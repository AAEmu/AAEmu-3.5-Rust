//! `UnitReqs.Validate` and `UnitRequirementsGameData.CanUseSkill`, plus
//! `SkillResultHelper.SkillResultErrorKeyToId` (1.2 / r208022 numbering).

use crate::data::items::ITEM_TREASURE_MAP_WITH_COORDINATES;
use crate::models::container::slot_type;
use crate::models::item::{Item, ItemClass};
use crate::server::GameServer;
use crate::world::{PlayerRef, WorldObject};

use super::data::{SkillTemplate, UnitReq};
use super::types::SkillCaster;

/// `UnitReqsValidationResult` (`ResultKey` as the C# key name, `ResultUShort`, `ResultUInt`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReqResult {
    pub key: &'static str,
    pub ushort: u16,
    pub value: u32,
}

impl ReqResult {
    pub const OK: ReqResult = ReqResult {
        key: "ok",
        ushort: 0,
        value: 0,
    };

    pub fn is_ok(&self) -> bool {
        self.key == "ok"
    }
}

/// `SkillResultHelper.SkillResultErrorKeyToIdFor_r208022`.
pub fn skill_result_for_key(key: &str) -> u8 {
    const TABLE: &[(&str, u8)] = &[
        ("", 0),
        ("ok", 0),
        ("skill_success", 0),
        ("skill_failure", 1),
        ("skill_source_died", 2),
        ("skill_source_alive", 3),
        ("skill_target_died", 4),
        ("skill_target_destroyed", 5),
        ("skill_target_alive", 6),
        ("skill_on_casting", 7),
        ("skill_cooldown_time", 8),
        ("skill_no_target", 9),
        ("skill_lack_health", 10),
        ("skill_lack_mana", 11),
        ("skill_obstacle", 12),
        ("skill_outof_height", 13),
        ("skill_too_close_range", 14),
        ("skill_too_far_range", 15),
        ("skill_outof_angle", 16),
        ("skill_cannot_cast_in_combat", 17),
        ("skill_cannot_cast_while_moving", 18),
        ("skill_cannot_cast_in_stun", 19),
        ("skill_cannot_cast_while_walking", 20),
        ("skill_cannot_cast_in_swimming", 21),
        ("skill_blank_minded", 22),
        ("skill_silence", 23),
        ("skill_crippled", 24),
        ("skill_cannot_cast_in_channeling", 25),
        ("skill_cannot_cast_in_prison", 26),
        ("skill_need_stealth", 27),
        ("skill_need_nocombat_target", 28),
        ("skill_target_immune", 29),
        ("skill_invalid_skill", 30),
        ("skill_inactive_ability", 31),
        ("skill_not_enough_ability_level", 32),
        ("skill_invalid_source", 33),
        ("skill_invalid_target", 34),
        ("skill_invalid_location", 35),
        ("skill_need_reagent", 36),
        ("skill_item_locked", 37),
        ("skill_need_money", 38),
        ("skill_need_labor_power", 39),
        ("skill_source_is_hanging", 40),
        ("skill_source_is_riding", 41),
        ("skill_higher_buff", 42),
        ("skill_not_pvp_area", 43),
        ("skill_not_now", 44),
        ("skill_no_perm", 45),
        ("skill_bag_full", 46),
        ("skill_protected_faction", 47),
        ("skill_protected_level", 48),
        ("skill_unit_reqs_or_fail", 49),
        ("backpack_occupied", 51),
        ("skill_obstacle_for_spawn_doodad", 52),
        ("skill_cannot_spawn_doodad_in_house", 53),
        ("skill_cannot_use_for_self", 54),
        ("skill_not_preoccupied", 55),
        ("skill_not_my_npc", 56),
        ("skill_not_checked_second_pass", 57),
        ("SKILL_CANNOT_USE_HERE", 58),
        ("skill_invalid_grade_enchant_support_item", 59),
        ("skill_check_character_p_stat_min", 60),
        ("skill_check_character_p_stat_max", 61),
        ("skill_item_secured", 62),
        ("skill_invalid_account_attribute", 63),
        ("skill_urk_level", 64),
        ("skill_urk_ability", 65),
        ("skill_urk_race", 66),
        ("skill_urk_gender", 67),
        ("skill_urk_equip_slot", 68),
        ("skill_urk_equip_item", 69),
        ("skill_urk_own_item", 70),
        ("skill_urk_trained_skill", 71),
        ("skill_urk_combat", 72),
        ("skill_urk_stealth", 73),
        ("skill_urk_health", 74),
        ("skill_urk_buff", 75),
        ("skill_urk_target_buff", 76),
        ("skill_urk_target_combat", 77),
        ("skill_urk_can_learn_craft", 78),
        ("skill_urk_doodad_range", 79),
        ("skill_urk_equip_shield", 80),
        ("skill_urk_nobuff", 81),
        ("skill_urk_target_buff_tag", 82),
        ("skill_urk_corpse_range", 83),
        ("skill_urk_equip_weapon_type", 84),
        ("skill_urk_target_health_less_than", 85),
        ("skill_urk_target_npc", 86),
        ("skill_urk_target_doodad", 87),
        ("skill_urk_equip_ranged", 88),
        ("skill_urk_no_buff_tag", 89),
        ("skill_urk_complete_quest_context", 90),
        ("skill_urk_progress_quest_context", 91),
        ("skill_urk_ready_quest_context", 92),
        ("skill_urk_target_npc_group", 93),
        ("skill_urk_area_sphere", 94),
        ("skill_urk_except_complete_quest_context", 95),
        ("skill_urk_precomplete_quest_context", 96),
        ("skill_urk_target_owner_type", 97),
        ("skill_urk_not_under_water", 98),
        ("skill_urk_faction_match", 99),
        ("skill_urk_tod", 100),
        ("skill_urk_mother_faction", 101),
        ("skill_urk_actability_point", 102),
        ("skill_urk_crime_point", 103),
        ("skill_urk_honor_point", 104),
        ("skill_urk_living_point", 105),
        ("skill_urk_crime_record", 106),
        ("skill_urk_jury_point", 107),
        ("skill_urk_source_owner_type", 108),
        ("skill_urk_appelation", 109),
        ("skill_urk_in_zone", 110),
        ("skill_urk_out_zone", 111),
        ("skill_urk_dominion_owner", 112),
        ("skill_urk_verdict_only", 113),
        ("skill_urk_faction_match_only", 114),
        ("skill_urk_mother_faction_only", 115),
        ("skill_urk_nation_owner", 116),
        ("skill_urk_faction_match_only_not", 117),
        ("skill_urk_mother_faction_only_not", 118),
        ("skill_urk_nation_member", 119),
        ("skill_urk_nation_member_not", 120),
        ("skill_urk_nation_owner_at_pos", 121),
        ("skill_urk_dominion_owner_at_pos", 122),
        ("skill_urk_housing", 123),
        ("skill_urk_health_margin", 124),
        ("skill_urk_mana_margin", 125),
        ("skill_urk_labor_power_margin", 126),
        ("skill_urk_unknown", 127),
        ("skill_urk_max_level", 128),
        ("skill_urk_expedition_owner", 129),
        ("skill_urk_expedition_member", 130),
    ];
    TABLE.iter().find(|(k, _)| *k == key).map_or(1, |(_, v)| *v)
}

fn ret(key: &'static str, success: bool) -> ReqResult {
    if success {
        ReqResult::OK
    } else {
        ReqResult {
            key,
            ushort: 0,
            value: 0,
        }
    }
}

fn ret_value(key: &'static str, value: u32, success: bool) -> ReqResult {
    if success {
        ReqResult::OK
    } else {
        ReqResult {
            key,
            ushort: 0,
            value,
        }
    }
}

fn ret_ushort(key: &'static str, ushort: u16, value: u32, success: bool) -> ReqResult {
    if success {
        ReqResult::OK
    } else {
        ReqResult { key, ushort, value }
    }
}

/// r208022 point-requirement comparison: `v1 == 0` means `points >= v2`, nonzero means `points <= v2` (`#159`).
#[inline]
fn meets_point_req(points: i32, v1: u32, v2: u32) -> bool {
    if v1 == 0 {
        i64::from(points) >= i64::from(v2)
    } else {
        i64::from(points) <= i64::from(v2)
    }
}

/// True when `player` is actively driving a wheeled physical vehicle moving faster than 5 m/s (`#159`).
pub(crate) fn is_driving_moving_physical_vehicle(server: &GameServer, player: &PlayerRef) -> bool {
    let (parent_id, attached_point) = {
        let c = player.data();
        (c.unit.transform.parent_obj_id, c.attached_point)
    };
    if parent_id == 0 || attached_point != crate::models::unit::attach_point::DRIVER {
        return false;
    }
    let Some(slave) = server
        .world
        .object(parent_id)
        .and_then(|o| o.as_slave().cloned())
    else {
        return false;
    };
    let (model_id, is_driver, vel) = {
        let s = slave.data();
        let is_driver = s.attached_characters.iter().any(|(ap, id)| {
            *ap == crate::models::unit::attach_point::DRIVER && *id == player.obj_id
        });
        (s.unit.model_id, is_driver, s.vehicle_velocity)
    };
    if !is_driver {
        return false;
    }
    let is_wheeled = server
        .game_data
        .systems
        .vehicles
        .vehicle_model(model_id)
        .is_some_and(|m| m.use_wheeled_vehicle_simulation);
    if !is_wheeled {
        return false;
    }
    let speed_sq = vel[0] * vel[0] + vel[1] * vel[1] + vel[2] * vel[2];
    speed_sq > 25.0
}

/// `UnitRequirementsGameData.CanActivateHighAbility(id, orUnitReqs, owner)`: the authored
/// `unit_reqs` rows of the `HighAbility` owner type for `id`. No rows -> true; OR needs one
/// passing row; AND needs every row to pass. `target ?? owner` is the owner itself.
pub fn can_activate_high_ability(
    server: &GameServer,
    id: u32,
    or_unit_reqs: bool,
    owner: &WorldObject,
) -> bool {
    let Some(rows) = server.game_data.systems.skills.unit_reqs.get("HighAbility") else {
        return true;
    };
    let rows: Vec<&UnitReq> = rows.iter().filter(|row| row.owner_id == id).collect();
    if rows.is_empty() {
        return true;
    }
    if or_unit_reqs {
        rows.iter()
            .any(|row| validate(server, row, owner, Some(owner)).is_ok())
    } else {
        rows.iter()
            .all(|row| validate(server, row, owner, Some(owner)).is_ok())
    }
}

/// `UnitReqs.Validate(owner, target)`.
pub fn validate(
    server: &GameServer,
    req: &UnitReq,
    owner: &WorldObject,
    target: Option<&WorldObject>,
) -> ReqResult {
    let unit = owner.is_unit().then_some(owner);
    let target_unit = target.filter(|t| t.is_unit());
    let player = owner.as_player();
    let (v1, v2) = (req.value1, req.value2);
    let items = server.systems.skills.ext.items();
    let quests = server.systems.skills.ext.quests();
    match req.kind {
        0x01 => ret(
            "skill_urk_level",
            unit.and_then(|u| u.with_unit(|x| x.unit().level))
                .is_some_and(|l| u32::from(l) >= v1 && (v2 == 0 || u32::from(l) <= v2)),
        ),
        0x02 => ret(
            "skill_urk_ability",
            player.is_some_and(|p| {
                let c = p.data();
                crate::db_character::ab_level(server, &c, v1 as u8) >= v2 as i32
            }),
        ),
        0x03 => ret(
            "skill_urk_race",
            player.is_some_and(|p| u32::from(p.data().race) == v1),
        ),
        0x04 => ret(
            "skill_urk_gender",
            player.is_some_and(|p| u32::from(p.data().gender) == v1),
        ),
        0x08 => ret(
            "skill_urk_equip_slot",
            player.is_some_and(|p| items.has_equipped(server, p, v1 as i32)),
        ),
        0x09 => ret(
            "skill_urk_equip_item",
            player.is_some_and(|p| {
                let equipment = p.data().inventory.equipment().clone();
                let equipped = !equipment
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .items_by_template(v1, -1)
                    .0
                    .is_empty();
                equipped
            }),
        ),
        0x0A => ret_value(
            "skill_urk_own_item",
            v1,
            player.is_some_and(|p| items.item_count(server, p, v1) > 0),
        ),
        0x0B => ret(
            "skill_urk_trained_skill",
            player.is_some_and(|p| p.data().skills.skills.iter().any(|s| s.id == v1)),
        ),
        0x0C => ret(
            "skill_urk_combat",
            unit.and_then(|u| u.with_unit(|x| x.unit().is_in_battle)) == Some(false),
        ),
        0x0F => ret_value(
            "skill_urk_buff",
            v1,
            unit.is_some_and(|u| u.with_base_unit(|b| b.buffs().check_buff(v1))),
        ),
        0x10 => ret_value(
            "skill_urk_target_buff",
            v1,
            target_unit.is_some_and(|t| t.with_base_unit(|b| b.buffs().check_buff(v1))),
        ),
        0x11 => ret(
            "skill_urk_target_combat",
            target_unit.and_then(|t| t.with_unit(|x| x.unit().is_in_battle)) == Some(false),
        ),
        // `UnitReqsKindType.CanLearnCraft` (0x13): CraftId, must not have learned it. The C#
        // branch was commented out (`UnitReqs.cs:96`, a2ab80abd^); the 1.2 data has 9 skills
        // using it, all training skills for a gated craft. Deviation recorded in PORTING.md.
        0x13 => ret_value(
            "skill_urk_can_learn_craft",
            v1,
            player.is_some_and(|p| !p.data().learned_crafts.contains(&v1)),
        ),
        0x14 => {
            let range = v2 as f32 / 1000.0;
            let o = super::geometry::Target::Obj(owner.clone());
            let found = super::geometry::around_radius(server, &o, range * 2.0, true)
                .into_iter()
                .filter(|d| d.as_doodad().is_some())
                .any(|d| {
                    super::geometry::distance_to(
                        server,
                        &o,
                        &super::geometry::Target::Obj(d.clone()),
                        true,
                    ) <= range
                        && d.with_base_unit(|b| b.template_id()) == v1
                });
            ret_value("skill_urk_doodad_range", v1, found)
        }
        0x15 => ret(
            "skill_urk_equip_shield",
            unit.is_some_and(|u| {
                items
                    .weapon_holdable(server, u, super::stats::equip_slot::OFFHAND)
                    .is_some_and(|h| h.slot_type_id == super::stats::slot_type::SHIELD)
            }),
        ),
        0x16 => ret_value(
            "skill_urk_nobuff",
            v1,
            unit.is_some_and(|u| !u.with_base_unit(|b| b.buffs().check_buff(v1))),
        ),
        0x17 => {
            let t = target_unit.or(unit);
            ret_value(
                "skill_urk_target_buff_tag",
                v1,
                t.is_some_and(|t| super::buffs::check_buff_tag(server, t, v1)),
            )
        }
        0x1A => ret(
            "skill_urk_target_health_less_than",
            target_unit
                .and_then(|t| t.with_unit(|x| x.unit().hpp()))
                .is_some_and(|h| h >= v1 as i32 && h <= v2 as i32),
        ),
        0x1B => ret_value(
            "skill_urk_target_npc",
            v1,
            target_unit.is_some_and(|t| {
                t.as_npc().is_some() && t.with_base_unit(|b| b.template_id()) == v1
            }),
        ),
        0x1C => {
            if let Some(target) = target {
                return ret(
                    "skill_urk_target_doodad",
                    target.as_doodad().is_some()
                        && target.with_base_unit(|b| b.template_id()) == v1,
                );
            }
            let current = unit
                .and_then(|u| u.with_unit(|x| x.unit().current_target))
                .unwrap_or(0);
            let doodad = server
                .world
                .object(current)
                .filter(|o| o.as_doodad().is_some())
                .or_else(|| {
                    unit.and_then(|u| {
                        super::geometry::around_radius(
                            server,
                            &super::geometry::Target::Obj(u.clone()),
                            5.0,
                            true,
                        )
                        .into_iter()
                        .find(|d| {
                            d.as_doodad().is_some() && d.with_base_unit(|b| b.template_id()) == v1
                        })
                    })
                });
            ret(
                "skill_urk_target_doodad",
                doodad.is_some_and(|d| d.with_base_unit(|b| b.template_id()) == v1),
            )
        }
        0x1D => ret(
            "skill_urk_equip_ranged",
            match owner {
                WorldObject::Npc(_) | WorldObject::Mate(_) | WorldObject::Slave(_) => true,
                WorldObject::Player(p) => items.has_equipped(
                    server,
                    p,
                    if v1 == 1 {
                        super::stats::equip_slot::MUSICAL
                    } else {
                        super::stats::equip_slot::RANGED
                    },
                ),
                _ => false,
            },
        ),
        0x1E => ret(
            "skill_urk_no_buff_tag",
            unit.is_some_and(|u| !super::buffs::check_buff_tag(server, u, v1)),
        ),
        0x1F => ret_value(
            "skill_urk_complete_quest_context",
            v1,
            player.is_some_and(|p| quests.quest_completed(server, p, v1)),
        ),
        0x20 => ret_value(
            "skill_urk_progress_quest_context",
            v1,
            player.is_some_and(|p| quests.quest_step(server, p, v1) == Some(QUEST_STEP_PROGRESS)),
        ),
        0x21 => ret_value(
            "skill_urk_ready_quest_context",
            v1,
            player.is_some_and(|p| quests.quest_step(server, p, v1) == Some(QUEST_STEP_READY)),
        ),
        // value2 != 0 negates: "target is NOT in group value1" (10.x zone sub_39770380;
        // e.g. skill 16881, Detection Orb, value1 200 value2 1).
        0x22 => ret(
            "skill_urk_target_npc_group",
            target_unit.is_some_and(|t| {
                let groups = &server.game_data.systems.quests.group_npcs;
                t.as_npc().is_some()
                    && !groups.members(v1).is_empty()
                    && groups.contains(v1, t.with_base_unit(|b| b.template_id())) == (v2 == 0)
            }),
        ),
        0x23 => {
            let p =
                super::geometry::world_pos(server, &super::geometry::Target::Obj(owner.clone()));
            ret_value(
                "skill_urk_area_sphere",
                v1,
                quests.inside_area_sphere(server, v1, v2, (p.x, p.y, p.z)),
            )
        }
        0x24 => ret(
            "skill_failure",
            player.is_some_and(|p| !quests.quest_completed(server, p, v1)),
        ),
        0x25 => ret_value(
            "skill_urk_precomplete_quest_context",
            v1,
            player.is_some_and(|p| {
                !quests.quest_completed(server, p, v1) && quests.quest_step(server, p, v1).is_some()
            }),
        ),
        0x26 => ret(
            "skill_urk_target_owner_type",
            target_unit
                .and_then(|t| t.with_unit(|x| x.base_unit_type() as u8))
                .is_some_and(|k| u32::from(k) == v1),
        ),
        0x27 => ret(
            "skill_urk_not_under_water",
            unit.and_then(|u| u.with_unit(|x| x.unit().is_under_water)) == Some(false),
        ),
        0x28 | 0x37 => ret_value(
            if req.kind == 0x28 {
                "skill_urk_faction_match"
            } else {
                "skill_urk_faction_match_only"
            },
            v1,
            unit.map_or(0, |u| u.with_base_unit(|b| b.faction_id())) == v1,
        ),
        0x29 => {
            let t = (f64::from(server.time.get_time()) * 100.0).floor() as u32;
            ret(
                "skill_urk_tod",
                if v1 <= v2 {
                    t >= v1 && t <= v2
                } else {
                    t >= v1 || t <= v2
                },
            )
        }
        0x2A | 0x38 => {
            let mother = unit
                .map(|u| u.with_base_unit(|b| b.faction_id()))
                .and_then(|f| server.game_data.factions.get(f).map(|x| x.mother_id))
                .unwrap_or(0);
            ret(
                if req.kind == 0x2A {
                    "skill_urk_mother_faction"
                } else {
                    "skill_urk_mother_faction_only"
                },
                mother == v1,
            )
        }
        0x2B => ret_value(
            "skill_urk_actability_point",
            v1,
            player.is_some_and(|p| {
                p.data()
                    .actability
                    .actabilities
                    .iter()
                    .find(|a| a.id == v1)
                    .is_some_and(|a| a.point >= v2 as i32)
            }),
        ),
        0x2C => ret_value(
            "skill_urk_crime_point",
            v1,
            player.is_some_and(|p| meets_point_req(i32::from(p.data().crime_point), v1, v2)),
        ),
        0x2E => ret_value(
            "skill_urk_crime_record",
            v1,
            player.is_some_and(|p| meets_point_req(p.data().infamy_point, v1, v2)),
        ),
        0x44 => ret_ushort(
            "skill_urk_unknown",
            0x308,
            0,
            !player.is_some_and(|p| is_driving_moving_physical_vehicle(server, p)),
        ),
        0x2D => ret(
            "skill_urk_honor_point",
            player.is_some_and(|p| {
                let h = p.data().honor_point;
                h >= v1 as i32 && h <= v2 as i32
            }),
        ),
        0x2F => ret_value(
            "skill_urk_jury_point",
            v1,
            player.is_some_and(|p| meets_point_req(p.data().jury_point, v1, v2)),
        ),
        0x30 => ret(
            "skill_failure",
            unit.and_then(|u| u.with_unit(|x| x.base_unit_type() as u8))
                .is_some_and(|k| u32::from(k) == v1),
        ),
        0x31 => ret(
            "skill_failure",
            player.is_some_and(|p| p.data().appellations.appellations.contains(&v1)),
        ),
        0x32 => ret(
            "skill_failure",
            player.is_some_and(|p| {
                let v = p.data().vocation_point;
                v >= v1 as i32 && v <= v2 as i32
            }),
        ),
        0x33 | 0x34 => {
            let zone_key = owner.transform().zone_id;
            let zone_id = server.game_data.zones.zone_by_key(zone_key).map(|z| z.id);
            if req.kind == 0x33 {
                ret_value("skill_urk_in_zone", v1, zone_id == Some(v1))
            } else {
                ret_value("skill_urk_out_zone", v1, zone_id != Some(v1))
            }
        }
        0x36 => ret(
            "skill_urk_verdict_only",
            player.is_some_and(|p| p.data().jury_point != 0),
        ),
        0x3A | 0x3B => {
            let f = unit.map_or(0, |u| u.with_base_unit(|b| b.faction_id()));
            if req.kind == 0x3A {
                ret("skill_urk_faction_match_only_not", f != v1)
            } else {
                let mother = server.game_data.factions.get(f).map_or(0, |x| x.mother_id);
                ret("skill_urk_mother_faction_only_not", mother != v1)
            }
        }
        0x41 | 0x42 => {
            let remaining = unit.and_then(|u| {
                u.with_unit(|u| {
                    let u = u.unit();
                    if req.kind == 0x41 {
                        i64::from(u.max_hp) - i64::from(u.hp)
                    } else {
                        i64::from(u.max_mp) - i64::from(u.mp)
                    }
                })
            });
            ret_value(
                if req.kind == 0x41 {
                    "skill_urk_health_margin"
                } else {
                    "skill_urk_mana_margin"
                },
                v1,
                remaining.is_some_and(|remaining| i64::from(v1) <= remaining),
            )
        }
        0x43 => {
            // TimedRewardsManager.GetMaxLabor(premium) - LaborPower. Read both values under one
            // data guard: two `p.data()` temporaries in one expression would lock the same std
            // Mutex twice and deadlock (`max_labor` only needs the account id).
            let remaining = player.map_or(0, |p| {
                let (account_id, labor_power) = {
                    let c = p.data();
                    (c.account_id, c.labor_power)
                };
                max_labor(server, account_id) - i32::from(labor_power)
            });
            ret_value("skill_urk_labor_power_margin", v1, v1 as i32 <= remaining)
        }
        0x45 => ret(
            "skill_urk_max_level",
            player.is_some_and(|p| u32::from(p.data().unit.level) <= v1),
        ),
        0x46 => ret(
            "skill_failure",
            player.is_some_and(|p| {
                let c = p.data();
                c.unit.expedition_id != 0
                    && server
                        .expeditions
                        .get(c.unit.expedition_id)
                        .is_some_and(|e| e.faction.owner_id == c.id)
            }),
        ),
        0x47 => ret(
            "skill_failure",
            player.is_some_and(|p| p.data().unit.expedition_id > 0),
        ),
        0x48 => ret(
            "skill_failure",
            player.is_some_and(|p| {
                !quests.quest_completed(server, p, v1)
                    && quests.quest_step(server, p, v1) != Some(QUEST_STEP_PROGRESS)
            }),
        ),
        0x49 => ret(
            "skill_failure",
            player.is_some_and(|p| {
                !quests.quest_completed(server, p, v1)
                    && quests.quest_step(server, p, v1) != Some(QUEST_STEP_READY)
            }),
        ),
        // C# 3.5 `UnitReqsKindType.Hero = 0x4F` (79): 3.5 `unit_reqs` uses it for hero gates
        // (Sk 29492 hero throne value1=0; grade-gated hero item rows value1=2..4). Active hero
        // status comes from `MobilizationManager`, the single roster source; grade is not tracked
        // yet, so value1 > 0 fails closed rather than letting non-graded heroes through.
        0x4F => ret_value(
            "skill_urk_hero",
            v1,
            player.is_some_and(|p| {
                if v1 != 0 {
                    return false;
                }
                let c = p.data();
                let mother = crate::systems::social::util::alliance_id(server, c.unit.faction_id);
                mother != 0 && server.systems.social.mobilization.active_hero(mother) == Some(c.id)
            }),
        ),
        _ => ReqResult::OK,
    }
}

/// `QuestComponentKind.Progress` / `Ready`.
pub const QUEST_STEP_PROGRESS: u8 = 4;
pub const QUEST_STEP_READY: u8 = 6;

/// `TimedRewardsManager.GetMaxLabor(player.Connection.Payment.PremiumState)` with the account's
/// real payment / premium grade (`premium_benefits.max_labor`).
pub fn max_labor(server: &GameServer, account_id: u32) -> i32 {
    i32::from(crate::systems::services::premium::max_labor(
        server, account_id,
    ))
}

/// `UnitRequirementsGameData.CanUseSkill(skillTemplate, ownerUnit, skillCaster)`.
pub fn can_use_skill(
    server: &GameServer,
    template: &SkillTemplate,
    owner: &WorldObject,
    skill_caster: &SkillCaster,
) -> ReqResult {
    let target = if template.target_type == 0 {
        Some(owner.clone())
    } else {
        let current = owner.with_unit(|u| u.unit().current_target).unwrap_or(0);
        server.world.object(current)
    };
    can_use_skill_on_target(server, template, owner, skill_caster, target.as_ref())
}

/// Whether `caster` is detained by the justice system (in prison, awaiting trial, or on trial).
pub(crate) fn has_justice_restriction(server: &GameServer, caster: &WorldObject) -> bool {
    use crate::systems::social::crime::buff;
    let Some(player) = caster.as_player() else {
        return false;
    };
    let detained_buff = player.data().unit.buffs.check_buffs(&[
        buff::PRISONER_NUIAN,
        buff::PRISONER_HARANYAN,
        buff::FORCIBLY_AWAITING_TRIAL,
        buff::TRIAL_DEFENDANT,
    ]);
    detained_buff
        || server
            .systems
            .social
            .trials
            .is_defendant(player.character_id)
}

/// Validate the resolved cast target, which may differ from the selected unit.
pub fn can_use_skill_on_target(
    server: &GameServer,
    template: &SkillTemplate,
    owner: &WorldObject,
    skill_caster: &SkillCaster,
    target: Option<&WorldObject>,
) -> ReqResult {
    // Buried Treasure check (no table carries this requirement).
    if template.id == super::skill::DIG_UP_TREASURE_SKILL
        && treasure_map_nearby(server, owner.as_player(), TREASURE_MAP_DIG_RANGE).is_none()
    {
        return ReqResult {
            key: "skill_urk_own_item",
            ushort: 0,
            value: ITEM_TREASURE_MAP_WITH_COORDINATES,
        };
    }
    let reqs: Vec<UnitReq> = server
        .game_data
        .systems
        .skills
        .unit_skill_requirements(template.id)
        .into_iter()
        .cloned()
        .collect();
    if reqs.is_empty() {
        return ReqResult::OK;
    }
    let mut res = !template.or_unit_reqs;
    let mut last_failed = ReqResult {
        key: "skill_failure",
        ushort: 0,
        value: 0,
    };
    for req in &reqs {
        let mut r = validate(server, req, owner, target);
        if !r.is_ok() && req.kind == 0x23 {
            if let (
                Some(player),
                SkillCaster::Item {
                    item_template_id, ..
                },
            ) = (owner.as_player(), *skill_caster)
            {
                let p = super::geometry::world_pos(
                    server,
                    &super::geometry::Target::Obj(owner.clone()),
                );
                if server.systems.skills.ext.quests().inside_item_quest_sphere(
                    server,
                    player,
                    item_template_id,
                    req.value1,
                    req.value2,
                    (p.x, p.y, p.z),
                ) {
                    r = ReqResult::OK;
                }
            }
        }
        let ok = r.is_ok();
        if !ok {
            last_failed = r;
        }
        if template.or_unit_reqs {
            res |= ok;
            if res {
                break;
            }
        } else {
            res &= ok;
        }
    }
    if res {
        ReqResult::OK
    } else {
        last_failed
    }
}

/// The `maxRange` both C# call sites pass to `GetTreasureMapWithCoordinatesNearbyItem`.
pub const TREASURE_MAP_DIG_RANGE: f64 = 5.0;

/// `UnitRequirementsGameData.GetTreasureMapWithCoordinatesNearbyItem(character, maxRange)`:
/// the id of the first `TreasureMapWithCoordinates` item in the player's bag whose map position
/// (at the player's height) is within `max_range` of the player.
pub fn treasure_map_nearby(
    server: &GameServer,
    player: Option<&PlayerRef>,
    max_range: f64,
) -> Option<u64> {
    let player = player?;
    let bag = player.data().inventory.get(slot_type::INVENTORY)?.clone();
    let maps: Vec<Item> = bag
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .items
        .iter()
        .filter(|i| i.template_id == ITEM_TREASURE_MAP_WITH_COORDINATES)
        .cloned()
        .collect();
    if maps.is_empty() {
        return None;
    }
    let obj = WorldObject::from(player);
    let pos = match server.world.world_of(&obj) {
        Some(w) => w.world_pos_rot(&obj),
        None => obj.transform().local(),
    };
    first_treasure_map_in_range(&maps, (pos.x, pos.y, pos.z), max_range)
}

/// The loop of `GetTreasureMapWithCoordinatesNearbyItem`: first `TreasureMap` whose
/// `(position - GetMapPosition(position.Z)).Length() <= maxRange` (float math as the C#).
pub fn first_treasure_map_in_range(
    maps: &[Item],
    pos: (f32, f32, f32),
    max_range: f64,
) -> Option<u64> {
    maps.iter()
        .filter(|m| m.class == ItemClass::TreasureMap)
        .find(|m| {
            let (mx, my, mz) = m.map_position(pos.2);
            let (dx, dy, dz) = (pos.0 - mx, pos.1 - my, pos.2 - mz);
            f64::from((dx * dx + dy * dy + dz * dz).sqrt()) <= max_range
        })
        .map(|m| m.id)
}

#[cfg(test)]
mod treasure_tests {
    use super::*;
    use crate::data::items::{ItemData, ItemTemplate, TemplateKind};

    fn map(id: u64, x: f64, y: f64) -> Item {
        let t = ItemTemplate::new(
            ITEM_TREASURE_MAP_WITH_COORDINATES,
            TemplateKind::TreasureMap,
        );
        let mut i = Item::create(id, &t, 1, 0, 1, &ItemData::default(), 0);
        i.set_map_position_x(x);
        i.set_map_position_y(y);
        i
    }

    #[test]
    fn picks_first_map_within_five_meters() {
        let maps = [map(1, 100.0, 100.0), map(2, 10.0, 13.0), map(3, 10.0, 10.0)];
        // map 2 is 5.0 away (inclusive), map 3 is closer but comes later.
        assert_eq!(
            first_treasure_map_in_range(&maps, (10.0, 8.0, 55.0), TREASURE_MAP_DIG_RANGE),
            Some(2)
        );
        assert_eq!(
            first_treasure_map_in_range(&maps, (10.0, 7.9, 55.0), TREASURE_MAP_DIG_RANGE),
            Some(3)
        );
        assert_eq!(
            first_treasure_map_in_range(&maps, (50.0, 50.0, 0.0), TREASURE_MAP_DIG_RANGE),
            None
        );
    }

    #[test]
    fn map_position_uses_the_given_height() {
        let m = map(1, 1.5, 2.25);
        assert_eq!(m.map_position(7.0), (1.5, 2.25, 7.0));
    }

    #[tokio::test]
    async fn dig_up_treasure_needs_a_nearby_map() {
        use crate::test_support::*;
        let server = test_server();
        let client = TestClient::new(&server, 1, 1);
        let p = spawn_player(
            &server,
            &client,
            test_character(1, "Digger", 10.0, 10.0),
            0x100,
        );
        let owner = WorldObject::from(&p);
        let t = SkillTemplate {
            id: super::super::skill::DIG_UP_TREASURE_SKILL,
            ..SkillTemplate::default()
        };
        let caster = SkillCaster::Unit(p.obj_id);
        let fail = ReqResult {
            key: "skill_urk_own_item",
            ushort: 0,
            value: ITEM_TREASURE_MAP_WITH_COORDINATES,
        };
        assert_eq!(can_use_skill(&server, &t, &owner, &caster), fail);
        let bag = p
            .data()
            .inventory
            .get(slot_type::INVENTORY)
            .unwrap()
            .clone();
        // too far (6 m), then within range (3 m)
        bag.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .items
            .push(map(7, 16.0, 10.0));
        assert_eq!(can_use_skill(&server, &t, &owner, &caster), fail);
        bag.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .items
            .push(map(8, 13.0, 10.0));
        assert_eq!(can_use_skill(&server, &t, &owner, &caster), ReqResult::OK);
        assert_eq!(
            treasure_map_nearby(&server, Some(&p), TREASURE_MAP_DIG_RANGE),
            Some(8)
        );
        // Other skills are not gated.
        let other = SkillTemplate {
            id: 1,
            ..SkillTemplate::default()
        };
        bag.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .items
            .clear();
        assert_eq!(
            can_use_skill(&server, &other, &owner, &caster),
            ReqResult::OK
        );
    }
}

#[cfg(test)]
mod labor_margin_tests {
    use std::sync::Arc;

    use super::*;
    use crate::managers::account::AccountState;
    use crate::net::connection::{AccountPayment, PaymentMethodType};
    use crate::test_support::{
        finishes_in_time, spawn_player, test_character, test_server, TestClient,
    };

    fn result_for(premium: bool) -> ReqResult {
        let server = Arc::new(test_server());
        let client = TestClient::new(&server, 1, 1001);
        let mut character = test_character(1, "Laborer", 100.0, 100.0);
        character.labor_power = 1998;
        let player = spawn_player(&server, &client, character, 0x101);
        server.accounts.set_state(
            1001,
            AccountState {
                payment: AccountPayment {
                    method: if premium {
                        PaymentMethodType::Premium
                    } else {
                        PaymentMethodType::None
                    },
                    location: 1,
                    start_time: 0,
                    end_time: 0,
                },
                premium_point: i32::from(premium),
            },
        );
        let req = UnitReq {
            id: 1,
            owner_id: 0,
            owner_type: String::new(),
            kind: 0x43,
            value1: 5,
            value2: 0,
        };
        let owner = WorldObject::from(&player);
        // The regression was a self-deadlock: two `Player::data()` guards alive in one
        // expression. Run on the helper thread so a future reintroduction fails (panics) instead
        // of hanging the whole test binary.
        finishes_in_time("unit req 0x43", move || {
            validate(&server, &req, &owner, None)
        })
    }

    #[tokio::test]
    async fn labor_margin_req_caps_by_the_account_payment() {
        // 2000 - 1998 = 2 < 5: a normal account refuses the 5-labor margin.
        assert_eq!(
            result_for(false),
            ReqResult {
                key: "skill_urk_labor_power_margin",
                ushort: 0,
                value: 5
            }
        );
        // The premium cap (5000) satisfies it.
        assert_eq!(result_for(true), ReqResult::OK);
    }
}

#[cfg(test)]
mod hero_gate_tests {
    use super::*;
    use crate::models::doodad::Doodad;
    use crate::test_support::{spawn_player, test_character, test_server, TestClient};
    use crate::world::Entity;

    const NUIA: u32 = 148;

    fn req(value1: u32) -> UnitReq {
        UnitReq {
            id: 1,
            owner_id: 29492,
            owner_type: "Skill".into(),
            kind: 0x4F,
            value1,
            value2: 0,
        }
    }

    #[tokio::test]
    async fn hero_unit_req_gates_throne_by_active_hero_roster_and_fails_closed_on_grade() {
        let server = test_server();
        let client = TestClient::new(&server, 1, 1001);
        let mut character = test_character(1, "Hero", 100.0, 100.0);
        character.unit.faction_id = NUIA;
        let player = spawn_player(&server, &client, character, 0x101);
        let owner = WorldObject::from(&player);
        let mgr = &server.systems.social.mobilization;

        // Non-hero is refused (3.5 Sk 29492 hero throne has kind 79, value1 = 0).
        assert_eq!(
            validate(&server, &req(0), &owner, None),
            ReqResult {
                key: "skill_urk_hero",
                ushort: 0,
                value: 0
            }
        );
        // Hero status is granted through the same roster used by issuance.
        mgr.set_active_hero(NUIA, Some(player.data().id));
        assert_eq!(validate(&server, &req(0), &owner, None), ReqResult::OK);
        // Grade-gated rows (value1 > 0) fail closed until hero grades are tracked.
        assert_eq!(
            validate(&server, &req(2), &owner, None),
            ReqResult {
                key: "skill_urk_hero",
                ushort: 0,
                value: 2
            }
        );
        // Revoking hero status restores the refusal.
        mgr.set_active_hero(NUIA, None);
        assert!(!validate(&server, &req(0), &owner, None).is_ok());

        // Non-player owners (doodads/thrones) never pass the hero requirement.
        let d = Entity::new(0x500, Doodad::new(9456));
        assert!(!validate(&server, &req(0), &WorldObject::from(&d), None).is_ok());
    }
}
