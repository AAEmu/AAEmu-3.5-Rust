//! Port of `AAEmu.Game/Physics/ShipSiegeAoEHit.cs`: extends a siege circle AoE
//! from the skill's pivot + `Unit.ModelSize` to the struck long hull's mass OBB
//! (XZ), without duplicating targets already collected.

use super::ship::PhysShip;

/// `ShipSiegeAoEHit.PivotQuerySlackMeters`: extra metres added to the siege
/// radius when querying nearby ship pivots so long hulls are not missed.
pub const PIVOT_QUERY_SLACK_METERS: f32 = 100.0;

/// `WorldManager.GetAround<Slave>` radius for a siege AoE of `radius` metres.
pub fn pivot_query_radius(radius: f32) -> f32 {
    if !radius.is_finite() || radius < 0.0 {
        return 0.0;
    }
    radius + PIVOT_QUERY_SLACK_METERS
}

/// `ShipSiegeAoEHit.CircleHitsHull`: whether a siege circle at `(world_x, world_y)`
/// intersects the hull's mass box in the horizontal plane, accounting for yaw,
/// scale and mass-centre offset. Coordinates are physics `(x east, y north)`.
#[allow(clippy::too_many_arguments)]
pub fn circle_hits_hull(
    world_x: f32,
    world_y: f32,
    radius: f32,
    hull_x: f32,
    hull_y: f32,
    bow: f32,
    mass_center_x: f32,
    mass_center_y: f32,
    mass_box_size_x: f32,
    mass_box_size_y: f32,
    scale: f32,
) -> bool {
    if !world_x.is_finite()
        || !world_y.is_finite()
        || !radius.is_finite()
        || radius <= 0.0
        || !hull_x.is_finite()
        || !hull_y.is_finite()
        || !bow.is_finite()
        || !scale.is_finite()
        || scale <= 0.0
    {
        return false;
    }
    // `PhysShip::bow()` heading: bow vector = (cos bow, sin bow),
    // starboard = (sin bow, -cos bow) in physics (x east, y north).
    let (sin, cos) = bow.sin_cos();
    let (bow_x, bow_y) = (cos, sin);
    let (stb_x, stb_y) = (sin, -cos);
    let rel_x = world_x - hull_x;
    let rel_y = world_y - hull_y;
    // Conjugate of the yaw rotation: world -> hull local (x starboard, y bow).
    let local_x = rel_x * stb_x + rel_y * stb_y - mass_center_x * scale;
    let local_y = rel_x * bow_x + rel_y * bow_y - mass_center_y * scale;
    let half_width = (mass_box_size_x * scale * 0.5).max(0.01);
    let half_length = (mass_box_size_y * scale * 0.5).max(0.01);
    let ox = local_x - local_x.clamp(-half_width, half_width);
    let oy = local_y - local_y.clamp(-half_length, half_length);
    ox * ox + oy * oy <= radius * radius
}

/// `ShipSiegeAoEHit.TrySiegePointHitsShipMassBoxXz` for a Rust [`PhysShip`].
pub fn circle_hits_phys_ship(world_x: f32, world_y: f32, radius: f32, ship: &PhysShip) -> bool {
    circle_hits_hull(
        world_x,
        world_y,
        radius,
        ship.pos.x,
        ship.pos.z,
        ship.bow(),
        ship.model.mass_center_x,
        ship.model.mass_center_y,
        ship.model.mass_box_size_x,
        ship.model.mass_box_size_y,
        ship.spec.scale,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::systems::ai::physics::ship::tests::{model, spec};
    use crate::systems::ai::physics::ship::{PhysShip, ShipGameView};

    #[test]
    fn siege_circle_hits_long_hull_away_from_pivot_and_respects_yaw() {
        // Model 3 mass box: 4 x 8 full extents (half 2 x 4), mass centre (0, 0).
        let s = PhysShip::new(
            spec(1, 1000.0, 1000.0, 99.0, 0.0),
            model(),
            ShipGameView::default(),
        );
        assert_eq!(
            (s.model.mass_box_size_x, s.model.mass_box_size_y),
            (4.0, 14.0)
        );
        // Hull at game (x=1000, north=99, up=1000), bow along +Z (north), half-length 7.
        // Pivot is behind the hull; the shell lands near the bow away from the pivot.
        assert!(!circle_hits_phys_ship(1000.0, 80.0, 1.0, &s));
        assert!(circle_hits_phys_ship(1000.0, 105.5, 1.0, &s));
        assert!(!circle_hits_phys_ship(1000.0, 108.0, 1.0, &s));
        assert!(circle_hits_phys_ship(1000.0, 108.0, 2.0, &s));
        // Rotating the hull 90 degrees moves its bow to +X (east axis).
        let turned = PhysShip::new(
            spec(2, 1000.0, 1000.0, 99.0, -std::f32::consts::FRAC_PI_2),
            model(),
            ShipGameView::default(),
        );
        assert!(circle_hits_phys_ship(1006.5, 99.0, 1.0, &turned));
        assert!(!circle_hits_phys_ship(1000.0, 106.0, 1.0, &turned));
    }

    #[test]
    fn mass_center_offset_scale_and_hostile_inputs() {
        // Model 6-like: mass centre +3 along bow, 6.5 x 30 full box, bow north.
        let north = std::f32::consts::FRAC_PI_2;
        assert!(circle_hits_hull(
            1000.0, 1018.0, 1.0, 1000.0, 1000.0, north, 0.0, 3.0, 6.5, 30.0, 1.0
        ));
        assert!(!circle_hits_hull(
            1000.0, 1018.0, 1.0, 1000.0, 1000.0, north, 0.0, 0.0, 6.5, 30.0, 1.0
        ));
        assert_eq!(pivot_query_radius(12.5), 112.5);
        assert_eq!(pivot_query_radius(f32::NAN), 0.0);
        assert_eq!(pivot_query_radius(-1.0), 0.0);
        for radius in [0.0, -1.0, f32::NAN, f32::INFINITY] {
            assert!(!circle_hits_hull(
                0.0, 0.0, radius, 0.0, 0.0, 0.0, 0.0, 0.0, 4.0, 8.0, 1.0
            ));
        }
        assert!(!circle_hits_hull(
            f32::NAN,
            0.0,
            1.0,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            4.0,
            8.0,
            1.0
        ));
        assert!(!circle_hits_hull(
            0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 4.0, 8.0, -1.0
        ));
    }
}
