//! 3.5 client level-design spawn sources (`Data/Worlds/<world>/level_design`).
//!
//! The 3.5 world places NPCs and doodads in the client's level editor data, not in the
//! pre-exported `npc_spawns*.json` / `doodad_spawns*.json` files:
//!
//! * `level_design/zone/{zoneKey}/{zone_server,editor,world_server}/npc_spawners.g`:
//!   one `spawner` block per placement. `spawnerType` is an `npc_spawners` template id, the
//!   placement's `spawnerId` is the editor's placement id; points / triangles are zone-local
//!   (continent = zone origin * 1024 + local). Patrol paths are names in the zone's
//!   `editor/npc.xml` (read lazily by the AI, see `systems::ai::geodata::manager`).
//! * `level_design/cells/{cellX}_{cellY}/doodad.g`: one `doodad` block per placement
//!   (cell-local coordinates; continent = cell * 1024 + local; `type` is the doodad template
//!   id, `family` the logic family, `ori` the orientation quaternion).
//!
//! The JSON loaders remain as fallback and skip rows duplicating a `.g` placement (same unit
//! and authored position), like the C# `ClientNpcSpawnerLoader` + `SpawnManager.Load`.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use super::*;
use crate::data::world_templates::WorldSpawnPosition;
use crate::models::transform::{PositionAndRotation, Quaternion};
use crate::systems::npcs::doodad::spawner::{DoodadSpawner, DoodadSpawnerDef, SpawnerBase};
use crate::systems::npcs::schedule::PeriodStatus;
use crate::systems::npcs::spawn_manager;
use crate::systems::skills::controllers::Vec3;

/// One node of an indentation-based level-design `.g` text file (`npc_spawners.g`,
/// `doodad.g`, `spawn_point.g`, ...): four spaces (or one tab) per nesting level.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GNode {
    pub name: String,
    /// Everything after the keyword, trimmed (`( x 1, y 2, z 3 )`, `188807`, ...).
    pub value: String,
    pub children: Vec<GNode>,
}

impl GNode {
    pub fn child(&self, name: &str) -> Option<&GNode> {
        self.children.iter().find(|c| c.name == name)
    }

    pub fn child_value(&self, name: &str) -> Option<&str> {
        self.child(name).map(|c| c.value.as_str())
    }

    pub fn children_named<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a GNode> {
        self.children.iter().filter(move |c| c.name == name)
    }

    pub fn child_u32(&self, name: &str) -> Option<u32> {
        self.child_value(name).and_then(|v| v.trim().parse().ok())
    }

    pub fn child_f32(&self, name: &str) -> Option<f32> {
        self.child_value(name).and_then(parse_f32)
    }
}

/// Parses one `.g` text document into its top-level nodes.
pub fn parse_g_text(text: &str) -> Vec<GNode> {
    fn open_node(stack: &mut [GNode], roots: &mut Vec<GNode>, node: GNode) {
        if let Some(parent) = stack.last_mut() {
            parent.children.push(node);
        } else {
            roots.push(node);
        }
    }

    let mut roots: Vec<GNode> = Vec::new();
    let mut stack: Vec<GNode> = Vec::new();
    for raw_line in text.split('\n') {
        let line = raw_line.trim_end_matches(['\r', ' ', '\t']);
        if line.is_empty() {
            continue;
        }
        let mut indent = 0usize;
        let mut index = 0usize;
        for b in line.bytes() {
            match b {
                b' ' => indent += 1,
                b'\t' => indent += 4,
                _ => break,
            }
            index += 1;
        }
        let content = &line[index..];
        // Hand-written files sometimes brace a block ("spawner { : }"); braces carry no data.
        if content == "{" || content == "}" {
            continue;
        }
        let cut = content.find([' ', '(']).unwrap_or(content.len());
        let name = content[..cut].to_string();
        let value = content[cut..].trim().to_string();
        // A deeper jump than one level (sloppy indentation) attaches to the deepest open node.
        let depth = (indent / 4).min(stack.len());
        while stack.len() > depth {
            if let Some(done) = stack.pop() {
                open_node(&mut stack, &mut roots, done);
            }
        }
        stack.push(GNode {
            name,
            value,
            children: Vec::new(),
        });
    }
    while let Some(done) = stack.pop() {
        open_node(&mut stack, &mut roots, done);
    }
    roots
}

fn parse_f32(text: &str) -> Option<f32> {
    text.trim().parse::<f32>().ok().filter(|v| v.is_finite())
}

/// Decodes `( x 1.5, y 2, z 3 )` / `( x 1.5, y 2, z 3, w 1 )` into key/value pairs.
fn tuple_fields(value: &str) -> Vec<(&str, &str)> {
    let value = value.trim();
    let Some(open) = value.find('(') else {
        return Vec::new();
    };
    let Some(close) = value.rfind(')') else {
        return Vec::new();
    };
    if close <= open {
        return Vec::new();
    }
    value[open + 1..close]
        .split(',')
        .filter_map(|part| {
            let part = part.trim();
            let split = part.find(char::is_whitespace)?;
            let key = part[..split].trim();
            let val = part[split..].trim().trim_start_matches(':').trim();
            (!key.is_empty() && !val.is_empty()).then_some((key, val))
        })
        .collect()
}

fn tuple_field<'a>(fields: &[(&'a str, &'a str)], key: &str) -> Option<&'a str> {
    fields.iter().find(|(k, _)| *k == key).map(|(_, v)| *v)
}

fn tuple_f32(fields: &[(&str, &str)], key: &str) -> Option<f32> {
    tuple_field(fields, key).and_then(parse_f32)
}

/// `( x 1, y 2, z 3 )` -> vector; `None` unless all three are finite numbers.
pub fn parse_vec3_tuple(value: &str) -> Option<Vec3> {
    let fields = tuple_fields(value);
    Some(Vec3::new(
        tuple_f32(&fields, "x")?,
        tuple_f32(&fields, "y")?,
        tuple_f32(&fields, "z")?,
    ))
}

/// `( x 0, y 0, z 0.5, w 0.5 )` -> quaternion; `w` defaults to 1.
fn parse_quaternion(value: &str) -> Option<[f32; 4]> {
    let fields = tuple_fields(value);
    Some([
        tuple_f32(&fields, "x")?,
        tuple_f32(&fields, "y")?,
        tuple_f32(&fields, "z")?,
        tuple_f32(&fields, "w").unwrap_or(1.0),
    ])
}

fn parse_cell_dir(name: &str) -> Option<(i32, i32)> {
    let (x, y) = name.split_once('_')?;
    Some((x.parse().ok()?, y.parse().ok()?))
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClientNpcPoint {
    pub position: Vec3,
    pub yaw: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClientNpcTriangle {
    pub a: Vec3,
    pub b: Vec3,
    pub c: Vec3,
    pub rate: f32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientNpcPath {
    pub name: String,
    pub point_no: i32,
}

/// One `spawner` block of a zone's `npc_spawners.g` (editor-local coordinates).
#[derive(Debug, Clone, PartialEq)]
pub struct ClientNpcSpawner {
    pub spawner_id: u32,
    pub spawner_type: u32,
    pub is_area: bool,
    pub points: Vec<ClientNpcPoint>,
    pub triangles: Vec<ClientNpcTriangle>,
    pub paths: Vec<ClientNpcPath>,
}

impl ClientNpcSpawner {
    /// One authored point (or a random point of an area's triangulation) and its yaw.
    fn pick_point(&self) -> Option<(Vec3, f32)> {
        if self.is_area && !self.triangles.is_empty() {
            let total: f32 = self.triangles.iter().map(|t| t.rate.max(0.0)).sum();
            let tri = if total > 0.0 {
                let mut roll = rand::random::<f32>() * total;
                let mut chosen = self.triangles.last().expect("non-empty");
                for t in &self.triangles {
                    roll -= t.rate.max(0.0);
                    if roll <= 0.0 {
                        chosen = t;
                        break;
                    }
                }
                chosen
            } else {
                let index = (rand::random::<f32>() * self.triangles.len() as f32)
                    .floor()
                    .min((self.triangles.len() - 1) as f32) as usize;
                &self.triangles[index]
            };
            let r1 = rand::random::<f32>();
            let r2 = rand::random::<f32>();
            let sqrt_r1 = r1.sqrt();
            let a = 1.0 - sqrt_r1;
            let b = sqrt_r1 * (1.0 - r2);
            let c = sqrt_r1 * r2;
            let position = Vec3::new(
                a * tri.a.x + b * tri.b.x + c * tri.c.x,
                a * tri.a.y + b * tri.b.y + c * tri.c.y,
                a * tri.a.z + b * tri.b.z + c * tri.c.z,
            );
            let yaw = self.points.first().map_or(0.0, |p| p.yaw);
            return Some((position, yaw));
        }
        let point = if self.points.len() > 1 {
            let index = (rand::random::<f32>() * self.points.len() as f32)
                .floor()
                .min((self.points.len() - 1) as f32) as usize;
            self.points[index]
        } else {
            *self.points.first()?
        };
        Some((point.position, point.yaw))
    }
}

/// Parses a zone's `npc_spawners.g`; malformed blocks (missing id/type/point) are skipped.
pub fn parse_npc_spawners(text: &str) -> Vec<ClientNpcSpawner> {
    let mut out = Vec::new();
    for node in parse_g_text(text) {
        if node.name != "spawner" {
            continue;
        }
        let Some(spawner_id) = node.child_u32("spawnerId") else {
            continue;
        };
        let Some(spawner_type) = node.child_u32("spawnerType") else {
            continue;
        };
        let mut points = Vec::new();
        if let Some(points_node) = node.child("points") {
            for point in points_node.children_named("point") {
                let Some(position) = point.child_value("pos").and_then(parse_vec3_tuple) else {
                    continue;
                };
                let yaw = point.child_f32("zRot").unwrap_or(0.0);
                points.push(ClientNpcPoint { position, yaw });
            }
        }
        // A block that names its position directly ("pos : / zRot :" without a points list).
        if points.is_empty() {
            if let Some(position) = node.child_value("pos").and_then(parse_vec3_tuple) {
                let yaw = node.child_f32("zRot").unwrap_or(0.0);
                points.push(ClientNpcPoint { position, yaw });
            }
        }
        if points.is_empty() {
            continue;
        }
        let is_area = node
            .child_value("spawnAreaType")
            .is_some_and(|v| v.eq_ignore_ascii_case("area"));
        let mut triangles = Vec::new();
        if let Some(tri_infos) = node.child("triInfos") {
            for tri in tri_infos.children_named("triInfo") {
                let read = |key| tri.child_value(key).and_then(parse_vec3_tuple);
                let (Some(a), Some(b), Some(c)) = (read("v1"), read("v2"), read("v3")) else {
                    continue;
                };
                triangles.push(ClientNpcTriangle {
                    a,
                    b,
                    c,
                    rate: tri.child_f32("areaRate").unwrap_or(0.0),
                });
            }
        }
        let mut paths = Vec::new();
        if let Some(paths_node) = node.child("paths") {
            for path in paths_node.children_named("path") {
                let fields = tuple_fields(&path.value);
                let Some(name) = tuple_field(&fields, "pathName").filter(|n| !n.is_empty()) else {
                    continue;
                };
                let point_no = tuple_field(&fields, "pointNo")
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(0);
                paths.push(ClientNpcPath {
                    name: name.to_string(),
                    point_no,
                });
            }
        }
        out.push(ClientNpcSpawner {
            spawner_id,
            spawner_type,
            is_area,
            points,
            triangles,
            paths,
        });
    }
    out
}

/// One `doodad` block of a cell's `doodad.g` (cell-local coordinates).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClientDoodad {
    pub template_id: u32,
    pub family_id: u32,
    pub position: Vec3,
    pub orientation: [f32; 4],
    pub scale: f32,
}

/// Full `(roll, pitch, yaw)` in radians from a level-design orientation quaternion
/// `ori ( x, y, z, w )`: `PositionAndRotation.FromQuaternion` (the retail 3.5
/// `ZoneDoodadPlacementCatalog.EulerDegreesFromOri` uses the same conversion and then
/// converts to degrees). Ladders / leaning props carry their tilt in `x`/`y`, so dropping
/// them would stand those doodads upright.
pub fn euler_from_quaternion(q: [f32; 4]) -> (f32, f32, f32) {
    PositionAndRotation::rotation_from_quaternion(Quaternion {
        x: q[0],
        y: q[1],
        z: q[2],
        w: q[3],
    })
}

/// Parses a cell's `doodad.g`; blocks without a template type or position are skipped.
pub fn parse_doodad_g(text: &str) -> Vec<ClientDoodad> {
    let mut out = Vec::new();
    for node in parse_g_text(text) {
        if node.name != "doodad" {
            continue;
        }
        let Some(template_id) = node.child_u32("type") else {
            continue;
        };
        let Some(position) = node.child_value("pos").and_then(parse_vec3_tuple) else {
            continue;
        };
        let orientation = node
            .child_value("ori")
            .and_then(parse_quaternion)
            .unwrap_or([0.0, 0.0, 0.0, 1.0]);
        let scale = node.child_f32("scale").unwrap_or(1.0);
        out.push(ClientDoodad {
            template_id,
            family_id: node.child_u32("family").unwrap_or(0),
            position,
            orientation,
            scale: if scale > 0.0 { scale } else { 1.0 },
        });
    }
    out
}

/// `(zone-local point, yaw)` in continent coordinates.
fn zone_world_position(
    local: Vec3,
    yaw: f32,
    origin_x: f32,
    origin_y: f32,
    world_id: u32,
    zone_id: u32,
) -> WorldSpawnPosition {
    WorldSpawnPosition {
        world_id,
        zone_id,
        x: local.x + origin_x,
        y: local.y + origin_y,
        z: local.z,
        yaw,
        pitch: 0.0,
        roll: 0.0,
    }
}

impl SpawnManager {
    /// Adds the client `npc_spawners.g` placements of every zone of this world.
    pub(super) fn load_client_npc_spawns(
        &self,
        server: &GameServer,
        world_path: &Path,
        exists: &TemplateExists<'_>,
        stats: &mut LoadStats,
        stored: &mut HashMap<u32, Vec<(f32, f32, f32)>>,
    ) {
        let zone_root = world_path.join("level_design").join("zone");
        let mut seen_spawner_ids: HashSet<u32> = HashSet::new();
        for (&zone_key, zone) in &self.world.template.xml_world.zones {
            let Some((text, _path)) = first_existing_spawner_file(&zone_root, zone_key) else {
                continue;
            };
            stats.client_npc_files += 1;
            let origin_x = zone.origin_x as f32 * 1024.0;
            let origin_y = zone.origin_y as f32 * 1024.0;
            for placement in parse_npc_spawners(&text) {
                stats.client_npc_entries += 1;
                if seen_spawner_ids.contains(&placement.spawner_id) {
                    stats.client_npc_duplicates += 1;
                    continue;
                }
                let Some(template) = server
                    .game_data
                    .systems
                    .npcs
                    .npc_spawners
                    .get_npc_spawner_template(placement.spawner_type)
                else {
                    stats.client_npc_missing_templates += 1;
                    continue;
                };
                if spawner_skip(&self.world.template.name, &template).is_some() {
                    stats.client_npc_skipped += 1;
                    continue;
                }
                let Some(member) = template.npcs.first() else {
                    stats.client_npc_missing_templates += 1;
                    continue;
                };
                let member_id = member.member_id;
                if !(exists.npc)(member_id) {
                    stats.client_npc_missing_npcs += 1;
                    continue;
                }
                let Some((local, yaw)) = placement.pick_point() else {
                    continue;
                };
                // C# `ClientNpcSpawnerLoader`: `AnchorPlacementPoint(points, local)` is the
                // authored placement anchor that `editor/npc.xml` routes are laid out from.
                let anchor_local = if placement.points.is_empty() {
                    local
                } else {
                    crate::systems::ai::behaviors::anchor_placement_point(
                        &placement
                            .points
                            .iter()
                            .map(|p| p.position)
                            .collect::<Vec<_>>(),
                        local,
                    )
                    .unwrap_or(local)
                };
                let position =
                    zone_world_position(local, yaw, origin_x, origin_y, self.world.id, zone_key);
                let (x, y, z) = (position.x, position.y, position.z);
                if stored.get(&member_id).is_some_and(|list| {
                    list.iter().any(|&(sx, sy, sz)| {
                        (sx - x).abs() < 2.0 && (sy - y).abs() < 2.0 && (sz - z).abs() < 2.0
                    })
                }) {
                    stats.client_npc_duplicates += 1;
                    continue;
                }
                stored.entry(member_id).or_default().push((x, y, z));
                seen_spawner_ids.insert(placement.spawner_id);
                let follow_path = placement
                    .paths
                    .first()
                    .map_or_else(String::new, |p| p.name.clone());
                let mut inner = self.inner();
                let spawner = NpcSpawner::new(
                    NpcSpawnerInit {
                        id: inner.next_id,
                        // Ordinary placements keep the spawner template id, which is the
                        // schedule key the Rust spawner consults.
                        spawner_id: placement.spawner_type,
                        unit_id: member_id,
                        follow_path,
                        follow_npc: 0,
                        respawn_time: 15,
                        despawn_time: 20,
                        special_link: String::new(),
                        count: 1,
                        npc_spawner_ids: vec![placement.spawner_type],
                        parent_world: Some(self.world.id),
                        template: Some(template.clone()),
                        spawnable_npcs: Vec::new(),
                    },
                    NpcSpawnerShared::new(position),
                );
                spawner.mark_placement();
                spawner.shared().set_placement_anchor_local(anchor_local);
                spawner.initialize_spawnable_npcs(Some(template.as_ref()));
                inner.next_id += 1;
                let key = inner.next_id;
                inner
                    .npc_spawners
                    .entry(key)
                    .or_insert_with(|| vec![Arc::new(spawner)]);
                stats.client_npc_spawners += 1;
            }
        }
        if stats.client_npc_spawners > 0 || stats.client_npc_missing_templates > 0 {
            tracing::info!(
                "Client npc_spawners.g for {}: {} files, {} placements, {} spawners (missing templates {}, skipped {}, duplicates {}, missing npcs {})",
                self.world.template.name,
                stats.client_npc_files,
                stats.client_npc_entries,
                stats.client_npc_spawners,
                stats.client_npc_missing_templates,
                stats.client_npc_skipped,
                stats.client_npc_duplicates,
                stats.client_npc_missing_npcs
            );
        }
    }

    /// Adds the client `level_design/cells/*/doodad.g` placements of this world.
    ///
    /// Classification follows the retail `MapDoodadPlantRules.Decide` (LevelPack source):
    /// * `template.group_id == 47` (`DoodadGroupId.Unused`, editor/QA props) is never planted;
    /// * templates named by a tower-defense `DoodadAlmighty` spawn target are spawned only by
    ///   the tower-defense wave runtime;
    /// * types listed in a cell's `ignore_doodad_spawners*.g` / `doodad_open*.g` are event
    ///   stands, not permanent boot plants: they are skipped when they have no game schedule,
    ///   and registered only when the schedule exists (so a `NotStarted` window can wake the
    ///   `DoodadSpawner` through its cron, while an `Ended` window is dead and skipped).
    pub(super) fn load_client_doodad_spawns(
        &self,
        server: &GameServer,
        world_path: &Path,
        exists: &TemplateExists<'_>,
        stats: &mut LoadStats,
        stored: &mut HashMap<u32, Vec<(f32, f32, f32)>>,
    ) {
        let cells_root = world_path.join("level_design").join("cells");
        let tower_doodad_targets: HashSet<u32> = server
            .game_data
            .systems
            .instances
            .tower_defs
            .progs
            .values()
            .flat_map(|prog| prog.spawn_targets.iter())
            .filter(|target| target.spawn_target_type == "DoodadAlmighty")
            .map(|target| target.spawn_target_id)
            .collect();
        let schedule = &server.game_data.systems.npcs.schedule;
        let doodad_data = &server.game_data.systems.npcs.doodad;
        const DOODAD_GROUP_UNUSED: u32 = 47;
        for (cell_x, cell_y, cell_dir) in doodad_g_files(&cells_root) {
            let path = cell_dir.join("doodad.g");
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            if text.trim().is_empty() || text.trim() == "\u{feff}" {
                continue;
            }
            stats.client_doodad_files += 1;
            let ignored_types = cell_ignored_doodad_types(&cell_dir);
            let origin_x = cell_x as f32 * 1024.0;
            let origin_y = cell_y as f32 * 1024.0;
            for doodad in parse_doodad_g(&text) {
                stats.client_doodad_entries += 1;
                let template_id = doodad.template_id;
                if !(exists.doodad)(template_id) {
                    stats.client_doodad_missing_templates += 1;
                    continue;
                }
                if doodad_data
                    .template(template_id)
                    .is_some_and(|t| t.group_id == DOODAD_GROUP_UNUSED)
                {
                    stats.client_doodad_skipped_unused_group += 1;
                    continue;
                }
                if tower_doodad_targets.contains(&template_id) {
                    stats.client_doodad_skipped_tower_targets += 1;
                    continue;
                }
                if ignored_types.contains(&template_id) {
                    let id = template_id as i32;
                    let scheduled = schedule.check_doodad_in_schedule_spawners(id)
                        && schedule.check_doodad_in_game_schedules(template_id);
                    let status = if scheduled {
                        schedule.period_status_doodad(id, spawn_manager::unix_now())
                    } else {
                        PeriodStatus::NotFound
                    };
                    match status {
                        PeriodStatus::NotStarted | PeriodStatus::InProgress => {}
                        // Pure ignore-list rows and stale ended windows are not boot plants
                        // (the retail LevelPack path arms only `NotStarted` via cron).
                        PeriodStatus::NotFound | PeriodStatus::Ended => {
                            stats.client_doodad_ignored_permanent += 1;
                            continue;
                        }
                    }
                }
                let x = doodad.position.x + origin_x;
                let y = doodad.position.y + origin_y;
                let z = doodad.position.z;
                if stored.get(&template_id).is_some_and(|list| {
                    list.iter().any(|&(sx, sy, sz)| {
                        (sx - x).abs() < 0.01 && (sy - y).abs() < 0.01 && (sz - z).abs() < 0.01
                    })
                }) {
                    stats.client_doodad_duplicates += 1;
                    continue;
                }
                stored.entry(template_id).or_default().push((x, y, z));
                let (roll, pitch, yaw) = euler_from_quaternion(doodad.orientation);
                let mut position = WorldSpawnPosition {
                    world_id: self.world.id,
                    zone_id: 0,
                    x,
                    y,
                    z,
                    yaw,
                    pitch,
                    roll,
                };
                self.fix_position(&mut position, false);
                let mut def = DoodadSpawnerDef {
                    base: SpawnerBase {
                        unit_id: template_id,
                        position,
                        ..SpawnerBase::default()
                    },
                    scale: doodad.scale,
                    count: 1,
                    related_ids: None,
                    family_id: doodad.family_id,
                    respawn_doodad_template_id: 0,
                    initial_func_group_id: 0,
                };
                let mut inner = self.inner();
                def.base.id = inner.next_id;
                let key = inner.next_id;
                inner
                    .doodad_spawners
                    .insert(key, Arc::new(DoodadSpawner::new(def, Some(self.world.id))));
                inner.next_id += 1;
                stats.client_doodad_spawners += 1;
            }
        }
        if stats.client_doodad_spawners > 0 || stats.client_doodad_missing_templates > 0 {
            tracing::info!(
                "Client level_design/cells doodad.g for {}: {} files, {} placements, {} spawners (missing templates {}, duplicates {}, ignored permanent {}, unused group {}, tower targets {})",
                self.world.template.name,
                stats.client_doodad_files,
                stats.client_doodad_entries,
                stats.client_doodad_spawners,
                stats.client_doodad_missing_templates,
                stats.client_doodad_duplicates,
                stats.client_doodad_ignored_permanent,
                stats.client_doodad_skipped_unused_group,
                stats.client_doodad_skipped_tower_targets
            );
        }
    }
}

/// `ZoneDoodadPlacementCatalog.IsIgnoreListFileName`: `doodad_open*.g` or any `*.g` name carrying
/// both `ignore` and `doodad` (`ignore_doodad_spawners_01.g`).
fn is_ignore_list_file_name(file_name: &str) -> bool {
    let lower = file_name.to_ascii_lowercase();
    lower.starts_with("doodad_open")
        || (lower.contains("ignore") && lower.contains("doodad") && lower.ends_with(".g"))
}

/// `doodadType <id>` entries of a cell's ignore / open list.
fn parse_ignore_doodad_types(text: &str) -> HashSet<u32> {
    let mut out = HashSet::new();
    fn collect(node: &GNode, out: &mut HashSet<u32>) {
        if node.name == "doodadType" {
            if let Ok(id) = node.value.trim().parse::<u32>() {
                if id != 0 {
                    out.insert(id);
                }
            }
        }
        for child in &node.children {
            collect(child, out);
        }
    }
    for node in parse_g_text(text) {
        collect(&node, &mut out);
    }
    out
}

fn cell_ignored_doodad_types(cell_dir: &Path) -> HashSet<u32> {
    let Ok(entries) = std::fs::read_dir(cell_dir) else {
        return HashSet::new();
    };
    let mut out = HashSet::new();
    for entry in entries.filter_map(Result::ok) {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if !is_ignore_list_file_name(&name) || !entry.file_type().is_ok_and(|t| t.is_file()) {
            continue;
        }
        if let Ok(text) = std::fs::read_to_string(entry.path()) {
            out.extend(parse_ignore_doodad_types(&text));
        }
    }
    out
}

/// First readable `npc_spawners.g` of a zone (`zone_server`, `editor`, `world_server`, as the
/// C# `ClientNpcSpawnerLoader`).
fn first_existing_spawner_file(zone_root: &Path, zone_key: u32) -> Option<(String, PathBuf)> {
    let zone_dir = zone_root.join(zone_key.to_string());
    for sub in ["zone_server", "editor", "world_server"] {
        let path = zone_dir.join(sub).join("npc_spawners.g");
        if !path.is_file() {
            continue;
        }
        let text = std::fs::read_to_string(&path).ok()?;
        return (!text.trim().is_empty() && text.trim() != "\u{feff}").then_some((text, path));
    }
    None
}

/// `cells/{x}_{y}` directories carrying a `doodad.g`, sorted by cell so object ids are
/// deterministic.
fn doodad_g_files(cells_root: &Path) -> Vec<(i32, i32, PathBuf)> {
    let Ok(entries) = std::fs::read_dir(cells_root) else {
        return Vec::new();
    };
    let mut cells: Vec<(i32, i32, PathBuf)> = entries
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter_map(|e| {
            let name = e.file_name();
            let (x, y) = parse_cell_dir(&name.to_string_lossy())?;
            let path = e.path();
            path.join("doodad.g").is_file().then_some((x, y, path))
        })
        .collect();
    cells.sort_by_key(|&(x, y, _)| (x, y));
    cells
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn g_text_parser_builds_the_indentation_tree() {
        let roots = parse_g_text(
            "spawner\n\tspawnerId 7\n\tpoints\n\t\tpoint\n\t\t\tpos ( x 1, y 2, z 3 )\n\t\t\tzRot 0.5\n\t\tpoint\n\t\t\tpos ( x 4, y 5, z 6 )\n\t\t\tzRot 1.0\nspawner {\n    spawnerId 8\n}\n",
        );
        assert_eq!(roots.len(), 2);
        let first = &roots[0];
        assert_eq!(first.child_u32("spawnerId"), Some(7));
        let points: Vec<_> = first
            .child("points")
            .unwrap()
            .children_named("point")
            .collect();
        assert_eq!(points.len(), 2);
        assert_eq!(
            points[0].child_value("pos").and_then(parse_vec3_tuple),
            Some(Vec3::new(1.0, 2.0, 3.0))
        );
        assert_eq!(points[1].child_f32("zRot"), Some(1.0));
        assert_eq!(roots[1].child_u32("spawnerId"), Some(8));
    }

    #[test]
    fn npc_spawners_g_reads_points_areas_and_paths() {
        let text = r#"
spawner
    spawnerId 188807
    spawnAreaType point
    spawnerType 21292
    points
        point
            pos ( x 1348.79, y 2287.86, z 744.883 )
            zRot 0.296706
    paths
        path ( pathName AIPath_355_tanne_91, pointNo 3 )
spawner
    spawnerId 188808
    spawnAreaType area
    spawnerType 21296
    points
        point
            pos ( x 10, y 10, z 5 )
            zRot 0.25
        point
            pos ( x 20, y 10, z 5 )
            zRot 0.25
        point
            pos ( x 10, y 20, z 5 )
            zRot 0.25
    triInfos
        triInfo
            v1 ( x 10, y 10, z 5 )
            v2 ( x 20, y 10, z 5 )
            v3 ( x 10, y 20, z 5 )
            areaRate 0.75
spawner
    spawnAreaType point
    spawnerId 2
    spawnerType 3
spawner
    spawnerId 3
    spawnerType 4
    pos ( x 7, y 8, z 9 )
    zRot 1.5
"#;
        let list = parse_npc_spawners(text);
        assert_eq!(list.len(), 3, "the block without points is skipped");
        let first = &list[0];
        assert_eq!(
            (first.spawner_id, first.spawner_type, first.is_area),
            (188807, 21292, false)
        );
        assert_eq!(first.points.len(), 1);
        assert_eq!(
            first.points[0].position,
            Vec3::new(1348.79, 2287.86, 744.883)
        );
        assert_eq!(first.points[0].yaw, 0.296706);
        assert_eq!(
            first.paths,
            vec![ClientNpcPath {
                name: "AIPath_355_tanne_91".into(),
                point_no: 3
            }]
        );

        let area = &list[1];
        assert!(area.is_area);
        assert_eq!(area.triangles.len(), 1);
        assert_eq!(area.triangles[0].rate, 0.75);
        let (position, yaw) = area.pick_point().expect("area point");
        assert!((10.0..=20.0).contains(&position.x));
        assert!((10.0..=20.0).contains(&position.y));
        assert!((position.x - 10.0) + (position.y - 10.0) <= 10.0 + 1e-4);
        assert_eq!(yaw, 0.25);

        let direct = &list[2];
        assert_eq!(direct.points.len(), 1);
        assert_eq!(direct.points[0].position, Vec3::new(7.0, 8.0, 9.0));
        assert_eq!(direct.points[0].yaw, 1.5);
    }

    #[test]
    fn doodad_g_reads_type_family_scale_and_full_orientation() {
        let text = r#"
doodad
    category 17
    type 6805
    family 0
    vegetation false
    pos ( x 780.95, y 857.587, z 193.318 )
    ori ( x 0, y 0, z 0.147809, w 0.989016 )
    scale 1
doodad
    category 17
    type 50001
    family 50000
    vegetation true
    pos ( x 10, y 20, z 30 )
    ori ( x 0, y 0, z 0.7071068, w 0.7071068 )
    scale 2.5
doodad
    category 17
    pos ( x 1, y 2, z 3 )
"#;
        let list = parse_doodad_g(text);
        assert_eq!(list.len(), 2, "a block without type is skipped");
        assert_eq!(
            (list[0].template_id, list[0].family_id, list[0].scale),
            (6805, 0, 1.0)
        );
        assert_eq!(list[0].position, Vec3::new(780.95, 857.587, 193.318));
        assert!(
            (euler_from_quaternion(list[0].orientation).2 - 0.296_62).abs() < 1e-4,
            "yaw is the editor orientation about the vertical axis"
        );
        assert_eq!(
            (list[1].template_id, list[1].family_id, list[1].scale),
            (50001, 50000, 2.5)
        );
        assert!(
            (euler_from_quaternion(list[1].orientation).2 - std::f32::consts::FRAC_PI_2).abs()
                < 1e-5
        );
        assert_eq!(euler_from_quaternion([0.0, 0.0, 0.0, 1.0]), (0.0, 0.0, 0.0));
        assert_eq!(parse_cell_dir("007_018"), Some((7, 18)));
        assert_eq!(parse_cell_dir("bad"), None);
    }

    #[test]
    fn euler_from_quaternion_keeps_ladder_tilt() {
        // A ladder placement from `cells/015_014/doodad.g`: its lean is in ori x/y, not yaw.
        let ladder = [0.0717073, -0.004606, 0.114034, 0.990875];
        let (roll, pitch, yaw) = euler_from_quaternion(ladder);
        assert!(
            roll > 0.1 && pitch.abs() > 0.02 && yaw > 0.2,
            "tilt must survive: roll={roll} pitch={pitch} yaw={yaw}"
        );
        // Euler -> quaternion -> Euler round trip matches `PositionAndRotation.FromQuaternion`.
        let source = PositionAndRotation::new(0.0, 0.0, 0.0, 0.1, 0.2, 0.3);
        let q = source.to_quaternion();
        let (r, p, y) = euler_from_quaternion([q.x, q.y, q.z, q.w]);
        assert!((r - 0.1).abs() < 1e-5 && (p - 0.2).abs() < 1e-5 && (y - 0.3).abs() < 1e-5);
        // Gimbal-locked pitch keeps the retail clamp (`CopySign(TwoPi, sinP)`).
        let (_, locked_pitch, _) = euler_from_quaternion([0.0, 0.7071068, 0.0, 0.7071068]);
        assert!(
            (locked_pitch.abs() - std::f32::consts::TAU).abs() < 1e-5,
            "locked pitch={locked_pitch}"
        );
    }

    #[test]
    fn zone_and_cell_coordinates_add_the_origin_in_metres() {
        let p = zone_world_position(Vec3::new(1.0, 2.0, 3.0), 0.5, 2048.0, 3072.0, 0, 129);
        assert_eq!(
            (p.x, p.y, p.z, p.yaw, p.zone_id, p.world_id),
            (2049.0, 3074.0, 3.0, 0.5, 129, 0)
        );
    }

    /// The shipped 3.5 `main_world` level design parses (skipped if the data is absent).
    #[test]
    fn shipped_main_world_level_design_parses() {
        let ld =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("app/Data/Worlds/main_world/level_design");
        if !ld.is_dir() {
            return;
        }
        let zone_355 = std::fs::read_to_string(ld.join("zone/355/editor/npc_spawners.g"))
            .expect("zone 355 npc_spawners.g");
        let npcs = parse_npc_spawners(&zone_355);
        assert!(npcs.len() > 100, "zone 355 placements: {}", npcs.len());
        let sample = npcs
            .iter()
            .find(|s| s.spawner_id == 188807)
            .expect("sample placement 188807");
        assert_eq!(sample.spawner_type, 21292);
        assert_eq!(
            sample.points[0].position,
            Vec3::new(1348.79, 2287.86, 744.883)
        );

        let cells = doodad_g_files(&ld.join("cells"));
        assert!(cells.len() > 400, "doodad.g cells: {}", cells.len());
        let text = std::fs::read_to_string(ld.join("cells/007_008/doodad.g")).unwrap();
        let doodads = parse_doodad_g(&text);
        assert!(
            doodads.len() > 100,
            "cell 007_008 doodads: {}",
            doodads.len()
        );
        assert_eq!(
            (doodads[0].template_id, doodads[0].position),
            (320, Vec3::new(780.95, 857.587, 193.318))
        );

        // Retail ignore/open lists: `ignore_doodad_spawners_01.g` and `doodad_open_*.g`.
        let cell = ld.join("cells/022_025");
        let ignored = cell_ignored_doodad_types(&cell);
        assert!(
            ignored.contains(&6805),
            "doodad_open_02.g types: {ignored:?}"
        );
        assert!(is_ignore_list_file_name("ignore_doodad_spawners_01.g"));
        assert!(is_ignore_list_file_name("doodad_open_03.g"));
        assert!(!is_ignore_list_file_name("doodad.g"));
        assert_eq!(
            parse_ignore_doodad_types("ignore_spawners\n    doodadType 8411\n    doodadType 0\n"),
            HashSet::from([8411])
        );
    }
}
