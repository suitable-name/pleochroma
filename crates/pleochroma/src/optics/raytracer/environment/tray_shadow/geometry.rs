//! Bounds and intersections for the shadow's source stone.
use super::TrayShadowOff;
use crate::{
    geometry::tool::{PreparedTools, StoneGeometry},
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
/// Margin over the shadow's reach: rounding and the bilinear splat.
const REACH_MARGIN: f32 = 1.02;
/// Largest growth of the map's resolution per side.
const MAX_RESOLUTION_SCALE: f32 = 2.0;
/// Where the border fade of the map starts, as a share of the half-extent: the map holds the
/// shadow only inside this share.
pub(super) const FADE_START: f32 = 0.85;
/// Width of the border fade, as a share of the half-extent.
pub(super) const FADE_WIDTH: f32 = 0.15;
/// The lowest light pitch, in radians, the map is built for: the lowest a front end offers
/// (`apps/pleochroma-cut/src/gui/render/camera_lighting.rs` and
/// `LIGHT_PITCH_RADIANS` in `crates/pleochroma-web-core/src/settings.rs`). A light below it is
/// evaluated at this pitch.
pub(super) const MIN_SHADOW_PITCH: f32 = 0.15;

/// The direction toward a light as the map evaluates it: the direction itself, or, for a light
/// lower than [`MIN_SHADOW_PITCH`], the direction of the same azimuth at that pitch. `None` for
/// a direction that is not finite.
pub(super) fn evaluated_light_dir(dir: Vec3) -> Option<Vec3> {
    if !dir.is_finite() {
        return None;
    }
    if dir.y.clamp(-1.0, 1.0).asin() >= MIN_SHADOW_PITCH {
        return Some(dir);
    }
    let (sin, cos) = MIN_SHADOW_PITCH.sin_cos();
    let horizontal = dir.x.hypot(dir.z);
    if horizontal > 0.0 {
        Some(Vec3::new(
            cos * dir.x / horizontal,
            sin,
            cos * dir.z / horizontal,
        ))
    } else {
        Some(Vec3::new(0.0, sin, 0.0))
    }
}

/// Where the vertex `v` casts its shadow on the tray plane `plane_y` under the light whose
/// direction toward it is `dir` (`dir.y > 0`), in world x and z.
pub(super) fn shadow_point(v: Vec3, dir: Vec3, plane_y: f32) -> [f32; 2] {
    let t = (v.y - plane_y) / dir.y;
    let along_x = t * dir.x;
    let along_z = t * dir.z;
    [v.x - along_x, v.z - along_z]
}

/// The square box that holds the shadow of every vertex under every light, grown from the box
/// `center +- unfaded` that holds the stone's surroundings; `None` when no shadow point leaves
/// that box. Returns `(low, high)` corners in world x and z.
fn shadow_box(
    vertices: &[Vec3],
    light_dirs: &[Vec3],
    plane_y: f32,
    center: [f32; 2],
    unfaded: f32,
) -> Option<([f32; 2], [f32; 2])> {
    let start_low = [center[0] - unfaded, center[1] - unfaded];
    let start_high = [center[0] + unfaded, center[1] + unfaded];
    let (mut low, mut high) = (start_low, start_high);
    let mut outside = false;
    for dir in light_dirs.iter().filter_map(|&d| evaluated_light_dir(d)) {
        for &v in vertices {
            let p = shadow_point(v, dir, plane_y);
            if !p.iter().all(|x| x.is_finite()) {
                continue;
            }
            outside |= p[0] < start_low[0]
                || p[0] > start_high[0]
                || p[1] < start_low[1]
                || p[1] > start_high[1];
            low = [low[0].min(p[0]), low[1].min(p[1])];
            high = [high[0].max(p[0]), high[1].max(p[1])];
        }
    }
    outside.then_some((low, high))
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
// The arithmetic of this impl is plain (two roundings, no `mul_add`): the precompute has no GPU
// twin and no bit pin, and a fused multiply-add is a library call on targets without the
// instruction. Each product is bound before it is added so that the plain form is explicit.
impl StoneFrame {
    /// Builds conservative bounds from the vertices of the true solid, with the minimum map
    /// extent of three horizontal radii.
    ///
    /// Only the plane tests use the minimum extent; the precompute builds its frame with
    /// `for_lights`.
    #[cfg(test)]
    pub(super) fn new(geom: StoneGeometry<'_>) -> Result<Self, TrayShadowOff> {
        Self::for_lights(geom, &[])
    }
    /// Builds conservative bounds from the vertices of the true solid.
    ///
    /// `light_dirs` are the directions toward every discrete shadow-casting light. The map is
    /// the square box of the stone's surroundings (three horizontal radii, inside the border
    /// fade) and the shadow every vertex casts under every light, evaluated no lower than
    /// [`MIN_SHADOW_PITCH`]. Its centre is the middle of that box, so it is not the stone's
    /// centre when the shadow lies on one side; with no light, or when every shadow fits the
    /// minimum map, the frame is the minimum one.
    pub(super) fn for_lights(
        geom: StoneGeometry<'_>,
        light_dirs: &[Vec3],
    ) -> Result<Self, TrayShadowOff> {
        let vertices = solid_vertices(geom).ok_or(TrayShadowOff::DegenerateStone)?;
        // The bounds and the plane come from the helper the Tray Reflection shares, so the
        // two planes cannot drift apart.
        let frame = solid_frame(&vertices).ok_or(TrayShadowOff::DegenerateStone)?;
        let minimum = MIN_EXTENT_RADII * frame.radius_xz;
        let grown = shadow_box(
            &vertices,
            light_dirs,
            frame.plane_y,
            frame.center,
            FADE_START * minimum,
        );
        let (center, half_extent) = grown.map_or((frame.center, minimum), |(low, high)| {
            let center = [
                f32::midpoint(low[0], high[0]),
                f32::midpoint(low[1], high[1]),
            ];
            let half = 0.5 * (high[0] - low[0]).max(high[1] - low[1]);
            (center, REACH_MARGIN * half / FADE_START)
        });
        Ok(Self {
            plane_y: frame.plane_y,
            center,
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
            let doubled = 2.0_f32 * index as f32;
            let offset = -1.0 + (doubled + 1.0) / n as f32;
            let scaled = self.half_extent * offset;
            scaled + center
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
        let radius_squared = self.sphere_radius * self.sphere_radius;
        let constant = offset.length_squared() - radius_squared;
        let along_squared = along * along;
        let discriminant = along_squared - constant;
        discriminant >= 0.0 && -along + discriminant.sqrt() > 0.0
    }
    /// Landing coordinates of a downward ray that starts above the tray.
    pub(super) fn plane_hit(&self, p: Vec3, d: Vec3) -> Option<[f32; 2]> {
        if d.y >= 0.0 || p.y <= self.plane_y {
            return None;
        }
        let t = (self.plane_y - p.y) / d.y;
        let along_x = t * d.x;
        let along_z = t * d.z;
        Some([along_x + p.x, along_z + p.z])
    }
}

/// Stone geometry and its acceleration structure shared by gather and photons.
pub(super) struct StoneHit<'a> {
    geom: StoneGeometry<'a>,
    soa: PlanesSoA32,
    tools: PreparedTools,
}
impl<'a> StoneHit<'a> {
    /// Builds the shared plane acceleration structure and the prepared tools.
    pub(super) fn new(geom: StoneGeometry<'a>) -> Self {
        Self {
            soa: build_plane_soa(geom.planes),
            tools: PreparedTools::new(geom.tools),
            geom,
        }
    }
    /// First boundary distance, point and outward normal along a ray.
    pub(super) fn first_hit(&self, p: Vec3, d: Vec3) -> Option<(f32, Vec3, Vec3)> {
        let hit = intersect_stone_soa(
            Ray { origin: p, dir: d },
            &self.soa,
            self.geom.planes.len(),
            &self.tools,
        )?;
        Some((hit.t, p + d * hit.t, hit.normal))
    }
    /// Next boundary distance, point, outward normal and tool-aware entry flag.
    ///
    /// Convex rays use this after entering, so they can only find an exit. The tool-aware
    /// intersection reports which side of the solid was reached, including across thin gaps.
    pub(super) fn next_boundary(&self, p: Vec3, d: Vec3) -> Option<(f32, Vec3, Vec3, bool)> {
        let (hit, entering) = intersect_stone_soa_side(
            Ray { origin: p, dir: d },
            &self.soa,
            self.geom.planes.len(),
            &self.tools,
        )?;
        Some((hit.t, p + d * hit.t, hit.normal, entering == Some(true)))
    }
    /// Whether the ray meets any stone boundary.
    pub(super) fn hits(&self, p: Vec3, d: Vec3) -> bool {
        self.first_hit(p, d).is_some()
    }
}
