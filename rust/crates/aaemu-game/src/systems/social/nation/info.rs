//! Nation info window and member counter queries (3.5): `CS*NationInfo*`,
//! `CSSendNationMemberCountList`, `CSNationGetNationName` and their G2C answers.

use crate::data::world_data::SystemFaction;
use crate::server::GameServer;
use crate::systems::social::packets::nation::SCNationInfoSetPacket;
use crate::world::PlayerRef;

/// Maximum `title` / `content` length in UTF-16 code units (`string.Length` in C#).
/// Longer values are refused with the same error as a non-owner request.
const MAX_INFO_LEN: usize = 1024;

/// `NationManager.SetNationInfo`: the nation king updates the title/content, persists the row
/// immediately and broadcasts `SCNationInfoSet` to every online player. Returns `false` when the
/// character does not own a nation or a field exceeds [`MAX_INFO_LEN`] (the caller sends
/// `OnlyNationOwner`, as the C# handler does).
pub async fn set_nation_info(
    server: &GameServer,
    player: &PlayerRef,
    title: String,
    content: String,
) -> bool {
    if title.encode_utf16().count() > MAX_INFO_LEN || content.encode_utf16().count() > MAX_INFO_LEN
    {
        return false;
    }
    let (faction_id, expedition_id) = {
        let data = player.data();
        (data.unit.faction_id, data.unit.expedition_id)
    };
    let Some(nation_id) = server.systems.social.nations.set_info(
        faction_id,
        expedition_id,
        player.character_id,
        &title,
        &content,
    ) else {
        return false;
    };
    {
        let _save = server.save.transaction_lock().await;
        if let Err(error) = sqlx::query("UPDATE nations SET title = ?, content = ? WHERE id = ?")
            .bind(crate::db::utf8mb4_column(&title, MAX_INFO_LEN).as_ref())
            .bind(crate::db::utf8mb4_column(&content, MAX_INFO_LEN).as_ref())
            .bind(nation_id)
            .execute(&server.db)
            .await
        {
            tracing::error!("Persisting the info of nation {nation_id} failed: {error}");
        }
    }
    server
        .world
        .broadcast_to_server(&SCNationInfoSetPacket { title, content });
    true
}

/// `NationManager.MemberCounts()`: `(nation id, member count, max member count)` for every
/// player nation, in `NationManager.All` order.
pub fn member_counts(server: &GameServer) -> Vec<(u32, i32, i32)> {
    let dominions = server.systems.housing.dominions.snapshots();
    let limits = &server.game_data.systems.social.nation_data;
    server
        .systems
        .social
        .nations
        .all()
        .into_iter()
        .map(|nation| {
            let members = server
                .expeditions
                .get(nation.expedition_id)
                .map_or(0, |expedition| expedition.members.len() as i32);
            let dominion_count = dominions
                .iter()
                .filter(|state| state.owner_expedition_id == nation.expedition_id)
                .count() as i32;
            (
                nation.id,
                members,
                limits.max_members_for_dominions(dominion_count),
            )
        })
        .collect()
}

/// `CSNationGetNationName`: every nation whose faction is known, as `(faction, title, content)`.
/// `FactionManager.GetFaction` returns the static record for an id that exists there and the
/// nation's own restored record otherwise.
pub fn nation_list(server: &GameServer) -> Vec<(SystemFaction, String, String)> {
    server
        .systems
        .social
        .nations
        .all()
        .into_iter()
        .map(|nation| {
            let faction = server
                .game_data
                .factions
                .get(nation.id)
                .cloned()
                .unwrap_or_else(|| nation.system_faction());
            (faction, nation.title.clone(), nation.content.clone())
        })
        .collect()
}

/// `NationManager.GetNation(id)` helper for the info window.
pub fn nation_info(server: &GameServer, nation_id: u32) -> Option<(String, String)> {
    server
        .systems
        .social
        .nations
        .get(nation_id)
        .map(|nation| (nation.title, nation.content))
}
