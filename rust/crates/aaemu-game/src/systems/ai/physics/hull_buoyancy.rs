//! Port of `AAEmu.Game/Physics/Hulls/HullBuoyancy.cs`: clipped flotation surfaces
//! (`Surface.Measure`), circular-segment tube quadrature (`Tube.Measure`) and the
//! displaced volume / first moment / water-drag integrals.
//!
//! Coordinates are the hull's local frame `(x starboard, y bow, z up)` matching C#;
//! integrals use `f64` while surface coordinates are `f32`-derived.

use std::ops::Add;

/// Upper bound on vertices/triangles of a loaded prefab flotation proxy.
pub const MAX_SURFACE_VERTICES: usize = 512;
pub const MAX_SURFACE_TRIANGLES: usize = 1024;

/// A 3D vector in the hull's local frame.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct V3 {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

impl V3 {
    pub const ZERO: Self = Self {
        x: 0.0,
        y: 0.0,
        z: 0.0,
    };
    pub const UNIT_Z: Self = Self {
        x: 0.0,
        y: 0.0,
        z: 1.0,
    };

    pub fn new(x: f64, y: f64, z: f64) -> Self {
        Self { x, y, z }
    }

    pub fn is_finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite() && self.z.is_finite()
    }

    pub fn dot(self, other: Self) -> f64 {
        self.x * other.x + self.y * other.y + self.z * other.z
    }

    pub fn cross(self, other: Self) -> Self {
        Self {
            x: self.y * other.z - self.z * other.y,
            y: self.z * other.x - self.x * other.z,
            z: self.x * other.y - self.y * other.x,
        }
    }

    pub fn len(self) -> f64 {
        self.dot(self).sqrt()
    }

    pub fn scale(self, s: f64) -> Self {
        Self {
            x: self.x * s,
            y: self.y * s,
            z: self.z * s,
        }
    }

    pub fn normalize(self) -> Option<Self> {
        let len = self.len();
        (len > 1e-9 && len.is_finite()).then(|| self.scale(1.0 / len))
    }
}

impl Add for V3 {
    type Output = Self;
    fn add(self, other: Self) -> Self {
        Self {
            x: self.x + other.x,
            y: self.y + other.y,
            z: self.z + other.z,
        }
    }
}

/// `HullBuoyancy.Submersion`: displaced volume, first moment about the mass centre,
/// water drag force and drag torque.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Submersion {
    pub volume: f64,
    pub first_moment: V3,
    pub drag: V3,
    pub drag_torque: V3,
}

impl Add for Submersion {
    type Output = Self;
    fn add(self, other: Self) -> Self {
        Self {
            volume: self.volume + other.volume,
            first_moment: self.first_moment + other.first_moment,
            drag: self.drag + other.drag,
            drag_torque: self.drag_torque + other.drag_torque,
        }
    }
}

/// Sutherland-Hodgman polygon clip against `dot(gradient, p) + offset > 0`
/// (`HullBuoyancy.Surface.Clip`), bounded to `output.len()` vertices.
fn clip(input: &[V3], gradient: V3, offset: f64, output: &mut [V3]) -> usize {
    let cap = output.len();
    if input.is_empty() || cap < 3 {
        return 0;
    }
    let mut count = 0;
    let mut previous = input[input.len() - 1];
    let mut prev_dist = gradient.dot(previous) + offset;
    for &current in input {
        let dist = gradient.dot(current) + offset;
        if (dist > 0.0) != (prev_dist > 0.0) {
            let denom = prev_dist - dist;
            if denom.abs() > 1e-12 && count < cap {
                let t = prev_dist / denom;
                output[count] = V3 {
                    x: previous.x + (current.x - previous.x) * t,
                    y: previous.y + (current.y - previous.y) * t,
                    z: previous.z + (current.z - previous.z) * t,
                };
                count += 1;
            }
        }
        if dist > 0.0 && count < cap {
            output[count] = current;
            count += 1;
        }
        previous = current;
        prev_dist = dist;
    }
    count
}

/// `HullBuoyancy.Surface.Accumulate`: linear pressure and first moment.
fn accumulate(
    point: V3,
    area: f64,
    normal: V3,
    gradient: V3,
    approach: f64,
    force: &mut V3,
    torque: &mut V3,
) {
    let pressure = normal.scale(-area * (gradient.dot(point) + approach).max(0.0));
    *force = *force + pressure;
    *torque = *torque + point.cross(pressure);
}

/// `HullBuoyancy.Surface`: a closed flotation mesh in the hull's local frame.
#[derive(Debug, Clone)]
pub struct Surface {
    vertices: Vec<V3>,
    triangles: Vec<usize>,
    bottom: f64,
    top: f64,
    full_volume: f64,
    winding: f64,
}

impl Surface {
    /// Validates bounds and computes winding/full volume as in C#'s constructor.
    pub fn new(vertices: Vec<V3>, triangles: Vec<usize>, bottom: f64, top: f64) -> Option<Self> {
        if vertices.is_empty()
            || triangles.len() < 3
            || !triangles.len().is_multiple_of(3)
            || vertices.len() > MAX_SURFACE_VERTICES
            || triangles.len() > MAX_SURFACE_TRIANGLES
            || !vertices.iter().all(|v| v.is_finite())
            || !triangles.iter().all(|&i| i < vertices.len())
            || !bottom.is_finite()
            || !top.is_finite()
        {
            return None;
        }
        let mut s = Self {
            vertices,
            triangles,
            bottom,
            top,
            full_volume: 0.0,
            winding: 1.0,
        };
        let measure = s.measure(V3::UNIT_Z, top, V3::ZERO, V3::ZERO, V3::ZERO);
        if !measure.volume.is_finite() {
            return None;
        }
        s.winding = if measure.volume < 0.0 { -1.0 } else { 1.0 };
        s.full_volume = measure.volume.abs();
        (s.full_volume > 0.0).then_some(s)
    }

    /// `HullBuoyancy.Surface.FromBox`: 8 vertices / 12 triangles of an axis-aligned box.
    pub fn from_box(centre: V3, half: V3) -> Option<Self> {
        if !centre.is_finite()
            || !half.is_finite()
            || half.x <= 0.0
            || half.y <= 0.0
            || half.z <= 0.0
        {
            return None;
        }
        let mut vertices = Vec::with_capacity(8);
        for i in 0..8 {
            vertices.push(V3::new(
                centre.x + half.x * if (i & 1) == 0 { -1.0 } else { 1.0 },
                centre.y + half.y * if (i & 2) == 0 { -1.0 } else { 1.0 },
                centre.z + half.z * if (i & 4) == 0 { -1.0 } else { 1.0 },
            ));
        }
        Self::new(
            vertices,
            vec![
                0, 2, 3, 0, 3, 1, 4, 5, 7, 4, 7, 6, 0, 1, 5, 0, 5, 4, 2, 6, 7, 2, 7, 3, 0, 4, 6, 0,
                6, 2, 1, 3, 7, 1, 7, 5,
            ],
            centre.z - half.z,
            centre.z + half.z,
        )
    }

    pub fn displaced_volume(&self, level: f64) -> f64 {
        if level <= self.bottom {
            return 0.0;
        }
        if level >= self.top {
            return self.full_volume;
        }
        self.measure(V3::UNIT_Z, level, V3::ZERO, V3::ZERO, V3::ZERO)
            .volume
            .min(self.full_volume)
            .max(0.0)
    }

    /// `HullBuoyancy.Surface.Measure`: clipped tetrahedra + entering-face drag integrals.
    pub fn measure(
        &self,
        up: V3,
        level: f64,
        mass_centre: V3,
        velocity: V3,
        angular_velocity: V3,
    ) -> Submersion {
        if !up.is_finite()
            || !level.is_finite()
            || !mass_centre.is_finite()
            || !velocity.is_finite()
            || !angular_velocity.is_finite()
        {
            return Submersion::default();
        }
        if up == V3::UNIT_Z && level <= self.bottom {
            return Submersion::default();
        }
        let first = self.vertices[0] + mass_centre.scale(-1.0);
        let height = level - up.dot(mass_centre);
        let origin = if up == V3::UNIT_Z && level > self.top {
            first
        } else {
            first + up.scale(height - up.dot(first))
        };
        let moving = velocity != V3::ZERO || angular_velocity != V3::ZERO;
        let mut volume = 0.0;
        let mut moment = V3::ZERO;
        let mut drag = V3::ZERO;
        let mut drag_torque = V3::ZERO;
        let mut polygon = [V3::ZERO; 5];
        let mut entering = [V3::ZERO; 5];
        for tri in self.triangles.as_chunks::<3>().0 {
            let face = [
                self.vertices[tri[0]] + mass_centre.scale(-1.0),
                self.vertices[tri[1]] + mass_centre.scale(-1.0),
                self.vertices[tri[2]] + mass_centre.scale(-1.0),
            ];
            let count = clip(&face, up.scale(-1.0), height, &mut polygon);
            for j in 1..count.saturating_sub(1) {
                let v = self.winding / 6.0
                    * (polygon[0] + origin.scale(-1.0)).dot(
                        (polygon[j] + origin.scale(-1.0))
                            .cross(polygon[j + 1] + origin.scale(-1.0)),
                    );
                volume += v;
                moment =
                    moment + (origin + polygon[0] + polygon[j] + polygon[j + 1]).scale(v * 0.25);
            }
            if !moving || count < 3 {
                continue;
            }
            let normal = (face[1] + face[0].scale(-1.0)).cross(face[2] + face[0].scale(-1.0));
            let len = normal.len();
            if len <= 0.0 || !len.is_finite() {
                continue;
            }
            let normal = normal.scale(self.winding / len);
            let gradient = normal.cross(angular_velocity);
            let approach = normal.dot(velocity);
            let entering_count = clip(&polygon[..count], gradient, approach, &mut entering);
            for j in 1..entering_count.saturating_sub(1) {
                let (a, b, c) = (entering[0], entering[j], entering[j + 1]);
                let area = (b + a.scale(-1.0)).cross(c + a.scale(-1.0)).len() * 0.5;
                let sum = (a + b + c).scale(1.0 / 6.0);
                for p in [a, b, c] {
                    accumulate(
                        sum + p.scale(0.5),
                        area / 3.0,
                        normal,
                        gradient,
                        approach,
                        &mut drag,
                        &mut drag_torque,
                    );
                }
            }
        }
        Submersion {
            volume,
            first_moment: moment,
            drag,
            drag_torque,
        }
    }
}

/// `HullBuoyancy.Tube`: circular tube along the hull's Y (bow) axis with
/// 8-point Gauss-Legendre quadrature on the partially submerged segment.
#[derive(Debug, Clone)]
pub struct Tube {
    radius: f64,
    half_length: f64,
    offset_z: f64,
    surface: Surface,
}

const GAUSS_NODES: [f64; 8] = [
    -0.960_289_856_5,
    -0.796_666_477_4,
    -0.525_532_409_9,
    -0.183_434_642_5,
    0.183_434_642_5,
    0.525_532_409_9,
    0.796_666_477_4,
    0.960_289_856_5,
];
const GAUSS_WEIGHTS: [f64; 8] = [
    0.101_228_536_3,
    0.222_381_034_5,
    0.313_706_645_9,
    0.362_683_783_4,
    0.362_683_783_4,
    0.313_706_645_9,
    0.222_381_034_5,
    0.101_228_536_3,
];

impl Tube {
    pub fn new(radius: f64, half_length: f64, offset_z: f64) -> Option<Self> {
        if !radius.is_finite()
            || radius <= 0.0
            || !half_length.is_finite()
            || half_length <= 0.0
            || !offset_z.is_finite()
            || offset_z == 0.0
        {
            return None;
        }
        const SIDES: usize = 32;
        let mut vertices = Vec::with_capacity(2 * SIDES + 2);
        let mut triangles = Vec::with_capacity(12 * SIDES);
        for i in 0..SIDES {
            let theta = (i as f64) * std::f64::consts::TAU / (SIDES as f64);
            let (sin, cos) = theta.sin_cos();
            let lower = i * 2;
            let upper = lower + 1;
            let next = (lower + 2) % (2 * SIDES);
            vertices.push(V3::new(radius * cos, -half_length, offset_z + radius * sin));
            vertices.push(V3::new(radius * cos, half_length, offset_z + radius * sin));
            triangles.extend([lower, upper, next, next, upper, next + 1]);
        }
        let (a, b) = (2 * SIDES, 2 * SIDES + 1);
        vertices.push(V3::new(0.0, -half_length, offset_z));
        vertices.push(V3::new(0.0, half_length, offset_z));
        for i in 0..SIDES {
            let lower = i * 2;
            let upper = lower + 1;
            let next = (lower + 2) % (2 * SIDES);
            triangles.extend([a, lower, next, b, next + 1, upper]);
        }
        let surface = Surface::new(vertices, triangles, offset_z - radius, offset_z + radius)?;
        Some(Self {
            radius,
            half_length,
            offset_z,
            surface,
        })
    }

    pub fn displaced_volume(&self, level: f64) -> f64 {
        if !level.is_finite() {
            return 0.0;
        }
        let h = (level - self.offset_z) / self.radius;
        2.0 * self.half_length * self.disk(h).0
    }

    /// Circular segment `(area, first moment)` of a unit-radius disk cut at `height`.
    fn disk(&self, height: f64) -> (f64, f64) {
        if height <= -1.0 {
            return (0.0, 0.0);
        }
        let scale = self.radius * self.radius;
        if height >= 1.0 {
            return (std::f64::consts::PI * scale, 0.0);
        }
        let chord = (1.0 - height * height).max(0.0).sqrt();
        (
            ((-height).acos() + height * chord) * scale,
            -2.0 / 3.0 * scale * self.radius * chord * chord * chord,
        )
    }

    pub fn measure(
        &self,
        up: V3,
        level: f64,
        mass_centre: V3,
        velocity: V3,
        angular_velocity: V3,
    ) -> Submersion {
        if !up.is_finite() || !level.is_finite() || !mass_centre.is_finite() {
            return Submersion::default();
        }
        let radial = V3::new(up.x, 0.0, up.z);
        let vertical_radius = self.radius * radial.len();
        let axial = up.y;
        let depth = level - self.offset_z * up.z;
        if depth <= -vertical_radius - axial.abs() * self.half_length {
            return Submersion::default();
        }
        let full_disk = std::f64::consts::PI * self.radius * self.radius;
        let (mut volume, mut axial_moment, mut radial_moment) = (0.0, 0.0, 0.0);
        if vertical_radius < 1e-6 {
            let wet_end = (depth / axial.abs()).clamp(-self.half_length, self.half_length);
            volume += (wet_end + self.half_length) * full_disk;
            axial_moment += axial.signum() * 0.5 * (wet_end - self.half_length) * volume;
        } else if axial.abs() < 1e-6 {
            let disk = self.disk(depth / vertical_radius);
            volume += disk.0 * (2.0 * self.half_length);
            radial_moment += disk.1 * (2.0 * self.half_length);
        } else {
            let slope = axial.abs();
            let full_end =
                ((depth - vertical_radius) / slope).clamp(-self.half_length, self.half_length);
            let wet_end =
                ((depth + vertical_radius) / slope).clamp(-self.half_length, self.half_length);
            volume += (full_end + self.half_length) * full_disk;
            axial_moment +=
                0.5 * (full_end - self.half_length) * (full_end + self.half_length) * full_disk;
            let midpoint = (full_end + wet_end) * 0.5;
            let half_span = (wet_end - full_end) * 0.5;
            if half_span > 0.0 {
                for i in 0..GAUSS_NODES.len() {
                    let y = midpoint + GAUSS_NODES[i] * half_span;
                    let disk = self.disk((depth - slope * y) / vertical_radius);
                    let weight = GAUSS_WEIGHTS[i] * half_span;
                    volume += disk.0 * weight;
                    axial_moment += disk.0 * weight * y;
                    radial_moment += disk.1 * weight;
                }
            }
            axial_moment *= axial.signum();
        }
        let moment = (V3::new(0.0, 0.0, self.offset_z) + mass_centre.scale(-1.0)).scale(volume);
        let mut moment = V3::new(moment.x, moment.y + axial_moment, moment.z);
        if radial_moment != 0.0 {
            if let Some(n) = radial.normalize() {
                moment = moment + n.scale(radial_moment);
            }
        }
        let mut wet = if velocity != V3::ZERO || angular_velocity != V3::ZERO {
            self.surface
                .measure(up, level, mass_centre, velocity, angular_velocity)
        } else {
            Submersion::default()
        };
        wet.volume = volume;
        wet.first_moment = moment;
        wet
    }
}

/// `HullBuoyancy`: flotation surfaces in the hull's local frame.
#[derive(Debug, Clone, Default)]
pub struct HullBuoyancy {
    boxes: Vec<Surface>,
    tube: Option<Tube>,
    keel: Option<Surface>,
    capacity: f64,
}

impl HullBuoyancy {
    pub fn from_boxes(boxes: Vec<Surface>) -> Self {
        let capacity = boxes
            .iter()
            .map(|b| b.displaced_volume(f64::INFINITY))
            .sum();
        Self {
            boxes,
            tube: None,
            keel: None,
            capacity,
        }
    }

    pub fn from_tube(radius: f64, half_length: f64, offset_z: f64) -> Option<Self> {
        let tube = Tube::new(radius, half_length, offset_z)?;
        let capacity = tube.displaced_volume(f64::INFINITY);
        Some(Self {
            boxes: Vec::new(),
            tube: Some(tube),
            keel: None,
            capacity,
        })
    }

    pub fn with_keel(&self, centre: V3, half: V3) -> Option<Self> {
        let keel = Surface::from_box(centre, half)?;
        let mut out = self.clone();
        out.capacity += keel.displaced_volume(f64::INFINITY);
        out.keel = Some(keel);
        Some(out)
    }

    pub fn capacity(&self) -> f64 {
        self.capacity
    }

    pub fn is_empty(&self) -> bool {
        self.capacity <= 0.0 || !self.capacity.is_finite()
    }

    pub fn displaced_volume(&self, local_water_level: f64) -> f64 {
        let mut volume = self
            .tube
            .as_ref()
            .map_or(0.0, |t| t.displaced_volume(local_water_level))
            + self
                .keel
                .as_ref()
                .map_or(0.0, |k| k.displaced_volume(local_water_level));
        for box_surface in &self.boxes {
            volume += box_surface.displaced_volume(local_water_level);
        }
        volume
    }

    /// `HullBuoyancy.Measure`: sum of box, tube and keel submersion integrals.
    pub fn measure(
        &self,
        up: V3,
        level: f64,
        mass_centre: V3,
        velocity: V3,
        angular_velocity: V3,
    ) -> Submersion {
        let mut result = Submersion::default();
        for box_surface in &self.boxes {
            result =
                result + box_surface.measure(up, level, mass_centre, velocity, angular_velocity);
        }
        if let Some(tube) = &self.tube {
            result = result + tube.measure(up, level, mass_centre, velocity, angular_velocity);
        }
        if let Some(keel) = &self.keel {
            result = result + keel.measure(up, level, mass_centre, velocity, angular_velocity);
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn box_submersion_matches_analytic_volume_and_moment() {
        let box_surface = Surface::from_box(V3::ZERO, V3::new(2.0, 4.0, 1.0)).unwrap();
        assert!((box_surface.displaced_volume(f64::INFINITY) - 64.0).abs() < 1e-6);
        assert_eq!(box_surface.displaced_volume(-1.0), 0.0);
        assert!((box_surface.displaced_volume(0.0) - 32.0).abs() < 1e-6);
        // Centroid of the lower half of the box is at z = -0.5.
        let wet = box_surface.measure(V3::UNIT_Z, 0.0, V3::ZERO, V3::ZERO, V3::ZERO);
        assert!((wet.volume - 32.0).abs() < 1e-6);
        assert!((wet.first_moment.z / wet.volume + 0.5).abs() < 1e-6);
        // Moving water produces a finite drag opposing the downward velocity.
        let drag =
            box_surface.measure(V3::UNIT_Z, 0.0, V3::ZERO, V3::new(0.0, 0.0, -2.0), V3::ZERO);
        assert!(drag.drag.z > 0.0 && drag.drag.is_finite() && drag.drag_torque.is_finite());
    }

    #[test]
    fn tube_quadrature_and_hull_buoyancy_aggregate() {
        let tube = Tube::new(1.0, 5.0, -1.0).unwrap();
        assert!((tube.displaced_volume(2.0) - 10.0 * std::f64::consts::PI).abs() < 1e-6);
        let b = HullBuoyancy::from_tube(1.0, 5.0, -1.0)
            .unwrap()
            .with_keel(V3::new(0.0, 0.0, -2.0), V3::new(1.0, 2.0, 0.5))
            .unwrap();
        let wet = b.measure(V3::UNIT_Z, 0.0, V3::ZERO, V3::ZERO, V3::ZERO);
        assert!(wet.volume > 0.0 && wet.volume.is_finite());
        assert!((b.displaced_volume(f64::INFINITY) - b.capacity()).abs() < 1e-6);
        assert_eq!(
            b.measure(
                V3::new(f64::NAN, 0.0, 0.0),
                0.0,
                V3::ZERO,
                V3::ZERO,
                V3::ZERO
            ),
            Submersion::default()
        );
    }

    #[test]
    fn invalid_geometry_is_rejected() {
        assert!(Surface::from_box(V3::ZERO, V3::new(0.0, 1.0, 1.0)).is_none());
        assert!(Surface::new(vec![V3::new(f64::NAN, 0.0, 0.0)], vec![0, 0, 0], 0.0, 1.0).is_none());
        assert!(Tube::new(-1.0, 1.0, 0.0).is_none());
        assert!(Tube::new(1.0, 1.0, 0.0).is_none());
    }
}
