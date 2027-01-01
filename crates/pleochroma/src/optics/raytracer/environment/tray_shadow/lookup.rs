//! Plane intersection and interpolation, with arithmetic mirrored by the GPU lookup.

use super::{
    TRAY_SHADOW_BAND_WIDTH_NM, TRAY_SHADOW_BANDS, TRAY_SHADOW_FIRST_CENTER_NM, TrayShadowMap,
};
use glam::Vec3;
use std::cmp::Ordering;

#[cfg(test)]
thread_local! {
    pub(super) static SPATIAL_PREPARATIONS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Index of the last band: the upper clamp and neighbour bound of the band coordinate.
const LAST_BAND: usize = TRAY_SHADOW_BANDS - 1;
/// [`LAST_BAND`] as the float the band coordinate is clamped to.
const LAST_BAND_F: f32 = (TRAY_SHADOW_BANDS - 1) as f32;

/// Linear interpolation in the operation order shared with WGSL bit for bit: a plain multiply
/// and add, not a fused one.
const fn lerp(a: f32, b: f32, t: f32) -> f32 {
    let step = (b - a) * t;
    a + step
}

/// Neighbour indices and interpolation weight for a clamped texel coordinate.
///
/// The coordinate is clamped to the nonnegative map dimension.
fn neighbours(value: f32, last: usize) -> (usize, usize, f32) {
    let lower = crate::cast::f32_to_usize(value.floor());
    let upper = (lower + 1).min(last);
    (lower, upper, value - lower as f32)
}

struct Spatial {
    corners: [usize; 4],
    ax: f32,
    ay: f32,
}

impl Spatial {
    const fn interpolate(&self, [a, b, c, d]: [f32; 4]) -> f32 {
        lerp(lerp(a, b, self.ax), lerp(c, d, self.ax), self.ay)
    }
}

impl TrayShadowMap {
    /// Where a downward ray from above the tray meets it, in map coordinates `[-1, 1]²`.
    /// The negated comparisons send a NaN component to the no-shadow path, as the WGSL twin does.
    ///
    /// C7 and the WGSL state the tests negated so that a NaN component means no shadow; the
    /// `partial_cmp` forms below keep that sense. The arithmetic is plain operations mirrored
    /// in WGSL: `mul_add` would break the CPU/GPU twin.
    #[must_use]
    pub fn plane_uv(&self, origin: Vec3, dir: Vec3) -> Option<[f32; 2]> {
        let points_down = dir.y.partial_cmp(&0.0) == Some(Ordering::Less);
        let above_plane = origin.y.partial_cmp(&self.plane_y) == Some(Ordering::Greater);
        if !points_down || !above_plane {
            return None;
        }
        let travel = (self.plane_y - origin.y) / dir.y;
        let along_x = dir.x * travel;
        let along_z = dir.z * travel;
        let hit_x = origin.x + along_x;
        let hit_z = origin.z + along_z;
        let map_u = (hit_x - self.center[0]) / self.half_extent;
        let map_v = (hit_z - self.center[1]) / self.half_extent;
        let in_map = |coordinate: f32| {
            matches!(
                coordinate.abs().partial_cmp(&1.0),
                Some(Ordering::Less | Ordering::Equal)
            )
        };
        if !in_map(map_u) || !in_map(map_v) {
            return None;
        }
        Some([map_u, map_v])
    }

    /// Spatial interpolation indices and weights, clamped to the outer texel centres.
    ///
    /// Plain operations mirrored in WGSL; `mul_add` would break the CPU/GPU twin.
    fn spatial(&self, uv: [f32; 2]) -> Spatial {
        #[cfg(test)]
        SPATIAL_PREPARATIONS.with(|count| count.set(count.get() + 1));
        let half = 0.5 * self.resolution as f32;
        let last = self.resolution - 1;
        let scaled_x = (uv[0] + 1.0) * half;
        let scaled_y = (uv[1] + 1.0) * half;
        let fx = (scaled_x - 0.5).clamp(0.0, last as f32);
        let fy = (scaled_y - 0.5).clamp(0.0, last as f32);
        let last = usize::try_from(last).unwrap_or(usize::MAX);
        let (i0, i1, ax) = neighbours(fx, last);
        let (j0, j1, ay) = neighbours(fy, last);
        let n = self.resolution as usize;
        Spatial {
            corners: [j0 * n + i0, j0 * n + i1, j1 * n + i0, j1 * n + i1],
            ax,
            ay,
        }
    }

    /// Irradiance ratio at map coordinates and wavelength, interpolated over centres.
    /// Coordinates outside the map give exactly one, leaving the tray unchanged.
    ///
    /// `lambda_nm` must be finite: a NaN wavelength propagates through the clamp.
    #[must_use]
    pub fn factor_at(&self, uv: [f32; 2], lambda_nm: f32) -> f32 {
        if !uv.iter().all(|v| v.abs() <= 1.0) {
            return 1.0;
        }
        self.factor_in(&self.spatial(uv), lambda_nm)
    }

    fn factor_in(&self, spatial: &Spatial, lambda_nm: f32) -> f32 {
        let fb = ((lambda_nm - TRAY_SHADOW_FIRST_CENTER_NM) / TRAY_SHADOW_BAND_WIDTH_NM)
            .clamp(0.0, LAST_BAND_F);
        let (b0, b1, ab) = neighbours(fb, LAST_BAND);
        let bil = |band| {
            spatial.interpolate(
                spatial
                    .corners
                    .map(|texel| self.factors[texel * TRAY_SHADOW_BANDS + band]),
            )
        };
        lerp(bil(b0), bil(b1), ab)
    }

    /// Every channel's ratio, or `None` when the ray does not meet this map.
    #[must_use]
    pub fn factors_for<const N: usize>(
        &self,
        origin: Vec3,
        dir: Vec3,
        lambdas: &[f32; N],
    ) -> Option<[f32; N]> {
        let uv = self.plane_uv(origin, dir)?;
        let spatial = self.spatial(uv);
        Some(std::array::from_fn(|k| {
            self.factor_in(&spatial, lambdas[k])
        }))
    }

    /// Bilinear linear-sRGB ratios for a Ray-Traced ray meeting this map.
    #[must_use]
    pub fn factor_rgb_for(&self, origin: Vec3, dir: Vec3) -> Option<[f32; 3]> {
        let uv = self.plane_uv(origin, dir)?;
        let spatial = self.spatial(uv);
        Some(std::array::from_fn(|k| {
            spatial.interpolate(spatial.corners.map(|texel| self.factors_rgb[texel][k]))
        }))
    }
}
