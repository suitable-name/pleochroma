//! Fixtures the zoning tests share: a seeded generator and the common zone builders.

use super::{Zone, ZoneAbsorption, ZoneFrame, ZoneShape, ZonedAbsorption};
use crate::optics::absorption::{AbsorptionBand, AbsorptionTensor};
use glam::{DQuat, DVec3};

/// A splitmix64 generator, so the property tests need no dependency.
pub(super) struct Rng(pub(super) u64);

impl Rng {
    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniform in [0, 1).
    pub(super) fn unit(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64
    }

    /// Uniform from `lo` up to, not including, `hi`.
    pub(super) fn range(&mut self, lo: f64, hi: f64) -> f64 {
        (hi - lo).mul_add(self.unit(), lo)
    }

    /// A point of the cube `[-half, half]^3`.
    pub(super) fn point(&mut self, half: f64) -> DVec3 {
        DVec3::new(
            self.range(-half, half),
            self.range(-half, half),
            self.range(-half, half),
        )
    }

    /// A uniformly spread unit direction (rejection sampling in the unit ball).
    pub(super) fn direction(&mut self) -> DVec3 {
        loop {
            let v = self.point(1.0);
            let l = v.length();
            if l > 0.1 && l <= 1.0 {
                return v / l;
            }
        }
    }
}

/// The normalised vector `(x, y, z)`.
pub(super) fn unit(x: f64, y: f64, z: f64) -> DVec3 {
    DVec3::new(x, y, z).normalize()
}

/// A one-band isotropic zone absorption with the given peak.
pub(super) fn absorb(peak: f32) -> ZoneAbsorption {
    ZoneAbsorption::per_mm(AbsorptionTensor::isotropic(vec![AbsorptionBand::new(
        550.0, 1.0e6, peak,
    )]))
}

/// A frame with a generic rotation and translation.
pub(super) fn test_frame() -> ZoneFrame {
    ZoneFrame {
        rotation: DQuat::from_axis_angle(unit(1.0, 2.0, 3.0), 0.7),
        translation: DVec3::new(0.3, -0.2, 0.5),
    }
}

/// A base plus the given shapes in order, with `frame` and `softness`; the fixture must validate.
pub(super) fn build(shapes: Vec<ZoneShape>, frame: ZoneFrame, softness: f32) -> ZonedAbsorption {
    let mut z = ZonedAbsorption::new(absorb(0.1));
    z.frame = frame;
    z.boundary_softness_mm = softness;
    for (i, shape) in shapes.into_iter().enumerate() {
        z.zones.push(Zone {
            shape,
            absorption: absorb(0.2 * (i + 1) as f32),
        });
    }
    assert_eq!(z.validate(), Ok(()), "fixture must validate");
    z
}

/// The vertices and triangles of an axis-aligned cube of half width `half` around `centre`.
pub(super) fn cube_parts(centre: DVec3, half: f64) -> (Vec<[f64; 3]>, Vec<[u32; 3]>) {
    let mut vertices = Vec::new();
    for i in 0..8u32 {
        let sx = if i & 1 == 0 { -1.0 } else { 1.0 };
        let sy = if i & 2 == 0 { -1.0 } else { 1.0 };
        let sz = if i & 4 == 0 { -1.0 } else { 1.0 };
        // Index bits: x = bit 0, y = bit 1, z = bit 2 -> v0(-,-,-) v1(+,-,-) v2(-,+,-) ...
        vertices.push([
            f64::mul_add(sx, half, centre.x),
            f64::mul_add(sy, half, centre.y),
            f64::mul_add(sz, half, centre.z),
        ]);
    }
    // The triangle list below is written for v0(-,-,-) v1(+,-,-) v2(+,+,-) v3(-,+,-)
    // v4(-,-,+) v5(+,-,+) v6(+,+,+) v7(-,+,+), so reorder the bit-indexed vertices to match.
    let order = [0usize, 1, 3, 2, 4, 5, 7, 6];
    let vertices: Vec<[f64; 3]> = order.iter().map(|&i| vertices[i]).collect();
    let triangles = vec![
        [0, 3, 2],
        [0, 2, 1],
        [4, 5, 6],
        [4, 6, 7],
        [0, 1, 5],
        [0, 5, 4],
        [3, 7, 6],
        [3, 6, 2],
        [0, 4, 7],
        [0, 7, 3],
        [1, 2, 6],
        [1, 6, 5],
    ];
    (vertices, triangles)
}

/// The cube of [`cube_parts`] as a mesh-shell zone shape.
pub(super) fn cube_shape(centre: DVec3, half: f64) -> ZoneShape {
    let (vertices, triangles) = cube_parts(centre, half);
    ZoneShape::MeshShell {
        vertices,
        triangles,
    }
}
