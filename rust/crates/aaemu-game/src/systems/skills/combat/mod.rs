//! Unit combat behaviour: `Unit.ReduceCurrentHp` (+ the `Character` override),
//! `PostUpdateCurrentHp`, `ReduceCurrentMp`, `DoDie` (+ the npc hooks around it), `IsInBattle`,
//! aggro (`AddUnitAggro`, `ClearAggroOfUnit`, `ClearAllAggro`, `Tagging.AddTagger`),
//! `SetCriminalState`, `SetForceAttack`, `SetFaction`, `SetInvisible`, `OnZoneChange` (zone
//! group buffs).

use crate::models::buff::{effect_state, Buff};
use crate::packets::world::SCUnitPointsPacket;
use crate::server::GameServer;
use crate::world::{now_ms, PlayerRef, WorldObject};

use super::packets::{
    SCCombatClearedPacket, SCCombatEngagedPacket, SCForceAttackSetPacket,
    SCUnitFactionChangedPacket, SCUnitInvisiblePacket,
};
use super::types::{buff_constants, DamageType, KillReason, SkillCaster};
use super::{
    broadcast, buffs, geometry, packets, packets_special, progress, relation, skill, stats, types,
};

mod aggro;
mod death;
mod fall_damage;
pub mod line_of_sight;
#[cfg(test)]
mod line_of_sight_tests;
mod pvp;

#[cfg(test)]
pub(super) use self::aggro::add_damage_aggro_with_combat;
pub(super) use self::aggro::add_damage_threat_with_combat_and_credit;
pub use self::aggro::{
    add_damage_aggro, add_unit_aggro, aggro_rating_in_percent, cancel_taunted_by,
    clear_aggro_of_unit, clear_all_aggro, drop_aggro_table, on_taunt_buff_applied,
    on_taunt_buff_refreshed, taunted_by,
};
pub(crate) use self::aggro::{
    add_tagger_for_damage, clear_incoming_aggro, npc_ignores_damage, refuses_foreign_aggro,
    tagging_credit,
};
pub use self::death::do_die;
pub use self::fall_damage::do_fall_damage;
pub(super) use self::pvp::{character_death_losses, death_penalty_applies, RecentPvpKills};
pub use self::pvp::{
    clear_assault_list, collect_assists, compute_death_wait_time, on_abuser_healed,
    record_pvp_damage_from, record_pvp_heal_from,
};

/// `LootingContainer.MaxLootingRange`.
pub const MAX_LOOTING_RANGE: f32 = 200.0;

fn unit_hp_mp(obj: &WorldObject) -> Option<(i32, i32)> {
    obj.with_unit(|u| (u.unit().hp, u.unit().mp))
}

/// `Unit.IsInBattle = value` (entering/leaving combat broadcasts `SCCombatEngagedPacket`/
/// `SCCombatClearedPacket` only on a flag transition, and raises
/// `IndunEventNpcCombatStarteds`/`Endeds`, `#142`).
pub fn set_in_battle(server: &GameServer, obj: &WorldObject, value: bool) {
    let changed = obj
        .with_unit(|u| {
            let u = u.unit_mut();
            if u.is_in_battle == value {
                false
            } else {
                u.is_in_battle = value;
                true
            }
        })
        .unwrap_or(false);
    if changed {
        announce_combat_transition(server, obj, value);
    }
}

fn announce_combat_transition(server: &GameServer, obj: &WorldObject, in_battle: bool) {
    if in_battle {
        broadcast_combat_engaged(server, obj);
        crate::systems::instances::events::on_unit_combat_start(server, obj);
    } else {
        broadcast_combat_cleared(server, obj);
        crate::systems::instances::events::on_unit_combat_end(server, obj);
    }
}

fn broadcast_combat_engaged(server: &GameServer, obj: &WorldObject) {
    broadcast(
        server,
        obj,
        &SCCombatEngagedPacket {
            obj_id: obj.obj_id(),
        },
        true,
    );
}

fn broadcast_combat_cleared(server: &GameServer, obj: &WorldObject) {
    broadcast(
        server,
        obj,
        &SCCombatClearedPacket {
            obj_id: obj.obj_id(),
        },
        true,
    );
}

pub(super) fn recover_player_combat(server: &GameServer, player: &PlayerRef, now: Option<i64>) {
    let was_in_battle = {
        let mut player = player.data();
        let unit = &mut player.unit;
        if now.is_some_and(|now| {
            unit.hp <= 0
                || unit.last_combat_activity_ms + super::relation::DEFAULT_COMBAT_TIMEOUT_MS >= now
        }) {
            return;
        }
        std::mem::replace(&mut unit.is_in_battle, false)
    };
    if was_in_battle {
        broadcast_combat_cleared(server, &WorldObject::from(player));
    } else {
        player.send(SCCombatClearedPacket {
            obj_id: player.obj_id,
        });
    }
}

/// The distinct player owners of an unlawful friendly attack.
pub(super) fn unlawful_attack_owners(
    server: &GameServer,
    attacker: &WorldObject,
    victim: &WorldObject,
) -> Option<(PlayerRef, PlayerRef)> {
    let attacker = super::relation::owner_character(server, attacker)?;
    let victim_owner = super::relation::owner_character(server, victim)?;
    if attacker.character_id == victim_owner.character_id {
        return None;
    }
    // 3.5 `9d3a6e9`/`d325d4f`: friendly damage and friendly kills inside an arena instant game are
    // exempt from crime/assault/Retribution evidence, for either the attacker or the victim.
    if server
        .systems
        .instances
        .instant_games
        .current(&attacker)
        .is_some()
        || server
            .systems
            .instances
            .instant_games
            .current(&victim_owner)
            .is_some()
    {
        return None;
    }
    let victim_is_protected = {
        let v = victim_owner.data();
        v.unit.is_in_duel || v.unit.buffs.check_buff(buff_constants::RETRIBUTION)
    };
    if victim_is_protected
        || (victim.as_player().is_none()
            && victim.with_base_unit(|b| b.buffs().check_buff(buff_constants::RETRIBUTION)))
    {
        return None;
    }
    let unlawful = {
        let a = attacker.data();
        !a.unit.is_in_duel
            && !a
                .skill_char
                .assaulted_by
                .contains(&victim_owner.character_id)
    };
    unlawful.then_some((attacker, victim_owner))
}

/// Refreshes the timeout for a unit that the client sees enter combat. The first-hit packet
/// already announces this entry; callers that transition `IsInBattle` themselves use
/// [`enter_combat_activity`].
pub(super) fn mark_combat_activity(unit: &WorldObject, now: i64) {
    unit.with_unit(|u| {
        let u = u.unit_mut();
        if !u.is_dead() {
            u.is_in_battle = true;
            u.last_combat_activity_ms = now;
        }
    });
}

/// `IsInBattle = true` + `LastCombatActivity = now` for a damage/effect entry; broadcasts
/// `SCCombatEngagedPacket` and the instance combat-start event only on the false→true transition.
pub(super) fn enter_combat_activity(server: &GameServer, unit: &WorldObject, now: i64) {
    let entered = unit
        .with_unit(|u| {
            let u = u.unit_mut();
            if u.is_dead() {
                return false;
            }
            let entered = !u.is_in_battle;
            u.is_in_battle = true;
            u.last_combat_activity_ms = now;
            entered
        })
        .unwrap_or(false);
    if entered {
        broadcast_combat_engaged(server, unit);
        crate::systems::instances::events::on_unit_combat_start(server, unit);
    }
}

/// Completion of Nightmare Grinder or its Fading Nightmare timeout credits the native kill.
pub(super) fn execute_fading_nightmare(
    server: &GameServer,
    target: &WorldObject,
    caster: Option<&WorldObject>,
    effect_npc: u32,
) {
    let Some(npc) = target.as_npc() else {
        return;
    };
    let (template_id, hp) = {
        let actor = npc.data();
        (actor.unit.template_id, actor.unit.hp)
    };
    if hp <= 0 || template_id != effect_npc || !super::harpoon::is_nightmare_infantry(template_id) {
        return;
    }
    let killer = caster.filter(|actor| actor.is_unit()).unwrap_or(target);
    reduce_current_hp(server, target, Some(killer), hp, KillReason::Damage);
}

/// `Character.ReduceCurrentHp` / `Unit.ReduceCurrentHp(attacker, value, killReason)`.
///
/// Rust-only bounds: damage never heals. The C# applied `Hp = Max(Hp - value, 0)` to any value,
/// so a negative one (a fall damage formula below zero) raised `Hp` past `MaxHp`. A negative
/// `value` is no damage here (heals go through `effects::combat::heal`), and the result stays
/// within `[0, max_hp]` (a unit whose `max_hp` is 0, i.e. not known, is not capped).
pub fn reduce_current_hp(
    server: &GameServer,
    target: &WorldObject,
    attacker: Option<&WorldObject>,
    value: i32,
    kill_reason: KillReason,
) {
    let _ = reduce_current_hp_with_credit(server, target, attacker, value, kill_reason, None, None);
}

/// Like [`reduce_current_hp`], returning actual HP removed (`old_hp - new_hp`) and optionally
/// crediting a known vehicle operator (`#175`) on lethal NPC hits before death callbacks run.
/// `damage_type` feeds the 3.5 immortality check (`Buffs.GetImmortalityForDamage`).
#[allow(clippy::too_many_arguments)]
pub(crate) fn reduce_current_hp_with_credit(
    server: &GameServer,
    target: &WorldObject,
    attacker: Option<&WorldObject>,
    mut value: i32,
    kill_reason: KillReason,
    damage_type: Option<DamageType>,
    credited_player: Option<&PlayerRef>,
) -> i32 {
    if value < 0 {
        tracing::warn!(
            "negative damage {value} on {} treated as 0 ({kill_reason:?})",
            target.obj_id()
        );
        value = 0;
    }
    let cfg = server.systems.skills.config();
    let duel_attacker = target.as_player().and_then(|player| {
        if !player.data().unit.is_in_duel {
            return None;
        }
        let attacker = attacker?;
        relation::owner_character(server, attacker)
            .map(|owner| owner.character_id)
            .or_else(|| attacker.as_npc().map(|npc| npc.data().unit.owner_id))
    });
    if let Some(p) = target.as_player() {
        if cfg.god_mode || p.data().unit.god_mode {
            tracing::debug!(
                "{}'s damage disabled because of GodMode flag (normal damage: {value})",
                p.data().unit.name
            );
            return 0;
        }
        // PvP assist tracking: remember who hit us recently
        if let Some(enemy) = attacker.and_then(WorldObject::as_player) {
            if value > 0
                && enemy.character_id != p.character_id
                && !server
                    .systems
                    .social
                    .duels
                    .is_dueling_with(enemy.character_id, p.character_id)
            {
                record_pvp_damage_from(p, enemy.character_id);
            }
        }
    }
    // base.ReduceCurrentHp
    let Some((hp, _)) = unit_hp_mp(target) else {
        return 0;
    };
    if hp <= 0 {
        return 0;
    }
    for index in buffs::absorption_effects(server, target) {
        value = buffs::consume_charge(server, target, index, value);
    }
    let applied_value = value;
    // Re-check and apply the damage under the same data lock: a concurrent lethal hit may
    // already have transitioned the unit since the early read above. The loser of such a
    // race does nothing at all (no points packet, no death side effects).
    let Some((old_hp, new_hp, mp, high_ability_rsc, was_alive, protection)) =
        target.with_unit(|u| {
            let u = u.unit_mut();
            if u.hp <= 0 || u.scripted_removed {
                return (0, 0, 0, 0, false, None);
            }
            // A living unit starts a new life. A claim left over from an earlier life whose
            // HP was restored outside `post_update_current_hp` (repair / load paths) must not
            // swallow this death.
            u.death_processed = false;
            let old_hp = u.hp;
            let duel_hit = u.is_in_duel
                && duel_attacker
                    .zip(target.as_player())
                    .is_some_and(|(attacker, player)| {
                        server
                            .systems
                            .social
                            .duels
                            .is_dueling_with(attacker, player.character_id)
                    });
            u.hp = (old_hp - value).max(i32::from(duel_hit));
            if u.max_hp > 0 {
                u.hp = u.hp.min(u.max_hp);
            }
            // 3.5 `Unit.ReduceCurrentHp`: `GetImmortalityForDamage` turns lethal damage into
            // 1 HP while a matching live buff protects; a one-time buff is claimed here.
            let mut protection = None;
            if u.hp == 0 && (damage_type.is_some() || kill_reason == KillReason::Fall) {
                if let Some((pos, one_time)) =
                    buffs::select_immortality(server, &u.buffs.effects, damage_type, kill_reason)
                {
                    if one_time {
                        let b = &mut u.buffs.effects[pos];
                        b.state = effect_state::FINISHED;
                        b.in_use = false;
                    }
                    let buff = u.buffs.effects[pos].clone();
                    u.hp = 1;
                    protection = Some((buff.index, one_time, buff));
                }
            }
            (old_hp, u.hp, u.mp, u.high_ability_rsc, true, protection)
        })
    else {
        return 0;
    };
    if !was_alive {
        tracing::debug!(
            "damage on {} ignored: the unit is dead or scripted-removed",
            target.obj_id()
        );
        return 0;
    }
    // `Character.ReduceCurrentHp`: a direct opponent hit that leaves a duelist at 1 HP is
    // remembered for the duel result, so regeneration before the check cannot hide the win.
    if old_hp > 1 && new_hp == 1 {
        if let (Some(target_player), Some(attacker_player)) = (
            target.as_player(),
            attacker.and_then(WorldObject::as_player),
        ) {
            if attacker_player.character_id != target_player.character_id
                && server
                    .systems
                    .social
                    .duels
                    .is_dueling_with(attacker_player.character_id, target_player.character_id)
            {
                server
                    .systems
                    .social
                    .duels
                    .record_decisive_hit(target_player, attacker_player);
            }
        }
    }
    // `#149`: non-temporary summoned mates (`item_id > 0`) collapse into the Injured+Downed state
    // at 1 HP (buffs 1578 & 1579, riders unmounted) instead of dying to a 0-HP corpse.
    if new_hp <= 0 {
        if let Some(mate) = target.as_mate() {
            if mate.data().item_id > 0 {
                let dealt = old_hp.saturating_sub(1).max(0);
                crate::systems::vehicles::mates::become_injured(server, mate);
                return dealt;
            }
        }
    }
    let dealt = old_hp.saturating_sub(new_hp).max(0);
    broadcast(
        server,
        target,
        &SCUnitPointsPacket {
            obj_id: target.obj_id(),
            hp: new_hp,
            mp: if new_hp > 0 { mp } else { 0 },
            high_ability_rsc,
        },
        true,
    );
    if dealt > 0 && new_hp > 0 {
        super::skill::on_damage_cast_pushback(server, target, dealt);
    }
    post_update_current_hp_with_credit(
        server,
        target,
        attacker,
        old_hp,
        new_hp,
        kill_reason,
        dealt,
        credited_player,
    );

    // Character armor durability
    if let Some(p) = target.as_player() {
        use KillReason as K;
        let rate = match kill_reason {
            K::PvpSiege | K::PvpBattleField | K::PvpHonorWar | K::PvpEnemy | K::PvpAlly => {
                cfg.pvp_durability_loss_rate
            }
            K::Unknown | K::Damage => {
                if attacker.is_some_and(|a| a.as_player().is_some()) {
                    cfg.pvp_durability_loss_rate
                } else {
                    cfg.pve_durability_loss_rate
                }
            }
            _ => 0.0,
        };
        if rate > 0.0 {
            let items = server.systems.skills.ext.items();
            let rate = rate * items.durability_decrement_chance(server);
            items.durability_loss(server, p, 1, durability_targets::ALL_ARMOR, rate);
        }
    }
    if let Some((index, one_time, buff)) = &protection {
        let subs = buffs::immortality_subscribers(server, target, buff);
        if *one_time {
            buffs::complete_dispel(server, target, *index);
        }
        buffs::fire_immortality(server, target, buff, attacker, applied_value, &subs);
    }
    dealt
}

/// `DurabilityLossTargets` (the C# enum values).
pub mod durability_targets {
    pub const ALL: u8 = 0;
    pub const ALL_ARMOR: u8 = 1;
    pub const ALL_WEAPONS: u8 = 2;
    pub const ALL_MAIN_WEAPONS: u8 = 3;
    pub const PRIMARY_WEAPON: u8 = 4;
    pub const SECONDARY_WEAPON: u8 = 5;
    pub const RANGED_WEAPON: u8 = 6;
    pub const SHIELD: u8 = 7;
    pub const FEET: u8 = 8;
}

/// `Unit.PostUpdateCurrentHp(attacker, oldHp, newHp, killReason)`.
pub fn post_update_current_hp(
    server: &GameServer,
    target: &WorldObject,
    attacker: Option<&WorldObject>,
    old_hp: i32,
    new_hp: i32,
    kill_reason: KillReason,
) {
    post_update_current_hp_with_credit(
        server,
        target,
        attacker,
        old_hp,
        new_hp,
        kill_reason,
        0,
        None,
    );
}

#[allow(clippy::too_many_arguments)]
fn post_update_current_hp_with_credit(
    server: &GameServer,
    target: &WorldObject,
    attacker: Option<&WorldObject>,
    old_hp: i32,
    new_hp: i32,
    kill_reason: KillReason,
    damage_dealt: i32,
    credited_player: Option<&PlayerRef>,
) {
    let Some((triggers, max_hp, hp)) = target.with_unit(|u| {
        let u = u.unit_mut();
        let hp = u.hp;
        if hp > 0 {
            // `PostUpdateCurrentHp`: HP is back (resurrection, repair, character load), so
            // the next death is a new transition. The live HP under the lock is authoritative:
            // a stale `new_hp` from a concurrent non-lethal hit must not clear another thread's
            // death claim.
            u.death_processed = false;
        }
        (u.hp_trigger_points_percent.clone(), u.max_hp, hp)
    }) else {
        return;
    };
    if target.as_slave().is_some() {
        use crate::systems::vehicles::slaves::repair_point_health_band;
        let new_band = repair_point_health_band(new_hp, max_hp);
        if repair_point_health_band(old_hp, max_hp) != new_band {
            crate::systems::vehicles::on_hp_change_trigger(server, target, new_band);
        }
    } else if !triggers.is_empty() && max_hp != 0 {
        let old_p = (old_hp as f32 * 100.0 / max_hp as f32).round_ties_even() as i32;
        let new_p = (new_hp as f32 * 100.0 / max_hp as f32).round_ties_even() as i32;
        // DoHpChangeTrigger: the vehicle overrides (slave repair points); npc AI hooks it.
        if old_p > new_p {
            if let Some(t) = triggers.iter().find(|t| old_p > **t && new_p <= **t) {
                tracing::trace!("hp trigger {t} (down) on {}", target.obj_id());
                crate::systems::vehicles::on_hp_change_trigger(server, target, *t);
            }
        }
        if old_p < new_p {
            if let Some(t) = triggers.iter().find(|t| old_p < **t && new_p >= **t) {
                tracing::trace!("hp trigger {t} (up) on {}", target.obj_id());
                crate::systems::vehicles::on_hp_change_trigger(server, target, *t);
            }
        }
    }
    if old_hp != new_hp {
        crate::systems::housing::dominion::runtime::on_hp_changed(
            server, target, attacker, old_hp, new_hp,
        );
    }
    if let Some(house) = target.as_house() {
        crate::systems::housing::manager::mark_hp_changed(house, old_hp, new_hp);
        let model_max_hp = {
            let h = house.data();
            crate::systems::ai::collision::objects::house_collision_max_hp(&h)
        };
        let objects = crate::systems::ai::collision::objects::house_model_state;
        if objects(old_hp, model_max_hp) != objects(new_hp, model_max_hp) {
            crate::systems::ai::collision::objects::sync_house(server, house);
        }
    }
    if hp > 0 {
        return;
    }
    // The alive -> dead transition is claimed exactly once per life: two lethal hits that
    // raced past the HP checks above must not both run the kill events or `DoDie`.
    if !try_claim_death(target) {
        tracing::debug!(
            "death of {} ignored: already handled for this life",
            target.obj_id()
        );
        return;
    }
    // Normal aggro updates skip dead NPCs, so record the accepted lethal hit before death
    // rewards / loot / quest callbacks read tagging rights (`#175`).
    if damage_dealt > 0 && target.as_npc().is_some() {
        if let Some(att) = attacker {
            aggro::add_tagger_for_damage(server, target, att, damage_dealt, credited_player, true);
        }
    }
    // attackerUnit.Events.OnKill(attackerUnit, { Target = attackerUnit }) (sic, C#); the
    // dungeon `OnUnitKilled` world event is the instances subsystem's. A gimmick's kill counts
    // for the character it acts for (`relation::credited_player`).
    if let Some(ap) = credited_player
        .cloned()
        .or_else(|| attacker.and_then(|a| super::relation::credited_player(server, a)))
    {
        crate::systems::quests::events::on_kill(
            server,
            &ap,
            Some(&WorldObject::from(&ap)),
            None,
            None,
        );
    }
    if attacker.is_some_and(WorldObject::is_unit) {
        // `attackerUnit.Events.OnKill` + dungeon `OnUnitKilled` / `OnUnitCombatEnd` / `OnDeath`
        // (systems::instances).
        crate::systems::instances::events::on_kill_in_reduce_hp(server, target);
    }
    death::do_die_after_claim_with_credit(server, target, attacker, kill_reason, credited_player);
}

/// Atomically claims the alive -> dead transition of `target` for the current life.
///
/// The object's data lock serializes every caller that can kill (skill damage, DoTs / regen,
/// fall damage, GM commands, PvP, NPC deaths): exactly one caller gets `true` and runs
/// [`do_die_after_claim`], every later lethal hit of the same life gets `false` and does
/// nothing. The flag is cleared when HP is restored or a living unit is damaged again, so an
/// object (a repaired tower, a resurrected character) can die once per life. A scripted
/// removal (`UnitBase::scripted_removed`) is final for the life, so it refuses every claim.
///
/// Rust-only: the C# `ReduceCurrentHp` checked `Hp <= 0`, applied the damage and called
/// `DoDie` without a lock, so two concurrent lethal hits could both run the death path.
pub fn try_claim_death(target: &WorldObject) -> bool {
    target
        .with_unit(|u| {
            let u = u.unit_mut();
            if u.death_processed || u.scripted_removed {
                false
            } else {
                u.death_processed = true;
                true
            }
        })
        .unwrap_or(false)
}

/// `ReduceCurrentMp(unit, value)`.
///
/// Deviation (the C# broadcast every time): a change that leaves `Mp` unchanged sends no
/// `SCUnitPoints`. The 1.2 client predicts its own regen between packets
/// (`X2::Unit::UpdateManaRegen`, `FUN_390b63f0` @ 0x390b63f0), so a packet for a zero change
/// (a 0-mana item use such as a regrade scroll) only snaps the bar back to the server's older
/// value while the client has already predicted further ahead. See PORTING.md.
pub fn reduce_current_mp(server: &GameServer, target: &WorldObject, value: i32) {
    let Some((hp, old_mp, mp)) = target
        .with_unit(|u| {
            let u = u.unit_mut();
            if u.hp == 0 {
                return None;
            }
            let old = u.mp;
            u.mp = (u.mp - value).max(0);
            Some((u.hp, old, u.mp))
        })
        .flatten()
    else {
        return;
    };
    if mp == old_mp {
        return;
    }
    broadcast(
        server,
        target,
        &SCUnitPointsPacket {
            obj_id: target.obj_id(),
            hp,
            mp,
            high_ability_rsc: super::ability_resource::current(target),
        },
        true,
    );
}

/// `StopAutoSkill(unit)`: cancels the auto attack task of a character.
pub fn stop_auto_skill(p: &PlayerRef) {
    let c = p.data();
    if let Some(a) = &c.unit.skill_state.auto_attack {
        a.cancel.cancel();
    }
}

// ------------------------------------------------------------------ states

/// `Unit.SetCriminalState(criminalState, attackedTarget)`.
pub fn set_criminal_state(
    server: &GameServer,
    unit: &WorldObject,
    criminal: bool,
    attacked: &WorldObject,
) {
    if criminal {
        if attacked.as_npc().is_some_and(|n| n.data().portal.is_none()) {
            return;
        }
        buffs::add_buff_by_id(server, unit, buff_constants::RETRIBUTION, unit, 0);
    } else {
        buffs::remove_buff(server, unit, buff_constants::RETRIBUTION);
    }
}

/// `Unit.SetForceAttack(value)`.
pub fn set_force_attack(server: &GameServer, unit: &WorldObject, value: bool) {
    // A repeated request changes nothing: no buff churn and no broadcast.
    if unit.with_unit(|u| u.unit().force_attack) == Some(value) {
        return;
    }
    unit.with_unit(|u| u.unit_mut().force_attack = value);
    if value {
        buffs::add_buff_by_id(server, unit, buff_constants::BLOODLUST, unit, 0);
    } else {
        buffs::remove_buff(server, unit, buff_constants::BLOODLUST);
    }
    broadcast(
        server,
        unit,
        &SCForceAttackSetPacket {
            obj_id: unit.obj_id(),
            on: value,
        },
        true,
    );
}

/// `Unit.SetInvisible(value)`.
pub fn set_invisible(server: &GameServer, unit: &WorldObject, value: bool) {
    unit.with_unit(|u| u.unit_mut().invisible = value);
    broadcast(
        server,
        unit,
        &SCUnitInvisiblePacket {
            obj_id: unit.obj_id(),
            invisible: value,
        },
        true,
    );
}

/// `Unit.SetFaction(factionId)` (the `Character` override returns early for the same faction
/// and kicks from foreign guilds / parties: social subsystem).
pub fn set_faction(server: &GameServer, unit: &WorldObject, faction_id: u32) {
    set_faction_with_temp(server, unit, faction_id, false);
}

/// `Unit.SetFaction(factionId)` with the `SCUnitFactionChangedPacket.temp` flag: a temporary
/// change (duel Red / Blue team, battlefield corps) keeps the *first* origin faction until it
/// is restored and is never persisted by `db_character::save_character`.
pub fn set_faction_with_temp(server: &GameServer, unit: &WorldObject, faction_id: u32, temp: bool) {
    let Some((old, name)) = unit.with_unit(|u| {
        let u = u.unit();
        (u.faction_id, u.name.clone())
    }) else {
        return;
    };
    if old == faction_id {
        tracing::info!("SetFaction: faction has already been established factionId={faction_id}");
        if !temp {
            // A persistent change to the faction a temporary change already shows makes that
            // faction permanent (it is then saved and no longer restored).
            unit.with_unit(|u| u.unit_mut().faction_temporary = false);
        }
    } else {
        unit.with_unit(|u| {
            let u = u.unit_mut();
            // Nested temporary changes (a duel inside a battlefield) keep the true origin.
            if !u.faction_temporary || !temp {
                u.origin_faction_id = old;
            }
            u.faction_id = faction_id;
            u.faction_temporary = temp;
        });
        broadcast(
            server,
            unit,
            &SCUnitFactionChangedPacket {
                obj_id: unit.obj_id(),
                unit_name: name,
                id: old,
                id2: faction_id,
                temp,
            },
            true,
        );
        if faction_id == 161 {
            // FactionsEnum.Pirate
            buffs::add_buff_by_id(server, unit, buff_constants::CONTEMPTUOUS, unit, 0);
        } else {
            buffs::remove_buff(server, unit, buff_constants::CONTEMPTUOUS);
        }
    }
    // Npc attacks the characters around it (quest 2486): systems::ai
    if let (Some(n), Some(ai)) = (unit.as_npc(), server.systems.hooks.ai.get()) {
        ai.npc_faction_set(server, n);
    }
}

/// `Unit.OnZoneChange(lastZoneKey, newZoneKey)`: zone group buffs.
pub fn on_zone_change(server: &GameServer, unit: &WorldObject, last_zone: u32, new_zone: u32) {
    let zones = &server.game_data.zones;
    let last = zones.zone_by_key(last_zone).map_or(0, |z| z.group_id);
    let new = zones.zone_by_key(new_zone).map_or(0, |z| z.group_id);
    if last as i16 == new as i16 {
        return;
    }
    let data = &server.game_data.systems.skills;
    if zones.zone_by_key(last_zone).is_some() {
        if let Some(&buff) = data.zone_group_buffs.get(&last) {
            buffs::remove_buff(server, unit, buff);
        }
    }
    if zones.zone_by_key(new_zone).is_some() {
        if let Some(&buff) = data.zone_group_buffs.get(&new) {
            if let Some(t) = data.buff(buff).cloned() {
                let b = buffs::new_buff(
                    server,
                    &t,
                    Some(unit),
                    &SkillCaster::Unit(unit.obj_id()),
                    None,
                    now_ms(),
                );
                buffs::add_buff(server, unit, b, 0, 0);
            }
        }
    }
}

/// `Unit.CombatTick`: leaves combat `DefaultCombatTimeout` after the last combat activity;
/// characters also end their post-cast state 5 s after the last cast.
pub fn combat_tick(server: &GameServer, unit: &WorldObject) {
    let now = now_ms();
    let leave = unit
        .with_unit(|u| {
            let u = u.unit_mut();
            if u.is_in_battle
                && u.last_combat_activity_ms + super::relation::DEFAULT_COMBAT_TIMEOUT_MS < now
            {
                u.is_in_battle = false;
                true
            } else {
                false
            }
        })
        .unwrap_or(false);
    if leave {
        broadcast(
            server,
            unit,
            &SCCombatClearedPacket {
                obj_id: unit.obj_id(),
            },
            true,
        );
    }
    if let Some(p) = unit.as_player() {
        let mut c = p.data();
        if c.skill_char.is_in_post_cast && c.skill_char.last_cast_ms + 5000 < now {
            c.skill_char.is_in_post_cast = false;
        }
    }
}

/// A buff of `unit` by id (helper).
pub fn buff_of(unit: &WorldObject, buff_id: u32) -> Option<Buff> {
    unit.with_base_unit(|b| b.buffs().effect_from_buff_id(buff_id).cloned())
}
