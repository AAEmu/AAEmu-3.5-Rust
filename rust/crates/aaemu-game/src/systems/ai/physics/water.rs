//! `Models/Game/World/WaterBodies` + `WaterBodyArea`: the water of a world (`WorldInstance.Water`):
//! the template ocean level plus the lakes / rivers ingested from the `object.dat` water volumes
//! of every loaded cell (`WorldCell.LoadCell` → `Water.AddFromCellData`).
//!
//! The C# keeps one `WaterBodies` per world instance and fills it for every instance of the
//! template when a cell loads; the content only depends on the template, so one store per
//! template is kept here. Cells are ingested when the physics (or a caller) syncs the store with
//! the heightmap cells loaded so far ([`WaterBodies::sync_loaded_cells`]), in cell order instead
//! of load order — area ids (`Areas` indices) can differ from the C#, nothing observable depends
//! on them.

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use std::time::Instant;

use crate::data::client_files::ClientFileManager;
use crate::data::world_templates::CELL_SIZE;
use crate::systems::ai::numerics::Vec3Ext;
use crate::systems::instances::encounters::howling_abyss;
use crate::systems::instances::encounters::registry as encounters;
use crate::systems::npcs::heightmap::{WorldHeightmap, CELL_HMAP_RESOLUTION};
use crate::systems::skills::controllers::Vec3;

use super::objects_file::{BrushPrefab, ObjectsFile, Prefab, WaterPrefab, WaterVolumeType};

/// `WaterBodyAreaType`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WaterBodyAreaType {
    Polygon,
    LineArray,
    /// Native CryEngine river volume (`WaterObjectVolumeType::River`, `#43`/`#44`).
    River,
}

/// Static waterfall brush marker (`#45`): transition marker only, never flat water.
#[derive(Debug, Clone, PartialEq)]
pub struct WaterfallArea {
    pub id: u32,
    pub name: String,
    pub asset_path: String,
    pub min: Vec3,
    pub max: Vec3,
}

impl WaterfallArea {
    pub fn intersects(
        &self,
        min_x: f32,
        min_y: f32,
        min_z: f32,
        max_x: f32,
        max_y: f32,
        max_z: f32,
    ) -> bool {
        self.min.x <= max_x
            && self.max.x >= min_x
            && self.min.y <= max_y
            && self.max.y >= min_y
            && self.min.z <= max_z
            && self.max.z >= min_z
    }
}

/// `System.Drawing.RectangleF`.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct RectF {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl RectF {
    /// `RectangleF.Contains(x, y)`.
    pub fn contains(&self, x: f32, y: f32) -> bool {
        self.x <= x && x < self.x + self.width && self.y <= y && y < self.y + self.height
    }
}

/// `WaterBodyArea`.
#[derive(Debug, Clone, PartialEq)]
pub struct WaterBodyArea {
    pub id: u32,
    pub area_type: WaterBodyAreaType,
    pub depth: f32,
    pub name: String,
    pub speed: f32,
    /// Unit flow axis in XY.
    pub flow_axis: (f32, f32),
    pub flow_speed_abs: f32,
    pub flow_speed_signed: f32,
    pub river_width: f32,
    pub points: Vec<Vec3>,
    /// Native water velocity in world XYZ for CryEngine river volumes (`#44`).
    pub flow_velocity: Vec3,
    /// CryPhysics flow vector at each native river-contour vertex (`#44`).
    pub flow_contour: Vec<Vec3>,
    /// World-space surface plane normal (`#43`). Zero normal falls back to `highest`.
    pub surface_plane_normal: Vec3,
    /// World-space surface plane distance `d = -dot(normal, p0)` (`#43`).
    pub surface_plane_d: f32,
    pub bounding_box: RectF,
    pub lowest: f32,
    pub highest: f32,
}

/// Extra half-width (m) beyond `RiverWidth` for the corridor test.
const RIVER_CORRIDOR_EDGE_PADDING_METERS: f32 = 1.0;

impl WaterBodyArea {
    pub fn new(name: &str, area_type: WaterBodyAreaType) -> Self {
        Self {
            id: 0,
            area_type,
            depth: 0.0,
            name: name.to_string(),
            speed: 0.0,
            flow_axis: (1.0, 0.0),
            flow_speed_abs: 0.0,
            flow_speed_signed: 0.0,
            river_width: 0.0,
            points: Vec::new(),
            flow_velocity: Vec3::new(0.0, 0.0, 0.0),
            flow_contour: Vec::new(),
            surface_plane_normal: Vec3::new(0.0, 0.0, 0.0),
            surface_plane_d: 0.0,
            bounding_box: RectF::default(),
            lowest: 0.0,
            highest: 0.0,
        }
    }

    /// `GetSurface(point, out surfacePoint, out flowDirection)`.
    pub fn get_surface(&self, point: Vec3) -> Option<(Vec3, Vec3)> {
        let flow = self.contains(point.x, point.y)?;
        let surface = match self.area_type {
            WaterBodyAreaType::Polygon | WaterBodyAreaType::River => Vec3::new(
                point.x,
                point.y,
                self.polygon_surface_height(point.x, point.y),
            ),
            WaterBodyAreaType::LineArray => {
                let mut closest = self.points[0];
                let mut closest_distance = 1_000_000_000f32;
                for p in &self.points {
                    let d = (point - *p).length_squared();
                    if d < closest_distance {
                        closest_distance = d;
                        closest = *p;
                    }
                }
                Vec3::new(point.x, point.y, closest.z)
            }
        };
        Some((surface, flow))
    }

    /// `GetPolygonSurfaceHeight(x, y)` (`#43`).
    pub fn polygon_surface_height(&self, x: f32, y: f32) -> f32 {
        if self.surface_plane_normal.z.abs() <= 1e-6 {
            return self.highest;
        }
        -(self.surface_plane_normal.x * x + self.surface_plane_normal.y * y + self.surface_plane_d)
            / self.surface_plane_normal.z
    }

    /// `InitializeNativeRiverFlow(streamSpeed)` (`#44`): orient the contour CCW and derive
    /// paired-bank tangents for triangle-strip flow interpolation.
    pub fn initialize_native_river_flow(&mut self, stream_speed: f32) {
        self.flow_contour.clear();
        if self.area_type != WaterBodyAreaType::River
            || self.points.len() <= 3
            || (self.points.len() & 1) != 0
        {
            return;
        }
        if signed_area_2d(&self.points) <= 0.0 {
            self.points.reverse();
        }
        let count = self.points.len();
        let half = count / 2;
        self.flow_contour = vec![Vec3::new(0.0, 0.0, 0.0); count];
        for i in 0..half {
            let tangent = if i == 0 {
                self.points[i + 1] - self.points[i]
            } else if i == half - 1 {
                self.points[i] - self.points[i - 1]
            } else {
                self.points[i + 1] - self.points[i - 1]
            };
            self.flow_contour[i] = normalize_or_zero(tangent) * stream_speed;
        }
        for i in 0..half {
            let index = count - 1 - i;
            let tangent = if i == 0 {
                self.points[index - 1] - self.points[index]
            } else if i == half - 1 {
                self.points[index] - self.points[index + 1]
            } else {
                self.points[index - 1] - self.points[index + 1]
            };
            self.flow_contour[index] = normalize_or_zero(tangent) * stream_speed;
        }
    }

    fn try_get_native_river_flow(&self, x: f32, y: f32) -> Option<Vec3> {
        let count = self.points.len();
        if count <= 3 || self.flow_contour.len() != count || (count & 1) != 0 {
            return None;
        }
        let half = count / 2;
        for i in 0..half - 1 {
            let opposite_next = count - 2 - i;
            let opposite = count - 1 - i;
            if let Some(flow) = self
                .try_interpolate_triangle_flow(x, y, i, i + 1, opposite_next)
                .or_else(|| self.try_interpolate_triangle_flow(x, y, opposite_next, opposite, i))
            {
                return Some(flow);
            }
        }
        None
    }

    fn try_interpolate_triangle_flow(
        &self,
        x: f32,
        y: f32,
        ia: usize,
        ib: usize,
        ic: usize,
    ) -> Option<Vec3> {
        let a = self.points[ia];
        let b = self.points[ib];
        let c = self.points[ic];
        let denominator = (b.y - c.y) * (a.x - c.x) + (c.x - b.x) * (a.y - c.y);
        if denominator.abs() <= 1e-12 {
            return None;
        }
        let wa = ((b.y - c.y) * (x - c.x) + (c.x - b.x) * (y - c.y)) / denominator;
        let wb = ((c.y - a.y) * (x - c.x) + (a.x - c.x) * (y - c.y)) / denominator;
        let wc = 1.0 - wa - wb;
        const EDGE_TOLERANCE: f32 = 1e-5;
        if wa < -EDGE_TOLERANCE || wb < -EDGE_TOLERANCE || wc < -EDGE_TOLERANCE {
            return None;
        }
        Some(self.flow_contour[ia] * wa + self.flow_contour[ib] * wb + self.flow_contour[ic] * wc)
    }

    /// `UpdateBounds()` (the river `BorderPoints` only feed debug output; not built).
    pub fn update_bounds(&mut self) {
        self.highest = 0.0;
        self.lowest = 0.0;
        let mut first = true;
        let (mut x_min, mut y_min, mut x_max, mut y_max) = (0f32, 0f32, 0f32, 0f32);
        let mut pad = self.river_width;
        if self.area_type == WaterBodyAreaType::LineArray {
            pad += RIVER_CORRIDOR_EDGE_PADDING_METERS;
        }
        for p in &self.points {
            if first {
                first = false;
                x_min = p.x - pad;
                y_min = p.y - pad;
                x_max = p.x + pad;
                y_max = p.y + pad;
                self.lowest = p.z;
                self.highest = p.z;
            } else {
                if p.x - pad < x_min {
                    x_min = p.x - pad;
                }
                if p.x + pad > x_max {
                    x_max = p.x + pad;
                }
                if p.y - pad < y_min {
                    y_min = p.y - pad;
                }
                if p.y + pad > y_max {
                    y_max = p.y + pad;
                }
                if p.z > self.highest {
                    self.highest = p.z;
                }
                if p.z < self.lowest {
                    self.lowest = p.z;
                }
            }
        }
        self.bounding_box = RectF {
            x: x_min,
            y: y_min,
            width: x_max - x_min,
            height: y_max - y_min,
        };
    }

    /// `Contains(x, y, out flowVector)`: `Some(flow)` when inside.
    fn contains(&self, x: f32, y: f32) -> Option<Vec3> {
        if !self.bounding_box.contains(x, y) {
            return None;
        }
        if self.area_type == WaterBodyAreaType::River {
            if !self.point_inside_polygon_2d(x, y) {
                return None;
            }
            return Some(
                self.try_get_native_river_flow(x, y)
                    .unwrap_or(self.flow_velocity),
            );
        }
        if self.area_type == WaterBodyAreaType::LineArray {
            return self.contains_river_corridor(x, y);
        }
        if !self.point_inside_polygon_2d(x, y) {
            return None;
        }
        let zero = Vec3::new(0.0, 0.0, 0.0);
        if self.flow_speed_abs <= 0.0 || self.flow_speed_signed == 0.0 {
            return Some(zero);
        }
        let (ax, ay) = self.flow_axis;
        let len_sq = ax * ax + ay * ay;
        if len_sq <= 1e-12 {
            return Some(zero);
        }
        let l = len_sq.sqrt();
        Some(Vec3::new(ax / l, ay / l, 0.0) * self.flow_speed_signed)
    }

    /// `PointInsidePolygon2D` (odd-even ray along +X; supports both closed and open contours).
    fn point_inside_polygon_2d(&self, x: f32, y: f32) -> bool {
        let pts = &self.points;
        if pts.len() < 3 {
            return false;
        }
        let mut inside = false;
        let mut j = pts.len() - 1;
        for i in 0..pts.len() {
            let (yi, yj) = (pts[i].y, pts[j].y);
            if (yi > y) != (yj > y) {
                let (xi, xj) = (pts[i].x, pts[j].x);
                let denom = yj - yi;
                if denom.abs() >= 1e-20 {
                    let xinters = xi + (y - yi) / denom * (xj - xi);
                    if x < xinters {
                        inside = !inside;
                    }
                }
            }
            j = i;
        }
        inside
    }

    fn contains_river_corridor(&self, x: f32, y: f32) -> Option<Vec3> {
        if self.points.len() < 2 {
            return None;
        }
        let p = Vec3::new(x, y, self.highest);
        let mut best = f32::INFINITY;
        let mut best_flow = Vec3::new(0.0, 0.0, 0.0);
        let half_width = self.river_width + RIVER_CORRIDOR_EDGE_PADDING_METERS;
        for side in 0..self.points.len() - 1 {
            let d = minimum_distance_to_line(self.points[side], self.points[side + 1], p);
            if d >= best {
                continue;
            }
            best = d;
            let seg = self.points[side + 1] - self.points[side];
            best_flow = if seg.length_squared() > 1e-12 {
                seg.normalized() * self.flow_speed_signed
            } else {
                Vec3::new(0.0, 0.0, 0.0)
            };
        }
        if best > half_width {
            return None;
        }
        Some(best_flow)
    }
}

/// `WaterBodyArea.MinimumDistanceToLine(v, w, p)` (2D).
pub fn minimum_distance_to_line(v3: Vec3, w3: Vec3, p3: Vec3) -> f32 {
    let (vx, vy, wx, wy, px, py) = (v3.x, v3.y, w3.x, w3.y, p3.x, p3.y);
    let l2 = (wx - vx) * (wx - vx) + (wy - vy) * (wy - vy);
    if l2 == 0.0 {
        return ((vx - px) * (vx - px) + (vy - py) * (vy - py)).sqrt();
    }
    let dot = (px - vx) * (wx - vx) + (py - vy) * (wy - vy);
    let t = 0f32.max(1f32.min(dot / l2));
    let (qx, qy) = (vx + t * (wx - vx), vy + t * (wy - vy));
    ((qx - px) * (qx - px) + (qy - py) * (qy - py)).sqrt()
}

/// XY grid size for the area index.
const SPATIAL_CELL_SIZE: f32 = 256.0;
/// Cry Ocean rows within this height above the template sea are skipped.
const TEMPLATE_SEA_DUPLICATE_SURFACE_MARGIN_METERS: f32 = 1.0;
/// `MinWaterBboxAreaSquareMeters`.
pub const MIN_WATER_BBOX_AREA_SQUARE_METERS: f32 = 5000.0;
/// `MinInstanceWaterBboxAreaSquareMeters` (`#40`: dungeon/instance pools like Sharpwind Mines ~4420 m²).
pub const MIN_INSTANCE_WATER_BBOX_AREA_SQUARE_METERS: f32 = 25.0;

fn signed_area_2d(points: &[Vec3]) -> f64 {
    let mut twice_area = 0f64;
    let n = points.len();
    for i in 0..n {
        let next = (i + 1) % n;
        twice_area += f64::from(points[i].x) * f64::from(points[next].y)
            - f64::from(points[next].x) * f64::from(points[i].y);
    }
    twice_area * 0.5
}

fn normalize_or_zero(value: Vec3) -> Vec3 {
    let len_sq = value.length_squared();
    if len_sq > 1e-12 {
        value / len_sq.sqrt()
    } else {
        Vec3::new(0.0, 0.0, 0.0)
    }
}

fn set_world_surface_plane(area: &mut WaterBodyArea, normal: [f32; 3]) {
    if area.points.is_empty() || normal[2].abs() <= 1e-6 {
        return;
    }
    let n = Vec3::new(normal[0], normal[1], normal[2]);
    let p0 = area.points[0];
    area.surface_plane_normal = n;
    area.surface_plane_d = -(n.x * p0.x + n.y * p0.y + n.z * p0.z);
}

fn native_river_flow_velocity(water: &WaterPrefab, cell_offset: Vec3) -> Vec3 {
    if water.shape_points.len() != 4 || water.speed == 0.0 {
        return Vec3::new(0.0, 0.0, 0.0);
    }
    let p0 = water_point_to_world_on_surface(cell_offset, water, water.shape_points[0]);
    let p1 = water_point_to_world_on_surface(cell_offset, water, water.shape_points[1]);
    let p2 = water_point_to_world_on_surface(cell_offset, water, water.shape_points[2]);
    let p3 = water_point_to_world_on_surface(cell_offset, water, water.shape_points[3]);
    let first = (p0 + p1) * 0.5;
    let second = (p2 + p3) * 0.5;
    normalize_or_zero(second - first) * water.speed
}
const HEURISTIC_RIVER_FLOW_SPEED: f32 = 1.0;
const HEURISTIC_FLOW_SIGN_HACK: f32 = -1.0;
const RIVER_LIKE_MIN_LENGTH_METERS: f32 = 120.0;
const RIVER_LIKE_MIN_ASPECT_RATIO: f32 = 2.5;
const RIVER_LIKE_MAX_HALF_WIDTH_METERS: f32 = 130.0;

/// `TryGetRiverLikePolygonMetrics` results.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RiverMetrics {
    pub length: f32,
    pub max_half_width: f32,
    pub mean_full_width: f32,
    pub area: f32,
    pub aspect: f32,
    pub axis: (f32, f32),
}

fn mean_xy(points: &[Vec3], n: usize) -> (f32, f32) {
    let (mut sx, mut sy) = (0f64, 0f64);
    for p in &points[..n] {
        sx += f64::from(p.x);
        sy += f64::from(p.y);
    }
    let inv = 1f32 / n as f32;
    ((sx * f64::from(inv)) as f32, (sy * f64::from(inv)) as f32)
}

fn mean_xy_open(points: &[Vec3]) -> (f32, f32) {
    let mut n = points.len();
    if n >= 2 && points[0] == points[n - 1] {
        n -= 1;
    }
    mean_xy(points, n)
}

fn covariance_xy(points: &[Vec3], n: usize, mean: (f32, f32)) -> (f32, f32, f32) {
    let (mut sxx, mut sxy, mut syy) = (0f64, 0f64, 0f64);
    for p in &points[..n] {
        let dx = p.x - mean.0;
        let dy = p.y - mean.1;
        sxx += f64::from(dx * dx);
        sxy += f64::from(dx * dy);
        syy += f64::from(dy * dy);
    }
    let inv = f64::from(1f32 / n.max(1) as f32);
    ((sxx * inv) as f32, (sxy * inv) as f32, (syy * inv) as f32)
}

fn normalize2(x: f32, y: f32) -> (f32, f32) {
    let l = (x * x + y * y).sqrt();
    (x / l, y / l)
}

/// `WaterBodies.TryGetRiverLikePolygonMetrics(points, ...)`.
pub fn river_like_polygon_metrics(points: &[Vec3]) -> Option<RiverMetrics> {
    if points.len() < 3 {
        return None;
    }
    let mut owned;
    let mut pts = points;
    if pts[0] != pts[pts.len() - 1] {
        owned = pts.to_vec();
        owned.push(pts[0]);
        pts = &owned;
    }
    let n = pts.len();
    let pca_count = if n >= 2 && pts[0] == pts[n - 1] {
        n - 1
    } else {
        n
    };
    let mut sum = 0f64;
    for i in 0..n - 1 {
        sum += f64::from(pts[i].x) * f64::from(pts[i + 1].y)
            - f64::from(pts[i + 1].x) * f64::from(pts[i].y);
    }
    let area = (sum * 0.5).abs() as f32;
    if area <= 1.0 {
        return None;
    }
    let mean = mean_xy(pts, pca_count);
    let (cxx, cxy, cyy) = covariance_xy(pts, pca_count, mean);
    if !cxx.is_finite() || !cxy.is_finite() || !cyy.is_finite() {
        return None;
    }
    let trace = cxx + cyy;
    let det = cxx * cyy - cxy * cxy;
    let mut disc = trace * trace - 4.0 * det;
    if disc < 0.0 {
        disc = 0.0;
    }
    let s = disc.sqrt();
    let lambda1 = 0.5 * (trace + s);
    let (mut vx, mut vy) = (cxy, lambda1 - cxx);
    if vx.abs() + vy.abs() < 1e-12 {
        vx = 1.0;
        vy = 0.0;
    }
    let v = normalize2(vx, vy);
    let perp = (-v.1, v.0);
    let (mut min_t, mut max_t) = (f32::INFINITY, f32::NEG_INFINITY);
    let (mut min_p, mut max_p) = (f32::INFINITY, f32::NEG_INFINITY);
    for p in pts {
        let d = (p.x - mean.0, p.y - mean.1);
        let t = d.0 * v.0 + d.1 * v.1;
        let q = d.0 * perp.0 + d.1 * perp.1;
        min_t = min_t.min(t);
        max_t = max_t.max(t);
        min_p = min_p.min(q);
        max_p = max_p.max(q);
    }
    let length = 0f32.max(max_t - min_t);
    let full_width = 0f32.max(max_p - min_p);
    let mean_full_width = area / 1e-3f32.max(length);
    Some(RiverMetrics {
        length,
        max_half_width: full_width * 0.5,
        mean_full_width,
        area,
        aspect: length / 1e-3f32.max(mean_full_width),
        axis: v,
    })
}

fn is_river_like_polygon(points: &[Vec3]) -> Option<(f32, f32)> {
    let m = river_like_polygon_metrics(points)?;
    if m.length < RIVER_LIKE_MIN_LENGTH_METERS
        || m.max_half_width > RIVER_LIKE_MAX_HALF_WIDTH_METERS
        || m.aspect < RIVER_LIKE_MIN_ASPECT_RATIO
    {
        return None;
    }
    Some(m.axis)
}

/// `TryGetHeightNoLoad` (only loaded cells with a heightmap).
fn height_no_load(hm: Option<&WorldHeightmap>, x: f32, y: f32) -> Option<f32> {
    let hm = hm?;
    let (ix, iy) = (x as i32, y as i32);
    let (cx, cy) = (ix / CELL_SIZE, iy / CELL_SIZE);
    if !hm.cell_has_height_map(cx, cy) {
        return None;
    }
    hm.get_cell_height(cx, cy, ix, iy).ok()
}

fn signed_speed_from_terrain_no_load(
    hm: Option<&WorldHeightmap>,
    a: (f32, f32),
    b: (f32, f32),
    speed_abs: f32,
) -> f32 {
    if speed_abs <= 0.0 {
        return 0.0;
    }
    let (Some(ha), Some(hb)) = (height_no_load(hm, a.0, a.1), height_no_load(hm, b.0, b.1)) else {
        return speed_abs;
    };
    if hb > ha {
        -speed_abs
    } else {
        speed_abs
    }
}

fn footprint_too_small(a: &WaterBodyArea, min_area: f32) -> bool {
    a.bounding_box.width * a.bounding_box.height < min_area
}

// Inspect the already loaded 2 m terrain grid in the source cell. Restricting the
// proof to this cell makes admission independent of which neighboring cells load first.
fn contour_has_inland_floor(
    hm: &WorldHeightmap,
    cell_offset: Vec3,
    lake: &WaterBodyArea,
    ocean_level: f32,
) -> bool {
    let cell_x = cell_offset.x as i32 / CELL_SIZE;
    let cell_y = cell_offset.y as i32 / CELL_SIZE;
    if !hm.cell_has_height_map(cell_x, cell_y) {
        return false;
    }

    let bounds = lake.bounding_box;
    let step = CELL_SIZE as f32 / CELL_HMAP_RESOLUTION as f32;
    let left = bounds.x - cell_offset.x;
    let top = bounds.y - cell_offset.y;
    let first_x = (left / step).ceil().max(0.0) as i32;
    let first_y = (top / step).ceil().max(0.0) as i32;
    let last_x = ((left + bounds.width) / step).ceil() as i32;
    let last_y = ((top + bounds.height) / step).ceil() as i32;
    let bottom = lake.highest - lake.depth;
    for grid_x in first_x..last_x.min(CELL_HMAP_RESOLUTION) {
        for grid_y in first_y..last_y.min(CELL_HMAP_RESOLUTION) {
            let x = cell_offset.x + grid_x as f32 * step;
            let y = cell_offset.y + grid_y as f32 * step;
            if hm
                .get_height_map_data_in_cell(cell_x, cell_y, grid_x, grid_y)
                .is_ok_and(|floor| floor > ocean_level && floor >= bottom && floor < lake.highest)
                && lake.point_inside_polygon_2d(x, y)
            {
                return true;
            }
        }
    }
    false
}

/// `WaterPointToWorld(cellOffset, water, filePoint)` (`#43`): keeps every 1.2 volume point
/// cell-local while evaluating the tilted CryEngine fog plane at `(filePoint.x, filePoint.y)`.
fn water_point_to_world_on_surface(cell_offset: Vec3, water: &WaterPrefab, p: [f32; 3]) -> Vec3 {
    let xy = cell_offset + Vec3::new(p[0], p[1], p[2]);
    Vec3::new(xy.x, xy.y, water.surface_height_at(p[0], p[1]))
}

#[derive(Debug, Default)]
struct Inner {
    areas: Vec<WaterBodyArea>,
    index: HashMap<(i32, i32), Vec<u32>>,
    waterfalls: Vec<WaterfallArea>,
    waterfall_index: HashMap<(i32, i32), Vec<u32>>,
    ingested_cells: HashSet<(i32, i32)>,
    calleil_level: Option<(u32, LevelChange)>,
    backflow_level: Option<(u32, LevelChange)>,
    phase_levels: HashMap<u32, LevelChange>,
}

impl Inner {
    fn surface_offset(&self, area: u32) -> f32 {
        if let Some(change) = self.phase_levels.get(&area) {
            return change.offset();
        }
        if let Some((id, change)) = &self.calleil_level {
            if *id == area {
                return change.offset();
            }
        }
        if let Some((id, change)) = &self.backflow_level {
            if *id == area {
                return change.offset();
            }
        }
        0.0
    }
}

#[derive(Debug)]
struct LevelChange {
    from: f32,
    to: f32,
    duration: f32,
    start: Instant,
}

impl LevelChange {
    fn offset(&self) -> f32 {
        let progress = if self.duration > 0.0 {
            (self.start.elapsed().as_secs_f32() / self.duration).min(1.0)
        } else {
            1.0
        };
        self.from + (self.to - self.from) * progress
    }
}

/// `WaterBodies`.
#[derive(Debug)]
pub struct WaterBodies {
    pub ocean_level: f32,
    pub min_ingest_bbox_area_sq_m: f32,
    inner: Mutex<Inner>,
}

impl WaterBodies {
    /// `InitWaterFromTemplate()` (main_world default threshold 5000 m²).
    pub fn new(ocean_level: f32) -> Self {
        Self::new_for_world(ocean_level, true)
    }

    /// Per-world ingest threshold (`#40`): 5000 m² for `main_world`, 25 m² for instance worlds.
    pub fn new_for_world(ocean_level: f32, is_main_world: bool) -> Self {
        Self {
            ocean_level,
            min_ingest_bbox_area_sq_m: if is_main_world {
                MIN_WATER_BBOX_AREA_SQUARE_METERS
            } else {
                MIN_INSTANCE_WATER_BBOX_AREA_SQUARE_METERS
            },
            inner: Mutex::new(Inner::default()),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn area_count(&self) -> usize {
        self.lock().areas.len()
    }

    /// `GetAreasSnapshot()`.
    pub fn areas_snapshot(&self) -> Vec<WaterBodyArea> {
        self.lock().areas.clone()
    }

    /// `GetWaterfallsSnapshot()` (`#45`).
    pub fn waterfalls_snapshot(&self) -> Vec<WaterfallArea> {
        self.lock().waterfalls.clone()
    }

    /// `GetWaterfallsIntersecting` (`#45`).
    pub fn waterfalls_intersecting(
        &self,
        min_x: f32,
        min_y: f32,
        min_z: f32,
        max_x: f32,
        max_y: f32,
        max_z: f32,
    ) -> Vec<WaterfallArea> {
        let inner = self.lock();
        if inner.waterfalls.is_empty() {
            return Vec::new();
        }
        let min_cx = (min_x / SPATIAL_CELL_SIZE).floor() as i32;
        let max_cx = (max_x / SPATIAL_CELL_SIZE).floor() as i32;
        let min_cy = (min_y / SPATIAL_CELL_SIZE).floor() as i32;
        let max_cy = (max_y / SPATIAL_CELL_SIZE).floor() as i32;
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for cx in min_cx..=max_cx {
            for cy in min_cy..=max_cy {
                let Some(ids) = inner.waterfall_index.get(&(cx, cy)) else {
                    continue;
                };
                for &id in ids {
                    if !seen.insert(id) {
                        continue;
                    }
                    let wf = &inner.waterfalls[id as usize];
                    if wf.intersects(min_x, min_y, min_z, max_x, max_y, max_z) {
                        out.push(wf.clone());
                    }
                }
            }
        }
        out
    }

    fn add_area(inner: &mut Inner, mut area: WaterBodyArea) {
        area.id = inner.areas.len() as u32;
        let bb = area.bounding_box;
        let min_cx = (bb.x / SPATIAL_CELL_SIZE).floor() as i32;
        let max_cx = ((bb.x + bb.width) / SPATIAL_CELL_SIZE).floor() as i32;
        let min_cy = (bb.y / SPATIAL_CELL_SIZE).floor() as i32;
        let max_cy = ((bb.y + bb.height) / SPATIAL_CELL_SIZE).floor() as i32;
        for cx in min_cx..=max_cx {
            for cy in min_cy..=max_cy {
                inner.index.entry((cx, cy)).or_default().push(area.id);
            }
        }
        inner.areas.push(area);
    }

    fn add_waterfall(inner: &mut Inner, mut wf: WaterfallArea) {
        wf.id = inner.waterfalls.len() as u32;
        let min_cx = (wf.min.x / SPATIAL_CELL_SIZE).floor() as i32;
        let max_cx = (wf.max.x / SPATIAL_CELL_SIZE).floor() as i32;
        let min_cy = (wf.min.y / SPATIAL_CELL_SIZE).floor() as i32;
        let max_cy = (wf.max.y / SPATIAL_CELL_SIZE).floor() as i32;
        for cx in min_cx..=max_cx {
            for cy in min_cy..=max_cy {
                inner
                    .waterfall_index
                    .entry((cx, cy))
                    .or_default()
                    .push(wf.id);
            }
        }
        inner.waterfalls.push(wf);
    }

    /// `ClearIngestedAreas()` (+ the cells ingested so far, so the next sync re-reads them).
    pub fn clear_ingested_areas(&self) {
        let mut inner = self.lock();
        inner.areas.clear();
        inner.index.clear();
        inner.waterfalls.clear();
        inner.waterfall_index.clear();
        inner.ingested_cells.clear();
        inner.calleil_level = None;
        inner.backflow_level = None;
        inner.phase_levels.clear();
    }

    /// Adds an area (tests / tools; `Areas.Add` + `RebuildSpatialIndex`).
    pub fn add(&self, area: WaterBodyArea) {
        Self::add_area(&mut self.lock(), area);
    }

    /// Inferred from the signed 1.2 WaterVolume rows and the paired positive/negative changes.
    /// Apply the delta to the nearest authored surface covering the doodad's position.
    pub(crate) fn shift_phase_surface(&self, anchor: Vec3, delta: f32, duration: f32) {
        if delta == 0.0 || !delta.is_finite() || !duration.is_finite() {
            return;
        }
        let mut inner = self.lock();
        let cell = (
            (anchor.x / SPATIAL_CELL_SIZE).floor() as i32,
            (anchor.y / SPATIAL_CELL_SIZE).floor() as i32,
        );
        let Some(ids) = inner.index.get(&cell) else {
            return;
        };
        let Some((id, from, _)) = ids
            .iter()
            .filter_map(|&id| {
                let area = &inner.areas[id as usize];
                if !area.bounding_box.contains(anchor.x, anchor.y) {
                    return None;
                }
                let (surface, _) = area.get_surface(anchor)?;
                let from = inner.surface_offset(id);
                Some((id, from, (surface.z + from - anchor.z).abs()))
            })
            .min_by(|a, b| a.2.total_cmp(&b.2))
        else {
            return;
        };
        inner.phase_levels.insert(
            id,
            LevelChange {
                from,
                to: from + delta,
                duration,
                start: Instant::now(),
            },
        );
    }

    /// Raise or lower the chamber's server-side surface over the authored phase duration.
    pub(crate) fn set_calleil_level(&self, anchor: Vec3, yaw: f32, offset: f32, duration: f32) {
        let mut inner = self.lock();
        let (id, from) = if let Some((id, change)) = &inner.calleil_level {
            (*id, change.offset())
        } else {
            let area = howling_abyss::calleil_chamber(anchor, yaw);
            let id = inner.areas.len() as u32;
            Self::add_area(&mut inner, area);
            (id, 0.0)
        };
        inner.calleil_level = Some((
            id,
            LevelChange {
                from,
                to: offset,
                duration,
                start: Instant::now(),
            },
        ));
    }

    /// Raise the Howling Abyss backflow chamber's server-side surface over the authored phase
    /// duration (doodads 5132 / 6367, `common_dungeon.watervolume_00/01`).
    pub(crate) fn set_backflow_level(&self, anchor: Vec3, yaw: f32, offset: f32, duration: f32) {
        let mut inner = self.lock();
        let (id, from) = if let Some((id, change)) = &inner.backflow_level {
            (*id, change.offset())
        } else {
            let area = howling_abyss::backflow_chamber(anchor, yaw);
            let id = inner.areas.len() as u32;
            Self::add_area(&mut inner, area);
            (id, 0.0)
        };
        inner.backflow_level = Some((
            id,
            LevelChange {
                from,
                to: offset,
                duration,
                start: Instant::now(),
            },
        ));
    }

    /// Selects the smallest containing physical water area, matching CryPhysics overlap priority
    /// (`#43`/`#44`). Checked BEFORE the flat ocean fallback so rivers/lakes intersecting
    /// `ocean_level` keep their own surface height and flow direction.
    fn try_select_area_under_lock(
        inner: &Inner,
        point: Vec3,
        require_at_or_below_surface: bool,
    ) -> Option<(Vec3, Vec3, u32)> {
        let cell = (
            (point.x / SPATIAL_CELL_SIZE).floor() as i32,
            (point.y / SPATIAL_CELL_SIZE).floor() as i32,
        );
        let ids = inner.index.get(&cell)?;
        let mut best: Option<(Vec3, Vec3, u32, f32, f32)> = None;
        for &id in ids {
            let area = &inner.areas[id as usize];
            if !area.bounding_box.contains(point.x, point.y) {
                continue;
            }
            let Some((mut surface, flow)) = area.get_surface(point) else {
                continue;
            };
            let offset = inner.surface_offset(id);
            surface.z += offset;
            if require_at_or_below_surface && point.z > surface.z {
                continue;
            }
            if point.z < surface.z - offset - area.depth {
                continue;
            }
            let footprint = area.bounding_box.width * area.bounding_box.height;
            let surface_dist = (surface.z - point.z).abs();
            let better = match best {
                None => true,
                Some((_, _, best_id, best_fp, best_sd)) => {
                    if (footprint - best_fp).abs() > 1e-4 {
                        footprint < best_fp
                    } else if (surface_dist - best_sd).abs() > 1e-4 {
                        surface_dist < best_sd
                    } else {
                        id < best_id
                    }
                }
            };
            if better {
                best = Some((surface, flow, id, footprint, surface_dist));
            }
        }
        best.map(|(surface, flow, id, _, _)| (surface, flow, id))
    }

    /// `IsWater(point, out flowDirection)`: `Some(flow)` in water.
    pub fn is_water(&self, point: Vec3) -> Option<Vec3> {
        let inner = self.lock();
        if let Some((_, flow, _)) = Self::try_select_area_under_lock(&inner, point, true) {
            return Some(flow);
        }
        if point.z <= self.ocean_level {
            return Some(Vec3::new(0.0, 0.0, 0.0));
        }
        None
    }

    /// Fishing uses the highest applicable surface and returns whether it is freshwater.
    pub(crate) fn fishing_water_at(&self, point: Vec3, terrain: f32) -> Option<bool> {
        let (surface, freshwater) = self.highest_fishing_surface(point, true)?;
        (terrain.is_finite()
            && terrain < surface
            && point.z >= terrain
            && (point.z - surface).abs() <= 1.0)
            .then_some(freshwater)
    }

    pub(crate) fn highest_fishing_surface(
        &self,
        point: Vec3,
        require_depth: bool,
    ) -> Option<(f32, bool)> {
        if !point.x.is_finite()
            || !point.y.is_finite()
            || !point.z.is_finite()
            || !self.ocean_level.is_finite()
        {
            return None;
        }
        let mut surface = self.ocean_level;
        let mut freshwater = false;
        let cell = (
            (point.x / SPATIAL_CELL_SIZE).floor() as i32,
            (point.y / SPATIAL_CELL_SIZE).floor() as i32,
        );
        let inner = self.lock();
        if let Some(ids) = inner.index.get(&cell) {
            for id in ids {
                let area = &inner.areas[*id as usize];
                if require_depth && area.depth <= 0.0 {
                    continue;
                }
                if !area.bounding_box.contains(point.x, point.y) {
                    continue;
                }
                if let Some((surf, _)) = area.get_surface(point) {
                    let z = surf.z + inner.surface_offset(*id);
                    if z.is_finite() && z >= surface {
                        surface = z;
                        freshwater = true;
                    }
                }
            }
        }
        Some((surface, freshwater))
    }

    /// `GetWaterSurface(point, out flowDirection)`.
    pub fn get_water_surface(&self, point: Vec3) -> (f32, Vec3) {
        let inner = self.lock();
        if let Some((surface, flow, _)) = Self::try_select_area_under_lock(&inner, point, false) {
            return (surface.z, flow);
        }
        (self.ocean_level, Vec3::new(0.0, 0.0, 0.0))
    }

    /// `AddFromCellData(cell)`: the water volumes of a cell's `object.dat`.
    pub fn add_from_cell_data(
        &self,
        hm: Option<&WorldHeightmap>,
        template_ocean_level: f32,
        cell_x: i32,
        cell_y: i32,
        objects: &ObjectsFile,
    ) {
        self.add_cell_objects(hm, template_ocean_level, (cell_x, cell_y), objects, false);
    }

    /// [`Self::add_from_cell_data`]. With `river_sectors`, small authored areas bypass the
    /// `main_world` decorative-puddle cut.
    pub(crate) fn add_cell_objects(
        &self,
        hm: Option<&WorldHeightmap>,
        template_ocean_level: f32,
        (cell_x, cell_y): (i32, i32),
        objects: &ObjectsFile,
        river_sectors: bool,
    ) {
        let offset = Vec3::new(
            (cell_x * CELL_SIZE) as f32,
            (cell_y * CELL_SIZE) as f32,
            0.0,
        );
        for (i, prefab) in objects.prefabs.iter().enumerate() {
            match prefab {
                Prefab::Water(w) => {
                    self.add_water(
                        hm,
                        template_ocean_level,
                        (cell_x, cell_y),
                        offset,
                        w,
                        i + 1,
                        river_sectors,
                    );
                }
                Prefab::Brush(b) => {
                    self.add_waterfall_brush(
                        &objects.asset_paths,
                        b,
                        offset,
                        (cell_x, cell_y),
                        i + 1,
                    );
                }
                Prefab::Other(_) => {}
            }
        }
    }

    fn add_waterfall_brush(
        &self,
        asset_paths: &[String],
        brush: &BrushPrefab,
        offset: Vec3,
        (cell_x, cell_y): (i32, i32),
        prefab_idx: usize,
    ) {
        let Ok(path_idx) = usize::try_from(brush.path_id) else {
            return;
        };
        let Some(asset_path) = asset_paths.get(path_idx) else {
            return;
        };
        if !asset_path.to_ascii_lowercase().contains("waterfall") {
            return;
        }
        let s = Vec3::new(brush.start_pos[0], brush.start_pos[1], brush.start_pos[2]) + offset;
        let e = Vec3::new(brush.end_pos[0], brush.end_pos[1], brush.end_pos[2]) + offset;
        let min = Vec3::new(s.x.min(e.x), s.y.min(e.y), s.z.min(e.z));
        let max = Vec3::new(s.x.max(e.x), s.y.max(e.y), s.z.max(e.z));
        if ![min.x, min.y, min.z, max.x, max.y, max.z]
            .iter()
            .all(|v| v.is_finite())
            || max.x - min.x < 0.1
            || max.y - min.y < 0.1
            || max.z - min.z < 0.5
        {
            return;
        }
        Self::add_waterfall(
            &mut self.lock(),
            WaterfallArea {
                id: 0,
                name: format!("Waterfall_C{cell_x}-{cell_y}_{prefab_idx}"),
                asset_path: asset_path.clone(),
                min,
                max,
            },
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn add_water(
        &self,
        hm: Option<&WorldHeightmap>,
        template_ocean_level: f32,
        (cell_x, cell_y): (i32, i32),
        offset: Vec3,
        water: &WaterPrefab,
        prefab_idx: usize,
        river_sectors: bool,
    ) {
        match water.volume_type {
            WaterVolumeType::Area if water.physics_contour_points.len() >= 3 => {
                let name = format!("Water_C{cell_x}-{cell_y}_{prefab_idx}");
                self.add_polygon_from_physics_contour(hm, water, offset, &name, !river_sectors);
            }
            WaterVolumeType::River if water.physics_contour_points.len() >= 3 => {
                let name = format!("River_C{cell_x}-{cell_y}_{prefab_idx}");
                self.add_river_from_physics_contour(water, offset, &name);
            }
            WaterVolumeType::Ocean
                if water.surface_height
                    > template_ocean_level + TEMPLATE_SEA_DUPLICATE_SURFACE_MARGIN_METERS
                    && water.physics_contour_points.len() >= 3 =>
            {
                let name = format!("Ocean_C{cell_x}-{cell_y}_{prefab_idx}");
                self.add_polygon_from_physics_contour(hm, water, offset, &name, true);
            }
            _ => {}
        }
    }

    fn add_river_from_physics_contour(&self, water: &WaterPrefab, offset: Vec3, name: &str) {
        let points: Vec<Vec3> = water
            .physics_contour_points
            .iter()
            .map(|p| water_point_to_world_on_surface(offset, water, *p))
            .collect();
        if points.len() < 3 {
            return;
        }
        let mut river = WaterBodyArea::new(name, WaterBodyAreaType::River);
        river.depth = water.depth;
        river.points = points;
        river.speed = water.speed;
        river.flow_speed_abs = water.speed.abs();
        river.flow_speed_signed = water.speed;
        set_world_surface_plane(&mut river, water.fog_plane_normal);
        river.flow_velocity = native_river_flow_velocity(water, offset);
        let horiz_sq = river.flow_velocity.x * river.flow_velocity.x
            + river.flow_velocity.y * river.flow_velocity.y;
        if horiz_sq > 1e-12 {
            river.flow_axis = normalize2(river.flow_velocity.x, river.flow_velocity.y);
        }
        river.initialize_native_river_flow(water.speed);
        river.update_bounds();
        // Explicit client physics river contour: do not discard narrow/short river sections
        // using the decorative-puddle threshold (`#44`).
        Self::add_area(&mut self.lock(), river);
    }

    fn add_polygon_from_physics_contour(
        &self,
        hm: Option<&WorldHeightmap>,
        water: &WaterPrefab,
        offset: Vec3,
        name: &str,
        filter_small: bool,
    ) {
        let mut lake = WaterBodyArea::new(name, WaterBodyAreaType::Polygon);
        lake.depth = water.depth;
        for v in &water.physics_contour_points {
            let p = water_point_to_world_on_surface(offset, water, *v);
            if !lake.points.contains(&p) {
                lake.points.push(p);
            }
        }
        if lake.points.len() < 3 {
            return;
        }
        set_world_surface_plane(&mut lake, water.fog_plane_normal);
        lake.points.push(lake.points[0]);
        lake.update_bounds();
        lake.flow_speed_abs = 0.0;
        lake.flow_speed_signed = 0.0;
        lake.speed = 0.0;
        if filter_small && footprint_too_small(&lake, self.min_ingest_bbox_area_sq_m) {
            // Raw type 2 (`Area`) records can describe a small standing pool in `main_world`.
            // Matching visual and physical contours with an inland floor inside the column
            // distinguish these from dry decorative shapes.
            if water.volume_type != WaterVolumeType::Area
                || water.shape_points != water.physics_contour_points
                || !water.depth.is_finite()
                || !hm
                    .is_some_and(|hm| contour_has_inland_floor(hm, offset, &lake, self.ocean_level))
            {
                return;
            }
        } else if let Some(axis) = is_river_like_polygon(&lake.points) {
            lake.flow_axis = axis;
            lake.flow_speed_abs = HEURISTIC_RIVER_FLOW_SPEED;
            let mean = mean_xy_open(&lake.points);
            let half_len = 10f32.max(lake.bounding_box.width + lake.bounding_box.height) * 0.25;
            let p0 = (mean.0 - axis.0 * half_len, mean.1 - axis.1 * half_len);
            let p1 = (mean.0 + axis.0 * half_len, mean.1 + axis.1 * half_len);
            lake.flow_speed_signed =
                signed_speed_from_terrain_no_load(hm, p0, p1, HEURISTIC_RIVER_FLOW_SPEED)
                    * HEURISTIC_FLOW_SIGN_HACK;
            lake.speed = lake.flow_speed_signed;
        }
        Self::add_area(&mut self.lock(), lake);
    }

    /// Ingests the `object.dat` of every heightmap cell loaded since the last call (the C# does
    /// it inside `WorldCell.LoadCell`; only cells whose heightmap loaded read their objects).
    pub fn sync_loaded_cells(
        &self,
        hm: &WorldHeightmap,
        files: &ClientFileManager,
        template_name: &str,
        template_ocean_level: f32,
    ) {
        let cells = encounters::water_cells(template_name);
        let has_indoor_pools = cells.indoor_pools;
        // The Howling Abyss pools are small river sectors beside dry passages.
        let river_sectors = cells.river_sectors;
        // The level boat spawns before the first player enters and loads the cell.
        if cells.preload_origin && !hm.is_cell_loaded(0, 0) {
            let _ = hm.get_height(files, 0.0, 0.0);
        }
        let loaded = hm.loaded_cell_count();
        if self.lock().ingested_cells.len() >= loaded {
            return;
        }
        for cx in 0..hm.cell_x {
            for cy in 0..hm.cell_y {
                if !hm.is_cell_loaded(cx, cy) {
                    continue;
                }
                if !self.lock().ingested_cells.insert((cx, cy)) {
                    continue;
                }
                if !hm.cell_has_height_map(cx, cy) {
                    continue;
                }
                let cell = format!("game/worlds/{template_name}/cells/{cx:03}_{cy:03}/client");
                let file = format!("{cell}/object.dat");
                if let Some(bytes) = files.read_file(&file) {
                    let objects = ObjectsFile::read(&bytes);
                    if !objects.ok && !objects.prefabs.is_empty() {
                        tracing::error!(
                            "Error loading objects from {file}, only {} prefabs read",
                            objects.prefabs.len()
                        );
                    }
                    self.add_cell_objects(
                        Some(hm),
                        template_ocean_level,
                        (cx, cy),
                        &objects,
                        river_sectors,
                    );
                }
                // Elevated dungeon pools are indoor visarea objects.
                if has_indoor_pools {
                    if let Some(areas) =
                        files
                            .read_file(&format!("{cell}/visareas.dat"))
                            .and_then(|bytes| {
                                crate::systems::ai::collision::cells::read_visareas(&bytes).ok()
                            })
                    {
                        let offset =
                            Vec3::new((cx * CELL_SIZE) as f32, (cy * CELL_SIZE) as f32, 0.0);
                        for (index, volume) in areas.water.iter().enumerate() {
                            self.add_polygon_from_physics_contour(
                                Some(hm),
                                volume,
                                offset,
                                &format!("IndoorWater_C{cx}-{cy}_{index}"),
                                false,
                            );
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::objects_file::tests::{object_dat, water_record};
    use super::*;

    #[test]
    fn calleil_water_is_contained_by_the_chamber_boundary() {
        let water = WaterBodies::new(0.0);
        water.set_calleil_level(
            Vec3::new(100.0, 100.0, 170.0),
            -std::f32::consts::PI,
            0.7,
            0.0,
        );
        // Both samples are in the bounding box. Only the first is in the chamber.
        assert!(water.is_water(Vec3::new(70.0, 90.0, 169.5)).is_some());
        assert!(water.is_water(Vec3::new(55.0, 90.0, 169.5)).is_none());
    }

    fn lake(points: &[(f32, f32)], z: f32, depth: f32) -> WaterBodyArea {
        let mut a = WaterBodyArea::new("lake", WaterBodyAreaType::Polygon);
        a.depth = depth;
        for (x, y) in points {
            a.points.push(Vec3::new(*x, *y, z));
        }
        a.points.push(a.points[0]);
        a.update_bounds();
        a
    }

    #[test]
    fn ocean_and_lake_surfaces() {
        let w = WaterBodies::new(100.0);
        assert!(w.is_water(Vec3::new(5.0, 5.0, 99.0)).is_some());
        assert!(w.is_water(Vec3::new(5.0, 5.0, 101.0)).is_none());
        w.add(lake(
            &[(0.0, 0.0), (300.0, 0.0), (300.0, 300.0), (0.0, 300.0)],
            150.0,
            10.0,
        ));
        assert_eq!(w.area_count(), 1);
        assert!(w.is_water(Vec3::new(150.0, 150.0, 145.0)).is_some());
        assert!(w.is_water(Vec3::new(150.0, 150.0, 151.0)).is_none());
        assert!(w.is_water(Vec3::new(150.0, 150.0, 139.0)).is_none());
        assert!(w.is_water(Vec3::new(350.0, 150.0, 145.0)).is_none());
        assert_eq!(w.get_water_surface(Vec3::new(150.0, 150.0, 160.0)).0, 150.0);
        // below the lake body: ocean level
        assert_eq!(w.get_water_surface(Vec3::new(150.0, 150.0, 120.0)).0, 100.0);
        assert_eq!(w.get_water_surface(Vec3::new(150.0, 150.0, 50.0)).0, 100.0);
    }

    #[test]
    fn river_corridor_flows_along_the_segments() {
        let w = WaterBodies::new(0.0);
        let mut r = WaterBodyArea::new("river", WaterBodyAreaType::LineArray);
        r.depth = 5.0;
        r.river_width = 10.0;
        r.points = vec![Vec3::new(0.0, 0.0, 50.0), Vec3::new(200.0, 0.0, 48.0)];
        r.flow_speed_abs = 1.0;
        r.flow_speed_signed = -1.0;
        r.update_bounds();
        w.add(r);
        let f = w.is_water(Vec3::new(50.0, 5.0, 47.0)).expect("in river");
        assert!((f.x + 1.0).abs() < 1e-3 && f.y == 0.0 && f.z > 0.0);
        assert!(w.is_water(Vec3::new(50.0, 12.0, 47.0)).is_none());
        // the surface is the closest centre point's height
        assert_eq!(w.get_water_surface(Vec3::new(180.0, 0.0, 49.0)).0, 48.0);
    }

    #[test]
    fn small_compiled_pools_require_an_inland_floor_in_the_water_column() {
        let contour = [
            [10.0, 10.0, 0.0],
            [20.0, 10.0, 0.0],
            [20.0, 20.0, 0.0],
            [10.0, 20.0, 0.0],
        ];
        let block = water_record(
            2,
            [0.0, 0.0, 119.0],
            [0.0, 0.0, 125.0],
            6.0,
            &contour,
            &contour,
        );
        let objects = ObjectsFile::read(&object_dat(&block));
        let point = Vec3::new(15.0, 15.0, 123.0);
        let no_heightmap = WaterBodies::new(100.0);
        no_heightmap.add_from_cell_data(None, 100.0, 0, 0, &objects);
        assert!(no_heightmap.is_water(point).is_none());

        let samples_per_axis = CELL_HMAP_RESOLUTION as usize;
        for (floor, expected) in [(120, true), (127, false), (110, false)] {
            let heightmap = WorldHeightmap::with_size(0, "test", 1, 1, 1.0);
            assert!(heightmap.insert_cell(0, 0, vec![floor; samples_per_axis.pow(2)]));
            let water = WaterBodies::new(100.0);
            water.add_from_cell_data(Some(&heightmap), 100.0, 0, 0, &objects);
            assert_eq!(water.is_water(point).is_some(), expected, "floor {floor}");
        }
    }

    #[test]
    fn river_like_metrics_and_cell_ingest() {
        // long thin polygon: river-like
        let pts: Vec<Vec3> = [(0.0, 0.0), (400.0, 0.0), (400.0, 40.0), (0.0, 40.0)]
            .iter()
            .map(|(x, y)| Vec3::new(*x, *y, 0.0))
            .collect();
        let m = river_like_polygon_metrics(&pts).expect("metrics");
        assert!((m.length - 400.0).abs() < 1e-3 && (m.area - 16000.0).abs() < 1e-2);
        assert!(is_river_like_polygon(&pts).is_some());
        // cell ingest: a lake contour in cell-local coordinates (type 2 = Area)
        let contour = [
            [10.0, 10.0, 0.0],
            [210.0, 10.0, 0.0],
            [210.0, 210.0, 0.0],
            [10.0, 210.0, 0.0],
        ];
        let block = water_record(2, [0.0, 0.0, 120.0], [0.0, 0.0, 125.0], 6.0, &[], &contour);
        let objects = ObjectsFile::read(&object_dat(&block));
        let w = WaterBodies::new(100.0);
        w.add_from_cell_data(None, 100.0, 1, 0, &objects);
        let areas = w.areas_snapshot();
        assert_eq!(areas.len(), 1);
        assert_eq!(areas[0].name, "Water_C1-0_1");
        assert!(w.is_water(Vec3::new(1124.0, 100.0, 124.0)).is_some());
        // an ocean volume (type 1 = Ocean) at sea level is skipped
        let block = water_record(1, [0.0, 0.0, 100.0], [0.0, 0.0, 100.5], 6.0, &[], &contour);
        let w = WaterBodies::new(100.0);
        w.add_from_cell_data(None, 100.0, 0, 0, &ObjectsFile::read(&object_dat(&block)));
        assert_eq!(w.area_count(), 0);
    }

    /// A contour reaching past -512 / 2048 from its cell origin (the real volumes of
    /// main_world cells 24-7 and 24-8 go to -1 111 / 2 104) stays one cell-local polygon, it is
    /// not stretched to the world origin over dry land.
    #[test]
    fn contour_beyond_the_cell_stays_local() {
        let contour = [
            [-1100.0, -300.0, 0.0],
            [50.0, -300.0, 0.0],
            [50.0, 100.0, 0.0],
            [-1100.0, 100.0, 0.0],
        ];
        let block = water_record(2, [0.0, 0.0, 278.0], [0.0, 0.0, 293.0], 15.0, &[], &contour);
        let w = WaterBodies::new(100.0);
        w.add_from_cell_data(None, 100.0, 24, 7, &ObjectsFile::read(&object_dat(&block)));
        let areas = w.areas_snapshot();
        assert_eq!(areas.len(), 1);
        let b = areas[0].bounding_box;
        assert_eq!(
            (b.x, b.y, b.width, b.height),
            (23476.0, 6868.0, 1150.0, 400.0)
        );
        assert!(w.is_water(Vec3::new(24000.0, 7000.0, 290.0)).is_some());
        // dry land far outside the volume, under the old stretched polygon
        assert!(w.is_water(Vec3::new(22450.0, 7100.0, 280.0)).is_none());
        assert!(w.is_water(Vec3::new(5000.0, 3000.0, 285.0)).is_none());
    }
}
