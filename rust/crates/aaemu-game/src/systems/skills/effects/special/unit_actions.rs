//! Special actions that change unit state rather than client visuals.

use crate::server::GameServer;
use crate::world::{now_ms, WorldObject};

use super::super::super::data::effects::RestoreManaEffect;
use super::super::super::explode_buff_rules as explode_buff;
use super::super::super::geometry::Target;
use super::super::super::packets::SCUnitDamagedPacket;
use super::super::super::state::AggroKind;
use super::super::super::types::{KillReason, SkillCastTarget, SkillCaster};
use super::super::super::{buffs, combat};
use super::{log_values, EffectArgs};

/// The native WZFakeDeath handler removes incoming aggro without killing the
/// unit or awarding kill credit. Its packet contains only the target unit ID.
pub fn fake_death(server: &GameServer, args: &EffectArgs<'_>, _values: [i32; 4]) {
    if let Some(target) = args.target.as_obj().filter(|target| target.is_unit()) {
        combat::clear_incoming_aggro(server, target);
    }
}

pub fn buff_steal(server: &GameServer, args: &EffectArgs<'_>, values: [i32; 4]) {
    let (Some(caster), Some(target)) = (&args.caster, args.target.as_obj()) else {
        return;
    };
    if !caster.is_unit()
        || !target.is_unit()
        || caster.same(target)
        || !crate::systems::skills::relation::can_attack(
            server,
            &Target::Obj(caster.clone()),
            &Target::Obj(target.clone()),
        )
    {
        return;
    }
    // 3.5: `[1, 1, ...]` reverses the steal — the caster's bad effects go to the target.
    let reverse = values[0] == 1 && values[1] == 1;
    let mut count = if values[2] > 0 { values[2] } else { values[0] };
    let donor = if reverse { caster } else { target };
    let recipient = if reverse { target } else { caster };
    let stealer = caster;
    let tag_id = u32::try_from(values[3].max(0)).unwrap_or(0);
    let data = &server.game_data.systems.skills;
    // `BuffKind`: 1 = Good, 2 = Bad.
    let wanted: i32 = if reverse { 2 } else { 1 };
    let now = now_ms();
    // `Buffs.GetAllBuffs`: only the donor's Good buffs (or Bad buffs when reversed), with
    // passives excluded and sorted by slot index.
    let mut held: Vec<crate::models::buff::Buff> = donor.with_base_unit(|unit| {
        unit.buffs()
            .effects
            .iter()
            .filter(|buff| {
                !buff.passive
                    && data
                        .buff(buff.template.id)
                        .is_some_and(|template| template.kind == wanted)
            })
            .cloned()
            .collect()
    });
    held.sort_by_key(|buff| buff.index);
    for original in held {
        if count <= 0 {
            break;
        }
        let Some(template) = data.buff(original.template.id).cloned() else {
            continue;
        };
        if original.passive || template.system {
            continue;
        }
        if tag_id != 0 && !data.buff_tags(template.id).contains(&tag_id) {
            continue;
        }
        if recipient.with_base_unit(|unit| unit.buffs().check_buff(template.id)) {
            continue;
        }
        // `BuffTemplate.CanApplyTo(recipient, stealer, skill)`.
        if !buffs::can_apply_to(
            server,
            recipient,
            &template,
            Some(stealer),
            args.source.skill(),
        ) {
            continue;
        }
        // `Buff.TakeForSteal`: only an Acting buff can be taken; the remaining duration is
        // kept when the original has one.
        if original.state != crate::models::buff::effect_state::ACTING {
            continue;
        }
        let remaining = if original.duration > 0 {
            let left = original.time_left(now);
            if left <= 0.0 {
                continue;
            }
            left as i32
        } else {
            0
        };
        let mut stolen = buffs::new_buff(
            server,
            &template,
            Some(stealer),
            &SkillCaster::Unit(stealer.obj_id()),
            args.source.skill(),
            now,
        );
        stolen.ab_level = original.ab_level;
        stolen.stack = original.stack;
        stolen.charge = original.charge;
        stolen.charge_initialized = true;
        buffs::add_buff(server, recipient, stolen, 0, remaining);
        let added = recipient.with_base_unit(|unit| {
            unit.buffs().effects.iter().any(|buff| {
                buff.template.id == original.template.id
                    && buff.caster_obj_id == stealer.obj_id()
                    && !buff.is_ended()
            })
        });
        if added {
            buffs::exit(server, donor, original.index, false);
            count -= 1;
        }
    }
}

/// 3.5 `Combo` (special type 48): opens a combo follow-up window for `value1` for `value2` ms.
pub fn combo(server: &GameServer, args: &EffectArgs<'_>, values: [i32; 4]) {
    let _ = server;
    let Some(p) = args.caster.as_ref().and_then(WorldObject::as_player) else {
        return;
    };
    if values[0] <= 0 || values[1] <= 0 {
        return;
    }
    p.data()
        .skills
        .open_combo_followup(values[0] as u32, values[1], now_ms());
}

/// The owner's effects as the burn decision sees them. The full template lookup is what classifies
/// a buff as beneficial (`kind`) and as system; the instance's own `passive` flag is the C#
/// `Buff.Passive` and `is_ended` its `IsEnded`.
fn beneficial_candidates(
    server: &GameServer,
    owner: &WorldObject,
) -> Vec<explode_buff::BurnCandidate> {
    let data = &server.game_data.systems.skills;
    owner.with_base_unit(|unit| {
        unit.buffs()
            .effects
            .iter()
            .map(|buff| {
                let template = data.buff(buff.template.id);
                explode_buff::BurnCandidate {
                    index: buff.index,
                    kind: template.map_or(0, |template| template.kind),
                    passive: buff.passive,
                    system: template.is_some_and(|template| template.system),
                    ended: buff.is_ended(),
                    aura_source: buff.aura_source != 0,
                    crowd_grant: buff.crowd_grant,
                    exempt: template.is_some_and(|template| template.exempt),
                    aura_source_template: template.is_some_and(|template| {
                        template.aura_radius > 0 && template.aura_slave_buff_id > 0
                    }),
                }
            })
            .collect()
    })
}

/// `ExplodeBuff` (special type 46): burns the target's beneficial effects away, `value1` damage
/// for each one and up to `max(value2, value3)` of them.
///
/// Ported from the C# `ExplodeBuff` / `ExplodeBuffRules` of commit `c78b3a659`. The shipped 10.x
/// rows are 5009 / 9531 `[1000, 20, 20, 0]` on 내부 충격 16410 / 20650 ("burns the enemy's
/// beneficial effects, dealing damage; no damage to a target without beneficial effects") and
/// 6411 `[2000, 50, 50, 0]` on the Timeout trigger of buff 449, where `args.source.skill()` is
/// `None`; nothing here needs the skill.
pub fn explode_buff(server: &GameServer, args: &EffectArgs<'_>, values: [i32; 4]) {
    log_values(args, "ExplodeBuff", values);
    let Some(caster) = &args.caster else {
        return;
    };
    let Some(target) = args
        .target
        .as_obj()
        .filter(|target| target.is_unit())
        .cloned()
    else {
        return;
    };
    if values[0] <= 0 {
        return;
    }
    let max_buffs = explode_buff::max_buffs_to_burn(values[1], values[2]);
    if max_buffs == 0 {
        return;
    }
    let chosen = explode_buff::select_buffs(&beneficial_candidates(server, &target), max_buffs);
    let damage = explode_buff::damage_for(chosen.len(), values[0]);
    if damage <= 0 {
        return;
    }
    for candidate in chosen {
        buffs::exit(server, &target, candidate.index, false);
    }
    combat::reduce_current_hp(server, &target, Some(caster), damage, KillReason::Damage);
    // The C# only reduced the HP; the 1.2 client shows the damage number from this packet. The
    // burn has no damage type of its own, so the hit type stays the packet's `Invalid` default.
    let p = SCUnitDamagedPacket::new(
        args.cast,
        args.caster_caster,
        caster.obj_id(),
        target.obj_id(),
        damage,
        0,
    );
    super::super::super::broadcast_with_subject(server, &target, Some(caster), &p, true);
}

/// `RedeemBuff` (special type 44): removes one of the caster's own beneficial effects to restore
/// `value1` mana.
///
/// Row 763 `[4000, 10, 15, 0]` of 효과 흡수 (Absorb Effect); the 의기 charge the same skill grants
/// is a separate effect and is not touched here. `value2` / `value3` read 10 / 15 on the only
/// shipped row and their meaning is not understood, so they are ignored (see `PORTING.md`). The
/// mana comes back through the fixed-value `RestoreManaEffect` path, so the heal and points
/// notifications match a real mana restore. No beneficial effect means nothing is removed and no
/// mana is restored.
pub fn redeem_buff(server: &GameServer, args: &EffectArgs<'_>, values: [i32; 4]) {
    log_values(args, "RedeemBuff", values);
    let Some(caster) = &args.caster else {
        return;
    };
    if values[0] <= 0 {
        return;
    }
    let Some(index) = explode_buff::select_buffs(&beneficial_candidates(server, caster), 1)
        .first()
        .map(|candidate| candidate.index)
    else {
        return;
    };
    buffs::exit(server, caster, index, false);
    let mut heal_args = args.clone();
    heal_args.target = Target::Obj(caster.clone());
    heal_args.target_caster = SkillCastTarget::Unit(caster.obj_id());
    super::super::combat::restore_mana(
        server,
        &RestoreManaEffect {
            id: 0,
            use_fixed_value: true,
            fixed_min: values[0],
            fixed_max: values[0],
            use_level_value: false,
            level_md: 0.0,
            level_va_start: 0,
            level_va_end: 0,
            percent: false,
        },
        &heal_args,
    );
}

/// WZAggroCopy (native 0x39364EF0 / 0x39321A10) replaces the target table
/// with a snapshot of the source table, leaving kill-credit tagging independent.
pub fn aggro_copy(server: &GameServer, args: &EffectArgs<'_>, _values: [i32; 4]) {
    let (Some(source), Some(target)) = (&args.caster, args.target.as_obj()) else {
        return;
    };
    if source.same(target) || !source.is_unit() || !target.is_unit() {
        return;
    }
    // `Unit.CopyAggroFrom`: a dead / already-died destination rejects the copy.
    if target
        .with_unit(|u| {
            let u = u.unit();
            u.death_processed || u.is_dead() || u.hp <= 0
        })
        .unwrap_or(true)
    {
        return;
    }
    let entries = source
        .with_unit(|unit| unit.unit().skill_state.aggro_table.clone())
        .unwrap_or_default();
    if entries.is_empty() {
        return;
    }
    let previous = target
        .with_unit(|unit| {
            unit.unit()
                .skill_state
                .aggro_table
                .keys()
                .copied()
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    for id in previous {
        if let Some(unit) = server.world.object(id) {
            combat::clear_aggro_of_unit(server, target, &unit);
        }
    }
    target.with_unit(|unit| unit.unit_mut().skill_state.aggro_table.clear());
    for (id, mut entry) in entries {
        let Some(unit) = server.world.object(id) else {
            continue;
        };
        if combat::refuses_foreign_aggro(server, target, &unit) {
            continue;
        }
        // The taunt lock is per NPC and per caster; a copied table must not carry it
        // (TAUNT-2: the 10x WZAggroCopy behaviour for the stamp is unknown).
        entry.taunt_time = 0;
        combat::add_unit_aggro(server, target, AggroKind::Etc, &unit, 0);
        target.with_unit(|owner| {
            let table = &mut owner.unit_mut().skill_state.aggro_table;
            // Keep the state set when the destination's first hit was announced.
            if let Some(registered) = table.get(&id) {
                entry.combat_notice_pending = registered.combat_notice_pending;
            }
            table.insert(id, entry);
        });
        if entry.total() > 0 {
            if let Some(player) = unit.as_player() {
                let mut character = player.data();
                if !character
                    .skill_char
                    .is_in_aggro_list_of
                    .contains(&target.obj_id())
                {
                    character
                        .skill_char
                        .is_in_aggro_list_of
                        .push(target.obj_id());
                }
            }
        }
    }
}

/// WZAggroReset (native 0x39320E60): flags select damage/heal/etc components,
/// value4 is their replacement value. All zero clears the table.
pub fn aggro_reset(server: &GameServer, args: &EffectArgs<'_>, values: [i32; 4]) {
    let Some(owner) = args.target.as_obj().filter(|o| o.is_unit()) else {
        return;
    };
    let clear_all = values == [0; 4];
    let ids = owner
        .with_unit(|unit| {
            let table = &mut unit.unit_mut().skill_state.aggro_table;
            for entry in table.values_mut() {
                // A reset drops the taunt lock with the counters (TAUNT-2: 10x WZAggroReset
                // does not show whether the stamp survives; Rust clears it).
                entry.taunt_time = 0;
                if values[0] != 0 {
                    entry.damage_aggro = values[3];
                }
                if values[1] != 0 {
                    entry.heal_aggro = values[3];
                }
                if values[2] != 0 {
                    entry.etc_aggro = values[3];
                }
            }
            table
                .iter()
                .filter(|(_, entry)| clear_all || entry.total() <= 0)
                .map(|(id, _)| *id)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    for id in ids {
        if let Some(unit) = server.world.object(id) {
            combat::clear_aggro_of_unit(server, owner, &unit);
        } else {
            owner.with_unit(|unit| {
                unit.unit_mut().skill_state.aggro_table.remove(&id);
            });
        }
    }
}

/// `LoseTarget.ClearFor(unit)`: clears the current target and broadcasts the change.
fn clear_target(server: &GameServer, unit: &WorldObject) {
    unit.with_unit(|u| u.unit_mut().current_target = 0);
    if let Some(player) = unit.as_player() {
        combat::stop_auto_skill(player);
    }
    super::super::super::broadcast(
        server,
        unit,
        &crate::packets::world_objects::SCTargetChangedPacket {
            obj_id: unit.obj_id(),
            target_obj_id: 0,
        },
        true,
    );
}

/// `LoseTarget` (special 8): clears the target unit's current target.
pub fn lose_target(server: &GameServer, args: &EffectArgs<'_>, _values: [i32; 4]) {
    let Some(unit) = args.target.as_obj().filter(|o| o.is_unit()) else {
        return;
    };
    clear_target(server, unit);
}

/// `LoseTargetingTheTarget` (special 146, 3.5): clears the target's target and the target
/// of every unit in its world whose current target is `unit`, when `unit`'s
/// `impossible_targeting` buffs restrict that holder (`RestrictsTargetSelection`).
pub fn lose_targeting_the_target(server: &GameServer, args: &EffectArgs<'_>, values: [i32; 4]) {
    super::log_values(args, "LoseTargetingTheTarget", values);
    let Some(unit) = args.target.as_obj().filter(|o| o.is_unit()) else {
        return;
    };
    clear_target(server, unit);
    let Some(world) = super::super::super::geometry::world_of(server, unit) else {
        return;
    };
    for holder in world.get_units_targeting(unit) {
        let targets_unit = holder
            .with_unit(|u| u.unit().current_target == unit.obj_id())
            .unwrap_or(false);
        if targets_unit && super::super::super::buffs::is_target_restricted(server, &holder, unit) {
            clear_target(server, &holder);
        }
    }
}

/// `ChangeTarget` (special 145): makes the affected unit's current target the caster and
/// publishes the 3.5 `SCTargetChangedPacket` (to the character itself, or broadcast for any
/// other unit).
pub fn change_target(server: &GameServer, args: &EffectArgs<'_>, _values: [i32; 4]) {
    let Some(new_target) = args.caster.as_ref().filter(|c| c.is_unit()) else {
        return;
    };
    let Some(affected) = args.target.as_obj().filter(|t| t.is_unit()) else {
        return;
    };
    affected.with_unit(|u| u.unit_mut().current_target = new_target.obj_id());
    let packet = crate::packets::world_objects::SCTargetChangedPacket {
        obj_id: affected.obj_id(),
        target_obj_id: new_target.obj_id(),
    };
    if let Some(player) = affected.as_player() {
        player.send(packet);
    } else {
        super::super::super::broadcast(server, affected, &packet, true);
    }
}

pub fn cancel_ongoing_buff(server: &GameServer, args: &EffectArgs<'_>, values: [i32; 4]) {
    let Some(unit) = args.target.as_obj().or(args.caster.as_ref()) else {
        return;
    };
    if values[0] > 0 {
        buffs::remove_buff(server, unit, values[0] as u32);
    } else {
        buffs::trigger_remove_on(
            server,
            unit,
            super::super::super::types::BuffRemoveOn::StartSkill,
            0,
        );
        buffs::trigger_remove_on(
            server,
            unit,
            super::super::super::types::BuffRemoveOn::UseSkill,
            0,
        );
    }
}

/// `NpcDespawn` (special 109): the casting NPC queues a corpse-free effect despawn
/// (`TryQueueEffectDespawn(caster, scheduleRespawn: false)`) handled on the spawn tick.
pub fn npc_despawn(server: &GameServer, args: &EffectArgs<'_>, _values: [i32; 4]) {
    let Some(npc) = args.caster.as_ref().and_then(WorldObject::as_npc) else {
        return;
    };
    let Some(world) = args
        .caster
        .as_ref()
        .and_then(|caster| super::super::super::geometry::world_of(server, caster))
    else {
        return;
    };
    let Some(manager) = server.systems.npcs.spawns.get(world.id) else {
        return;
    };
    manager.try_queue_effect_despawn(server, npc, false);
}

/// 1.2 skill15220 (Pet Dual-Recovery Potion) restores value1/value2 percent HP/MP.
pub fn heal_pet(server: &GameServer, args: &EffectArgs<'_>, values: [i32; 4]) {
    let Some(unit) = args.target.as_obj().filter(|o| o.as_mate().is_some()) else {
        return;
    };
    if let Some(mate) = unit.as_mate() {
        let needs_recovery = {
            let m = mate.data();
            m.unit.is_dead() || m.is_injured || m.is_downed
        };
        if needs_recovery {
            crate::systems::vehicles::mates::revive_mate_with_recovery(
                server,
                mate,
                Some([values[0], values[1]]),
            );
            return;
        }
    }
    let Some(points) = unit
        .with_unit(|u| {
            let unit = u.unit_mut();
            if unit.hp <= 0 {
                return None;
            }
            let hp = i64::from(unit.max_hp.max(0)) * i64::from(values[0].clamp(0, 100)) / 100;
            let mp = i64::from(unit.max_mp.max(0)) * i64::from(values[1].clamp(0, 100)) / 100;
            unit.hp = (i64::from(unit.hp) + hp).min(i64::from(unit.max_hp.max(0))) as i32;
            unit.mp = (i64::from(unit.mp) + mp).min(i64::from(unit.max_mp.max(0))) as i32;
            Some((unit.hp, unit.mp))
        })
        .flatten()
    else {
        return;
    };
    super::super::super::broadcast(
        server,
        unit,
        &crate::packets::world::SCUnitPointsPacket {
            obj_id: unit.obj_id(),
            hp: points.0,
            mp: points.1,
            high_ability_rsc: crate::systems::skills::ability_resource::current(unit),
        },
        true,
    );
}
