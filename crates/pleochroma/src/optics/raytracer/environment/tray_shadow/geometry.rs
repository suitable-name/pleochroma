//! Bounds and intersections for the shadow's source stone.
use super::TrayShadowOff;
use crate::{
    geometry::tool::StoneGeometry,
    optics::raytracer::{
        camera::Ray,
        environment::tray_plane::{solid_frame, solid_vertices},
        intersect::build_plane_soa,
        intersect_stone::{intersect_stone_soa, intersect_stone_soa_side},
    },
    simd::PlanesSoA32,
};
use glam::Vec3;

/// Smallest half-extent of the map, in horizontal radii of the stone.
const MIN_EXTENT_RADII: f32 = 3.0;
/// Largest half-extent of the map, in horizontal radii of the stone.
const MAX_EXTENT_RADII: f32 = 8.0;
/// Margin over the shadow tip's reach.
const REACH_MARGIN: f32 = 1.1;
/// Largest growth of the map's resolution per side.
const MAX_RESOLUTION_SCALE: f32 = 2.0;
/// Range of light elevations the reach is evaluated at, in radians.
const PITCH_RANGE: (f32, f32) = (1.0e-3, 1.5);

/// Half-extent of the map that holds the shadow of a stone `height` over the tray, with the
/// horizontal radius `radius`, under a light `pitch` radians over the horizon: the reach of the
/// shadow tip, `radius + height / tan(pitch)`, with a margin of 10 %, between three and eight
/// radii. The pitch is held to `[0.001, 1.5]` rad, so a light at or under the horizon takes the
/// upper bound.
pub(super) fn shadow_half_extent(radius: f32, height: f32, pitch: f32) -> f32 {
    let pitch = if pitch.is_finite() {
        pitch.clamp(PITCH_RANGE.0, PITCH_RANGE.1)
    } else {
        PITCH_RANGE.0
    };
    let reach = REACH_MARGIN * (radius + height.max(0.0) / pitch.tan());
    reach.clamp(MIN_EXTENT_RADII * radius, MAX_EXTENT_RADII * radius)
}

/// Tray placement and conservative bounding sphere around the stone.
pub(super) struct StoneFrame {
    /// Height of the receiving plane.
    pub(super) plane_y: f32,
    /// Horizontal centre of the map.
    pub(super) center: [f32; 2],
    /// Half-width of the square map.
    pub(super) half_extent: f32,
    /// Factor by which the map's resolution per side grows with the extent, in `[1, 2]`.
    pub(super) resolution_scale: f32,
    /// Centre of the conservative emission sphere.
    pub(super) sphere_center: Vec3,
    /// Radius of the conservative emission sphere.
    pub(super) sphere_radius: f32,
    /// Offset used for rays launched from the tray or a surface.
    pub(super) lift: f32,
}
#[expect(
    clippy::suboptimal_flops,
    reason = "the precompute has no GPU twin and no bit pin; a plain multiply-add avoids a library fma call on targets without the instruction"
)]
impl StoneFrame {
    /// Builds conservative bounds from the vertices of the true solid, with the minimum map
    /// extent of three horizontal radii.
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "the precompute builds its frame with `for_light`; the plane tests use the minimum extent"
        )
    )]
    pub(super) fn new(geom: StoneGeometry<'_>) -> Result<Self, TrayShadowOff> {
        Self::for_light(geom, None)
    }
    /// Builds conservative bounds from the vertices of the true solid.
    ///
    /// With the elevation of the lowest shadow-casting light, in radians, the map's half-extent
    /// grows to hold the shadow's tip, between three and eight horizontal radii (see
    /// [`shadow_half_extent`]); `None` keeps the minimum of three.
    pub(super) fn for_light(
        geom: StoneGeometry<'_>,
        lowest_pitch: Option<f32>,
    ) -> Result<Self, TrayShadowOff> {
        let vertices = solid_vertices(geom).ok_or(TrayShadowOff::DegenerateStone)?;
        // The bounds and the plane come from the helper the Tray Reflection shares, so the
        // two planes cannot drift apart.
        let frame = solid_frame(&vertices).ok_or(TrayShadowOff::DegenerateStone)?;
        let top_y = vertices
            .iter()
            .map(|v| v.y)
            .fold(f32::NEG_INFINITY, f32::max);
        let minimum = MIN_EXTENT_RADII * frame.radius_xz;
        let half_extent = lowest_pitch.map_or(minimum, |pitch| {
            shadow_half_extent(frame.radius_xz, top_y - frame.plane_y, pitch)
        });
        Ok(Self {
            plane_y: frame.plane_y,
            center: frame.center,
            half_extent,
            resolution_scale: (half_extent / minimum).clamp(1.0, MAX_RESOLUTION_SCALE),
            sphere_center: frame.sphere_center,
            sphere_radius: frame.sphere_radius,
            lift: 1e-4 * frame.sphere_radius,
        })
    }
    /// World-space centre of a square map texel.
    pub(super) fn texel_center(&self, (i, j): (u32, u32), n: u32) -> Vec3 {
        let axis = |index: u32, center: f32| {
            let offset = -1.0 + (2.0_f32 * index as f32 + 1.0) / n as f32;
            self.half_extent * offset + center
        };
        Vec3::new(
            axis(i, self.center[0]),
            self.plane_y,
            axis(j, self.center[1]),
        )
    }
    /// Whether the forward ray intersects the conservative sphere.
    pub(super) fn hits_sphere(&self, p: Vec3, d: Vec3) -> bool {
        let offset = p - self.sphere_center;
        let along = offset.dot(d);
        let constant = offset.length_squared() - self.sphere_radius * self.sphere_radius;
        let discriminant = along * along - constant;
        discriminant >= 0.0 && -along + discriminant.sqrt() > 0.0
    }
    /// Landing coordinates of a downward ray that starts above the tray.
    pub(super) fn plane_hit(&self, p: Vec3, d: Vec3) -> Option<[f32; 2]> {
        if d.y >= 0.0 || p.y <= self.plane_y {
            return None;
        }
        let t = (self.plane_y - p.y) / d.y;
        Some([t * d.x + p.x, t * d.z + p.z])
    }
}

/// Stone geometry and its acceleration structure shared by gather and photons.
pub(super) struct StoneHit<'a> {
    geom: StoneGeometry<'a>,
    soa: PlanesSoA32,
}
impl<'a> StoneHit<'a> {
    /// Builds the shared plane acceleration structure.
    pub(super) fn new(geom: StoneGeometry<'a>) -> Self {
        Self {
            soa: build_plane_soa(geom.planes),
            geom,
        }
    }
    /// First boundary distance, point and outward normal along a ray.
    pub(super) fn first_hit(&self, p: Vec3, d: Vec3) -> Option<(f32, Vec3, Vec3)> {
        let hit = intersect_stone_soa(
            Ray { origin: p, dir: d },
            &self.soa,
            self.geom.planes.len(),
            self.geom.tools,
        )?;
        Some((hit.t, p + d * hit.t, hit.normal))
    }
    /// Next boundary distance, point, outward normal and entry flag for a ray believed inside.
    ///
    /// The flag is true when the boundary is an entry: a thin gap put a previous exit inside the
    /// intersection's `1e-4` self-hit floor, so the stretch was air and the caller must adopt
    /// that state as the path tracer does.
    pub(super) fn next_hit_inside(&self, p: Vec3, d: Vec3) -> Option<(f32, Vec3, Vec3, bool)> {
        let (hit, entering) = intersect_stone_soa_side(
            Ray { origin: p, dir: d },
            &self.soa,
            self.geom.planes.len(),
            self.geom.tools,
        )?;
        Some((hit.t, p + d * hit.t, hit.normal, entering == Some(true)))
    }
    /// Whether the ray meets any stone boundary.
    pub(super) fn hits(&self, p: Vec3, d: Vec3) -> bool {
        self.first_hit(p, d).is_some()
    }
}
