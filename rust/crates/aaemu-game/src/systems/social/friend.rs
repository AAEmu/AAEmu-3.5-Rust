//! `Core/Managers/FriendMananger` + `Models/Game/Char/{CharacterFriends,CharacterBlocked}`: the
//! global friend list (`_allFriends`), `SendStatusChange`, `GetFriendInfo`, `FormatFriend`,
//! adding / removing friends and blocked users. (Moved here from `managers::friend`, which
//! re-exports this module.)

use std::collections::HashMap;
use std::sync::RwLock;

use sqlx::mysql::MySqlPool;
use sqlx::Row;

use crate::db::int;
use crate::db_character::{offline_blocked_infos, offline_friend_infos};
use crate::error::{GameError, Result};
use crate::managers::name::{normalize_name, normalize_removal_name};
use crate::models::char_data::{FriendEntry, FriendInfo};
use crate::models::character::Character;
use crate::packets::world::SCFriendStatusChangedPacket;
use crate::server::GameServer;
use crate::systems::economy::error_message::{
    ADD_FRIEND, BLOCK_USER, CANNOT_ADD_FRIEND_SELF, CANNOT_BLOCK_USER_SELF,
    CANNOT_FIND_IN_FRIEND_LIST, UNBLOCK_USER, USER_NOT_EXIST,
};
use crate::systems::social::packets::friend::*;
use crate::world::PlayerRef;

#[derive(Debug, Default)]
pub struct FriendManager {
    /// `_allFriends` (id -> template).
    all: RwLock<HashMap<u32, FriendEntry>>,
}

impl FriendManager {
    /// `Load()`. Note (C#): the dictionary is keyed by the `id` column alone while the table's
    /// key is `(id, owner)`, so a repeated id aborts the load (`Dictionary.Add`).
    pub async fn load(&self, pool: &MySqlPool) -> Result<()> {
        let rows = sqlx::query(
            "SELECT CAST(id AS SIGNED) AS id, CAST(friend_id AS SIGNED) AS friend_id, CAST(owner AS SIGNED) AS owner FROM friends",
        )
        .fetch_all(pool)
        .await?;
        let mut all = self
            .all
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for r in rows {
            let f = FriendEntry {
                id: int(&r, "id")? as u32,
                friend_id: int(&r, "friend_id")? as u32,
                owner: int(&r, "owner")? as u32,
            };
            if all.insert(f.id, f).is_some() {
                return Err(GameError::Protocol(format!(
                    "duplicate friends id {}",
                    f.id
                )));
            }
        }
        tracing::info!("Loaded {} friends", all.len());
        Ok(())
    }

    /// `AddToAllFriends(template)` (`TryAdd`).
    pub fn add_to_all(&self, f: FriendEntry) {
        self.all
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .entry(f.id)
            .or_insert(f);
    }

    /// `RemoveFromAllFriends(id)`.
    pub fn remove_from_all(&self, id: u32) {
        self.all
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&id);
    }

    /// Owners that have `character_id` as friend (`SendStatusChange` recipients).
    pub fn owners_of(&self, character_id: u32) -> Vec<u32> {
        self.all
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .values()
            .filter(|f| f.friend_id == character_id)
            .map(|f| f.owner)
            .collect()
    }

    pub fn count(&self) -> usize {
        self.all
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .len()
    }
}

/// `FormatFriend(character)` (`in_party` is the character's `InParty`).
pub fn format_friend(c: &Character, in_party: bool) -> FriendInfo {
    FriendInfo {
        character_id: c.id,
        name: c.unit.name.clone(),
        race: c.race,
        level: c.unit.level,
        heir_level: c.unit.heir_level,
        health: c.unit.hp,
        abilities: [c.ability1, c.ability2, c.ability3],
        x: c.unit.transform.x,
        y: c.unit.transform.y,
        z: c.unit.transform.z,
        zone_id: c.unit.transform.zone_id,
        in_party,
        is_online: true,
        last_world_leave_time: c.leave_time,
    }
}

pub(crate) fn format_friend_for(
    server: &GameServer,
    owner: &PlayerRef,
    target: &PlayerRef,
) -> Option<FriendInfo> {
    let position = crate::world::session::disclosed_character_position(server, owner, target);
    if crate::world::visibility::hidden_from_lookup(target, owner) {
        return None;
    }
    let c = target.data();
    let mut info = format_friend(&c, c.in_party);
    (info.x, info.y, info.z) = position.unwrap_or_default();
    Some(info)
}

/// `FriendMananger.SendStatusChange(unit, forOnline, value)`.
pub fn send_status_change(server: &GameServer, p: &PlayerRef, for_online: bool, value: bool) {
    let owners = server.friends.owners_of(p.character_id);
    if owners.is_empty() {
        return;
    }
    for owner in owners {
        let Some(o) = server.world.character_by_id(owner) else {
            continue;
        };
        let Some(mut info) = format_friend_for(server, &o, p) else {
            continue;
        };
        if for_online {
            info.is_online = value;
            if !value {
                (info.x, info.y, info.z) = (0.0, 0.0, 0.0);
            }
        } else {
            info.in_party = value;
        }
        o.send(SCFriendStatusChangedPacket { friend: info });
    }
}

/// `FriendMananger.GetFriendInfo(name)`: the online character, else the `characters` row of
/// that name (`None` when there is none).
pub async fn friend_info_by_name(server: &GameServer, name: &str) -> Option<FriendInfo> {
    if !crate::db::valid_persisted_name(name, 128) {
        return None;
    }
    if let Some(p) = server.world.character_by_name(name) {
        let c = p.data();
        return Some(format_friend(&c, c.in_party));
    }
    let want = normalize_name(name);
    let id =
        match sqlx::query("SELECT CAST(id AS SIGNED) AS id, name FROM characters WHERE `name` = ?")
            .bind(name)
            .fetch_all(&server.db)
            .await
        {
            // Filter in Rust so MySQL accent-insensitive collations do not alias accented names
            // (`#151`), keeping the last exact match (`while (reader.Read()) friendId = ...`).
            Ok(rows) => rows
                .iter()
                .filter(|r| {
                    r.try_get::<String, _>("name")
                        .is_ok_and(|row_name| normalize_name(&row_name) == want)
                })
                .last()
                .and_then(|r| int(r, "id").ok())
                .map_or(0, |v| v as u32),
            Err(e) => {
                tracing::error!("GetFriendInfo({name}): {e}");
                return None;
            }
        };
    if id == 0 {
        return None;
    }
    friend_infos(server, &[id]).await.into_iter().next()
}

/// `FriendMananger.GetFriendInfo(ids)`: online characters first, then the offline rows.
pub async fn friend_infos(server: &GameServer, ids: &[u32]) -> Vec<FriendInfo> {
    let mut out = Vec::new();
    let mut offline = Vec::new();
    for &id in ids {
        match server.world.character_by_id(id) {
            Some(p) => {
                let c = p.data();
                out.push(format_friend(&c, c.in_party));
            }
            None => offline.push(id),
        }
    }
    if offline.is_empty() {
        return out;
    }
    match offline_friend_infos(&server.db, &offline).await {
        Ok(v) => out.extend(v),
        Err(e) => tracing::error!("GetFriendInfo: {e}"),
    }
    out
}

/// `CharacterFriends.AddFriend(name)`.
///
/// Every refusal answers `SCAddFriend` (the client's `OnAddFriend` shows 551's "$1 does not
/// exist." from `FriendInfo.name` and the localized text for the others). Adding yourself is
/// refused with 501: a deviation from the C# `AddFriend`, which only rejected a missing or
/// duplicate id (recorded in `PORTING.md`). The already-a-friend id 502 is INFERRED (no
/// dedicated client text). A target that blocked the owner is answered with 551 as if
/// unknown (capture-pending, case `BLOCK-LIST-2`). A full list uses the existing add error.
pub async fn add_friend(server: &GameServer, owner: &PlayerRef, name: &str) {
    const MAX_FRIENDS: usize = 200;
    if owner.data().friends.len() >= MAX_FRIENDS {
        tracing::debug!(character = owner.character_id, "Friend list is full");
        owner.send(SCAddFriendPacket::failure(ADD_FRIEND, name));
        return;
    }
    let friend = match server.world.character_by_name(name) {
        Some(target) => format_friend_for(server, owner, &target),
        None => friend_info_by_name(server, name).await.map(|mut info| {
            (info.x, info.y, info.z) = (0.0, 0.0, 0.0);
            info
        }),
    };
    let Some(friend) = friend else {
        owner.send(SCAddFriendPacket::failure(USER_NOT_EXIST, name));
        return;
    };
    if friend.character_id == owner.character_id {
        owner.send(SCAddFriendPacket::failure(CANNOT_ADD_FRIEND_SELF, name));
        return;
    }
    // A friend add is a direct player-to-player request even though 1.2 has no separate
    // request packet (the list entry is written immediately): do not add someone who blocked
    // the owner. Offline targets have no loaded blocked list, so only online targets are
    // checked (capture-pending, case `BLOCK-LIST-2`).
    if server
        .world
        .character_by_id(friend.character_id)
        .is_some_and(|target| {
            crate::world::visibility::hidden_from_lookup(&target, owner)
                || is_blocked_by(&target, owner.character_id)
        })
    {
        // The client has no "target blocked you" text; answer with the unknown-user error
        // (551) so the owner gets a reply without learning about the block.
        owner.send(SCAddFriendPacket::failure(USER_NOT_EXIST, name));
        return;
    }
    let id = match server.ids.friend.get_next_id() {
        Ok(id) => id,
        Err(e) => {
            tracing::error!("{e}");
            return;
        }
    };
    let entry = FriendEntry {
        id,
        friend_id: friend.character_id,
        owner: owner.character_id,
    };
    let refused = {
        let mut c = owner.data();
        if c.friends.len() >= MAX_FRIENDS
            || c.friends.iter().any(|f| f.friend_id == friend.character_id)
        {
            true
        } else {
            c.friends.push(entry);
            false
        }
    };
    if refused {
        server.ids.friend.release_id(id);
        owner.send(SCAddFriendPacket::failure(ADD_FRIEND, name));
        return;
    }
    server.friends.add_to_all(entry);
    owner.send(SCAddFriendPacket {
        friend,
        success: true,
        error_message: 0,
    });
}

/// `CharacterFriends.RemoveFriend(name)`: unknown name 551, known but not on the list 556.
///
/// `#394`: resolves against the owner's saved friend IDs first (online -> `NameManager` -> DB
/// `characters`) using `normalize_removal_name`, so deleted friends stored with a `'!'`
/// tombstone under `DeleteReleaseName` can still be removed even if another character reused
/// their name.
pub async fn remove_friend(server: &GameServer, owner: &PlayerRef, name: &str) {
    let want = normalize_removal_name(name);
    let mut friend_ids: Vec<u32> = owner.data().friends.iter().map(|f| f.friend_id).collect();
    friend_ids.sort_unstable();
    let mut matched: Option<u32> = None;
    let mut unresolved = Vec::new();
    for fid in friend_ids {
        if let Some(p) = server.world.character_by_id(fid) {
            if normalize_removal_name(&p.data().unit.name) == want {
                matched = Some(fid);
                break;
            }
            continue;
        }
        if let Some(registered) = server.names.get_character_name(fid) {
            if normalize_removal_name(&registered) == want {
                matched = Some(fid);
                break;
            }
            continue;
        }
        unresolved.push(fid);
    }
    if matched.is_none() && !unresolved.is_empty() {
        if let Ok(infos) = offline_friend_infos(&server.db, &unresolved).await {
            if let Some(info) = infos
                .into_iter()
                .find(|info| normalize_removal_name(&info.name) == want)
            {
                matched = Some(info.character_id);
            }
        }
    }
    let target_id = match matched {
        Some(id) => id,
        None => {
            let Some(friend) = friend_info_by_name(server, name).await else {
                owner.send(SCDeleteFriendPacket::failure(USER_NOT_EXIST, 0, name));
                return;
            };
            friend.character_id
        }
    };
    let entry = {
        let mut c = owner.data();
        match c.friends.iter().position(|f| f.friend_id == target_id) {
            Some(i) => {
                let e = c.friends.remove(i);
                c.removed_friends.push(target_id);
                Some(e)
            }
            None => None,
        }
    };
    let Some(entry) = entry else {
        owner.send(SCDeleteFriendPacket::failure(
            CANNOT_FIND_IN_FRIEND_LIST,
            target_id,
            name,
        ));
        return;
    };
    server.friends.remove_from_all(entry.id);
    owner.send(SCDeleteFriendPacket {
        character_id: target_id,
        success: true,
        friend_name: name.to_string(),
        error_message: 0,
    });
}

/// `true` when `recipient` has blocked `sender_id`.
///
/// Every delivery path reads the list once under the recipient's lock and drops the delivery
/// when it returns `true`. The 1.2 client only displays what the server sends (its whisper
/// handler in `chat/chat_msg_event.alb` has no block-list check), so the server enforces the
/// list. 1.2 retail's sender-side reply is unknown: the client has no "target blocked you"
/// error, so the sender gets nothing (capture-pending, case `BLOCK-LIST-1`).
pub fn is_blocked_by(recipient: &PlayerRef, sender_id: u32) -> bool {
    let owner_id = recipient.character_id;
    recipient
        .data()
        .blocked
        .iter()
        .any(|&(owner, blocked)| owner == owner_id && blocked == sender_id)
}

/// Resolves a character name for the blocked list: the online character first, else the
/// `NameManager` registration (offline characters, including deleted-name exclusions). The
/// C# only resolved online characters, so blocking an offline player silently failed.
fn blocked_target(server: &GameServer, name: &str) -> Option<(u32, String)> {
    if let Some(p) = server.world.character_by_name(name) {
        let c = p.data();
        return Some((c.id, c.unit.name.clone()));
    }
    let id = server
        .names
        .get_character_id(&crate::managers::name::normalize_name(name));
    if id == 0 {
        return None;
    }
    let display = server
        .names
        .get_character_name(id)
        .unwrap_or_else(|| crate::managers::name::normalize_name(name));
    Some((id, display))
}

/// `CharacterBlocked.AddBlockedUser(name)`: unknown name 551, self 352, already blocked 353
/// (353 INFERRED: no dedicated client text).
pub fn add_blocked_user(server: &GameServer, owner: &PlayerRef, name: &str) {
    let Some((blocked_id, blocked_name)) = blocked_target(server, name) else {
        owner.send(SCAddBlockedUserPacket::failure(USER_NOT_EXIST, 0, name));
        return;
    };
    if blocked_id == owner.character_id {
        owner.send(SCAddBlockedUserPacket::failure(
            CANNOT_BLOCK_USER_SELF,
            blocked_id,
            &blocked_name,
        ));
        return;
    }
    let already = {
        let mut c = owner.data();
        if c.blocked.iter().any(|(_, b)| *b == blocked_id) {
            true
        } else {
            c.blocked.push((owner.character_id, blocked_id));
            false
        }
    };
    if already {
        owner.send(SCAddBlockedUserPacket::failure(
            BLOCK_USER,
            blocked_id,
            &blocked_name,
        ));
        return;
    }
    owner.send(SCAddBlockedUserPacket {
        character_id: blocked_id,
        character_name: blocked_name,
        success: true,
        error_message: 0,
    });
}

/// `CharacterBlocked.RemoveBlockedUser(name)`: unknown name 551, not blocked 354.
///
/// `#394`: resolves against the owner's saved blocked IDs first so deleted characters with
/// `'!'` release tombstones can still be unblocked.
pub async fn remove_blocked_user(server: &GameServer, owner: &PlayerRef, name: &str) {
    let want = normalize_removal_name(name);
    let mut blocked_ids: Vec<u32> = owner.data().blocked.iter().map(|&(_, b)| b).collect();
    blocked_ids.sort_unstable();
    let mut matched: Option<(u32, String)> = None;
    let mut unresolved = Vec::new();
    for bid in blocked_ids {
        if let Some(p) = server.world.character_by_id(bid) {
            let cname = p.data().unit.name.clone();
            if normalize_removal_name(&cname) == want {
                matched = Some((bid, cname));
                break;
            }
            continue;
        }
        if let Some(registered) = server.names.get_character_name(bid) {
            if normalize_removal_name(&registered) == want {
                matched = Some((bid, normalize_removal_name(&registered)));
                break;
            }
            continue;
        }
        unresolved.push(bid);
    }
    if matched.is_none() && !unresolved.is_empty() {
        if let Ok(infos) = offline_blocked_infos(&server.db, &unresolved).await {
            if let Some(info) = infos
                .into_iter()
                .find(|info| normalize_removal_name(&info.name) == want)
            {
                let clean = normalize_removal_name(&info.name);
                matched = Some((info.character_id, clean));
            }
        }
    }
    let (blocked_id, blocked_name) = match matched {
        Some(pair) => pair,
        None => match blocked_target(server, name) {
            Some(pair) => pair,
            None => {
                owner.send(SCDeleteBlockedUserPacket::failure(USER_NOT_EXIST, 0, name));
                return;
            }
        },
    };
    let not_blocked = {
        let mut c = owner.data();
        match c.blocked.iter().position(|(_, b)| *b == blocked_id) {
            Some(i) => {
                c.blocked.remove(i);
                c.removed_blocked.push(blocked_id);
                false
            }
            None => true,
        }
    };
    if not_blocked {
        owner.send(SCDeleteBlockedUserPacket::failure(
            UNBLOCK_USER,
            blocked_id,
            &blocked_name,
        ));
        return;
    }
    owner.send(SCDeleteBlockedUserPacket {
        character_id: blocked_id,
        success: true,
        blocked_name: name.to_string(),
        error_message: 0,
    });
}

#[cfg(test)]
mod cap_tests {
    use aaemu_commons::PacketStream;

    use crate::opcodes::{cs, sc};
    use crate::systems::social::flow_tests::{pc, settle};
    use crate::systems::social::packets::body;
    use crate::test_support::test_server;

    #[tokio::test]
    async fn friend_add_refuses_the_201st_entry() {
        let server = test_server();
        let mut a = pc(&server, 1, "Al", 100.0, 100.0);
        let mut b = pc(&server, 2, "Bob", 110.0, 100.0);
        let mut c = pc(&server, 3, "Carl", 120.0, 100.0);
        settle(&mut [&mut a, &mut b, &mut c]);
        a.p.data()
            .friends
            .extend((100..299).map(|id| crate::models::char_data::FriendEntry {
                id,
                friend_id: id,
                owner: 1,
            }));
        for name in ["Bob", "Carl"] {
            let mut s = PacketStream::new();
            s.write_str(name);
            a.send(&server, cs::CSAddFriendPacket, s).await;
            assert_eq!(a.p.data().friends.len(), 200);
            let frames = a.frames();
            assert_eq!(frames.len(), 1);
            assert_eq!(frames[0].0, sc::SCAddFriendPacket);
            if name == "Carl" {
                assert_eq!(
                    frames[0].1,
                    body(
                        &crate::systems::social::packets::friend::SCAddFriendPacket::failure(
                            502, name
                        )
                    )
                );
            }
        }
        assert_eq!(server.friends.owners_of(2), [1]);
        assert!(server.friends.owners_of(3).is_empty());
    }
}
