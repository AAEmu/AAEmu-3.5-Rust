//! 3.5 `Models/Game/World/SpawnAreaTriangle` and `NpcSpawner.PickTriangle`:
//! uniform sampling inside one weighted triangle of an area spawner's roaming polygon
//! (triangulation from the client's `npc_spawners.g`).

use rand::Rng;

/// One weighted triangle `(A, B, C)`; `rate` is its fraction of the polygon area.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpawnAreaTriangle {
    pub a: [f32; 3],
    pub b: [f32; 3],
    pub c: [f32; 3],
    pub rate: f32,
}

impl SpawnAreaTriangle {
    /// `SpawnAreaTriangle.RandomPoint`: uniform random point inside the triangle using
    /// `sqrt(r1)` barycentric coordinates.
    pub fn random_point(&self, rng: &mut impl Rng) -> [f32; 3] {
        let r1 = rng.gen::<f32>();
        let r2 = rng.gen::<f32>();
        let sqrt_r1 = r1.sqrt();
        let wa = 1.0 - sqrt_r1;
        let wb = sqrt_r1 * (1.0 - r2);
        let wc = sqrt_r1 * r2;
        [
            wa * self.a[0] + wb * self.b[0] + wc * self.c[0],
            wa * self.a[1] + wb * self.b[1] + wc * self.c[1],
            wa * self.a[2] + wb * self.b[2] + wc * self.c[2],
        ]
    }
}

/// `NpcSpawner.PickTriangle`: proportional to `rate` (`rate <= 0` counts as `1`), falling back
/// to the first triangle when the accumulated roll has not landed on any row.
pub fn pick_triangle<'a>(
    triangles: &'a [SpawnAreaTriangle],
    rng: &mut impl Rng,
) -> Option<&'a SpawnAreaTriangle> {
    let total: f32 = triangles
        .iter()
        .map(|t| if t.rate > 0.0 { t.rate } else { 1.0 })
        .sum();
    if !total.is_finite() || total <= 0.0 {
        return triangles.first();
    }
    let mut roll = rng.gen::<f32>() * total;
    for triangle in triangles {
        roll -= if triangle.rate > 0.0 {
            triangle.rate
        } else {
            1.0
        };
        if roll <= 0.0 {
            return Some(triangle);
        }
    }
    triangles.first()
}

#[cfg(test)]
mod tests {
    use rand::{rngs::StdRng, SeedableRng};

    use super::*;

    fn tri(rate: f32) -> SpawnAreaTriangle {
        SpawnAreaTriangle {
            a: [0.0, 0.0, 100.0],
            b: [10.0, 0.0, 100.0],
            c: [0.0, 10.0, 100.0],
            rate,
        }
    }

    #[test]
    fn random_point_is_uniform_inside_the_triangle() {
        let t = tri(1.0);
        let mut rng = StdRng::seed_from_u64(1234);
        let mut sum = [0.0; 3];
        const N: usize = 20_000;
        for _ in 0..N {
            let p = t.random_point(&mut rng);
            // Triangle (0,0)-(10,0)-(0,10): x >= 0, y >= 0, x + y <= 10, z interpolated.
            assert!(
                p[0] >= -1e-4 && p[1] >= -1e-4 && p[0] + p[1] <= 10.0 + 1e-3,
                "{p:?}"
            );
            assert!((p[2] - 100.0).abs() < 1e-3);
            for i in 0..3 {
                sum[i] += p[i];
            }
        }
        // Centroid of the uniform distribution is (a + b + c) / 3.
        assert!((sum[0] / N as f32 - 10.0 / 3.0).abs() < 0.1);
        assert!((sum[1] / N as f32 - 10.0 / 3.0).abs() < 0.1);
    }

    #[test]
    fn pick_triangle_respects_rates_and_guards_bad_weights() {
        let mut rng = StdRng::seed_from_u64(7);
        assert_eq!(pick_triangle(&[], &mut rng), None);
        let wide = SpawnAreaTriangle {
            rate: 9.0,
            ..tri(9.0)
        };
        let narrow = SpawnAreaTriangle {
            rate: 1.0,
            ..tri(1.0)
        };
        let rows = [wide, narrow];
        let mut wide_hits = 0;
        for _ in 0..10_000 {
            if std::ptr::eq(pick_triangle(&rows, &mut rng).unwrap(), &rows[0]) {
                wide_hits += 1;
            }
        }
        assert!((8_500..=9_500).contains(&wide_hits), "hits {wide_hits}");

        // rate <= 0 (including NaN, whose `> 0` comparison is false) counts as 1.
        let zero = [tri(0.0), tri(-3.0)];
        assert!(pick_triangle(&zero, &mut rng).is_some());
        let bad_nan = [tri(f32::NAN), tri(1.0)];
        assert!(pick_triangle(&bad_nan, &mut rng).is_some());
        // A non-finite total falls back to the first row.
        let bad_inf = [tri(f32::INFINITY), tri(1.0)];
        assert!(std::ptr::eq(
            pick_triangle(&bad_inf, &mut rng).unwrap(),
            &bad_inf[0]
        ));
    }
}
