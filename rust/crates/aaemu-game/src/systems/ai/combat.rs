//! The aggro / combat members of `Npc` the AI owns (`ClearAllAggro` override,
//! `ClearAllAggroTargetsAndCheckCombatState`, `CheckIfEmptyAggroToReturn`, `OnDamageReceived`)
//! on top of the `Unit` implementations of the skills subsystem (`AddUnitAggro`,
//! `ClearAggroOfUnit`, base `ClearAllAggro`, `CanAttack`, `IsInBattle`,
//! `GetAggroRatingInPercent`).

use crate::server::GameServer;
use crate::systems::skills::combat as skills_combat;
use crate::systems::skills::geometry::Target;
use crate::systems::skills::packets::SCAiAggroPacket;
use crate::systems::skills::relation;
use crate::systems::skills::state::AggroKind;
use crate::world::{PlayerRef, WorldObject};

use super::framework::AiCtx;
use super::npc;

/// `BaseUnit.CanAttack(target)`.
pub fn can_attack(server: &GameServer, me: &WorldObject, target: &WorldObject) -> bool {
    relation::can_attack(
        server,
        &Target::Obj(me.clone()),
        &Target::Obj(target.clone()),
    )
}

/// `Unit.AddUnitAggro(kind, unit, amount)`.
pub fn add_unit_aggro(
    server: &GameServer,
    owner: &WorldObject,
    kind: AggroKind,
    unit: &WorldObject,
    amount: i32,
) -> bool {
    skills_combat::add_unit_aggro(server, owner, kind, unit, amount)
}

/// `Unit.ClearAggroOfUnit(unit)`.
pub fn clear_aggro_of_unit(server: &GameServer, owner: &WorldObject, unit: &WorldObject) {
    skills_combat::clear_aggro_of_unit(server, owner, unit);
    clear_group_share_latch_if_aggro_empty(owner);
}

/// A fight that ends because an abuser died or vanished must let a later fight against the same
/// object id share with the spawned group again.
fn clear_group_share_latch_if_aggro_empty(owner: &WorldObject) {
    let Some(npc) = owner.as_npc() else {
        return;
    };
    let mut d = npc.data();
    if d.unit.skill_state.aggro_table.is_empty() {
        d.npc_group_last_share_abuser = 0;
    }
}

/// `ClearAggroOfUnit` for an abuser whose object no longer exists (the C# keeps the `Unit`
/// reference alive; here only its obj id is known): the entry and its watch are dropped.
pub fn clear_aggro_of_missing(server: &GameServer, owner: &WorldObject, unit_id: u32) {
    let removed = owner
        .with_unit(|u| {
            u.unit_mut()
                .skill_state
                .aggro_table
                .remove(&unit_id)
                .is_some()
        })
        .unwrap_or(false);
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
        if let Some(n) = owner.as_npc() {
            server
                .systems
                .skills
                .ext
                .npcs()
                .npc_aggro_removed(server, n, unit_id);
        }
        clear_group_share_latch_if_aggro_empty(owner);
    }
}

/// `Unit.IsInBattle = value`.
pub fn set_in_battle(server: &GameServer, obj: &WorldObject, value: bool) {
    skills_combat::set_in_battle(server, obj, value);
}

/// `Character.HasActiveLivingAggro()`: at least one unit still listed in
/// `IsInAggroListOf` is alive and has not started dying.
pub(crate) fn has_active_living_aggro(server: &GameServer, player: &PlayerRef) -> bool {
    let ids = player.data().skill_char.is_in_aggro_list_of.clone();
    ids.into_iter().any(|id| {
        server
            .world
            .object(id)
            .and_then(|obj| {
                obj.with_unit(|u| {
                    let unit = u.unit();
                    !unit.is_dead() && unit.hp > 0 && !unit.death_processed
                })
            })
            .unwrap_or(false)
    })
}

/// `Character.HasActiveMateInBattle()`: any active mate of the character is in battle and alive.
fn has_active_mate_in_battle(server: &GameServer, player: &PlayerRef) -> bool {
    let instance = player.data().unit.transform.instance_id;
    server
        .systems
        .vehicles
        .mates
        .get(instance)
        .get_active_mates(player.character_id)
        .into_iter()
        .any(|mate| {
            let d = mate.data();
            d.unit.is_in_battle && !d.unit.is_dead() && d.unit.hp > 0
        })
}

/// `Npc.ClearAllAggroTargetsAndCheckCombatState()`.
pub fn clear_all_aggro_targets_and_check_combat_state(server: &GameServer, npc_obj: &WorldObject) {
    let ids: Vec<u32> = npc_obj
        .with_unit(|u| u.unit().skill_state.aggro_table.keys().copied().collect())
        .unwrap_or_default();
    let mut player_aggro_list: Vec<PlayerRef> = Vec::new();
    let mut mate_aggro_list: Vec<crate::world::MateRef> = Vec::new();
    for id in &ids {
        let Some(unit) = server.world.object(*id) else {
            continue;
        };
        let mut owner = relation::owner_character(server, &unit);
        if owner.is_none() {
            if let Some(mate) = unit.as_mate() {
                let owner_obj_id = mate.data().owner_obj_id;
                if owner_obj_id != 0 {
                    owner = server.world.character_by_obj_id(owner_obj_id);
                }
            }
        }
        if let Some(mate) = unit.as_mate() {
            if !mate_aggro_list
                .iter()
                .any(|existing| std::sync::Arc::ptr_eq(existing, mate))
            {
                mate_aggro_list.push(mate.clone());
            }
        }
        if let Some(player) = owner {
            if !player_aggro_list
                .iter()
                .any(|existing| existing.character_id == player.character_id)
            {
                player_aggro_list.push(player);
            }
        }
    }

    if !player_aggro_list.is_empty() || !ids.is_empty() {
        crate::systems::skills::broadcast(
            server,
            npc_obj,
            &SCAiAggroPacket::new(npc_obj.obj_id()),
            true,
        );
    }
    skills_combat::drop_aggro_table(server, npc_obj);

    for mate in &mate_aggro_list {
        set_in_battle(server, &WorldObject::from(mate), false);
    }
    for player in &player_aggro_list {
        player
            .data()
            .skill_char
            .is_in_aggro_list_of
            .retain(|id| *id != npc_obj.obj_id());
        if !has_active_living_aggro(server, player) && !has_active_mate_in_battle(server, player) {
            set_in_battle(server, &WorldObject::from(player), false);
        }
    }
    set_in_battle(server, npc_obj, false);
}

/// `Npc.ClearAllAggro()` (override): base + clear targets + `CheckIfEmptyAggroToReturn()`.
pub fn npc_clear_all_aggro(c: &mut AiCtx<'_>) {
    // A new fight against the same abuser must share again.
    c.npc.data().npc_group_last_share_abuser = 0;
    skills_combat::clear_all_aggro(c.server, &c.obj);
    let last = c.npc.data().unit.skill_state.aggro_table.len();
    clear_all_aggro_targets_and_check_combat_state(c.server, &c.obj);
    if last > 0 {
        check_if_empty_aggro_to_return(c);
    }
}

/// `Npc.CheckIfEmptyAggroToReturn()`: with an empty aggro table, an NPC more than 4 m away
/// from its idle position returns, and leaves combat.
pub fn check_if_empty_aggro_to_return(c: &mut AiCtx<'_>) {
    if !c.npc.data().unit.skill_state.aggro_table.is_empty() {
        return;
    }
    let pos = npc::world_pos(c.server, &c.obj);
    let distance_to_idle =
        crate::systems::skills::controllers::calculate_distance(c.ai.idle_position, pos, true);
    // A dead NPC stays where it died (`ReturnState` would restore its hp).
    if distance_to_idle > 4.0 && !npc::is_dead(&c.obj) {
        c.go_to_return();
    }
    set_in_battle(c.server, &c.obj, false);
}

/// `Npc.OnDamageReceived(attacker, amount)`.
pub fn on_damage_received(c: &mut AiCtx<'_>, attacker: &WorldObject, amount: i32) {
    add_unit_aggro(c.server, &c.obj, AggroKind::Damage, attacker, amount);
    c.on_aggro_target_changed();
}
