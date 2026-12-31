//! The per-unit envelope uses server pace and cached terrain. The global guard owns the
//! packet's verdict, timing and displacement grants.

use super::{Cost, PositionAndRotation};
use crate::data::world_templates::CELL_SIZE;
use crate::models::movement::{GameStanceType, MoveTypeActorFlags, UnitMove};
use crate::models::unit::{UnitAttribute, UnitBase};
use crate::server::GameServer;
use crate::world::WorldInstance;

const HORIZONTAL_BURST_SECONDS: f32 = 0.8;
const UP_BURST_METRES: f32 = 4.0;
const UP_REFILL_MPS: f32 = 0.35;
const FLOOR_TOLERANCE: f32 = 6.0;
const GROUND_FOLLOW_TOLERANCE: f32 = 2.0;

#[derive(Debug, Clone, Copy)]
pub(super) struct Pace {
    pub(super) speed: f32,
    swimming: bool,
    gliding: bool,
}

impl Pace {
    pub(super) fn unit(
        server: &GameServer,
        unit: &UnitBase,
        mount: bool,
        movement: &UnitMove,
        now: i64,
    ) -> Self {
        let data = &server.game_data.systems;
        let model = data.ai.ai.actor_model(unit.model_id);
        let swimming = unit.is_under_water;
        // A deploy starts with a lift even when the previous movement packet was grounded.
        let mut glide_speed = 0.0_f32;
        if !movement
            .actor_flags
            .contains(MoveTypeActorFlags::STANDING_ON_SOLID)
            && (unit.skill_state.airborne
                || matches!(
                    movement.stance,
                    GameStanceType::COMBAT2 | GameStanceType::FLY
                ))
        {
            for effect in &unit.buffs.effects {
                if let Some(&speed) = server
                    .game_data
                    .skills
                    .gliding_fast_speeds
                    .get(&effect.template.id)
                {
                    glide_speed = glide_speed.max(speed);
                } else if data
                    .skills
                    .buff(effect.template.id)
                    .is_some_and(|b| b.gliding)
                {
                    // The fastest authored 1.2 glider, used when the compact lacks the column.
                    glide_speed = glide_speed.max(16.0);
                }
            }
        }
        let stance = if swimming {
            GameStanceType::SWIM
        } else {
            GameStanceType::RELAXED
        };
        let speed = model
            .and_then(|m| {
                m.stance(stance)
                    .or_else(|| m.stance(GameStanceType::COMBAT))
            })
            .map(|s| s.max_speed)
            .filter(|s| s.is_finite() && *s > 0.0)
            // The regular player and swim stances in the 1.2 game_stances table.
            .unwrap_or(if swimming {
                3.0
            } else if mount {
                10.0
            } else {
                5.4
            });
        let attr = if swimming {
            UnitAttribute::SwimSpeedMul
        } else {
            UnitAttribute::MoveSpeedMul
        };
        let speed_mul = unit.calculate_with_bonuses(1000.0, attr, now) as f32 / 1000.0;
        Self {
            speed: glide_speed.max(speed * speed_mul),
            swimming,
            gliding: glide_speed > 0.0,
        }
    }

    pub(super) fn vehicle(server: &GameServer, unit: &UnitBase, now: i64) -> Option<Self> {
        let speed = server
            .game_data
            .systems
            .vehicles
            .vehicle_model(unit.model_id)?
            .velocity;
        if !speed.is_finite() || speed <= 0.0 {
            return None;
        }
        let mul =
            unit.calculate_with_bonuses(1000.0, UnitAttribute::MoveSpeedMul, now) as f32 / 1000.0;
        Some(Self {
            speed: speed * mul,
            swimming: false,
            gliding: false,
        })
    }
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Sample {
    pub(super) speed: f32,
    pub(super) unexplained_up: f32,
    pub(super) descent: f32,
    pub(super) floor_gap: f32,
    pub(super) enforce: bool,
}

impl Sample {
    pub(super) fn measure(
        server: &GameServer,
        world: &WorldInstance,
        pace: Pace,
        before: PositionAndRotation,
        to: (f32, f32, f32),
        supported: bool,
        (global_speed, enforce): (f32, bool),
    ) -> Self {
        let up = (to.2 - before.z).max(0.0);
        let descent = if supported {
            0.0
        } else {
            (before.z - to.2).max(0.0)
        };
        let mut sample = Self {
            speed: (pace.speed * 1.3 + 0.7 + if descent > 0.05 { 0.5 } else { 0.0 })
                .min(global_speed),
            unexplained_up: if supported || pace.gliding || pace.swimming {
                0.0
            } else {
                up
            },
            descent,
            floor_gap: 0.0,
            enforce,
        };
        if supported || pace.swimming {
            return sample;
        }
        let Some(maps) = server.systems.npcs.heightmaps.get_ref() else {
            return sample;
        };
        let Some(map) = maps.template(world.template.id) else {
            return sample;
        };
        let height = |x: f32, y: f32| {
            if !x.is_finite() || !y.is_finite() || x < 0.0 || y < 0.0 {
                return None;
            }
            let (x, y) = (x as i32, y as i32);
            let (cx, cy) = (x / CELL_SIZE, y / CELL_SIZE);
            if !map.cell_has_height_map(cx, cy) || map.grid_is_hole(maps.files(), x / 2, y / 2) {
                return None;
            }
            map.get_cell_height(cx, cy, x, y).ok()
        };
        if let Some(ground) = height(to.0, to.1) {
            if ground > world.template.ocean_level {
                sample.floor_gap = (ground - to.2).max(0.0);
            }
            // Heightmap cells are quantized. A unit moving within the terrain band can
            // gain height between samples while it follows a slope.
            if up > 0.0
                && (to.0 != before.x || to.1 != before.y)
                && (to.2 - ground).abs() <= GROUND_FOLLOW_TOLERANCE
                && height(before.x, before.y).is_some_and(|from_ground| {
                    (before.z - from_ground).abs() <= GROUND_FOLLOW_TOLERANCE
                })
            {
                sample.unexplained_up = 0.0;
            }
        }
        sample
    }
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Budget {
    pub(super) horizontal: f32,
    pub(super) up: f32,
}

impl Budget {
    pub(super) fn refill(&mut self, sample: Sample, dt: f32) {
        let cap = sample.speed * HORIZONTAL_BURST_SECONDS;
        self.horizontal = (self.horizontal + dt * sample.speed).min(cap);
        // A jump can rise by several metres, but subsequent jump flags cannot refill
        // this budget. Landing and descent restore it naturally.
        self.up = (self.up + dt * UP_REFILL_MPS).min(UP_BURST_METRES);
    }

    pub(super) fn excess(self, sample: Sample, cost: Cost) -> Cost {
        Cost {
            horizontal: (cost.horizontal - self.horizontal).max(0.0),
            up: (sample.unexplained_up - self.up).max(0.0),
        }
    }

    pub(super) fn charge(&mut self, sample: Sample, cost: Cost) {
        self.horizontal = (self.horizontal - cost.horizontal).max(0.0);
        self.up = (self.up + sample.descent - sample.unexplained_up).clamp(0.0, UP_BURST_METRES);
    }
}

impl Default for Budget {
    fn default() -> Self {
        Self {
            horizontal: f32::INFINITY,
            up: UP_BURST_METRES,
        }
    }
}

#[derive(Debug)]
pub(super) struct Report {
    pub(super) cost: Cost,
    pub(super) allowance: Budget,
    pub(super) sample: Sample,
}

impl Report {
    pub(super) fn below_floor(sample: Sample) -> bool {
        sample.floor_gap > FLOOR_TOLERANCE
    }

    /// A corrected move is a warning. An audit-only report is diagnostic, like the other
    /// `sus` audits, so it only appears when that target is enabled at debug.
    pub(super) fn log(&self, me: &crate::world::PlayerRef, obj_id: u32) {
        macro_rules! report {
            ($level:ident) => {
                tracing::$level!(
                    target: "sus",
                    character_id = me.character_id,
                    obj_id,
                    measured_horizontal_m = self.cost.horizontal,
                    allowed_horizontal_m = self.allowance.horizontal,
                    allowed_horizontal_mps = self.sample.speed,
                    unexplained_up_m = self.sample.unexplained_up,
                    allowed_up_m = self.allowance.up,
                    below_terrain_m = self.sample.floor_gap,
                    allowed_below_terrain_m = FLOOR_TOLERANCE,
                    enforced = self.sample.enforce,
                    "Movement exceeded the per-unit envelope"
                )
            };
        }
        if self.sample.enforce {
            report!(warn);
        } else {
            report!(debug);
        }
    }
}
