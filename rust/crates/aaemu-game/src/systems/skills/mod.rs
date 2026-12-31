//! Phase-3 subsystem: skills / buffs / effects / plots / combat.
//!
//! C# scope: `Core/Managers/SkillManager` (effects, plots, tags, modifiers, combat buffs),
//! `PlotManager`, `EffectTaskManager`, `ManaRegenManager`, `AnimationManager`,
//! `Models/Game/Skills/**`, the behaviour half of `Models/Game/Units/Buffs`
//! (`BuffTemplate.Start/Dispel`, tick / dispel tasks, tolerance, triggers, `TriggerRemoveOn`),
//! `Unit` combat (`ReduceCurrentHp`, `DoDie`, regen, aggro, `UseSkill`), cooldown / GCD handling,
//! character progression used by skills (exp, labor, skill learning) and the skill packets.
//!
//! Layout:
//! * [`data`] — every table (`server.game_data.systems.skills`);
//! * [`types`] — wire types (`SkillCaster`, `SkillCastTarget`, `SkillObject`, `CastAction`, ...);
//! * [`packets`] / [`handlers`] — S->C / C->S packets;
//! * [`skill`] — `Skill` (use, cast, channel, apply, end, stop) and auto attack;
//! * [`buffs`] — buff behaviour, triggers, tolerance; [`effects`] — effect templates;
//! * [`controllers`] — server-side skill controllers (pull / lift / fear / leap / dash);
//! * [`plots`] — plot trees; [`combat`] — hp / mp / death / aggro / states; [`regen`] — ticks;
//! * [`stats`] — attribute getters; [`relation`] / [`geometry`] — targeting helpers;
//! * [`ext`] — hooks into the npcs / economy / quests / social subsystems.

pub mod ability_resource;
pub mod ability_sets;
pub mod aura;
pub mod bless_uthstin;
pub mod bridges;
pub mod buff_reqs;
pub mod buffs;
pub mod combat;
pub mod controllers;
pub mod data;
pub(crate) mod debug_casts;
pub mod effects;
pub(crate) mod explode_buff_rules;
pub mod ext;
pub mod geometry;
pub mod glider;
pub(crate) mod ground_snap_rules;
pub mod handlers;
pub(crate) mod harpoon;
pub mod heir;
pub mod heir_skills;
mod mount_authority;
pub(crate) mod nazar_pull;
pub(crate) mod npc_lasso;
pub mod packets;
pub mod packets_special;
pub mod plots;
pub mod priest;
pub mod progress;
pub mod regen;
pub mod relation;
pub mod resurrect;
pub mod skill;
mod source_authority;
pub mod special_ability;
pub mod state;
pub mod stats;
pub mod tasks;
pub mod types;
pub mod unit_reqs;
pub(crate) mod validation;
pub mod water;
mod yata_costume;

#[cfg(test)]
mod ability_sets_tests;
#[cfg(test)]
mod action_event_tests;
#[cfg(test)]
mod arc_lightning_tests;
#[cfg(test)]
mod bless_uthstin_tests;
#[cfg(test)]
mod buff_tests;
#[cfg(test)]
mod cast_validation_tests;
#[cfg(test)]
mod cooldown_persistence_tests;
#[cfg(test)]
mod death_once_tests;
#[cfg(test)]
pub(crate) mod doodad_item_gate_tests;
#[cfg(test)]
mod effect_task_manager_tests;
#[cfg(test)]
mod exp_recovery_tests;
#[cfg(test)]
mod fall_damage_tests;
#[cfg(test)]
mod glider_gate_tests;
#[cfg(test)]
mod handler_permission_tests;
#[cfg(test)]
mod heir_skill_tests;
#[cfg(test)]
mod heir_tests;
#[cfg(test)]
mod high_ability_tests;
#[cfg(test)]
mod immortality_tests;
#[cfg(test)]
mod leap_skill_controller_tests;
#[cfg(test)]
mod lizard_stun_flow_tests;
#[cfg(test)]
mod mana_regen_manager_tests;
#[cfg(test)]
mod player_skill_audit_tests;
#[cfg(test)]
mod post_cast_tests;
#[cfg(test)]
mod quest_item_start_tests;
#[cfg(test)]
mod quest_machine_flow_tests;
#[cfg(test)]
mod reflect_tests;
#[cfg(test)]
mod resurrect_tests;
#[cfg(test)]
mod resurrection_buff_tests;
#[cfg(test)]
mod resurrection_target_tests;
#[cfg(test)]
mod sc_unit_impulse_packet_tests;
#[cfg(test)]
mod self_hit_tests;
#[cfg(test)]
mod skill_tests;
#[cfg(test)]
mod special_ability_tests;
#[cfg(test)]
pub(crate) mod tests;
#[cfg(test)]
mod tl_id_flow_tests;
#[cfg(test)]
mod trigger_amount_tests;
#[cfg(test)]
mod zone_buff_tests;

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock, Weak};

use dashmap::DashMap;

use crate::models::buff::BuffEvent;
use crate::net::packet::{ServerPacket, LEVEL_ENCRYPTED};
use crate::net::registry::PacketRegistry;
use crate::opcodes::cs;
use crate::server::GameServer;
use crate::systems::{SaveStage, UnitHooks};
use crate::world::{PlayerRef, WorldObject};

pub use data::Data;

/// The `AppConfiguration.World` values the skill code reads (defaults = the shipped
/// `Configurations/World.json`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SkillsConfig {
    pub god_mode: bool,
    pub pve_durability_loss_rate: f32,
    pub pvp_durability_loss_rate: f32,
    pub vocation_rate: f64,
    pub actability_rate: f64,
    pub honor_rate: f64,
}

impl Default for SkillsConfig {
    fn default() -> Self {
        Self {
            god_mode: false,
            pve_durability_loss_rate: 1.0,
            pvp_durability_loss_rate: 1.0,
            vocation_rate: 1.0,
            actability_rate: 1.0,
            honor_rate: 1.0,
        }
    }
}

/// A single pending player cast buffered by the server-side spell queue (last press wins).
#[derive(Debug, Clone)]
pub(crate) struct QueuedSkill {
    pub packet: handlers::CSStartSkillPacket,
    pub generation: u64,
    pub cancel: state::CancelToken,
}

/// Managers of this subsystem (`server.systems.skills`).
#[derive(Debug, Default)]
pub struct System {
    server: OnceLock<Weak<GameServer>>,
    /// Hooks into the other subsystems.
    pub ext: ext::ExtHooks,
    /// `SkillTlIdManager`.
    pub tl_ids: tasks::TlIdManager,
    pub(crate) debug_casts: debug_casts::CastDebug,
    /// Subscribed buff triggers (`BuffTriggersHandler`).
    pub triggers: Mutex<Vec<buffs::TriggerSub>>,
    /// Abuser obj id -> obj ids of the units that have it in their aggro table
    /// (`OnAbuserHealed` / `OnAbuserDied` subscriptions).
    pub aggro_watch: Mutex<HashMap<u32, HashSet<u32>>>,
    /// `ManaRegenManager.Registrations` (character id -> entry).
    pub mana_regen: Mutex<HashMap<u32, Arc<regen::ManaRegenEntry>>>,
    /// Aura / crowd buff owners and the recipients they applied (AURA-4, CROWD-1).
    pub aura: aura::AuraState,
    recent_pvp_kills: Mutex<combat::RecentPvpKills>,
    /// Skill ids `Unit.UseSkill` already reported as missing from the static data (the C# threw a
    /// NullReferenceException on every call, here only the first call per id is a warning).
    pub(crate) missing_skill_warned: Mutex<HashSet<u32>>,
    /// Server-side spell queue: at most one buffered `CSStartSkillPacket` per player `obj_id`.
    pub(crate) queued_skills: DashMap<u32, QueuedSkill>,
    queued_skill_gen: AtomicU64,
    config: RwLock<SkillsConfig>,
}

impl System {
    pub(crate) fn next_queue_generation(&self) -> u64 {
        self.queued_skill_gen.fetch_add(1, Ordering::Relaxed) + 1
    }

    /// Cancels and removes any queued skill for `obj_id`.
    pub fn clear_queued_skill(&self, obj_id: u32) {
        if let Some((_, queued)) = self.queued_skills.remove(&obj_id) {
            queued.cancel.cancel();
        }
    }
}

impl System {
    /// Startup after the phase-1/2 managers: hook installation, timers.
    pub async fn start(server: &Arc<GameServer>) -> anyhow::Result<()> {
        bind(server);
        regen::start_tickers(server);
        aura::start_ticker(server);
        Ok(())
    }

    /// This subsystem's part of `SaveManager.DoSave` (buffs are saved with the characters).
    pub async fn save(
        &self,
        _server: &GameServer,
        _tx: &mut sqlx::Transaction<'_, sqlx::MySql>,
        _stage: SaveStage,
    ) -> crate::Result<usize> {
        Ok(0)
    }

    /// The bound server (tasks / plots need an owned handle).
    pub fn server(&self) -> Option<Arc<GameServer>> {
        self.server.get().and_then(Weak::upgrade)
    }

    pub fn config(&self) -> SkillsConfig {
        *self
            .config
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub fn set_config(&self, c: SkillsConfig) {
        *self
            .config
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = c;
    }
}

/// The skills subsystem's `UnitHooks`.
struct SkillUnitHooks;

impl UnitHooks for SkillUnitHooks {
    fn on_buff_event(&self, server: &GameServer, owner: &WorldObject, event: &BuffEvent) {
        buffs::on_buff_event(server, owner, event);
    }

    fn on_unit_zone_change(
        &self,
        server: &GameServer,
        unit: &WorldObject,
        last_zone: u32,
        new_zone: u32,
    ) {
        combat::on_zone_change(server, unit, last_zone, new_zone);
    }
}

/// Binds the server handle (tasks) and installs the unit hooks. Idempotent.
pub fn bind(server: &Arc<GameServer>) {
    let _ = server.systems.skills.server.set(Arc::downgrade(server));
    install_hooks(server);
}

/// Installs the skills subsystem's hooks (`UnitHooks` and its implementations of the other
/// subsystems' hooks). No I/O; also used by the flow tests.
pub fn install_hooks(server: &GameServer) {
    server.systems.hooks.unit.install(Arc::new(SkillUnitHooks));
    bridges::install(server);
}

/// `GameObject.BroadcastPacket(packet, self)` for any object (players around, plus the object
/// itself when it is a player and `include_self`).
pub fn broadcast(
    server: &GameServer,
    obj: &WorldObject,
    packet: &dyn ServerPacket,
    include_self: bool,
) {
    match geometry::world_of(server, obj) {
        Some(w) => crate::world::broadcast(&w, obj, packet, include_self),
        None => {
            if include_self {
                if let Some(p) = obj.as_player() {
                    p.send_dyn(packet);
                }
            }
        }
    }
}

/// Broadcasts a combat packet that identifies two units.
fn broadcast_with_subject(
    server: &GameServer,
    anchor: &WorldObject,
    subject: Option<&WorldObject>,
    packet: &dyn ServerPacket,
    include_self: bool,
) {
    if let Some(world) = geometry::world_of(server, anchor) {
        crate::world::broadcast_with_subject(&world, anchor, subject, packet, include_self);
    } else if let Some(p) = anchor.as_player().filter(|_| include_self) {
        if !subject.is_some_and(|subject| crate::world::visibility::hidden_from(subject, p)) {
            p.send_dyn(packet);
        }
    }
}

/// `SendPacketToPlayers(units, packet)`: the packet goes to every player among `units`.
pub fn send_to_players(_server: &GameServer, units: &[WorldObject], packet: &dyn ServerPacket) {
    let mut out = crate::net::connection::Fanout::new(packet);
    for u in units {
        if let Some(p) = u.as_player() {
            out.send(&p.conn);
        }
    }
}

/// The part of `Character.Load()` / world entry that needs the buff behaviour: the buffs added
/// while loading are started (bonuses, modifier caches, timers), the cached stats are
/// recomputed with them, and `RestoreSavedHpMp` clamps to the exact `MaxHp` / `MaxMp`.
/// `CSMoveUnitPacket.RemoveEffects`: a moving velocity removes `RemoveOnMove` buffs
/// (called by `world::session::move_unit` before the position update).
pub fn on_move_request(server: &GameServer, unit: &PlayerRef, vel_x: i16, vel_y: i16, _vel_z: i16) {
    // Stationary water bobbing sends a non-zero VelZ every frame; only horizontal velocity
    // counts as moving (`CSMoveUnitPacket.RemoveEffects`).
    let moving = vel_x != 0 || vel_y != 0;
    if !moving {
        return;
    }
    let wraith = unit
        .data()
        .unit
        .skill_state
        .skill_task
        .as_ref()
        .and_then(|task| match task.kind {
            state::SkillTaskKind::EndChanneling { channel_doodad }
                if task.skill.id == skill::SUMMON_WRAITH =>
            {
                Some((task.skill.clone(), channel_doodad))
            }
            _ => None,
        });
    let obj = WorldObject::from(unit);
    buffs::trigger_remove_on(server, &obj, types::BuffRemoveOn::Move, 0);
    crate::systems::dispatch_buff_events(server, &obj);
    if let Some((cast, doodad)) = wraith {
        skill::stop(server, &cast, &obj, doodad);
    }
}

/// The tail of `Character.SetPosition` after a move: the underwater state, then, when the
/// position changed, `BuffRemoveOn.Move` and the party position update
/// (`TeamManager.UpdatePosition` when `InParty`); plus `DoFallDamage(FallVel)` when the client
/// reports a fall velocity.
pub fn on_moved(server: &GameServer, unit: &PlayerRef, old_pos: (f32, f32, f32), fall_vel: u16) {
    on_moved_observed(server, unit, old_pos, fall_vel, false);
}

pub fn on_moved_observed(
    server: &GameServer,
    unit: &PlayerRef,
    old_pos: (f32, f32, f32),
    fall_vel: u16,
    client_surface_movement: bool,
) {
    let obj = WorldObject::from(unit);
    let (moved, horizontally_moved) = {
        let t = unit.data().unit.transform;
        let dx = t.x - old_pos.0;
        let dy = t.y - old_pos.1;
        let dz = t.z - old_pos.2;
        // Ignore sub-10 cm settling jitter (float rounding / slope snap packets arriving slightly
        // after a high-ping player stops moving) so Meditate / Play Dead / music buffs stay intact.
        (dx * dx + dy * dy + dz * dz > 0.01, dx * dx + dy * dy > 0.01)
    };
    water::update_character_under_water_observed(server, unit, client_surface_movement);
    if moved {
        // A pure vertical delta is regular water bobbing; it must not strip Move-removed buffs.
        if horizontally_moved {
            buffs::trigger_remove_on(server, &obj, types::BuffRemoveOn::Move, 0);
            crate::systems::dispatch_buff_events(server, &obj);
        }
        crate::systems::social::session::on_moved(server, unit);
    }
    if fall_vel > 0 {
        combat::do_fall_damage(server, &obj, fall_vel);
    }
}

/// Track landing independently of fall damage: short jumps also trigger landing buffs.
pub fn on_actor_move(
    server: &GameServer,
    unit: &WorldObject,
    flags: crate::models::movement::MoveTypeActorFlags,
    fall_vel: u16,
) {
    use crate::models::movement::MoveTypeActorFlags as F;
    let airborne = flags.contains(F::JUMPING)
        || (!flags.contains(F::STANDING_ON_SOLID) && !flags.contains(F::STANDING_ON_OBJECT));
    let landed = unit
        .with_unit(|u| {
            let state = &mut u.unit_mut().skill_state;
            let landed = (state.airborne && !airborne) || fall_vel > 0;
            state.airborne = airborne;
            landed
        })
        .unwrap_or(false);
    if landed {
        on_landed(server, unit);
    }
}

pub(super) fn on_landed(server: &GameServer, unit: &WorldObject) {
    buffs::fire_unit_event(
        server,
        unit.obj_id(),
        types::BuffEventTriggerKind::Landing,
        0,
    );
    buffs::trigger_remove_on(server, unit, types::BuffRemoveOn::Land, 0);
}

pub fn on_character_loaded(server: &GameServer, player: &PlayerRef) {
    let obj = WorldObject::from(player);
    crate::systems::dispatch_buff_events(server, &obj);
    stats::update_gear_bonuses(server, player, None, None);
    stats::refresh_cached_stats(server, &obj);
    let mut c = player.data();
    c.unit.hp = c.saved_hp.min(c.unit.max_hp);
    c.unit.mp = c.saved_mp.min(c.unit.max_mp);
}

/// Registers this subsystem's C->S packets.
pub fn register(reg: &mut PacketRegistry) {
    use handlers::*;
    reg.register::<CSStartSkillPacket>(LEVEL_ENCRYPTED, cs::CSStartSkillPacket);
    reg.register::<CSStopCastingPacket>(LEVEL_ENCRYPTED, cs::CSStopCastingPacket);
    reg.register::<CSFireCastingSkillPacket>(LEVEL_ENCRYPTED, cs::CSFireCastingSkillPacket);
    reg.register::<CSRemoveBuffPacket>(LEVEL_ENCRYPTED, cs::CSRemoveBuffPacket);
    reg.register::<CSLearnSkillPacket>(LEVEL_ENCRYPTED, cs::CSLearnSkillPacket);
    reg.register::<CSLearnBuffPacket>(LEVEL_ENCRYPTED, cs::CSLearnBuffPacket);
    reg.register::<CSResetSkillsPacket>(LEVEL_ENCRYPTED, cs::CSResetSkillsPacket);
    reg.register::<CSSwapAbilityPacket>(LEVEL_ENCRYPTED, cs::CSSwapAbilityPacket);
    reg.register::<CSSkillControllerStatePacket>(LEVEL_ENCRYPTED, cs::CSSkillControllerStatePacket);
    reg.register::<CSCreateSkillControllerPacket>(
        LEVEL_ENCRYPTED,
        cs::CSCreateSkillControllerPacket,
    );
    reg.register::<CSSetForceAttackPacket>(LEVEL_ENCRYPTED, cs::CSSetForceAttackPacket);
    reg.register::<CSChangeTargetPacket>(LEVEL_ENCRYPTED, cs::CSChangeTargetPacket);
    reg.register::<resurrect::CSResurrectCharacterPacket>(
        LEVEL_ENCRYPTED,
        cs::CSResurrectCharacterPacket,
    );
    reg.register::<heir::CSHeirLevelUpPacket>(LEVEL_ENCRYPTED, cs::CSHeirLevelUpPacket);
    heir_skills::register(reg);
    bless_uthstin::register(reg);
    ability_sets::register(reg);
    reg.register::<CSSelectHighAbilityPacket>(LEVEL_ENCRYPTED, cs::CSSelectHighAbilityPacket);
}
