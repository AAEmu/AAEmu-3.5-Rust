//! Client-side mate cast authority. Skill eligibility and slave seat mapping are separate rules.

use std::sync::Arc;

use crate::server::GameServer;
use crate::systems::vehicles::data::attach_point;
use crate::world::{MateRef, PlayerRef, SlaveRef, WorldObject};

pub(super) const RIDERS_ESCAPE_SKILLS: [u32; 3] = [22_130, 22_131, 22_143];

pub(super) fn rider_escape_summoner(server: &GameServer, slave: &SlaveRef) -> Option<PlayerRef> {
    let (summoner, obj_id, instance) = {
        let slave = slave.data();
        (
            slave.summoner_id,
            slave.summoner_obj_id,
            slave.unit.transform.instance_id,
        )
    };
    let player = server.world.character_by_obj_id(obj_id)?;
    let current_instance = player.data().unit.transform.instance_id;
    (player.character_id == summoner && current_instance == instance).then_some(player)
}

pub(super) fn may_use_rider_escape(
    server: &GameServer,
    player: &PlayerRef,
    slave: &SlaveRef,
) -> bool {
    rider_escape_summoner(server, slave).is_some_and(|owner| Arc::ptr_eq(&owner, player))
}

pub(super) fn may_use_mate(player: &PlayerRef, mate: &MateRef) -> bool {
    let (point, riding, parent) = {
        let player = player.data();
        (
            player.attached_point,
            player.is_riding,
            player.unit.transform.parent_obj_id,
        )
    };
    let mate_data = mate.data();
    if mate_data.owner_obj_id == player.obj_id {
        return true; // Pet commands also work while the owner is unmounted.
    }
    riding
        && point != attach_point::NONE
        && parent == mate.obj_id
        && mate_data
            .passenger(point)
            .is_some_and(|seat| seat.obj_id == player.obj_id)
}

/// Whether `player` summoned `slave` (by object id, or by character id after a relog).
fn summoned_by(slave: &SlaveRef, player: &PlayerRef, character_id: u32) -> bool {
    let data = slave.data();
    data.summoner_obj_id == player.obj_id || (character_id != 0 && data.summoner_id == character_id)
}

/// A slave (ship, cannon, cart, ...) answers the skills of its owner and of the characters
/// attached to it (driver, gunner, passengers); a harpoon child also answers the owner of the
/// slave it is mounted on. A ship cannon answers only the character manning it.
pub(super) fn may_use_slave(
    server: &crate::server::GameServer,
    player: &PlayerRef,
    slave: &SlaveRef,
) -> bool {
    let (parent, point) = {
        let player = player.data();
        (player.unit.transform.parent_obj_id, player.attached_point)
    };
    let character_id = player.character_id;
    // A cannon mounted on a ship answers its gunner only: manning it is what grants the shot.
    if crate::systems::vehicles::slaves::is_manned_cannon(server, slave) {
        return parent == slave.obj_id
            && point == attach_point::DRIVER
            && slave
                .data()
                .attached_characters
                .iter()
                .any(|(seat, obj)| *seat == attach_point::DRIVER && *obj == player.obj_id);
    }
    if parent == slave.obj_id || summoned_by(slave, player, character_id) {
        return true;
    }
    let (attached, bearer) = {
        let data = slave.data();
        (
            data.attached_characters
                .iter()
                .any(|(_, obj)| *obj == player.obj_id),
            data.owner_obj_id,
        )
    };
    if attached {
        return true;
    }
    // A child slave mounted on another slave of the player (one level, like the attach tree).
    bearer != 0
        && super::geometry::world_of(server, &WorldObject::from(player))
            .and_then(|w| w.slave(bearer))
            .is_some_and(|bearer| summoned_by(&bearer, player, character_id))
}

/// Retail `mount_skills.id` rows for vehicle movement, weapon operation and siege mode.
fn slave_skill_requires_aboard(row: u32) -> bool {
    matches!(row,
        16..=20 | 22..=30 | 34..=35 | 37 | 39..=40 | 42..=46 | 48..=49 | 51..=52 |
        54 | 58 | 60 | 66..=67 | 69..=70 | 72 | 74 | 81 | 116 | 118 | 121 | 127 |
        129 | 142..=143 | 149 | 173..=176 | 178..=179 | 182..=186 | 189..=190 |
        193 | 198..=200 | 211..=212 | 216 | 237 | 245 | 249 | 264 | 266..=270 |
        273 | 276..=280 | 286 | 288 | 290 | 320..=321 | 324 | 330 | 341..=342 | 369
    )
}

fn slave_skill_allows_offboard(row: u32) -> bool {
    // Horns, cargo access, ship instruments, music and owner marking.
    // Summon and recall use the item or player skill paths.
    matches!(row, 65 | 120 | 123..=124 | 172 | 177 | 191 | 201 | 234..=236 |
        238..=240 | 254..=261 | 292..=294)
}

/// Mounted attacks, rider escape and steering/movement abilities. Pet attacks, heals,
/// and commands continue to work when the owner is dismounted.
fn mate_skill_requires_rider(skill_id: u32) -> bool {
    matches!(
        skill_id,
        11016
            | 11017
            | 11028
            | 11037
            | 11309
            | 15396
            | 17092
            | 17104
            | 17152
            | 17155
            | 17159
            | 17526
            | 20421
            | 20430
            | 21172
            | 21175
            | 22279
            | 22485
            | 22493
            | 22845
            | 22868
            | 22896
            | 23022
            | 23283
            | 23330
            | 23732
            | 24012
            | 24022
            | 24039
            | 24102
            | 24237
            | 24239
    )
}

pub(super) fn mate_skill_has_rider(player: &PlayerRef, mate: &MateRef, skill_id: u32) -> bool {
    if !mate_skill_requires_rider(skill_id) {
        return true;
    }
    let (parent, point, riding) = {
        let data = player.data();
        (
            data.unit.transform.parent_obj_id,
            data.attached_point,
            data.is_riding,
        )
    };
    riding
        && parent == mate.obj_id
        && point != attach_point::NONE
        && mate
            .data()
            .passenger(point)
            .is_some_and(|p| p.obj_id == player.obj_id)
}

fn aboard_slave(server: &crate::server::GameServer, player: &PlayerRef, slave: &SlaveRef) -> bool {
    let (parent, point) = {
        let data = player.data();
        (data.unit.transform.parent_obj_id, data.attached_point)
    };
    if point == attach_point::NONE {
        return false;
    }
    let occupies_seat = |vehicle: &SlaveRef| {
        vehicle
            .data()
            .attached_characters
            .contains(&(point, player.obj_id))
    };
    if parent == slave.obj_id {
        return occupies_seat(slave);
    }
    // Some ship implements are child slaves. An operator seated on the bearer can
    // control one when the ordinary ownership and bar checks also grant access.
    let bearer = slave.data().owner_obj_id;
    bearer != 0
        && bearer == parent
        && super::geometry::world_of(server, &WorldObject::from(player))
            .and_then(|world| world.slave(bearer))
            .is_some_and(|vehicle| occupies_seat(&vehicle))
}

pub(super) fn may_operate_bar_skill(
    server: &crate::server::GameServer,
    player: &PlayerRef,
    caster: &WorldObject,
    row: u32,
    skill_id: u32,
) -> bool {
    match caster {
        WorldObject::Mate(mate) => {
            mate_skill_has_rider(player, mate, skill_id)
                || super::source_authority::allow_missing(server, player, skill_id, "mate rider")
        }
        WorldObject::Slave(slave) => {
            if slave_skill_allows_offboard(row) || aboard_slave(server, player, slave) {
                return true;
            }
            if slave_skill_requires_aboard(row) {
                return super::source_authority::allow_missing(
                    server,
                    player,
                    skill_id,
                    "vehicle seat",
                );
            }
            super::source_authority::allow_uncertain(server, player, skill_id, "vehicle seat")
        }
        _ => false,
    }
}

/// Who may a `Mount` caster packet of `player` name as the caster: a mate the player may use or
/// a slave the player owns or is attached to. Any other object (the player itself, an NPC, a
/// doodad, another player, a foreign slave) is refused: a "mount" cast is a vehicle bar skill,
/// never a way to cast a player skill without its ability checks.
pub(super) fn may_cast_as(
    server: &crate::server::GameServer,
    player: &PlayerRef,
    caster: &WorldObject,
) -> bool {
    match caster {
        WorldObject::Mate(mate) => may_use_mate(player, mate),
        WorldObject::Slave(slave) => may_use_slave(server, player, slave),
        _ => false,
    }
}

/// The `mount_skills` rows the vehicle bar of `caster` offers: the mate's `skills` entries or
/// the slave template's `slave_mount_skills`, plus the entries `buff_mount_skills` grants
/// through the vehicle's active buffs.
fn vehicle_bar_mount_skills(
    server: &crate::server::GameServer,
    caster: &WorldObject,
) -> Option<Vec<u32>> {
    let data = &server.game_data.systems.vehicles;
    let mut mount_ids = match caster {
        WorldObject::Mate(mate) => mate.data().skills.clone(),
        WorldObject::Slave(slave) => data.slave_mount_skill_list(slave.data().unit.template_id),
        _ => return None,
    };
    let buffs: Vec<u32> = caster
        .with_unit(|u| {
            u.unit()
                .buffs
                .effects
                .iter()
                .filter(|b| !b.is_ended())
                .map(|b| b.template.id)
                .collect()
        })
        .unwrap_or_default();
    for buff_id in buffs {
        mount_ids.extend(data.buff_mount_skill_ids(buff_id));
    }
    Some(mount_ids)
}

/// Whether `skill_id` is on the mount / slave bar of `caster`: the mate's `skills` entries and
/// the slave template's `slave_mount_skills`, each a `mount_skills.id` that maps to the skill the
/// client casts, plus the entries `buff_mount_skills` grants through the vehicle's active buffs.
/// The bar also decides the rider / operator skill through `mount_attached_skills`.
pub(super) fn may_use_vehicle_skill(
    server: &crate::server::GameServer,
    caster: &WorldObject,
    skill_id: u32,
) -> bool {
    let data = &server.game_data.systems.vehicles;
    vehicle_bar_mount_skills(server, caster).is_some_and(|ids| {
        ids.iter()
            .any(|id| data.mount_skill_skill_id(*id) == skill_id)
    })
}

/// Whether the client's `mount_skills` row (`CSStartSkill.Caster.MountSkillTemplateId`) is on
/// the bar of `caster` and casts `skill_id`. The sender names the row it pressed, so a row that
/// is absent or names another skill is stale / forged; resolving the rider by it also keeps the
/// duplicate skill ids of the 1.2 data apart (59 '물 퍼올리기' vs 226 '물 퍼올리기(견본)').
pub(super) fn may_use_vehicle_skill_row(
    server: &crate::server::GameServer,
    caster: &WorldObject,
    mount_skill_id: u32,
    skill_id: u32,
) -> bool {
    let data = &server.game_data.systems.vehicles;
    mount_skill_id != 0
        && vehicle_bar_mount_skills(server, caster).is_some_and(|ids| ids.contains(&mount_skill_id))
        && data.mount_skill_skill_id(mount_skill_id) == skill_id
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every slave bar entry in the real 1.2 data maps to a skill its own slave accepts, and every
    /// mate bar entry maps to a skill the mate accepts. Also reports the item-summonable vehicles
    /// without bar skills (`carriage 7`, ...), which have no skill to authorize.
    #[tokio::test]
    #[ignore = "needs AAEMU_COMPACT_DB"]
    async fn real_compact_db_every_vehicle_bar_skill_is_allowed() {
        use crate::data::client_files::ClientFileManager;
        use crate::systems::vehicles::data::VehiclesData;
        use crate::world::Entity;

        let Ok(path) = std::env::var("AAEMU_COMPACT_DB") else {
            return;
        };
        let conn = rusqlite::Connection::open_with_flags(
            &path,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )
        .unwrap();
        let app = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("app");
        let files = ClientFileManager::new();
        let ctx = crate::systems::DataLoadCtx {
            conn: &conn,
            app_path: &app,
            files: &files,
            language: "en_us",
        };
        let vehicles = VehiclesData::load(&ctx).expect("vehicles data");
        let mut data = crate::data::GameData::empty();
        data.systems.vehicles = vehicles;
        let server = crate::test_support::test_server_with(data);
        let vehicles = &server.game_data.systems.vehicles;

        let mut checked = 0usize;
        for &(_, slave_id, mount_skill_id) in &vehicles.slave_mount_skills {
            let skill_id = vehicles.mount_skill_skill_id(mount_skill_id);
            assert_ne!(
                skill_id, 0,
                "slave {slave_id}: mount skill {mount_skill_id}"
            );
            let slave = Entity::new(0x300, crate::models::slave::Slave::new(1, slave_id));
            let caster = WorldObject::from(&slave);
            assert!(
                may_use_vehicle_skill(&server, &caster, skill_id),
                "slave {slave_id} must accept its bar skill {skill_id} (mount skill {mount_skill_id})"
            );
            checked += 1;
        }
        for m in &vehicles.npc_mount_skills {
            let skill_id = vehicles.mount_skill_skill_id(m.mount_skill_id);
            if skill_id == 0 {
                continue;
            }
            let mut mate = crate::models::mate::Mate::new(1, m.npc_id);
            mate.skills = vec![m.mount_skill_id];
            let mate = Entity::new(0x300, mate);
            let caster = WorldObject::from(&mate);
            assert!(
                may_use_vehicle_skill(&server, &caster, skill_id),
                "mate npc {} must accept its bar skill {skill_id}",
                m.npc_id
            );
            checked += 1;
        }
        assert!(checked > 0, "no vehicle bar skills loaded");
        // Independent pairs from the 1.2 data: mount skill 16 -> 10473 is the steel cannon's
        // bar (slave 10), mount skill 34 -> 13350 a slave bar skill.
        assert_eq!(vehicles.mount_skill_skill_id(16), 10_473);
        let cannon = Entity::new(0x301, crate::models::slave::Slave::new(2, 10));
        assert!(may_use_vehicle_skill(
            &server,
            &WorldObject::from(&cannon),
            10_473
        ));
        assert_eq!(vehicles.mount_skill_skill_id(34), 13_350);
        let cart = Entity::new(0x302, crate::models::slave::Slave::new(3, 79));
        assert!(may_use_vehicle_skill(
            &server,
            &WorldObject::from(&cart),
            13_350
        ));
        // Summonable vehicles with no `slave_mount_skills` rows in the 1.2 data: there is no
        // bar skill to authorize, so the strict allowlist must not invent one.
        for slave_id in [7u32, 9, 6, 3, 45, 52, 86, 18, 12, 13] {
            assert!(
                vehicles.slave_mount_skill_list(slave_id).is_empty(),
                "slave {slave_id} now has bar skills; add it to the allowlist coverage"
            );
        }
    }
}
