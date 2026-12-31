use crate::models::buff::Buff;
use crate::server::GameServer;
use crate::world::{now_ms, PlayerRef, WorldObject};

use super::super::geometry::{distance_to, Target};
use super::super::packets::SCCombatFirstHitPacket;
use super::super::state::{Aggro, AggroKind};
use super::super::types::tags;
use super::super::{buffs, send_to_players};
use super::{clear_assault_list, mark_combat_activity, MAX_LOOTING_RANGE};

// ------------------------------------------------------------------ aggro

/// `Tagging.AddTagger(unit, damage, creditedPlayer, killingBlow)` on `owner`.
/// A mate's damage tags its owner (C#); a slave's tags the credited vehicle operator, else
/// its gunner / owner, so kills made with a ship cannon credit the gunner (`#175`/`#139`).
pub(crate) fn add_tagger_for_damage(
    server: &GameServer,
    owner: &WorldObject,
    unit: &WorldObject,
    damage: i32,
    credited_player: Option<&PlayerRef>,
    killing_blow: bool,
) {
    if damage <= 0 {
        return;
    }
    let player = if let Some(cp) = credited_player {
        if unit.as_slave().is_some() {
            cp.clone()
        } else {
            match tagging_credit(server, unit) {
                Some(p) => p,
                None => cp.clone(),
            }
        }
    } else {
        let Some(p) = tagging_credit(server, unit) else {
            return;
        };
        p
    };
    if let Some(npc) = owner.as_npc() {
        if crate::systems::economy::fishing::owned_sport_fish_owner(server, npc)
            .is_some_and(|fish_owner| player.character_id != fish_owner)
        {
            return;
        }
    }
    add_tagger_for(server, owner, &player, damage, killing_blow);
}

/// The character `unit`'s damage is tagged for: the unit itself, its mate's owner, its slave's
/// gunner / owner, or the character a gimmick acts for.
pub(crate) fn tagging_credit(server: &GameServer, unit: &WorldObject) -> Option<PlayerRef> {
    let mut check = unit.clone();
    if let Some(m) = unit.as_mate() {
        let owner_obj = m.data().owner_obj_id;
        if let Some(c) = server.world.character_by_obj_id(owner_obj) {
            check = WorldObject::from(c);
        }
    } else if let Some(s) = unit.as_slave() {
        let gunner = s
            .data()
            .attached_characters
            .iter()
            .find(|(point, _)| *point == crate::models::unit::attach_point::DRIVER)
            .map(|(_, id)| *id);
        let credited = gunner
            .and_then(|id| server.world.character_by_obj_id(id))
            .or_else(|| super::relation::owner_character(server, unit));
        if let Some(c) = credited {
            check = WorldObject::from(c);
        }
    }
    // A gimmick's damage is tagged for the character it acts for (`relation::credited_player`).
    super::relation::credited_player(server, &check)
}

fn add_tagger_for(
    server: &GameServer,
    owner: &WorldObject,
    player: &PlayerRef,
    damage: i32,
    killing_blow: bool,
) {
    if damage <= 0 {
        return;
    }
    let social = server.systems.skills.ext.social();
    let team = social.team_of(server, player.obj_id);
    let max_hp = owner.with_unit(|u| u.unit().max_hp).unwrap_or(0);
    let owner_target = Target::Obj(owner.clone());
    // members of the team within looting range (their damage counts for the team)
    let team_members: Vec<u32> = if team != 0 {
        let (_, members) = social.team_members(server, team);
        members
            .into_iter()
            .filter(|m| {
                server.world.character_by_obj_id(*m).is_some_and(|c| {
                    distance_to(
                        server,
                        &Target::Obj(WorldObject::from(c)),
                        &owner_target,
                        true,
                    ) <= MAX_LOOTING_RANGE
                })
            })
            .collect()
    } else {
        Vec::new()
    };
    owner.with_unit(|u| {
        let t = &mut u.unit_mut().skill_state.tagging;
        let had_tag = t.tagger != 0 || t.tag_team != 0;
        let preserve_tag = killing_blow && t.has_majority_tag;
        match t.taggers.iter_mut().find(|(id, _)| *id == player.obj_id) {
            Some((_, d)) => *d = d.saturating_add(damage),
            None => t.taggers.push((player.obj_id, damage)),
        }
        if !had_tag {
            t.tagger = player.obj_id;
            if team != 0 {
                t.tag_team = team;
            }
        }
        // Once a majority tagger exists, a finisher still contributes to quest sharing
        // without stealing loot / XP / honor tag rights.
        if preserve_tag {
            return;
        }
        if team != 0 {
            let party_damage: i64 = t
                .taggers
                .iter()
                .filter(|(id, _)| team_members.contains(id))
                .map(|(_, d)| i64::from(*d))
                .sum();
            if (party_damage as f64) > f64::from(max_hp) * 0.5 {
                t.tag_team = team;
                t.tagger = player.obj_id;
                t.has_majority_tag = true;
            }
        } else if let Some((_, d)) = t.taggers.iter().find(|(id, _)| *id == player.obj_id) {
            if f64::from(*d) > f64::from(max_hp) * 0.5 {
                t.tagger = player.obj_id;
                t.tag_team = 0;
                t.has_majority_tag = true;
            }
        }
    });
}

/// `Unit.AddUnitAggro(kind, unit, amount)` on `owner`: `true` when the unit was already in the
/// table (the C# returns `isNewAggro = true` for an existing entry).
pub fn add_unit_aggro(
    server: &GameServer,
    owner: &WorldObject,
    kind: AggroKind,
    unit: &WorldObject,
    amount: i32,
) -> bool {
    add_aggro_amounts(server, owner, kind, unit, amount, None, true, None)
}

/// Damage effects award actual damage credit independently of their authored threat.
/// Other callers retain `add_unit_aggro`'s historical zero/negative amount semantics.
pub fn add_damage_aggro(
    server: &GameServer,
    owner: &WorldObject,
    unit: &WorldObject,
    damage: i32,
    threat: i32,
) -> bool {
    add_damage_aggro_with_combat_and_credit(server, owner, unit, damage, threat, true, None)
}

/// Records damage threat even when the hit does not announce combat.
#[cfg(test)]
pub(in crate::systems::skills) fn add_damage_aggro_with_combat(
    server: &GameServer,
    owner: &WorldObject,
    unit: &WorldObject,
    damage: i32,
    threat: i32,
    engage_combat: bool,
) -> bool {
    add_damage_aggro_with_combat_and_credit(
        server,
        owner,
        unit,
        damage,
        threat,
        engage_combat,
        None,
    )
}

/// Records damage threat and tagging with an optional credited vehicle operator (`#175`).
pub(in crate::systems::skills) fn add_damage_aggro_with_combat_and_credit(
    server: &GameServer,
    owner: &WorldObject,
    unit: &WorldObject,
    damage: i32,
    threat: i32,
    engage_combat: bool,
    credited_player: Option<&PlayerRef>,
) -> bool {
    add_aggro_amounts(
        server,
        owner,
        AggroKind::Damage,
        unit,
        threat.max(0),
        Some(damage.max(0)),
        engage_combat,
        credited_player,
    )
}

/// Records damage threat before HP reduction; tagging receives the accepted HP loss after
/// the hit so overkill and prevented damage do not inflate kill credit.
pub(in crate::systems::skills) fn add_damage_threat_with_combat_and_credit(
    server: &GameServer,
    owner: &WorldObject,
    unit: &WorldObject,
    threat: i32,
    engage_combat: bool,
    credited_player: Option<&PlayerRef>,
) -> bool {
    add_aggro_amounts(
        server,
        owner,
        AggroKind::Damage,
        unit,
        threat.max(0),
        Some(0),
        engage_combat,
        credited_player,
    )
}

/// An owned sport fish never takes aggro or damage credit from a character other than its
/// owner, so its landing credits the owner. Every aggro-table insert, and with it
/// [`add_tagger`], passes through here (taunt and aggro copy included).
pub(crate) fn refuses_foreign_aggro(
    server: &GameServer,
    holder: &WorldObject,
    unit: &WorldObject,
) -> bool {
    let Some(npc) = holder.as_npc() else {
        return false;
    };
    crate::systems::economy::fishing::owned_sport_fish_owner(server, npc).is_some_and(|owner| {
        tagging_credit(server, unit).is_some_and(|credit| credit.character_id != owner)
    })
}

/// `Npc.OnDamageReceived` (`4af9625`) pre-check: a dead / already-died NPC or one under
/// `Returning` / `NoFight` ignores the damage event entirely (no `AddUnitAggro`, tagging,
/// engage-combat quest or AI target change); the HP loss itself still applies.
pub(crate) fn npc_ignores_damage(server: &GameServer, npc: &WorldObject) -> bool {
    let dead = npc
        .with_unit(|u| {
            let u = u.unit();
            u.death_processed || u.is_dead() || u.hp <= 0
        })
        .unwrap_or(true);
    if dead {
        return true;
    }
    buffs::check_buff_tag(server, npc, tags::RETURNING)
        || buffs::check_buff_tag(server, npc, tags::NO_FIGHT)
}

/// `Unit.AddUnitAggro` -> `TryGrantEngageCombatQuest`: an NPC with
/// `engage_combat_give_quest_id` starts that quest for the attacker's player (owner for a mate
/// or other owned unit) and all live, online team members in the NPC's world. Existing/completed
/// recipients are filtered by the quest hook.
fn grant_engage_combat_quest(server: &GameServer, owner: &WorldObject, attacker: &WorldObject) {
    let Some(npc) = owner.as_npc() else {
        return;
    };
    let quest_id = {
        let d = npc.data();
        server
            .systems
            .skills
            .ext
            .npcs()
            .npc_engage_combat_quest(server, &d)
    };
    if quest_id == 0 {
        return;
    }
    let attacker_player = if let Some(p) = attacker.as_player() {
        Some(p.clone())
    } else if let Some(mate) = attacker.as_mate() {
        let owner_obj_id = mate.data().owner_obj_id;
        if owner_obj_id == 0 {
            None
        } else {
            server.world.character_by_obj_id(owner_obj_id)
        }
    } else {
        super::relation::owner_character(server, attacker)
    };
    let Some(attacker_player) = attacker_player else {
        return;
    };
    let owner_world = owner.transform().instance_id;
    let mut beneficiaries: Vec<PlayerRef> = Vec::new();
    let mut add_if_alive = |p: PlayerRef| {
        let alive = {
            let c = p.data();
            c.is_online && !c.unit.is_dead() && c.unit.hp > 0
        };
        if alive
            && !beneficiaries
                .iter()
                .any(|existing| existing.character_id == p.character_id)
        {
            beneficiaries.push(p);
        }
    };
    add_if_alive(attacker_player.clone());
    if let Some(team) = server
        .systems
        .social
        .teams
        .active_team_by_unit(attacker_player.character_id)
    {
        for member in team.members.iter().flatten() {
            let ally = &member.character;
            if ally.data().unit.transform.instance_id == owner_world {
                add_if_alive(ally.clone());
            }
        }
    }
    for recipient in beneficiaries {
        server.systems.skills.ext.quests().engage_combat_quest(
            server,
            &recipient,
            quest_id,
            owner.obj_id(),
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn add_aggro_amounts(
    server: &GameServer,
    owner: &WorldObject,
    kind: AggroKind,
    unit: &WorldObject,
    amount: i32,
    damage_credit: Option<i32>,
    engage_combat: bool,
    credited_player: Option<&PlayerRef>,
) -> bool {
    // `Unit.AddUnitAggro`: a dead / already-died holder accepts no new entries.
    if owner
        .with_unit(|u| {
            let u = u.unit();
            u.death_processed || u.is_dead() || u.hp <= 0
        })
        .unwrap_or(true)
    {
        return false;
    }
    if refuses_foreign_aggro(server, owner, unit) {
        return false;
    }
    if buffs::check_buff_tag(server, owner, tags::NO_FIGHT)
        || buffs::check_buff_tag(server, owner, tags::RETURNING)
    {
        clear_aggro_of_unit_quiet(server, owner, unit);
        return false;
    }
    if buffs::check_buff_tag(server, unit, tags::NO_FIGHT)
        || buffs::check_buff_tag(server, unit, tags::RETURNING)
    {
        clear_aggro_of_unit_quiet(server, owner, unit);
        return false;
    }
    if kind == AggroKind::Damage {
        let tag_dmg = damage_credit.unwrap_or(amount);
        if tag_dmg > 0 {
            add_tagger_for_damage(server, owner, unit, tag_dmg, credited_player, false);
        }
    }
    let aggro_mul = super::stats::stat(server, unit, super::stats::StatKind::AggroMul);
    let incoming = super::stats::stat(server, owner, super::stats::StatKind::IncomingAggroMul);
    let amount = (amount as f32 * (aggro_mul as f32 / 100.0)) as i32;
    let amount = (amount as f32 * (incoming as f32 / 100.0)) as i32;
    let unit_id = unit.obj_id();
    // Zero-threat damage earns credit without creating an entry, but it can engage existing
    // threat. Other aggro sources retain their zero/negative amount semantics.
    let credit_only = damage_credit.is_some() && amount <= 0;
    let (existed, announce_combat) = owner
        .with_unit(|u| {
            let table = &mut u.unit_mut().skill_state.aggro_table;
            match table.get_mut(&unit_id) {
                Some(a) => {
                    if damage_credit.is_none() {
                        a.add(kind, amount);
                    } else if !credit_only {
                        a.damage_aggro = a.damage_aggro.saturating_add(amount);
                    }
                    let announce_combat =
                        engage_combat && std::mem::take(&mut a.combat_notice_pending);
                    (true, announce_combat)
                }
                None if credit_only => (false, false),
                None => {
                    let mut a = Aggro {
                        combat_notice_pending: !engage_combat,
                        ..Aggro::default()
                    };
                    a.add(kind, amount);
                    table.insert(unit_id, a);
                    (false, engage_combat)
                }
            }
        })
        .unwrap_or((false, engage_combat && !credit_only));
    if credit_only && !announce_combat {
        if kind == AggroKind::Damage {
            grant_engage_combat_quest(server, owner, unit);
        }
        return existed;
    }
    let player = unit.as_player().cloned();
    if !existed {
        server
            .systems
            .skills
            .aggro_watch
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .entry(unit_id)
            .or_default()
            .insert(owner.obj_id());
    }
    if announce_combat {
        // The first-hit packet puts both player participants in combat on the client,
        // even for sight aggro or a call for help that deals no damage.
        let now = now_ms();
        for participant in [owner, unit] {
            if participant.as_player().is_some() {
                mark_combat_activity(participant, now);
            }
        }
        send_to_players(
            server,
            &[owner.clone(), unit.clone()],
            &SCCombatFirstHitPacket {
                victim: owner.obj_id(),
                hitter: unit_id,
                hit_type: 0,
            },
        );
    }
    if kind == AggroKind::Damage {
        grant_engage_combat_quest(server, owner, unit);
    }
    let Some(player) = player else {
        return existed;
    };
    let (total, dead) = owner
        .with_unit(|u| {
            let u = u.unit();
            (
                u.skill_state
                    .aggro_table
                    .get(&unit_id)
                    .map_or(0, Aggro::total),
                u.is_dead(),
            )
        })
        .unwrap_or((0, true));
    if total > 0 && !dead {
        let mut c = player.data();
        if !c.skill_char.is_in_aggro_list_of.contains(&owner.obj_id()) {
            c.skill_char.is_in_aggro_list_of.push(owner.obj_id());
        }
    }
    if let Some(n) = owner.as_npc() {
        server
            .systems
            .skills
            .ext
            .quests()
            .on_aggro(server, &player, n);
    }
    existed
}

/// `NpcAggroTable::TauntedBy(caster, copyTop)` of the 10.x zone server (10x-ONLY; the 1.2
/// client and the C# have no taunt logic, but buffs 171 / 502 and skill 17300 describe it).
///
/// 3.5 `Npc.BeginTaunt(taunter, takeTopThreat)` applies the taunt to any `Npc` holder whose
/// caster is another live unit, without a relation check: the 4.0.3.6 elf-start capture has
/// the rabbit (template 7684, faction `Friendly`) taunting the dryads (template 506, faction
/// 115) with buff 4544 (`skill 19593` + `target_npc_tag_id` 282); the friendly dryads chase it
/// but cannot attack it. Only an NPC holder has a stamped table (10x checks the victim's unit
/// kind). 10x additionally refuses members of the NPC's own group; `npc_groups` is loaded by
/// `npc/group_data.rs` for spawner expansion, but no runtime membership links a spawned NPC
/// back to its group, so there is nothing to check. Creates the entry with the same side
/// effects as a zero-threat `AddUnitAggro`, stamps it, and with `copy_top` raises its total to
/// the current highest total of the table (a one-off copy, never above it).
pub fn taunted_by(server: &GameServer, npc: &WorldObject, caster: &WorldObject, copy_top: bool) {
    if npc.as_npc().is_none() || !caster.is_unit() || npc.same(caster) {
        return;
    }
    add_unit_aggro(server, npc, AggroKind::Etc, caster, 0);
    let caster_id = caster.obj_id();
    // 10x uses its server clock. A stamp of 0 means "no taunt", so keep it non-zero; the
    // 64-bit unix-ms value never wraps (a `u32` stamp wrapped every ~49.7 days and broke the
    // latest-stamp order across the wrap).
    let stamp = now_ms().max(1) as u64;
    let stamped = npc
        .with_unit(|u| {
            let table = &mut u.unit_mut().skill_state.aggro_table;
            let top = if copy_top {
                table.values().map(Aggro::total).max().unwrap_or(0)
            } else {
                0
            };
            let Some(entry) = table.get_mut(&caster_id) else {
                return false;
            };
            entry.taunt_time = stamp;
            if copy_top {
                let total = entry.total();
                if top > total {
                    entry.etc_aggro = entry.etc_aggro.wrapping_add(top - total);
                }
            }
            true
        })
        .unwrap_or(false);
    if stamped {
        tracing::debug!(
            "taunt: npc {} locked on caster {} (copy_top = {copy_top})",
            npc.obj_id(),
            caster_id
        );
        crate::systems::ai::manager::post(server, npc.obj_id(), |c| c.on_aggro_target_changed());
    }
}

/// `NpcAggroTable::CancelTauntedBy(caster)` (10x-ONLY): clears the caster's stamp only when no
/// other taunt buff from that caster remains on the NPC. Threat is not reduced.
pub fn cancel_taunted_by(server: &GameServer, npc: &WorldObject, caster_obj_id: u32) {
    if npc.as_npc().is_none() || caster_obj_id == 0 {
        return;
    }
    let remaining = npc.with_base_unit(|b| {
        b.buffs().effects.iter().any(|e| {
            e.caster_obj_id == caster_obj_id
                && server
                    .game_data
                    .systems
                    .skills
                    .buff(e.template.id)
                    .is_some_and(|t| t.taunt)
        })
    });
    if remaining {
        return;
    }
    let cleared = npc
        .with_unit(|u| {
            u.unit_mut()
                .skill_state
                .aggro_table
                .get_mut(&caster_obj_id)
                .map(|e| {
                    let stamped = e.taunt_time != 0;
                    e.taunt_time = 0;
                    stamped
                })
                .unwrap_or(false)
        })
        .unwrap_or(false);
    if cleared {
        tracing::debug!(
            "taunt: npc {} released caster {caster_obj_id}",
            npc.obj_id()
        );
        crate::systems::ai::manager::post(server, npc.obj_id(), |c| c.on_aggro_target_changed());
    }
}

/// The generic buff-start hook of a taunt buff: 10.x runs `TauntedBy` when the buff is created
/// on an NPC. Re-stamping a refresh is capture-pending (TAUNT-1; the 10x refresh path is
/// unknown).
pub fn on_taunt_buff_applied(server: &GameServer, owner: &WorldObject, b: &Buff) {
    let Some(template) = server.game_data.systems.skills.buff(b.template.id) else {
        return;
    };
    if !template.taunt || b.caster_obj_id == 0 {
        return;
    }
    let Some(caster) = buffs::find_obj(server, b.caster_obj_id) else {
        return;
    };
    taunted_by(server, owner, &caster, template.taunt_with_top_aggro);
}

/// The refresh hook of a taunt buff. The stack-rule overwrite replaces the effect's caster, so
/// a refresh by a second taunter would otherwise leave the previous caster's stamp on the NPC
/// for good: its buff is gone, and `on_removed` only cancels the current (new) caster. Release
/// the previous caster first (their other live taunt buffs, if any, keep the stamp), then stamp
/// the new caster like a fresh application.
pub fn on_taunt_buff_refreshed(
    server: &GameServer,
    owner: &WorldObject,
    b: &Buff,
    previous_caster_obj_id: u32,
) {
    let Some(template) = server.game_data.systems.skills.buff(b.template.id) else {
        return;
    };
    if !template.taunt {
        return;
    }
    if previous_caster_obj_id != 0 && previous_caster_obj_id != b.caster_obj_id {
        cancel_taunted_by(server, owner, previous_caster_obj_id);
    }
    on_taunt_buff_applied(server, owner, b);
}

/// `Unit.ClearAggroOfUnit(unit)` on `owner`.
pub fn clear_aggro_of_unit(server: &GameServer, owner: &WorldObject, unit: &WorldObject) {
    clear_aggro_of_unit_inner(server, owner, unit, true);
}

/// `ClearAggroOfUnit` for callers that legitimately reach it for a unit that is not in the
/// owner's table (the `AddUnitAggro` NoFight / Returning guards, the death fan-out of
/// `clear_incoming_aggro`): the C# logged "Failed to remove ..." for these as well, here the
/// absent entry is only a debug line.
fn clear_aggro_of_unit_quiet(server: &GameServer, owner: &WorldObject, unit: &WorldObject) {
    clear_aggro_of_unit_inner(server, owner, unit, false);
}

fn clear_aggro_of_unit_inner(
    server: &GameServer,
    owner: &WorldObject,
    unit: &WorldObject,
    warn_if_absent: bool,
) {
    if let Some(tp) = unit.as_player() {
        tp.data()
            .skill_char
            .is_in_aggro_list_of
            .retain(|id| *id != owner.obj_id());
        if let Some(me) = owner.as_player() {
            let (me_id, target_id) = (me.character_id, tp.character_id);
            me.data()
                .skill_char
                .assault_on
                .retain(|id| *id != target_id);
            tp.data().skill_char.assaulted_by.retain(|id| *id != me_id);
        }
    }
    let unit_id = unit.obj_id();
    let (last, removed, now_count) = owner
        .with_unit(|u| {
            let table = &mut u.unit_mut().skill_state.aggro_table;
            let last = table.len();
            let removed = table.remove(&unit_id).is_some();
            (last, removed, table.len())
        })
        .unwrap_or((0, false, 0));
    if last == 0 {
        return;
    }
    if removed {
        if let Some(set) = server
            .systems
            .skills
            .aggro_watch
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get_mut(&unit_id)
        {
            set.remove(&owner.obj_id());
        }
    } else if warn_if_absent {
        tracing::warn!(
            "Failed to remove unit[{unit_id}] aggro from NPC[{}]",
            owner.obj_id()
        );
    } else {
        tracing::debug!(
            "Unit[{unit_id}] was not in the aggro table of NPC[{}]",
            owner.obj_id()
        );
    }
    if now_count != last {
        if let Some(n) = owner.as_npc() {
            server
                .systems
                .skills
                .ext
                .npcs()
                .npc_aggro_removed(server, n, unit_id);
        }
    }
}

/// `Unit.ClearAllAggro()` (taggers cleared, abuser event subscriptions dropped; the table
/// itself stays, as in the C# base implementation).
pub fn clear_all_aggro(server: &GameServer, owner: &WorldObject) {
    let ids: Vec<u32> = owner
        .with_unit(|u| {
            let s = &mut u.unit_mut().skill_state;
            s.tagging = Default::default();
            s.aggro_table.keys().copied().collect()
        })
        .unwrap_or_default();
    let mut watch = server
        .systems
        .skills
        .aggro_watch
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    for id in ids {
        if let Some(set) = watch.get_mut(&id) {
            set.remove(&owner.obj_id());
        }
    }
    drop(watch);
    // Character.ClearAllAggro: AggroTable.Clear() + ClearAssaultList()
    if let Some(p) = owner.as_player() {
        p.data().unit.skill_state.aggro_table.clear();
        clear_assault_list(server, p);
    }
}

/// `List<uint>.Remove(value)` (first occurrence).
pub(super) fn remove_first(list: &mut Vec<u32>, value: u32) {
    if let Some(i) = list.iter().position(|v| *v == value) {
        list.remove(i);
    }
}

/// Remove the unit from every aggro table watching it. Death and FakeDeath share
/// this operation (native WZFakeDeath handler 0x3936F060).
pub(crate) fn clear_incoming_aggro(server: &GameServer, victim: &WorldObject) {
    let holders: Vec<u32> = server
        .systems
        .skills
        .aggro_watch
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .remove(&victim.obj_id())
        .map(|s| s.into_iter().collect())
        .unwrap_or_default();
    for h in holders {
        if let Some(holder) = server.world.object(h) {
            clear_aggro_of_unit_quiet(server, &holder, victim);
        }
    }
}

/// Empties `owner`'s aggro table and unregisters it from the `aggro_watch` reverse index of
/// every unit that was in it, so a later death of such a unit does not fan out to an owner
/// that no longer holds it. (Characters' lists and the NPC combat state are the caller's.)
pub fn drop_aggro_table(server: &GameServer, owner: &WorldObject) {
    let ids: Vec<u32> = owner
        .with_unit(|u| {
            let t = &mut u.unit_mut().skill_state.aggro_table;
            let ids = t.keys().copied().collect();
            t.clear();
            ids
        })
        .unwrap_or_default();
    unwatch_aggro(server, owner.obj_id(), &ids);
}

/// Removes `owner_id` from the `aggro_watch` sets of `abusers`.
pub(crate) fn unwatch_aggro(server: &GameServer, owner_id: u32, abusers: &[u32]) {
    let mut watch = server
        .systems
        .skills
        .aggro_watch
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    for id in abusers {
        if let Some(set) = watch.get_mut(id) {
            set.remove(&owner_id);
            if set.is_empty() {
                watch.remove(id);
            }
        }
    }
}

/// `Npc.GetAggroRatingInPercent(objId)`: aggregates threat by responsible owner (a mate's
/// aggro counts toward `OwnerObjId`), sorts descending, and returns the owner's rank as
/// `100 / count * position`; an empty table returns 0 and an absent owner returns 100.
pub fn aggro_rating_in_percent(server: &GameServer, npc_obj: &WorldObject, obj_id: u32) -> f32 {
    let entries: Vec<(u32, i32)> = npc_obj
        .with_unit(|u| {
            u.unit()
                .skill_state
                .aggro_table
                .iter()
                .map(|(id, a)| (*id, a.total()))
                .collect()
        })
        .unwrap_or_default();
    let mut grouped: Vec<(u32, i64)> = Vec::new();
    for (owner_key, total) in entries {
        let owner_id = server
            .world
            .object(owner_key)
            .and_then(|o| o.as_mate().map(|mate| mate.data().owner_obj_id))
            .filter(|owner_id| *owner_id > 0)
            .unwrap_or(owner_key);
        let amount = i64::from(total.max(0));
        if let Some((_, sum)) = grouped.iter_mut().find(|(id, _)| *id == owner_id) {
            *sum = sum.saturating_add(amount);
        } else {
            grouped.push((owner_id, amount));
        }
    }
    if grouped.is_empty() {
        return 0.0;
    }
    grouped.sort_by_key(|entry| std::cmp::Reverse(entry.1));
    let Some(pos) = grouped.iter().position(|(id, _)| *id == obj_id) else {
        return 100.0;
    };
    100.0 / grouped.len() as f32 * pos as f32
}
