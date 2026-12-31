//! The NPC subsystem's implementations of the other subsystems' hooks:
//!
//! * [`NpcSkills`]: `skills::ext::NpcSkillHooks` (`Npc` attribute getters, `Npc.DoDie`, spawner
//!   respawn time, doodad skill hits / channel doodads / `SpawnDoodad`, portals, the NPC-owned
//!   effect templates);
//!
//! installed by [`install`] from `System::start`. The mate / slave / instance / AI parts of
//! `NpcSkillHooks` stay at their trait defaults (owned by the vehicles, instances and AI
//! subsystems).

use std::sync::Arc;

use crate::data::world_data::Portal;
use crate::models::npc::Npc;
use crate::models::transform::{PositionAndRotation, Transform};
use crate::server::GameServer;
use crate::systems::instances::encounters::hooks as encounter_hooks;
use crate::systems::instances::encounters::registry as encounters;
use crate::systems::skills::data::{EffectKind, EffectTemplate};
use crate::systems::skills::effects::special::movement::{add_distance_to_front_deg, deg_to_rad};
use crate::systems::skills::effects::EffectArgs;
use crate::systems::skills::ext::NpcSkillHooks;
use crate::systems::skills::geometry::{around_radius, instance_and_zone, world_pos, Target};
use crate::systems::skills::stats::StatKind;
use crate::systems::skills::types::{BuffRemoveOn, SkillCastTarget, SkillCaster, SkillObject};
use crate::world::{DoodadRef, NpcRef, PlayerRef, WorldInstance, WorldObject};

use super::doodad::interactions::world_interaction_type as wi;
use super::doodad::manager as doodads;
use super::doodad::tasks;

/// `BaseUnitType.Npc`.
const BASE_UNIT_TYPE_NPC: u32 = 1;

/// Permission of the current function that actually offers this recipe. The 1.2 client's
/// `sub_398A9480` checks both legacy CraftStart lists and CraftPack membership before sending
/// CSExecuteCraft; another function in the same phase (such as ParentInfo) grants no access.
pub fn doodad_craft_permission(
    server: &GameServer,
    doodad: &crate::world::DoodadRef,
    craft_id: u32,
) -> Option<u8> {
    use super::doodad::templates::FuncTemplate;
    let group = doodad.data().func_group_id;
    let data = &server.game_data.systems.npcs.doodad;
    let crafts = &server.game_data.systems.economy.craft;
    data.doodad_funcs(group).iter().find_map(|func| {
        let offers_craft = match data.func_template(func.func_id, &func.func_type)? {
            FuncTemplate::CraftPack(pack) => crafts
                .craft_pack_crafts
                .get(&pack.craft_pack_id)
                .is_some_and(|recipes| recipes.contains(&craft_id)),
            FuncTemplate::CraftStart(start) => data
                .phase_func_templates
                .get("DoodadFuncCraftStartCraft")
                .is_some_and(|recipes| {
                    recipes.values().any(|recipe| {
                        matches!(recipe, FuncTemplate::CraftStartCraft(r)
                            if r.doodad_func_craft_start_id == start.id && r.craft_id == craft_id)
                    })
                }),
            _ => false,
        };
        if !offers_craft {
            return None;
        }
        u8::try_from(func.perm_id).ok()
    })
}

/// Installs this subsystem's hook implementations into the other subsystems.
pub fn install(server: &GameServer) {
    install_economy(server);
    server.systems.skills.ext.npcs.install(Arc::new(NpcSkills));
}

/// `transform.CloneDetached()` of a world object: its world position / rotation, no parent.
pub fn detached_transform(world: &WorldInstance, obj: &WorldObject) -> Transform {
    let mut t = obj.transform();
    let pr = world.world_pos_rot(obj);
    t.parent_obj_id = 0;
    t.set_position(pr.x, pr.y, pr.z, pr.rot_x, pr.rot_y, pr.rot_z);
    t
}

/// The world instance and doodad handle of a doodad obj id.
fn doodad_by_obj_id(
    server: &GameServer,
    obj_id: u32,
) -> Option<(Arc<WorldInstance>, crate::world::DoodadRef)> {
    let obj = server.world.object(obj_id)?;
    let d = obj.as_doodad()?.clone();
    let world = server.world.world_of(&obj)?;
    Some((world, d))
}

/// `skills::ext::NpcSkillHooks` of the NPC subsystem.
pub struct NpcSkills;

impl NpcSkillHooks for NpcSkills {
    fn npc_attribute(&self, server: &GameServer, npc: &Npc, attr: StatKind) -> Option<f64> {
        use StatKind as S;
        // Only the getters `Npc` overrides; everything else is the `Unit` one.
        if !matches!(
            attr,
            S::Str
                | S::Dex
                | S::Sta
                | S::Int
                | S::Spi
                | S::Fai
                | S::MaxHp
                | S::HpRegen
                | S::PersistentHpRegen
                | S::MaxMp
                | S::MpRegen
                | S::PersistentMpRegen
                | S::LevelDps
                | S::Dps
                | S::DpsInc
                | S::OffhandDps
                | S::RangedDps
                | S::RangedDpsInc
                | S::MDps
                | S::MDpsInc
                | S::Armor
                | S::MagicResistance
        ) {
            return None;
        }
        let s = super::npc::stats::npc_stats(&server.game_data, npc)?;
        Some(match attr {
            S::Str => f64::from(s.str_),
            S::Dex => f64::from(s.dex),
            S::Sta => f64::from(s.sta),
            S::Int => f64::from(s.int),
            S::Spi => f64::from(s.spi),
            S::Fai => f64::from(s.fai),
            S::MaxHp => f64::from(s.max_hp),
            S::HpRegen => f64::from(s.hp_regen),
            S::PersistentHpRegen => f64::from(s.persistent_hp_regen),
            S::MaxMp => f64::from(s.max_mp),
            S::MpRegen => f64::from(s.mp_regen),
            S::PersistentMpRegen => f64::from(s.persistent_mp_regen),
            S::LevelDps => f64::from(s.level_dps),
            S::Dps => f64::from(s.dps),
            S::DpsInc => f64::from(s.dps_inc),
            S::OffhandDps => f64::from(s.offhand_dps),
            S::RangedDps => f64::from(s.ranged_dps),
            S::RangedDpsInc => f64::from(s.ranged_dps_inc),
            S::MDps => f64::from(s.mdps),
            S::MDpsInc => f64::from(s.mdps_inc),
            S::Armor => f64::from(s.armor),
            S::MagicResistance => f64::from(s.magic_resistance),
            _ => return None,
        })
    }

    fn npc_before_death(&self, server: &GameServer, npc: &NpcRef, killer: Option<&WorldObject>) {
        super::npc::death::before_death(server, npc, killer);
    }

    fn npc_after_death(&self, server: &GameServer, npc: &NpcRef, killer: Option<&WorldObject>) {
        super::npc::death::after_death(server, npc, killer);
    }

    fn on_unit_died(&self, server: &GameServer, unit: &WorldObject) {
        super::spawn_manager::despawn_creator_summons(server, unit);
    }

    fn npc_damage_received(
        &self,
        server: &GameServer,
        npc: &NpcRef,
        _attacker: &WorldObject,
        _amount: i32,
    ) {
        // Npc.OnDamageReceived: AddUnitAggro is done by the damage effect;
        // Ai.OnAggroTargetChanged (systems::ai)
        crate::systems::ai::hooks::on_damage_received(server, npc);
    }

    fn npc_no_aggro_target(&self, server: &GameServer, npc: &NpcRef) {
        crate::systems::ai::hooks::on_no_aggro_target(server, npc);
    }

    fn npc_aggro_removed(&self, server: &GameServer, _npc: &NpcRef, abuser: u32) {
        // `(this as Npc)?.CheckIfEmptyAggroToReturn(unit)` checks the *abuser*
        crate::systems::ai::hooks::check_abuser_empty_aggro(server, abuser);
    }

    fn npc_move_state(
        &self,
        _server: &GameServer,
        npc: &NpcRef,
    ) -> (
        crate::models::movement::GameStanceType,
        crate::models::movement::MoveTypeAlertness,
    ) {
        let n = npc.data();
        (n.current_game_stance, n.current_alertness)
    }

    fn npc_respawn_time(&self, server: &GameServer, npc: &NpcRef) -> i32 {
        server
            .systems
            .npcs
            .spawns
            .npc_spawner_of(npc.obj_id)
            .map_or(0, |s| s.respawn_time())
    }

    // npc_damage_received / npc_no_aggro_target / npc_aggro_removed: the NPC AI (later phase).

    fn npc_engage_combat_quest(&self, server: &GameServer, npc: &Npc) -> u32 {
        server
            .game_data
            .systems
            .npcs
            .npc
            .template(npc.unit.template_id)
            .map_or(0, |t| t.engage_combat_give_quest_id)
    }

    fn accepts_doodad_skill_hit(
        &self,
        server: &GameServer,
        doodad: &WorldObject,
        skill_id: u32,
    ) -> bool {
        let Some(doodad) = doodad.as_doodad() else {
            return false;
        };
        let phase = doodad.data().func_group_id;
        server
            .game_data
            .systems
            .npcs
            .doodad
            .accepts_skill_hit(phase, skill_id)
    }

    fn doodad_skill_hit(
        &self,
        server: &GameServer,
        doodad: &WorldObject,
        caster: &WorldObject,
        skill_id: u32,
    ) {
        let (Some(d), Some(world)) = (doodad.as_doodad(), server.world.world_of(doodad)) else {
            return;
        };
        doodads::on_skill_hit(server, &world, d, Some(caster), skill_id);
    }

    fn spawn_channel_doodad(
        &self,
        server: &GameServer,
        caster: &WorldObject,
        doodad_template_id: u32,
    ) -> Option<u32> {
        let world = server.world.world_of(caster)?;
        let doodad = doodads::create(server, &world, 0, doodad_template_id, Some(caster), true)?;
        let t = detached_transform(&world, caster);
        doodad.data().transform = t;
        doodads::init_doodad(server, &world, &doodad);
        doodads::spawn(server, &world, &doodad);
        Some(doodad.obj_id)
    }

    fn delete_doodad(&self, server: &GameServer, obj_id: u32) {
        if let Some((world, d)) = doodad_by_obj_id(server, obj_id) {
            doodads::delete(server, &world, &d);
        }
    }

    /// `Interaction` (10): the 1.2 `special_effects` rows carry a `WorldInteractionType`
    /// in `value1` (row 11030: 19 `Use`, 36: 10 `DigTerrain`, 215: 29 `SummonBeanstalk`)
    /// and an optional doodad argument in `value2` (row 215: 149). The authored interaction
    /// classes are the same ones `InteractionEffect` runs, so this is its special-effect twin.
    fn apply_special_effect(
        &self,
        server: &GameServer,
        special_type: i32,
        args: &EffectArgs<'_>,
        values: [i32; 4],
    ) -> bool {
        match special_type {
            10 => {
                interaction_effect(server, values[0], values[1].max(0) as u32, args);
                true
            }
            // `DestroyAndSpawnSlave` (72): row 8224 is the only row, on skill 19165 ("destroy
            // the isolated ship and make a new one appear", slave template 125's mount skill).
            72 => {
                crate::systems::vehicles::slaves::destroy_and_spawn(server, args);
                true
            }
            _ => false,
        }
    }

    fn apply_effect(
        &self,
        server: &GameServer,
        kind: EffectKind,
        template: &EffectTemplate,
        args: &EffectArgs<'_>,
    ) -> bool {
        use EffectTemplate as T;
        // Slave `SpawnEffect`, `RepairSlaveEffect`, ... (vehicles subsystem).
        if crate::systems::vehicles::effects::apply_effect(server, kind, template, args) {
            return true;
        }
        match template {
            T::Interaction {
                world_interaction,
                doodad_id,
                ..
            } => {
                interaction_effect(server, *world_interaction, *doodad_id, args);
                true
            }
            T::Spawn(e) => {
                spawn_effect(server, e, args);
                true
            }
            T::NpcSpawnerSpawn(e) => {
                npc_spawner_spawn_effect(server, e, args);
                true
            }
            T::NpcSpawnerDespawn { spawner_id, .. } => {
                if *spawner_id != 0 {
                    if let Some(world) = args.caster.as_ref().and_then(|c| server.world.world_of(c))
                    {
                        if let Some(manager) = server.systems.npcs.spawns.get(world.id) {
                            manager.despawn_npc_event_spawners(server, *spawner_id);
                        }
                    }
                }
                true
            }
            T::KillNpcWithoutCorpse(e) => {
                kill_npc_without_corpse(server, e, args);
                true
            }
            T::NpcControl(e) => {
                npc_control(server, e, args);
                true
            }
            T::SpawnGimmick(e) => {
                spawn_gimmick_effect(server, e, args);
                true
            }
            T::OpenPortal { id, distance, .. } => {
                open_portal_effect(server, *id, *distance, args);
                true
            }
            T::ScopedF {
                range, doodad_id, ..
            } => {
                scoped_f_effect(server, *range, *doodad_id, args);
                true
            }
            T::MoveToRezPoint { .. } => {
                // The C# body only traces.
                tracing::trace!("MoveToRezPointEffect");
                true
            }
            T::SpawnFish {
                range, doodad_id, ..
            } => {
                spawn_fish_effect(server, args, *range, *doodad_id);
                true
            }
            // PutDownBackpack (items + housing) is not handled here.
            _ => false,
        }
    }

    fn spawn_doodad(
        &self,
        server: &GameServer,
        caster: &WorldObject,
        template_id: u32,
        zone_id: u32,
        pos: PositionAndRotation,
        delay_ms: i32,
        source_skill_id: u32,
    ) -> Option<DoodadRef> {
        let world = server.world.world_of(caster)?;
        let Some(doodad) = doodads::create(server, &world, 0, template_id, Some(caster), true)
        else {
            tracing::error!("SpawnDoodad: doodad template {template_id} does not exist");
            return None;
        };
        // `GeoData.GetHeight(doodad.Transform.World.Position)` (the caster-based position).
        let base = detached_transform(&world, caster);
        let z = crate::systems::ai::collision::ground_height_or(
            server,
            world.id,
            base.x,
            base.y,
            base.z,
            || super::heightmap::get_height(server, zone_id, base.x, base.y, base.z),
        );
        {
            let mut d = doodad.data();
            d.transform = base;
            d.transform.zone_id = zone_id;
            d.transform
                .set_position(pos.x, pos.y, z, pos.rot_x, pos.rot_y, pos.rot_z);
            d.source_skill_id = source_skill_id;
        }
        if delay_ms > 0 {
            // `SpawnDoodad.cs`: `doodad.InitDoodad(); if (delay > 0) Thread.Sleep(delay);
            // doodad.Spawn();`. The init and the spawn run together once the delay is over (the
            // start phase, e.g. a clout, begins with the visible summon). `InitDoodad()` hands
            // the phase `ParentWorld.GetUnit(OwnerObjId)`: that unit is taken here, at the cast,
            // so a caster who leaves during the delay still owns the clout.
            let owner_obj_id = doodad.data().owner_obj_id;
            let owner = world.unit(owner_obj_id);
            tasks::schedule_spawn(
                server,
                &doodad,
                owner.as_ref(),
                std::time::Duration::from_millis(delay_ms as u64),
            );
        } else {
            doodads::init_doodad(server, &world, &doodad);
            doodads::spawn(server, &world, &doodad);
        }
        Some(doodad)
    }

    fn npc_pet_item_id(&self, server: &GameServer, npc: &NpcRef) -> u32 {
        let template_id = npc.data().unit.template_id;
        server
            .game_data
            .systems
            .npcs
            .npc
            .template(template_id)
            .map_or(0, |t| t.pet_item_id)
    }

    fn despawn_npc(&self, server: &GameServer, npc: &NpcRef) {
        // `Npc.DoDespawn(npc)` -> `Spawner.DoDespawn(npc)` (C#: NRE without a spawner).
        match server.systems.npcs.spawns.npc_spawner_of(npc.obj_id) {
            Some(s) => s.do_despawn(server, npc),
            None => tracing::error!(
                "DoDespawn: NPC {} has no spawner (NullReferenceException)",
                npc.obj_id
            ),
        }
    }

    fn npc_non_pushable_by_actor(&self, server: &GameServer, npc: &NpcRef) -> bool {
        let template_id = npc.data().unit.template_id;
        server
            .game_data
            .systems
            .npcs
            .npc
            .template(template_id)
            .is_some_and(|t| t.non_pushable_by_actor)
    }

    // npc_move_state: the NPC AI / movement simulation keeps the stance (later phase).
    // ---- mates / slaves: systems::vehicles ----

    fn unmount_active_mates(&self, server: &GameServer, player: &PlayerRef) {
        crate::systems::vehicles::mates::unmount_active_mates_on_blink(server, player);
    }

    fn spawn_mount(
        &self,
        server: &GameServer,
        player: &PlayerRef,
        skill_item: &crate::systems::skills::types::SkillCaster,
    ) {
        if let crate::systems::skills::types::SkillCaster::Item { item_id, .. } = skill_item {
            crate::systems::vehicles::mates::spawn_mount(server, player, *item_id);
        }
    }

    fn mate_is_max_level(&self, server: &GameServer, mate: &crate::world::MateRef) -> bool {
        crate::systems::vehicles::mates::is_max_level(server, &mate.data())
    }

    fn mate_add_exp(&self, server: &GameServer, mate: &crate::world::MateRef, exp: i32) {
        crate::systems::vehicles::mates::add_exp(server, mate, exp);
    }

    fn bind_slave(
        &self,
        server: &GameServer,
        player: &PlayerRef,
        slave_obj_id: u32,
        attach_point: i32,
    ) {
        use crate::systems::vehicles::slaves;
        slaves::bind_slave(
            server,
            player,
            slave_obj_id,
            attach_point as u8,
            slaves::attach_reason::NEW_MASTER,
            Some(slaves::passenger_reach(player)),
        );
    }

    fn spawn_slave(
        &self,
        server: &GameServer,
        player: &PlayerRef,
        skill_item: &crate::systems::skills::types::SkillCaster,
        placement: Option<crate::systems::skills::ext::SummonPlacement>,
        max_range: f32,
        client_spawn: Option<bool>,
    ) {
        crate::systems::vehicles::slaves::create_from_skill(
            server,
            player,
            skill_item,
            placement,
            max_range,
            client_spawn,
        );
    }

    fn riders_escape(
        &self,
        server: &GameServer,
        player: &PlayerRef,
        target: &crate::systems::skills::types::SkillCastTarget,
    ) {
        crate::systems::vehicles::slaves::riders_escape(server, player, target);
    }

    fn character_slave(&self, server: &GameServer, player: &PlayerRef) -> Option<WorldObject> {
        crate::systems::vehicles::slaves::character_slave(server, player)
    }

    fn world_gate(&self, server: &GameServer, id: u32) -> Option<Portal> {
        super::portal::world_gates_by_id(server, id).cloned()
    }

    fn closest_return_portal(&self, server: &GameServer, player: &PlayerRef) -> Option<Portal> {
        Some(super::portal::closest_return_portal(server, player))
    }

    fn add_private_portal(
        &self,
        server: &GameServer,
        player: &PlayerRef,
        x: f32,
        y: f32,
        z: f32,
        z_rot: f32,
        zone_id: u32,
        name: &str,
    ) {
        super::portal::add_private_portal(server, player, x, y, z, z_rot, zone_id, name);
    }

    #[allow(clippy::too_many_arguments)]
    fn add_private_portal_with_id(
        &self,
        server: &GameServer,
        player: &PlayerRef,
        id: u32,
        x: f32,
        y: f32,
        z: f32,
        z_rot: f32,
        zone_id: u32,
        name: &str,
    ) {
        super::portal::add_private_portal_with_id(
            server, player, id, x, y, z, z_rot, zone_id, name,
        );
    }

    fn rename_private_portal(&self, server: &GameServer, player: &PlayerRef, id: u32, name: &str) {
        super::portal::change_private_portal_name(server, player, id, name);
    }

    // main_world_position / leave_instance: the trait defaults are the instances subsystem's.
}

/// `InteractionEffect.Apply`.
pub(crate) fn interaction_effect(
    server: &GameServer,
    world_interaction: i32,
    doodad_id: u32,
    args: &EffectArgs<'_>,
) {
    tracing::debug!("InteractionEffect, {world_interaction}");
    let Some(caster) = &args.caster else {
        return;
    };
    // Doodad use (gathering, looting a doodad, the mailbox, ...) is a skill Interaction effect,
    // not CSStartInteraction; the client's interaction gate (FUN_393b3d50) refuses it while
    // gliding. Answer 334 through the shared check.
    if crate::systems::skills::glider::refuse_interaction(server, caster) {
        return;
    }
    let wi_type = world_interaction as u32;
    if super::doodad::interactions::interaction_class(wi_type).is_none() {
        tracing::error!("InteractionEffect, Unknown world interaction: {world_interaction}");
        return;
    }
    crate::systems::skills::buffs::trigger_remove_on(server, caster, BuffRemoveOn::Interaction, 0);
    crate::systems::dispatch_buff_events(server, caster);
    if wi_type == super::doodad::interactions::world_interaction_type::SUMMON_DOODAD
        && doodad_id == super::doodad::interactions::TREANT_TREE
        && matches!(
            args.cast,
            crate::systems::skills::types::CastAction::Plot {
                plot_id: 393,
                event_id: 3252,
                skill_id: super::doodad::interactions::TREANT_PLANT_TREE,
                ..
            }
        )
        && args
            .source
            .skill()
            .is_some_and(|skill| skill.id == super::doodad::interactions::TREANT_PLANT_TREE)
        && caster
            .as_npc()
            .is_some_and(|npc| matches!(npc.data().unit.template_id, 2522 | 5983))
    {
        super::doodad::interactions::summon_treant_tree(server, caster, &args.target);
        return;
    }
    if let (
        super::doodad::interactions::world_interaction_type::SUMMON_DOODAD,
        super::viboros::ICE_TRAP,
        crate::systems::skills::types::CastAction::Plot {
            plot_id: 755,
            event_id: 6173,
            skill_id: 21241,
            ..
        },
        Target::Pos(center),
    ) = (wi_type, doodad_id, args.cast, &args.target)
    {
        if args.source.skill().is_some_and(|skill| skill.id == 21241) {
            super::viboros::spawn_ice_trap(server, caster, center);
            return;
        }
    }
    if doodad_id == super::twisted_gate::PORTAL_DOODAD {
        if let (Some(skill), Some(boss)) = (args.source.skill(), caster.as_npc()) {
            if skill.id == super::twisted_gate::PORTAL_SKILL
                && boss.data().unit.template_id == super::twisted_gate::BOSS
            {
                if matches!(
                    args.cast,
                    crate::systems::skills::types::CastAction::Plot { .. }
                ) {
                    super::twisted_gate::spawn_portal(server, caster, boss, &args.target, skill);
                }
                return;
            }
        }
    }
    let target = match &args.target {
        Target::Obj(o) => Some(o.clone()),
        Target::Pos(_) => None,
    };
    let doodad = target.as_ref().and_then(WorldObject::as_doodad);
    let phase_before = doodad.map_or(0, |doodad| doodad.data().func_group_id);
    if let Some(skill) = args.source.skill() {
        // `MagicalEnchant` reads the `SkillItem` caster (the lunastone) and the
        // `SkillCastItemTarget` (the item to enchant); the other classes ignore them.
        let casts = super::doodad::interactions::InteractionCasts {
            caster_item_template_id: match args.caster_caster {
                SkillCaster::Item {
                    item_template_id, ..
                } => Some(item_template_id),
                _ => None,
            },
            target_item_id: match args.target_caster {
                SkillCastTarget::Item { id, .. } => Some(id),
                _ => None,
            },
        };
        match &target {
            Some(t) => {
                // End the player's interaction skill before `DoodadFuncExitIndun` loads the
                // destination world so `SCSkillEndedPacket` precedes `SCLoadInstancePacket` (`#94`/`#95`).
                if caster.as_player().is_some() {
                    if let (Some(doodad), Some(skill_ref)) =
                        (t.as_doodad(), args.source.skill.as_ref())
                    {
                        let func_group_id = doodad.data().func_group_id;
                        let dd = &server.game_data.systems.npcs.doodad;
                        let is_exit_indun = dd.funcs_for_group(func_group_id).iter().any(|f| {
                            f.func_type == "DoodadFuncExitIndun" && f.skill_id == skill.template.id
                        });
                        if is_exit_indun {
                            crate::systems::skills::skill::end_skill(server, skill_ref, caster);
                        }
                    }
                }
                super::doodad::interactions::execute_interaction_with(
                    server,
                    wi_type,
                    caster,
                    Some(t),
                    skill.template.id,
                    doodad_id,
                    None,
                    casts,
                );
            }
            None => match (wi_type, &args.target) {
                (wi::SUMMON_DOODAD, Target::Pos(p)) => {
                    super::doodad::interactions::summon_doodad_at_with_skill(
                        server,
                        caster,
                        p,
                        doodad_id,
                        skill.template.id,
                    );
                }
                // The C# passes the cast details whatever the target resolved to.
                (wi::MAGICAL_ENCHANT, _) => {
                    super::doodad::interactions::execute_interaction_with(
                        server,
                        wi_type,
                        caster,
                        None,
                        skill.template.id,
                        doodad_id,
                        None,
                        casts,
                    );
                }
                _ => {}
            },
        }
    }
    let Some(character) = caster.as_player() else {
        return;
    };
    if character.data().skill_char.skill_cancelled {
        return;
    }
    let (template_id, phase) = doodad.map_or((0, 0), |doodad| {
        let d = doodad.data();
        let entered_phase = if d.func_group_id != phase_before {
            d.func_group_id
        } else {
            0
        };
        (d.template_id, entered_phase)
    });
    crate::systems::quests::events::on_world_interaction(
        server,
        character,
        character,
        template_id,
        world_interaction,
        phase,
    );
    if template_id == 4614 && args.source.skill().is_some_and(|skill| skill.id == 19103) {
        crate::systems::quests::events::credit_white_arden_statue(server, character);
    }
}

/// `SpawnEffect.Apply` (the NPC owner type; slaves are the vehicles subsystem's).
fn spawn_effect(
    server: &GameServer,
    e: &crate::systems::skills::data::effects::SpawnEffect,
    args: &EffectArgs<'_>,
) {
    tracing::trace!(
        "SpawnEffect: OwnerTypeId={}, SubType={}, UseSummonerFaction={}, LifeTime={}",
        e.owner_type_id,
        e.sub_type,
        e.use_summoner_faction,
        e.life_time
    );
    if e.owner_type_id != BASE_UNIT_TYPE_NPC {
        if e.owner_type_id == 2 {
            tracing::debug!("SpawnEffect: slave {} (vehicles subsystem)", e.sub_type);
        }
        return;
    }
    let Some(caster) = &args.caster else {
        return;
    };
    let _summon_lock = server.systems.npcs.spawns.spawn_lock();
    let Some(world) = server.world.world_of(caster) else {
        return;
    };
    let viboros_egg = if e.id == super::viboros::HATCH_EFFECT
        && e.sub_type == super::viboros::HATCHLING
        && world.template.name
            == crate::systems::instances::encounters::howling_abyss::GREATER_WORLD
        && args
            .source
            .skill()
            .is_some_and(|skill| skill.id == super::viboros::HATCH_SKILL)
    {
        caster
            .as_npc()
            .filter(|egg| egg.data().unit.template_id == super::viboros::EGG)
    } else {
        None
    };
    if viboros_egg.is_some_and(|egg| !super::viboros::can_hatch(server, &world, egg)) {
        return;
    }
    // `#125`: a despawned NPC or cancelled Tower Defense controller must not leak late summons.
    if let Some(npc) = caster.as_npc() {
        if world
            .npc(npc.obj_id)
            .is_none_or(|live| !std::sync::Arc::ptr_eq(&live, npc))
            || crate::systems::instances::tower_def::is_npc_cancelled(npc)
        {
            return;
        }
    }
    let dragon_summon =
        super::red_dragon::is_ground_summon(e.sub_type) && super::red_dragon::is_boss(caster);
    let nazar_summon = super::nazar::is_summon_template(e.sub_type)
        && args
            .source
            .skill()
            .is_some_and(|skill| skill.id == super::nazar::SUMMON_SKILL)
        && caster
            .as_npc()
            .is_some_and(|npc| npc.data().unit.template_id == super::nazar::BOSS);
    if (dragon_summon || nazar_summon)
        && caster.as_npc().is_some_and(|n| !n.data().unit.is_in_battle)
    {
        return;
    }
    if e.id == super::twisted_gate::MISTFIEND_EFFECT && e.sub_type == super::twisted_gate::MISTFIEND
    {
        if let (Some(boss), Some(skill)) = (caster.as_npc(), args.source.skill()) {
            if boss.data().unit.template_id == super::twisted_gate::BOSS
                && skill.id == super::twisted_gate::PORTAL_SKILL
            {
                super::twisted_gate::spawn_mistfiend(
                    server,
                    &world,
                    caster,
                    boss,
                    skill,
                    e.life_time,
                );
                return;
            }
        }
    }
    let godfrey = args
        .source
        .skill()
        .filter(|skill| matches!(skill.id, 21158 | 21159))
        .filter(|_| {
            e.sub_type == crate::systems::instances::encounters::howling_abyss::FROZEN_MARAUDER
                && world.template.name
                    == crate::systems::instances::encounters::howling_abyss::GREATER_WORLD
        })
        .and_then(|skill| caster.as_npc().map(|boss| (skill, boss)))
        .filter(|(_, boss)| {
            boss.data().unit.template_id
                == crate::systems::instances::encounters::howling_abyss::GODFREY_BOSS
        });
    if let Some((skill, boss)) = godfrey {
        let full =
            crate::systems::instances::encounters::howling_abyss::marauder_slots(&world, boss)
                .iter()
                .all(|&id| id != 0);
        if !skill.mark_cast_effect_once(e.id) || full {
            return;
        }
    }
    // A plot "Location" target is a position unit: the NPC appears there (the C# spawner reads
    // the target's transform). Stand-ins of the caster were used before, which put a
    // projectile-style summon (the rift summoners) on top of the summoner instead of at its
    // landing point.
    let (target, target_pos) = match &args.target {
        Target::Obj(o) => (o.clone(), None),
        Target::Pos(p) => (caster.clone(), Some(*p)),
    };
    let manager = server.systems.npcs.spawns.get_or_create(&world);
    let spawner = match &target_pos {
        None => manager.get_npc_spawner_at(server, e.sub_type, &target),
        Some(p) => manager.get_npc_spawner_at_pos(
            server,
            e.sub_type,
            p.instance_id,
            p.zone_id,
            &ground_level_for(server, e.sub_type, p),
        ),
    };
    let Some(spawner) = spawner else {
        tracing::info!("SpawnEffect: SubType={} not found in spawners.", e.sub_type);
        return;
    };
    // dir id 1 = relative to target/spawner, 2 = relative to caster.
    let rel = |id: u32| match id {
        1 => Some(match &target_pos {
            Some(p) => ground_level_for(server, e.sub_type, p),
            None => world.world_pos_rot(&target),
        }),
        2 => Some(world.world_pos_rot(caster)),
        _ => None,
    };
    let (Some(p), Some(o)) = (rel(e.pos_dir_id), rel(e.ori_dir_id)) else {
        tracing::warn!(
            "SpawnEffect: Unhandled PosDirId {} or OriDirId {}",
            e.pos_dir_id,
            e.ori_dir_id
        );
        return;
    };
    let (angle, distance) = e.roll_placement();
    let (xx, yy) = add_distance_to_front_deg(distance, p.x, p.y, angle);
    let mut position = spawner.position();
    position.x = xx;
    position.y = yy;
    position.z = if dragon_summon {
        let Some(z) = super::red_dragon::surface_height(server, &world, xx, yy, p.z) else {
            return;
        };
        z
    } else {
        p.z
    };
    position.yaw = o.rot_z + deg_to_rad(e.ori_angle);
    spawner.set_position(position);
    spawner.set_respawn_time(0); // don't respawn
    let params = super::npc::spawner::SpawnEffectParams {
        use_summoner_faction: e.use_summoner_faction,
        use_summoner_aggro_target: e.use_summoner_aggro_target,
        nazar_summon,
        despawn_on_creator_death: !nazar_summon && !dragon_summon && e.despawn_on_creator_death,
        life_time: e.life_time,
    };
    spawner.do_spawn_effect(server, spawner.id, &params, Some(caster), Some(&target));
    if let Some(egg) = viboros_egg {
        if spawner.spawned_npcs().values().any(|list| !list.is_empty()) {
            egg.data().viboros_egg_hatched = true;
        }
    }
    if dragon_summon {
        for npc in spawner.spawned_npcs().into_values().flatten() {
            npc.data().summoner_obj_id = caster.obj_id();
        }
    }
    if let Some((_, boss)) = godfrey {
        let mut slots =
            crate::systems::instances::encounters::howling_abyss::marauder_slots(&world, boss);
        for npc in spawner.spawned_npcs().into_values().flatten() {
            if let Some(slot) = slots.iter_mut().find(|id| **id == 0) {
                npc.data().summoner_obj_id = boss.obj_id;
                *slot = npc.obj_id;
            }
        }
        boss.data().godfrey_marauders = Some(Box::new(slots));
    }
    // A hatchling inherits the encounter target before it reaches its idle
    // self-despawn skill. The egg vanishes immediately after this effect.
    // Calleil's lightning elementals (21116-21118, 20106-20108) have the same idle
    // KillNpcWithoutCorpse skill (21114, 20111). Their summon is cast by the boss itself.
    let encounter_boss = encounters::summon_boss(e.sub_type);
    if let Some(boss_id) = encounter_boss {
        let boss_target = world.around(caster, |unit| {
            unit.as_npc()
                .is_some_and(|n| n.data().unit.template_id == boss_id)
                .then(|| npc_aggro_target(server, &world, unit))
                .flatten()
        });
        if let Some(victim) =
            npc_aggro_target(server, &world, caster).or_else(|| boss_target.into_iter().next())
        {
            for summoned in spawner.spawned_npcs().into_values().flatten() {
                crate::systems::ai::hooks::engage(server, &summoned, &victim);
            }
        }
    }
}

/// The position a summon at a plot location appears at: the location itself for a flying or
/// swimming template, else the ground below it (the plots of the rift summoners place their
/// location 500 m above the landing point of a falling projectile).
fn ground_level_for(
    server: &GameServer,
    template_id: u32,
    p: &crate::systems::skills::geometry::PosUnit,
) -> PositionAndRotation {
    let mut pos = p.pos;
    let npcs = &server.game_data.systems.npcs.npc;
    let flyer = npcs
        .template(template_id)
        .is_some_and(|t| npcs.is_fly_or_swim(t.model_id));
    if !flyer {
        pos.z = crate::systems::ai::collision::ground_height_or(
            server,
            p.instance_id,
            pos.x,
            pos.y,
            pos.z,
            || crate::systems::npcs::heightmap::get_height(server, p.zone_id, pos.x, pos.y, pos.z),
        );
    }
    pos
}

/// `SpawnFishEffect.Apply`: choose the nearest active visible fish school to the bobber
/// honoring `range` (mm) and `doodad_id`, enforce at most one live hooked fish per angler,
/// spawn it with `respawn_time: 0`, and immediately transition it out of `Spawning` into combat.
fn spawn_fish_effect(server: &GameServer, args: &EffectArgs<'_>, range: u32, doodad_id: u32) {
    use crate::systems::ai::framework::{AiKind, BehaviorKind};
    use crate::systems::economy::fishing;

    let Some(caster) = &args.caster else {
        return;
    };
    let Some(player) = caster.as_player() else {
        return;
    };
    if let Some(skill) = args.source.skill.as_ref() {
        if skill.cancelled() {
            return;
        }
    }
    fishing::release_stale_hook(server, player);
    let serial = server.systems.npcs.spawns.spawn_lock();
    let Some(world) = server.world.world_of(caster) else {
        return;
    };
    if instance_and_zone(&args.target).0 != world.id {
        return;
    }
    let fish_spawner_id = get_fish_spawner_id(server, &args.target, range, doodad_id);
    if fish_spawner_id == 0 {
        let name = player.data().unit.name.clone();
        tracing::debug!("Fish Spawner ID not found for player {name}.");
        return;
    }
    let template = server
        .game_data
        .systems
        .npcs
        .npc_spawners
        .get_npc_spawner_template(fish_spawner_id);
    let Some(template) = template.filter(|t| !t.npcs.is_empty()) else {
        tracing::warn!("No NPC templates available for fish spawner {fish_spawner_id}.");
        return;
    };
    let reserved_cast = if let Some(skill) = args.source.skill.as_ref() {
        let Some(cast_id) = fishing::reserve_fishing_hook(player, skill) else {
            return;
        };
        Some((skill, cast_id))
    } else if fishing::has_live_hook(player) {
        return;
    } else {
        None
    };
    // Weighted random fish selection
    let entry = if template.npcs.len() == 1 {
        &template.npcs[0]
    } else {
        select_weighted_fish(&template.npcs, rand::random::<f64>())
    };
    tracing::debug!(
        "Selected fish template {} from spawner {fish_spawner_id}",
        entry.member_id
    );
    // Temporary spawner at the bobber (`target.Transform.Clone().CloneAsSpawnPosition()`).
    let bobber = world_pos(server, &args.target);
    let grid_zone = world.template.zone_id_at(bobber.x, bobber.y);
    let position = crate::data::world_templates::WorldSpawnPosition {
        world_id: world.template.id,
        zone_id: if grid_zone != 0 {
            grid_zone
        } else {
            instance_and_zone(&args.target).1
        },
        x: bobber.x,
        y: bobber.y,
        z: bobber.z,
        roll: bobber.rot_x,
        pitch: bobber.rot_y,
        yaw: bobber.rot_z,
    };
    let temp_spawner = Arc::new(super::npc::spawner::NpcSpawner::new(
        super::npc::spawner::NpcSpawnerInit {
            id: 0,
            spawner_id: fish_spawner_id,
            unit_id: entry.member_id,
            follow_path: String::new(),
            follow_npc: 0,
            respawn_time: 0,
            despawn_time: 20,
            special_link: String::new(),
            count: 1,
            npc_spawner_ids: Vec::new(),
            parent_world: Some(world.id),
            template: Some(template.clone()),
            spawnable_npcs: Vec::new(),
        },
        super::npc::spawner::NpcSpawnerShared::new(position),
    ));
    let (player_id, player_name) = {
        let c = player.data();
        (c.id, c.unit.name.clone())
    };
    let spawned = match super::npc::spawner::spawn_member(server, entry, &temp_spawner, player_id) {
        Ok(Some(v)) if !v.is_empty() => v,
        Ok(_) => {
            if let Some((_, cast_id)) = reserved_cast {
                fishing::release_fishing_reservation(player, cast_id);
            }
            tracing::warn!(
                "npcTemplate.Spawn returned no fish for template {}",
                entry.member_id
            );
            return;
        }
        Err(e) => {
            if let Some((_, cast_id)) = reserved_cast {
                fishing::release_fishing_reservation(player, cast_id);
            }
            tracing::error!("Error spawning fish from template {}: {e}", entry.member_id);
            return;
        }
    };
    // Register so that Despawn() -> RemoveNpcFromSpawnedList doesn't log a false warning
    temp_spawner.try_add_spawned(fish_spawner_id, spawned.clone());
    if let Some((skill, cast_id)) = reserved_cast {
        let registered =
            fishing::register_reserved_hook(server, player, &spawned[0], skill, cast_id);
        fishing::release_fishing_reservation(player, cast_id);
        if !registered {
            drop(serial);
            for npc in spawned {
                temp_spawner.despawn(server, &npc);
            }
            return;
        }
    }
    let fish = WorldObject::from(&spawned[0]);
    // Aggro & targeting
    spawned[0].data().unit.current_target = player.obj_id;
    crate::systems::skills::combat::add_unit_aggro(
        server,
        &fish,
        crate::systems::skills::state::AggroKind::Damage,
        caster,
        10_000,
    );
    player.data().unit.current_target = fish.obj_id();
    crate::systems::skills::broadcast(
        server,
        caster,
        &crate::packets::world_objects::SCTargetChangedPacket {
            obj_id: player.obj_id,
            target_obj_id: fish.obj_id(),
        },
        true,
    );
    let hooked = spawned[0].clone();
    let angler = player.clone();
    drop(serial);
    crate::systems::ai::manager::post(server, hooked.obj_id, move |ctx| {
        if ctx.ai.kind != AiKind::AlmightyNpc
            || !Arc::ptr_eq(&ctx.npc, &hooked)
            || !fishing::owns_hooked_fish(ctx.server, &angler, &hooked)
        {
            return;
        }
        let has_aggro = hooked
            .data()
            .unit
            .skill_state
            .aggro_table
            .get(&angler.obj_id)
            .is_some_and(|aggro| aggro.total() > 0);
        if !has_aggro {
            return;
        }
        // Spawning has no aggro transition. Start the hooked fish's combat before the idle scan.
        if ctx.ai.current_behavior() == Some(BehaviorKind::Spawning) {
            ctx.go_to_combat();
        } else {
            ctx.on_aggro_target_changed();
        }
    });
    tracing::debug!(
        "Successfully spawned fish {} (owner {player_id}) at bobber for {player_name}",
        entry.member_id
    );
}

/// `SpawnFishEffect.SelectWeightedRandom(npcs)` with `roll01 = Random.Shared.NextDouble()`.
fn select_weighted_fish(
    npcs: &[super::npc::spawner_data::NpcSpawnerNpc],
    roll01: f64,
) -> &super::npc::spawner_data::NpcSpawnerNpc {
    let total_weight: f32 = npcs.iter().map(|n| n.weight).sum();
    if total_weight <= 0.0 {
        return &npcs[0];
    }
    let roll = roll01 * f64::from(total_weight);
    let mut current = 0.0f64;
    for entry in npcs {
        current += f64::from(entry.weight);
        if roll < current {
            return entry;
        }
    }
    &npcs[0]
}

/// `SpawnFishEffect.SelectSchool`: closest eligible active fish school to the bobber in XY.
fn get_fish_spawner_id(server: &GameServer, bobber: &Target, range: u32, doodad_id: u32) -> u32 {
    if range == 0 {
        return 0;
    }
    let radius = range as f32 / 1000.0;
    let pos = world_pos(server, bobber);
    let data = &server.game_data.systems.npcs.doodad;
    around_radius(server, bobber, radius.next_up(), false)
        .into_iter()
        .filter_map(|object| {
            let doodad = object.as_doodad()?;
            if !doodad.is_visible() {
                return None;
            }
            let (template_id, func_group_id) = {
                let d = doodad.data();
                (d.template_id, d.func_group_id)
            };
            if (doodad_id != 0 && doodad_id != template_id)
                || data.template(template_id).map(|t| t.group_id) != Some(FISH_SCHOOL_DOODAD_GROUP)
            {
                return None;
            }
            let school_id = doodad.obj_id;
            let school = world_pos(server, &Target::Obj(object));
            let dx = school.x - pos.x;
            let dy = school.y - pos.y;
            let distance = dx * dx + dy * dy;
            if !distance.is_finite() || distance > radius * radius {
                return None;
            }
            data.phase_funcs(func_group_id).iter().find_map(|func| {
                let super::doodad::templates::FuncTemplate::FishSchool(fish) =
                    data.phase_func_template(func.func_id, &func.func_type)?
                else {
                    return None;
                };
                Some((distance, school_id, fish.npc_spawner_id))
            })
        })
        .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)))
        .map_or(0, |(_, _, spawner_id)| spawner_id)
}

/// The `DoodadGroups` id of fish school doodads (`GetFishSpawnerId`).
const FISH_SCHOOL_DOODAD_GROUP: u32 = 65;

/// `NpcSpawnerSpawnEffect.Apply`.
fn npc_spawner_spawn_effect(
    server: &GameServer,
    e: &crate::systems::skills::data::effects::NpcSpawnerSpawnEffect,
    args: &EffectArgs<'_>,
) {
    let _items = server.systems.economy.operation_scope();
    let _serial = server.systems.npcs.spawns.spawn_lock();
    tracing::info!(
        "NpcSpawnerSpawnEffect: SpawnerId={}, LifeTime={}, UseSummonerAggroTarget={}, ActivationState={}",
        e.spawner_id,
        e.life_time,
        e.use_summoner_aggro_target,
        e.activation_state
    );
    let Some(caster) = &args.caster else {
        return;
    };
    let Some(world) = server.world.world_of(caster) else {
        return;
    };
    // `#125`: a despawned NPC or cancelled Tower Defense controller must not leak late summons.
    if let Some(npc) = caster.as_npc() {
        if world
            .npc(npc.obj_id)
            .is_none_or(|live| !std::sync::Arc::ptr_eq(&live, npc))
            || crate::systems::instances::tower_def::is_npc_cancelled(npc)
        {
            return;
        }
    }
    if e.spawner_id == super::red_dragon::EVENT_SPAWNER {
        let valid_egg = args
            .source
            .skill()
            .is_some_and(|s| s.id == super::red_dragon::CHALLENGE_EGG)
            && args
                .target
                .as_obj()
                .and_then(WorldObject::as_doodad)
                .is_some_and(|egg| {
                    let d = egg.data();
                    d.template_id == super::red_dragon::EGG && d.transform.instance_id == world.id
                });
        if !valid_egg {
            return;
        }
    }
    let manager = server.systems.npcs.spawns.get_or_create(&world);
    let spawners = manager.get_npc_spawner(e.spawner_id);
    if spawners.is_empty() {
        tracing::info!(
            "NpcSpawnerSpawnEffect: SpawnerId={} not found in spawners.",
            e.spawner_id
        );
        return;
    }
    let world_id = caster.transform().world_id;
    let inherit_target = e.use_summoner_aggro_target
        || caster.as_npc().is_some_and(|npc| {
            encounters::forces_spawner_aggro(npc.data().unit.template_id, e.spawner_id)
        });
    let summoner_target = inherit_target
        .then(|| npc_aggro_target(server, &world, caster))
        .flatten();
    for spawner in spawners {
        // spawn in the same world as for caster
        let mut position = spawner.position();
        position.world_id = world_id;
        spawner.set_position(position);
        let existing: Vec<_> = spawner.spawned_npcs().into_values().flatten().collect();
        let Some(npc) = spawner.force_spawn(server, 0) else {
            continue;
        };
        let spawned: Vec<_> = spawner
            .spawned_npcs()
            .into_values()
            .flatten()
            .filter(|n| !existing.iter().any(|old| std::sync::Arc::ptr_eq(old, n)))
            .collect();
        crate::systems::instances::tower_def::on_summoned(server, caster, &spawned);
        if let Some(s) = server.systems.npcs.spawns.npc_spawner_of(npc.obj_id) {
            s.set_respawn_time(0);
        }
        if let Some(victim) = &summoner_target {
            for summoned in &spawned {
                crate::systems::ai::hooks::engage(server, summoned, victim);
            }
        } else if e.use_summoner_aggro_target && caster.as_player().is_some() {
            // A player summoner has no aggro table. The 16 item skills that reach this path
            // (quest summons such as 21684 / 23291) aim the add at the player's NPC target, or
            // else at the player, as before.
            let victim = match &args.target {
                Target::Obj(o) if o.as_npc().is_some() => o,
                _ => caster,
            };
            for summoned in &spawned {
                crate::systems::skills::combat::add_unit_aggro(
                    server,
                    &WorldObject::from(summoned),
                    crate::systems::skills::state::AggroKind::Damage,
                    victim,
                    1,
                );
            }
        }
        if e.life_time > 0.0 {
            super::npc::spawner::schedule_npc_do_despawn(server, &npc, e.life_time);
        }
        if e.despawn_on_creator_death {
            for n in &spawned {
                server
                    .systems
                    .npcs
                    .spawns
                    .add_creator_summon(caster.obj_id(), n);
            }
        }
    }
}

pub(crate) fn npc_aggro_target(
    server: &GameServer,
    world: &crate::world::WorldInstance,
    caster: &WorldObject,
) -> Option<WorldObject> {
    let target_id = caster.as_npc()?.data().current_aggro_target;
    world.object(target_id).filter(|target| {
        target.is_visible()
            && target.with_unit(|u| u.unit().hp > 0).unwrap_or(false)
            && crate::systems::skills::relation::relation_to(
                server,
                &Target::Obj(caster.clone()),
                &Target::Obj(target.clone()),
            ) == crate::systems::skills::types::RelationState::Hostile
    })
}

/// `KillNpcWithoutCorpseEffect.Apply`.
///
/// The effect removes matching living NPCs (never dead ones): the explicit target, the caster
/// for `Vanish` when it differs from the target, and every unit within `Radius` of the origin
/// (`target ?? caster`) via `GetUnitsWithinRadius`. Each matching NPC is queued once through
/// `SpawnManager.TryQueueEffectDespawn(npc, scheduleRespawn: true)`; with `GiveExp` the kill
/// experience (`Npc.KillExp`) goes to the owner character of the caster, else the NPC's
/// current aggro target, else the effect target. `NpcId == 0` only matches the caster itself
/// (and only when `Vanish` is set).
fn kill_npc_without_corpse(
    server: &GameServer,
    e: &crate::systems::skills::data::effects::KillNpcWithoutCorpseEffect,
    args: &EffectArgs<'_>,
) {
    tracing::info!(
        "KillNpcWithoutCorpseEffect npc={}, Radius={}, Vanish={}",
        e.npc_id,
        e.radius,
        e.vanish
    );
    let caster = args.caster.as_ref();
    let target = args.target.as_obj();
    let Some(origin) = target.or(caster) else {
        return;
    };
    let Some(world) = crate::systems::skills::geometry::world_of(server, origin) else {
        return;
    };
    if server.systems.npcs.spawns.get(world.id).is_none() {
        return;
    }

    try_kill_npc_without_corpse(
        server,
        &world,
        e,
        caster,
        target,
        target.and_then(WorldObject::as_npc),
    );
    let caster_is_target = caster
        .zip(target)
        .is_some_and(|(caster, target)| caster.same(target));
    if e.vanish && !caster_is_target {
        try_kill_npc_without_corpse(
            server,
            &world,
            e,
            caster,
            target,
            caster.and_then(WorldObject::as_npc),
        );
    }

    if e.npc_id == 0 || e.radius <= 0.0 || origin.region().is_none() {
        return;
    }
    for unit in world.units_within_radius(origin, e.radius) {
        try_kill_npc_without_corpse(server, &world, e, caster, target, unit.as_npc());
    }
}

/// `KillNpcWithoutCorpseEffect.TryRemove(npc, world, caster, target)`.
fn try_kill_npc_without_corpse(
    server: &GameServer,
    world: &Arc<WorldInstance>,
    e: &crate::systems::skills::data::effects::KillNpcWithoutCorpseEffect,
    caster: Option<&WorldObject>,
    target: Option<&WorldObject>,
    npc: Option<&NpcRef>,
) {
    let Some(npc) = npc else {
        return;
    };
    let (is_dead, template_id, aggro_target) = {
        let npc_data = npc.data();
        (
            npc_data.unit.is_dead(),
            npc_data.unit.template_id,
            npc_data.current_aggro_target,
        )
    };
    if is_dead {
        return;
    }
    if e.npc_id == 0 {
        let caster_is_npc = caster
            .and_then(WorldObject::as_npc)
            .is_some_and(|caster_npc| Arc::ptr_eq(caster_npc, npc));
        if !e.vanish || !caster_is_npc {
            return;
        }
    } else if template_id != e.npc_id {
        return;
    }
    let Some(manager) = server.systems.npcs.spawns.get(world.id) else {
        return;
    };
    // Claim the life before queueing so no other path can kill or credit it while the despawn
    // timer runs; undo the claim if the queue refuses the NPC.
    if !super::npc::death::claim_scripted_removal(npc) {
        return;
    }
    if !manager.try_queue_effect_despawn(server, npc, true) {
        super::npc::death::unclaim_scripted_removal(npc);
        return;
    }
    use crate::systems::skills::relation::owner_character;
    let character = caster
        .and_then(|caster| owner_character(server, caster))
        .or_else(|| {
            (aggro_target != 0)
                .then(|| server.world.object(aggro_target))
                .flatten()
                .and_then(|aggro| owner_character(server, &aggro))
        })
        .or_else(|| target.and_then(|target| owner_character(server, target)));
    if e.give_exp {
        if let Some(character) = &character {
            let experience = {
                let npc_data = npc.data();
                super::npc::stats::npc_stats(&server.game_data, &npc_data).map_or(0, |s| s.kill_exp)
            };
            if experience > 0 {
                crate::systems::skills::progress::add_exp(server, character, experience, true);
            }
        }
    }
    // Monster-hunt credit for the claimed scripted removal (no exp/loot/honor).
    super::npc::death::credit_scripted_kill(server, npc, character.as_ref());
}

/// `NpcControlEffect.Apply` on an NPC target (`systems::ai`: follow path, command sets,
/// `AttackUnit` -> `SetFaction(Monstrosity)`).
fn npc_control(
    server: &GameServer,
    e: &crate::systems::skills::data::effects::NpcControlEffect,
    args: &EffectArgs<'_>,
) {
    if let Some(n) = args.target.as_obj().and_then(WorldObject::as_npc) {
        crate::systems::ai::hooks::npc_control_effect(server, e, n);
    }
}

/// `SpawnGimmickEffect.Apply`.
fn spawn_gimmick_effect(
    server: &GameServer,
    e: &crate::systems::skills::data::effects::SpawnGimmickEffect,
    args: &EffectArgs<'_>,
) {
    let Some(caster) = &args.caster else {
        return;
    };
    if !caster.is_unit() {
        return;
    }
    let Some(world) = server.world.world_of(caster) else {
        return;
    };
    tracing::trace!(
        "SpawnGimmickEffect GimmickId={}, scale={}",
        e.gimmick_id,
        e.scale
    );
    let mut params = super::gimmick::manager::SpawnGimmickParams {
        gimmick_id: e.gimmick_id,
        target_position: Some(crate::systems::skills::geometry::world_pos(
            server,
            &args.target,
        )),
        offset_from_source: e.offset_from_source,
        offset_coordinate_id: e.offset_coordinate_id as i32,
        offset_x: e.offset[0],
        offset_y: e.offset[1],
        offset_z: e.offset[2],
        scale: e.scale,
        velocity_coordinate_id: e.velocity_coordinate_id as i32,
        velocity_x: e.velocity[0],
        velocity_y: e.velocity[1],
        velocity_z: e.velocity[2],
        ang_vel_coordinate_id: e.ang_vel_coordinate_id as i32,
        ang_vel_x: e.ang_vel[0],
        ang_vel_y: e.ang_vel[1],
        ang_vel_z: e.ang_vel[2],
    };
    // Overwhelm (18406, plot 388 event 3246) authors `source_id = 4` (the picked player) on its
    // SpawnGimmickEffects 140-142 so the rocks drop above that victim, while the skill caster is
    // Stonebrother Colossus (`args.caster_caster`). Keep the victim as the drop position, but
    // spawn the boulder under the boss so its faction and collision skill (18252) are hostile to
    // players and friendly to Colossus.
    let resolved_caster;
    let spawn_caster = if e.gimmick_id == encounters::FALLING_ROCK {
        params.target_position = Some(world.world_pos_rot(caster));
        params.offset_from_source = false;
        let skill_caster_id = args.caster_caster.obj_id();
        if skill_caster_id != 0 && skill_caster_id != caster.obj_id() {
            resolved_caster = world.unit(skill_caster_id);
            resolved_caster.as_ref().unwrap_or(caster)
        } else {
            caster
        }
    } else {
        caster
    };
    for encounter in encounter_hooks::all() {
        encounter.gimmick_spawn_target(server, e, args, spawn_caster, &world, &mut params);
    }
    let Some(gimmick) =
        super::gimmick::manager::spawn_from_effect(server, &world, &params, spawn_caster)
    else {
        return;
    };
    // C# 3.5 `SpawnGimmickEffect.Apply` after `GimmickSpawner`:
    // `if (casterUnit.Gimmick == null) return;` (the spawner links the gimmick only to an Npc
    // caster) then `CurrentTarget = Character` from the caster's target, else the first
    // `Character` from `WorldManager.GetAround<Character>(casterUnit)` (no radius: the caster's
    // region neighbourhood).
    if caster.as_npc().is_none() {
        return;
    }
    let current_target = caster.with_unit(|u| u.unit().current_target).unwrap_or(0);
    let target_player = if current_target != 0 {
        world
            .unit(current_target)
            .and_then(|o| o.as_player().cloned())
    } else {
        None
    };
    let target_player = target_player.or_else(|| world.players_around(caster).into_iter().next());
    if let Some(player) = target_player {
        gimmick.data().unit.current_target = player.obj_id;
    }
}

/// `OpenPortalEffect.Apply`.
fn open_portal_effect(server: &GameServer, effect_id: u32, distance: f32, args: &EffectArgs<'_>) {
    let Some(owner) = args.caster.as_ref().and_then(WorldObject::as_player) else {
        tracing::error!("OpenPortalEffect: caster is not a character (InvalidCastException)");
        return;
    };
    let SkillObject::PortalInfo {
        kind, id, x, y, z, ..
    } = args.skill_object.clone()
    else {
        tracing::error!("OpenPortalEffect: no SkillObjectPortalInfo (InvalidCastException)");
        return;
    };
    let me = WorldObject::from(owner);
    let pos = match server.world.world_of(&me) {
        Some(w) => w.world_pos_rot(&me),
        None => owner.data().unit.transform.local(),
    };
    if !super::portal::open_portal_point_in_range((pos.x, pos.y, pos.z), (x, y, z), distance) {
        tracing::debug!(
            "OpenPortalEffect: gate point ({x}, {y}, {z}) too far from ({}, {}, {})",
            pos.x,
            pos.y,
            pos.z
        );
        return;
    }
    let effect = super::portal::PortalEffectObject { kind, id, x, y, z };
    super::portal::open_portal(server, owner, &effect, effect_id);
}

/// `ScopedFEffect.Apply`: the first doodad of `doodad_id` within `range / 1000` m is used.
fn scoped_f_effect(server: &GameServer, range: i32, doodad_id: u32, args: &EffectArgs<'_>) {
    tracing::trace!("ScopedFEffect");
    let Some(caster) = &args.caster else {
        return;
    };
    if caster.as_player().is_none() {
        return;
    }
    let skill_id = args.source.skill().map_or(0, |s| s.template.id);
    let around = around_radius(
        server,
        &Target::Obj(caster.clone()),
        range as f32 / 1000.0,
        false,
    );
    for o in around {
        let Some(d) = o.as_doodad() else {
            continue;
        };
        if d.data().template_id != doodad_id {
            continue;
        }
        if let Some(world) = server.world.world_of(&o) {
            doodads::use_doodad(server, &world, d, Some(caster), skill_id, 0);
        }
        break;
    }
}

// ---------------------------------------------------------------------------------------------
// Economy hooks (shops, loot, treasure maps)
// ---------------------------------------------------------------------------------------------

/// The NPC subsystem's implementations of the economy hooks: `NpcEconomyHooks` (shop flags,
/// merchant goods, specialty coin, coin item funcs), `LootNpcHooks` (tagging, despawn times,
/// func-driven loot doodads) and `TreasureMapSource` (treasure chest spawners).
pub struct NpcsForEconomy {
    server: std::sync::Weak<GameServer>,
}

/// Installs the NPC subsystem's implementations of the economy hooks.
pub fn install_economy(server: &GameServer) {
    let me = Arc::new(NpcsForEconomy {
        server: server
            .self_arc()
            .map_or_else(std::sync::Weak::new, |s| Arc::downgrade(&s)),
    });
    let e = &server.systems.economy;
    e.hooks.npcs.install(me.clone());
    e.loot.hooks.npcs.install(me.clone());
    server.items.treasure_maps.install(me);
}

/// 1.2 `merchant_packs` 224 / 225: "defense-side goods sold during a siege" and
/// "siege-side goods sold during a siege" (the attack side). The name-derived rule
/// (`Housing.SiegeShopGate`) is INFERRED; see PORTING.md and the config page.
const SIEGE_DEFENSE_MERCHANT_PACK: u32 = 224;
const SIEGE_ATTACK_MERCHANT_PACK: u32 = 225;

/// The siege-time goods gate for one catalog. Only the two named packs are gated; every
/// other pack keeps selling at any time. The period is the one the client is shown for the
/// NPC's territory (`social::dominion::snapshot`), so warmup and siege agree with the siege
/// window; the roster is the persisted participant list of that siege.
fn siege_goods_sell_now(
    server: &GameServer,
    buyer: &PlayerRef,
    npc: Option<&NpcRef>,
    pack_id: u32,
) -> bool {
    use crate::systems::housing::dominion::state::{SiegeSide, SiegeStatus};
    let side = match pack_id {
        SIEGE_DEFENSE_MERCHANT_PACK => SiegeSide::Defender,
        SIEGE_ATTACK_MERCHANT_PACK => SiegeSide::Attacker,
        _ => return true,
    };
    if !server.config.housing.siege_shop_gate {
        return true;
    }
    let Some(npc) = npc else {
        return false;
    };
    let zone_key = npc.data().unit.transform.zone_id;
    let Some(zone_group_id) = server
        .game_data
        .zones
        .zone_by_key(zone_key)
        .map(|zone| zone.group_id)
    else {
        return false;
    };
    let Some(state) = server.systems.housing.dominions.get(zone_group_id) else {
        return false;
    };
    let now = chrono::Utc::now().timestamp();
    let Some(period) = crate::systems::social::dominion::snapshot(server, &state, now)
        .map(|dominion| dominion.siege_timers.siege_period)
    else {
        return false;
    };
    if !matches!(
        period,
        crate::systems::housing::dominion::calendar::PERIOD_WARMUP
            | crate::systems::housing::dominion::calendar::PERIOD_SIEGE
    ) {
        return false;
    }
    state.siege.as_ref().is_some_and(|siege| {
        siege.status != SiegeStatus::Finished
            && siege
                .participants
                .get(&buyer.character_id)
                .is_some_and(|participant| participant.side == side)
    })
}

impl crate::systems::economy::hooks::NpcEconomyHooks for NpcsForEconomy {
    fn shop_info(
        &self,
        server: &GameServer,
        npc: &NpcRef,
    ) -> Option<crate::systems::economy::hooks::NpcShopInfo> {
        let template_id = npc.data().unit.template_id;
        let t = server.game_data.systems.npcs.npc.template(template_id)?;
        Some(crate::systems::economy::hooks::NpcShopInfo {
            merchant: t.merchant,
            merchant_pack_ids: t.merchant_pack_ids.clone(),
            blacksmith: t.blacksmith,
            auctioneer: t.auctioneer,
            banker: t.banker,
            specialty: t.specialty,
            stabler: t.stabler,
            priest: t.priest,
            repairman: t.repairman,
        })
    }

    fn merchant_sells(
        &self,
        server: &GameServer,
        buyer: &PlayerRef,
        npc: Option<&NpcRef>,
        pack_ids: &[u32],
        item_id: u32,
        grade: u8,
    ) -> bool {
        let Some(template) = server.game_data.items.template(item_id) else {
            return false;
        };
        pack_ids.iter().any(|pack_id| {
            server
                .game_data
                .systems
                .npcs
                .npc
                .goods
                .get(pack_id)
                .is_some_and(|g| g.sells_item_at_grade(template, grade))
                && siege_goods_sell_now(server, buyer, npc, *pack_id)
        })
    }

    fn merchant_sells_with_currency(
        &self,
        server: &GameServer,
        buyer: &PlayerRef,
        npc: Option<&NpcRef>,
        pack_ids: &[u32],
        item_id: u32,
        grade: u8,
        currency: u8,
    ) -> bool {
        let Some(template) = server.game_data.items.template(item_id) else {
            return false;
        };
        pack_ids.iter().any(|pack_id| {
            server
                .game_data
                .systems
                .npcs
                .npc
                .goods
                .get(pack_id)
                .is_some_and(|g| {
                    g.currency_matches(currency) && g.sells_item_at_grade(template, grade)
                })
                && siege_goods_sell_now(server, buyer, npc, *pack_id)
        })
    }

    fn specialty_coin_id(&self, server: &GameServer, npc: &NpcRef) -> u32 {
        let template_id = npc.data().unit.template_id;
        server
            .game_data
            .systems
            .npcs
            .npc
            .template(template_id)
            .map_or(0, |t| t.specialty_coin_id)
    }

    fn merchant_price_ratio(&self, server: &GameServer, npc: &NpcRef) -> f32 {
        let template_id = npc.data().unit.template_id;
        server
            .game_data
            .systems
            .npcs
            .npc
            .merchant_price_ratio(template_id)
    }

    fn buy_coin_item(
        &self,
        server: &GameServer,
        player: &PlayerRef,
        doodad: &crate::world::DoodadRef,
        id: u32,
    ) {
        // `CSBuyCoinItemPacket` names a `doodad_funcs` row. Only a `DoodadFuncPurchase` of the
        // doodad's *current* phase that is priced in a coin item may run: the same packet with
        // any other func id (loot, use, a func of another phase) must not execute that func.
        use super::doodad::templates::FuncTemplate;
        // Serialize the current-phase check and the purchase with the phase machine, so the
        // phase cannot move between them.
        let Some(_operation) = super::doodad::phase::Operation::enter(doodad) else {
            // Busy doodad: answer like the other reservation sites instead of staying silent.
            player.send(super::doodad::packets::error_msg(
                super::doodad::packets::error_message::NO_INTERACTION_AVAILABLE,
            ));
            return;
        };
        let caster = WorldObject::from(player);
        // The store window's reach (the NPC interaction reach); resolved here so the
        // `blocked_child_doodads` refusal runs before any purchase side effect.
        let Some(world) = crate::systems::economy::store::parent_world(server, player) else {
            return;
        };
        if super::doodad::phase::refuse_blocked_child_doodad(server, &world, doodad, Some(&caster))
        {
            return;
        }
        let data = &server.game_data.systems.npcs.doodad;
        let group = doodad.data().func_group_id;
        let Some(func) = data.func(id) else {
            tracing::debug!(
                "BuyCoinItem, no doodadFunc for objId: {}, id: {id}",
                doodad.obj_id
            );
            return;
        };
        if func.group_id != group || func.func_type != "DoodadFuncPurchase" {
            tracing::debug!(
                "BuyCoinItem, func {id} is not a purchase of doodad {} phase {group}",
                doodad.obj_id
            );
            return;
        }
        let Some(template) = data.func_template(func.func_id, &func.func_type) else {
            tracing::warn!(
                "BuyCoinItem, no purchase template for objId: {}, id: {id}",
                doodad.obj_id
            );
            return;
        };
        let FuncTemplate::Purchase(purchase) = template else {
            return;
        };
        if purchase.coin_item_id == 0 || purchase.coin_count < 1 {
            tracing::debug!(
                "BuyCoinItem, func {id} is not priced in a coin item (coin item {}, count {})",
                purchase.coin_item_id,
                purchase.coin_count
            );
            return;
        }
        if !crate::systems::npcs::npc::reach::within_interaction_reach(
            server,
            player,
            &WorldObject::from(doodad),
        ) {
            player.send(super::doodad::packets::error_msg(
                super::doodad::packets::error_message::TOO_FAR_AWAY,
            ));
            return;
        }
        let Some(ctx) = super::doodad::runtime::DoodadCtx::of(server, doodad) else {
            return;
        };
        // The C# only ran the template (its `CSBuyCoinItemPacket` never advanced the phase);
        // 301 of the 468 purchase rows carry a `next_phase`, so a granted purchase moves the
        // doodad through the normal phase machinery (phase funcs + `SCDoodadPhaseChangedPacket`).
        if super::doodad::funcs::use_func(template, &ctx, Some(&caster), 0, 0)
            && func.next_phase > 0
        {
            super::doodad::manager::do_change_phase(
                server,
                &ctx.world,
                doodad,
                Some(&caster),
                func.next_phase,
            );
        }
    }
}

impl crate::systems::economy::looting::LootNpcHooks for NpcsForEconomy {
    fn tagging(
        &self,
        server: &GameServer,
        npc: &NpcRef,
    ) -> crate::systems::economy::looting::NpcTagging {
        let (team, tagger) = {
            let n = npc.data();
            let t = &n.unit.skill_state.tagging;
            (
                if t.tag_team != 0 {
                    t.tag_team
                } else {
                    n.tag_team
                },
                if t.tagger != 0 {
                    t.tagger
                } else {
                    n.tagger_obj_id
                },
            )
        };
        crate::systems::economy::looting::NpcTagging {
            tag_team: team,
            tagger: (tagger != 0)
                .then(|| server.world.character_by_obj_id(tagger))
                .flatten(),
        }
    }

    fn spawner_despawn_time(&self, server: &GameServer, npc: &NpcRef) -> Option<f64> {
        server
            .systems
            .npcs
            .spawns
            .npc_spawner_of(npc.obj_id)
            .map(|s| f64::from(s.despawn_time))
    }

    fn set_despawn(&self, server: &GameServer, npc: &NpcRef, at_ms: i64) {
        let delta = (at_ms - chrono::Utc::now().timestamp_millis()) as f64 / 1000.0;
        let at = super::spawn_manager::add_secs(super::spawn_manager::now(), delta);
        server.systems.npcs.spawns.set_despawn_field(npc.obj_id, at);
    }

    fn try_handle_func_driven_loot(
        &self,
        server: &GameServer,
        player: &PlayerRef,
        doodad: &WorldObject,
    ) -> bool {
        let Some(d) = doodad.as_doodad() else {
            return false;
        };
        if !d.data().has_loot_item() {
            return false;
        }
        let Some(world) = server.world.world_of(doodad) else {
            return false;
        };
        // `DoodadFuncRecoverItem` is not a loot func in r208022 (`DoodadInteractionTypeGate`
        // `0x3c2c40` gates only `DoodadFuncLootItem` and `DoodadFuncLootPack` on `LootManager`),
        // so the retail client routes pack/furniture recovery through `CSStartSkill` (`11361` /
        // `15309`) rather than `CSLootOpenBag`.
        doodads::loot_open_bag_doodad(server, &world, player, d);
        true
    }

    fn distance_to(&self, server: &GameServer, a: &WorldObject, b: &WorldObject) -> Option<f32> {
        Some(crate::systems::skills::geometry::distance_to(
            server,
            &Target::Obj(a.clone()),
            &Target::Obj(b.clone()),
            false,
        ))
    }
}

impl crate::managers::item::TreasureMapSource for NpcsForEconomy {
    fn pick_treasure_chest(&self) -> Option<crate::models::item::TreasureMapTarget> {
        use rand::Rng;
        let server = self.server.upgrade()?;
        let spawns = server
            .systems
            .npcs
            .spawns
            .get(crate::models::character::DEFAULT_INSTANCE_ID)?;
        let chests = spawns.get_treasure_chest_doodad_spawners(&server);
        if chests.is_empty() {
            return None;
        }
        let chest = &chests[rand::thread_rng().gen_range(0..chests.len())];
        let data = &server.game_data.systems.npcs.doodad;
        let group = data
            .template(chest.unit_id)
            .or_else(|| data.template(chest.respawn_doodad_template_id()))
            .map(|t| t.group_id);
        Some(crate::models::item::TreasureMapTarget {
            x: chest.position.x,
            y: chest.position.y,
            chest_group_id: group,
        })
    }
}

#[cfg(test)]
mod spawn_fish_tests {
    use super::super::npc::spawner_data::NpcSpawnerNpc;
    use super::select_weighted_fish;

    fn npc(member_id: u32, weight: f32) -> NpcSpawnerNpc {
        NpcSpawnerNpc {
            id: member_id,
            npc_spawner_template_id: 1,
            member_id,
            member_type: "Npc".into(),
            weight,
            unit_id: 0,
        }
    }

    #[test]
    fn weighted_fish_selection_follows_the_roll() {
        let npcs = [npc(10, 1.0), npc(20, 3.0), npc(30, 0.0)];
        // total 4: [0, 1) -> 10, [1, 4) -> 20
        assert_eq!(select_weighted_fish(&npcs, 0.0).member_id, 10);
        assert_eq!(select_weighted_fish(&npcs, 0.2499).member_id, 10);
        assert_eq!(select_weighted_fish(&npcs, 0.25).member_id, 20);
        assert_eq!(select_weighted_fish(&npcs, 0.9999).member_id, 20);
        // no weight: the first entry
        let zero = [npc(1, 0.0), npc(2, 0.0)];
        assert_eq!(select_weighted_fish(&zero, 0.7).member_id, 1);
    }
}

#[cfg(test)]
mod summon_doodad_position_tests {
    use std::sync::Arc;

    use super::interaction_effect;
    use crate::data::GameData;
    use crate::models::transform::PositionAndRotation;
    use crate::systems::npcs::doodad::templates::DoodadTemplate;
    use crate::systems::skills::effects::{EffectArgs, EffectSource};
    use crate::systems::skills::geometry::{PosUnit, Target};
    use crate::systems::skills::state::SkillRun;
    use crate::systems::skills::types::{CastAction, SkillCastTarget, SkillCaster, SkillObject};
    use crate::test_support::*;
    use crate::world::WorldObject;

    #[tokio::test]
    async fn position_target_spawns_the_summoned_doodad_at_that_position() {
        let mut data = GameData::empty();
        data.systems.npcs.doodad.templates.insert(
            5017,
            DoodadTemplate {
                id: 5017,
                ..Default::default()
            },
        );
        let server = test_server_with(data);
        let client = TestClient::new(&server, 1, 1001);
        let player = spawn_player(
            &server,
            &client,
            test_character(1, "Caster", 100.0, 100.0),
            server.ids.object.get_next_id().unwrap(),
        );
        let pos = PosUnit {
            instance_id: 0,
            zone_id: 7,
            pos: PositionAndRotation::new(112.0, 120.0, 30.0, 0.0, 0.0, 1.5),
        };
        let skill = SkillRun::new(
            Arc::new(crate::systems::skills::tests::skill_template(18222)),
            1,
        );
        let args = EffectArgs {
            caster: Some(WorldObject::from(&player)),
            caster_caster: SkillCaster::Unit(player.obj_id),
            target: Target::Pos(pos),
            target_caster: SkillCastTarget::Position {
                obj_id: 0,
                x: 112.0,
                y: 120.0,
                z: 30.0,
                rot: 1.5,
                obj_id1: 0,
                obj_id2: 0,
                obj_id3: 0,
            },
            cast: CastAction::Skill {
                skill_id: 18222,
                tl_id: 0,
            },
            source: EffectSource::from_skill(skill),
            skill_object: &SkillObject::None,
        };
        interaction_effect(&server, 31, 5017, &args);
        let doodad = server
            .world
            .world(0)
            .expect("instance 0")
            .all_doodads()
            .into_iter()
            .find(|d| d.data().template_id == 5017)
            .expect("the summoned doodad was spawned");
        let t = doodad.data().transform;
        assert_eq!((t.x, t.y, t.z), (112.0, 120.0, 30.0));
        assert_eq!(t.rot_z, 1.5);
        assert_eq!((t.instance_id, t.zone_id), (0, TEST_ZONE));
        assert_eq!(t.parent_obj_id, 0);
    }
}
