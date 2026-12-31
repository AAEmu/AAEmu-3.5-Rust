//! The underwater state of units: the `IsUnderWater` setters (`Character`: breath refill +
//! `SCUnderWaterPacket`; `Unit`: a plain field) and the parts of `Character.SetPosition` /
//! `Unit.SetPosition` that update it.

use crate::packets::g2c_misc::SCUnderWaterPacket;
use crate::server::GameServer;
use crate::systems::instances::encounters::hooks as encounter_hooks;
use crate::systems::skills::controllers::Vec3;
use crate::systems::skills::packets::SCLeftTimeNoticePacket;
use crate::systems::skills::stats::{stat, StatKind};
use crate::world::{PlayerRef, WorldInstance, WorldObject};

/// `Character.SetPosition`: the probe is raised to a ship's deck level for this fraction of its
/// mass box height.
const DECK_PROBE_FRACTION: f32 = 0.35;
const AIRWAY_HEIGHT_RATIO: f32 = 0.9;
const CLIENT_SURFACE_TOLERANCE: f32 = 0.15;
const EXIT_HYSTERESIS: f32 = 0.03;

fn airway_submerged(
    feet: f32,
    surface: f32,
    body_height: f32,
    was_submerged: bool,
    observed_surface: bool,
    confirmed_surface: &mut bool,
) -> bool {
    if !feet.is_finite() || !surface.is_finite() || !body_height.is_finite() || body_height <= 0.0 {
        *confirmed_surface = false;
        return false;
    }
    let airway = feet + body_height.clamp(0.5, 4.0) * AIRWAY_HEIGHT_RATIO;
    let airway_depth = surface - airway;
    // Movement observations refine the visual surface. The server decides deeper submersion.
    if airway_depth > CLIENT_SURFACE_TOLERANCE {
        *confirmed_surface = false;
        return true;
    }
    *confirmed_surface |= observed_surface;
    let threshold = if was_submerged { -EXIT_HYSTERESIS } else { 0.0 };
    !*confirmed_surface && airway_depth > threshold
}

/// `Character.IsUnderWater = value`: on a change, leaving the water refills the breath
/// (`Breath = LungCapacity`) and sends `SCLeftTimeNoticePacket` before `SCUnderWaterPacket`.
pub fn set_player_under_water(server: &GameServer, p: &PlayerRef, value: bool) {
    {
        let mut c = p.data();
        if c.unit.is_under_water == value {
            return;
        }
        c.unit.is_under_water = value;
    }
    if !value {
        let lung = stat(server, &WorldObject::from(p), StatKind::LungCapacity) as u32;
        p.data().breath = lung;
        p.send(SCLeftTimeNoticePacket { left_time: lung });
    }
    p.send(SCUnderWaterPacket { start: value });
}

/// `IsUnderWater = value` of any unit (the character setter for players).
pub fn set_under_water(server: &GameServer, obj: &WorldObject, value: bool) {
    match obj.as_player() {
        Some(p) => set_player_under_water(server, p, value),
        None => {
            obj.with_unit(|u| u.unit_mut().is_under_water = value);
        }
    }
}

/// The closest slave in the parent chain of `obj` (direct parent first, then the sticky
/// parent's ancestry), as `Character.SetPosition` looks it up.
fn attached_slave(world: &WorldInstance, obj: &WorldObject) -> Option<WorldObject> {
    let walk = |start: Option<WorldObject>| {
        let mut cur = start;
        for _ in 0..16 {
            let o = cur?;
            if o.as_slave().is_some() {
                return Some(o);
            }
            cur = match o.transform().parent_obj_id {
                0 => None,
                id => world.object(id),
            };
        }
        None
    };
    let parent = match obj.transform().parent_obj_id {
        0 => None,
        id => world.object(id),
    };
    walk(parent).or_else(|| walk(world.sticky_parent(obj)))
}

pub(crate) fn character_water_probe(
    server: &GameServer,
    world: &WorldInstance,
    obj: &WorldObject,
) -> Vec3 {
    let w = world.world_pos_rot(obj);
    let mut probe = Vec3::new(w.x, w.y, w.z);
    // Probe slightly above the character "feet" position to avoid false drowning when standing
    // on a ship deck (server-side Z for attached characters can be lower).
    if let Some(slave) = attached_slave(world, obj) {
        let model_id = slave.as_slave().map_or(0, |s| s.data().unit.model_id);
        let ship = server
            .game_data
            .systems
            .ai
            .ai
            .ship_model(model_id)
            .map(|m| m.mass_box_size_z);
        if let Some(size_z) = ship {
            let deck_probe_z =
                world.world_pos_rot(&slave).z + size_z * slave.scale() * DECK_PROBE_FRACTION;
            if deck_probe_z > probe.z {
                probe.z = deck_probe_z;
            }
        }
    }
    probe
}

/// The underwater part of `Character.SetPosition` (after the position is applied).
pub fn update_character_under_water(server: &GameServer, p: &PlayerRef) {
    update_character_under_water_observed(server, p, false);
}

/// Underwater update with optional client surface-swim observation from `CSMoveUnitPacket`.
pub fn update_character_under_water_observed(
    server: &GameServer,
    p: &PlayerRef,
    observed_surface: bool,
) {
    let obj = WorldObject::from(p);
    let Some(world) = super::geometry::world_of(server, &obj) else {
        p.data().skill_char.water_surface_confirmed = false;
        set_player_under_water(server, p, false);
        return;
    };
    let (model_id, scale) = {
        let player = p.data();
        (player.unit.model_id, player.unit.scale)
    };
    let model_height = server
        .game_data
        .systems
        .services
        .models
        .get_actor_model(model_id)
        .map_or(2.0, |model| {
            if model.actor_height > 0.0 {
                model.actor_height
            } else {
                model.height
            }
        });
    let scale = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    let body_height = (model_height * scale).clamp(0.5, 4.0);
    let w = world.world_pos_rot(&obj);
    let mut probe = Vec3::new(w.x, w.y, w.z);
    // A deck can provide the airway position when the standing offset is below it.
    if let Some(slave) = attached_slave(&world, &obj) {
        let model_id = slave.as_slave().map_or(0, |s| s.data().unit.model_id);
        let ship = server
            .game_data
            .systems
            .ai
            .ai
            .ship_model(model_id)
            .map(|m| m.mass_box_size_z);
        if let Some(size_z) = ship {
            let deck_probe_z =
                world.world_pos_rot(&slave).z + size_z * slave.scale() * DECK_PROBE_FRACTION;
            let airway_height = body_height * AIRWAY_HEIGHT_RATIO;
            if deck_probe_z > probe.z + airway_height {
                probe.z = deck_probe_z - airway_height;
            }
        }
    }
    let instance = world.id;
    if crate::systems::ai::physics::is_water(server, instance, probe).is_none() {
        p.data().skill_char.water_surface_confirmed = false;
        set_player_under_water(server, p, false);
        return;
    }
    // Water contact puts out Salphira's Fire (2574 / 15454): the 3.5 buffs table has no
    // `remove_on_water` column, so the known water-dispelled buffs are filtered in the
    // `BuffRemoveOn.Water` trigger. It runs even in shallow water / when already Wet.
    crate::systems::skills::buffs::trigger_remove_on(
        server,
        &obj,
        crate::systems::skills::types::BuffRemoveOn::Water,
        0,
    );
    encounter_hooks::for_world(&world.template.name).on_character_water(server, &world, p, &obj);
    let surface = crate::systems::ai::physics::water_surface(server, instance, probe)
        .map_or(world.template.ocean_level, |(s, _)| s);
    let submerged = {
        let mut player = p.data();
        let was_submerged = player.unit.is_under_water;
        airway_submerged(
            probe.z,
            surface,
            body_height,
            was_submerged,
            observed_surface,
            &mut player.skill_char.water_surface_confirmed,
        )
    };
    set_player_under_water(server, p, submerged);
}

/// The underwater part of `Unit.SetPosition` for units that are not characters: below
/// `OceanLevel - 2` (98 without a world) the unit is under water.
pub fn update_unit_under_water(server: &GameServer, obj: &WorldObject) {
    if obj.as_player().is_some() || !obj.is_unit() {
        return;
    }
    let world = crate::systems::skills::geometry::world_of(server, obj);
    let threshold = world
        .as_ref()
        .map_or(98.0, |w| w.template.ocean_level - 2.0);
    let z = match &world {
        Some(w) => w.world_pos_rot(obj).z,
        None => obj.transform().z,
    };
    let under = obj.with_unit(|u| u.unit().is_under_water).unwrap_or(false);
    if !under && z < threshold {
        set_under_water(server, obj, true);
    } else if under && z > threshold {
        set_under_water(server, obj, false);
    }
}
