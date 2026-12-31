//! Periodic unit ticks: `Unit.OnActiveRegionTick` (`CombatTick` + `RegenTick`, the `Character`
//! overrides with `BreathTick`) for every unit in a region near a player, about once per second,
//! and `ManaRegenManager` (the Dash buff mana drain, every 200 ms).

use std::collections::HashSet;
use std::sync::{Arc, Weak};
use std::time::Duration;

use crate::packets::world::SCUnitPointsPacket;
use crate::server::GameServer;
use crate::world::{Player, PlayerRef, WorldObject};

use super::packets::{env_source, SCEnvDamagePacket, SCLeftTimeNoticePacket};
use super::types::{buff_constants, KillReason};
use super::{broadcast, combat};

/// `ManaRegenTemplate` (one registration per character id).
#[derive(Debug)]
pub struct ManaRegenEntry {
    pub(super) owner: Weak<Player>,
    pub tick: f64,
    pub tick_level_mana_cost: f64,
    pub level: u8,
}

/// Keep the running mana drain for the same player session.
pub fn register_mana_regen(
    server: &GameServer,
    p: &PlayerRef,
    tick: f64,
    tick_level_mana_cost: f32,
) {
    let level = p.data().unit.level;
    let owner = Arc::downgrade(p);
    let mut entries = server
        .systems
        .skills
        .mana_regen
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if entries
        .get(&p.character_id)
        .is_some_and(|entry| entry.owner.ptr_eq(&owner))
    {
        return;
    }
    entries.insert(
        p.character_id,
        Arc::new(ManaRegenEntry {
            owner,
            tick,
            tick_level_mana_cost: f64::from(tick_level_mana_cost),
            level,
        }),
    );
}

/// `ManaRegenTemplate.CalculateManaCostPerTick` (formula 13 with `ab_level`).
fn mana_cost_per_tick(server: &GameServer, e: &ManaRegenEntry) -> f64 {
    let params = std::collections::HashMap::from([("ab_level", f64::from(e.level))]);
    let f = server
        .game_data
        .formulas
        .get_formula(13)
        .map_or(0.0, |f| f.evaluate(&params));
    f * e.tick_level_mana_cost
}

/// Clear only the registration processed by this tick.
pub(super) fn remove_current_mana_registration(
    server: &GameServer,
    character_id: u32,
    entry: &Arc<ManaRegenEntry>,
) -> bool {
    let mut entries = server
        .systems
        .skills
        .mana_regen
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let std::collections::hash_map::Entry::Occupied(current) = entries.entry(character_id) else {
        return false;
    };
    if !Arc::ptr_eq(current.get(), entry) {
        return false;
    }
    current.remove();
    true
}

/// `ManaRegenManager.Tick`.
pub fn mana_regen_tick(server: &GameServer) {
    let entries: Vec<_> = server
        .systems
        .skills
        .mana_regen
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .iter()
        .map(|(&id, entry)| (id, Arc::clone(entry)))
        .collect();
    for (character_id, entry) in entries {
        let Some(player) = entry.owner.upgrade().filter(|owner| {
            server
                .world
                .character_by_obj_id(owner.obj_id)
                .is_some_and(|live| Arc::ptr_eq(owner, &live))
        }) else {
            remove_current_mana_registration(server, character_id, &entry);
            continue;
        };
        let (dash, mp) = {
            let c = player.data();
            (
                c.unit
                    .buffs
                    .effect_from_buff_id(buff_constants::DASH)
                    .map(|buff| buff.index),
                c.unit.mp,
            )
        };
        let obj = WorldObject::from(&player);
        if dash.is_some() {
            let per_tick = mana_cost_per_tick(server, &entry);
            if f64::from(mp) >= per_tick {
                combat::reduce_current_mp(server, &obj, per_tick as i32);
                continue;
            }
        }
        if remove_current_mana_registration(server, character_id, &entry) {
            if let Some(index) = dash {
                player.data().unit.buffs.remove_effect_by_index(index);
                crate::systems::dispatch_buff_events(server, &obj);
            }
        }
    }
}

/// `Character.RegenTick`.
fn character_regen(server: &GameServer, p: &PlayerRef) {
    // Fast-path before computing 6 stats (equipment + buff + formula evaluation): dead or
    // drowning characters never regenerate.
    {
        let c = p.data();
        if c.unit.is_dead() || c.breath == 0 {
            return;
        }
    }
    let obj = WorldObject::from(p);
    let s = super::stats::stats(
        server,
        &obj,
        &[
            super::stats::StatKind::MaxHp,
            super::stats::StatKind::MaxMp,
            super::stats::StatKind::HpRegen,
            super::stats::StatKind::MpRegen,
            super::stats::StatKind::PersistentHpRegen,
            super::stats::StatKind::PersistentMpRegen,
        ],
    );
    let (max_hp, max_mp, hp_regen, mp_regen, php, pmp) = (
        s[0] as i32,
        s[1] as i32,
        s[2] as i32,
        s[3] as i32,
        s[4] as i32,
        s[5] as i32,
    );
    let res = {
        let mut c = p.data();
        let drowning = c.breath == 0;
        let post_cast = c.skill_char.is_in_post_cast;
        let u = &mut c.unit;
        if u.is_dead() || !(u.hp < max_hp || u.mp < max_mp) || drowning {
            return;
        }
        let old_hp = u.hp;
        u.hp += if u.is_in_battle { php } else { hp_regen };
        u.mp += if post_cast { pmp } else { mp_regen };
        u.hp = u.hp.min(max_hp);
        u.mp = u.mp.min(max_mp);
        (old_hp, u.hp, u.mp)
    };
    broadcast(
        server,
        &obj,
        &SCUnitPointsPacket {
            obj_id: obj.obj_id(),
            hp: res.1,
            mp: res.2,
            high_ability_rsc: super::ability_resource::current(&obj),
        },
        true,
    );
    combat::post_update_current_hp(server, &obj, Some(&obj), res.0, res.1, KillReason::Unknown);
}

/// `Character.BreathTick`.
fn breath_tick(server: &GameServer, p: &PlayerRef) {
    let obj = WorldObject::from(p);
    let (dead, under_water, breath, max_hp) = {
        let c = p.data();
        (
            c.unit.is_dead(),
            c.unit.is_under_water,
            c.breath,
            c.unit.max_hp,
        )
    };
    if dead || !under_water {
        return;
    }
    if breath == 0 {
        let damage = (f64::from(max_hp) * 0.1) as i32;
        combat::reduce_current_hp(server, &obj, Some(&obj), damage, KillReason::Damage);
        p.send(SCEnvDamagePacket {
            source: env_source::DROWNING,
            target: obj.obj_id(),
            amount: damage as u32,
            ..Default::default()
        });
    } else {
        let b = {
            let mut c = p.data();
            c.breath = c.breath.saturating_sub(1000);
            c.breath
        };
        p.send(SCLeftTimeNoticePacket { left_time: b });
    }
}

/// `OnActiveRegionTick` for every unit around the players of every world.
pub fn active_region_tick(server: &GameServer) {
    let mut seen = HashSet::new();
    for world in server.world.worlds() {
        let players = world.all_characters();
        if players.is_empty() {
            continue;
        }
        // Collect unique active sectors first so we acquire the grid read lock ONCE per world
        // instead of once per player (eliminating O(players * nearby_objects) Arc clones in hubs).
        let mut active_regions = HashSet::new();
        for p in &players {
            if let Some((inst, rx, ry)) = p.region() {
                if inst == world.id {
                    world.each_neighbor((rx, ry), |n| {
                        active_regions.insert(n);
                    });
                }
            }
        }
        for u in world.units_in_regions(&active_regions) {
            if !seen.insert(u.obj_id()) {
                continue;
            }
            combat::combat_tick(server, &u);
            if let Some(pp) = u.as_player() {
                character_regen(server, pp);
                breath_tick(server, pp);
                crate::systems::social::session::update_team_position(server, pp, false);
            }
        }
        // Any player not yet placed in a region still ticks itself (preserving prior `vec![me]`).
        for p in players {
            if seen.insert(p.obj_id) {
                let me = WorldObject::from(&p);
                combat::combat_tick(server, &me);
                character_regen(server, &p);
                breath_tick(server, &p);
                crate::systems::social::session::update_team_position(server, &p, false);
            }
        }
    }
}

/// Starts the periodic ticks (region tick 1 s, mana regen 200 ms).
pub fn start_tickers(server: &Arc<GameServer>) {
    let weak = Arc::downgrade(server);
    tokio::spawn(async move {
        let mut iv = tokio::time::interval(Duration::from_millis(1000));
        loop {
            iv.tick().await;
            let Some(s) = weak.upgrade() else { break };
            crate::systems::run_blocking(&s, active_region_tick).await;
        }
    });
    let weak = Arc::downgrade(server);
    tokio::spawn(async move {
        let mut iv = tokio::time::interval(Duration::from_millis(200));
        loop {
            iv.tick().await;
            let Some(s) = weak.upgrade() else { break };
            crate::systems::run_blocking(&s, mana_regen_tick).await;
        }
    });
}
