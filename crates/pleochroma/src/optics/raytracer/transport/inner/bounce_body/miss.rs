//! The miss/escape block of the bounce loop, including the bounce off a Tray Reflection's glossy
//! floor. A child module of `bounce_body`, so it sees [`PathState`]'s private fields.

use super::{Flow, PathState, depolarize_and_scale, record_termination};
use crate::{
    geometry::plane::GpuFacetPlane,
    optics::raytracer::{
        camera::{HitRecord, Ray},
        environment::{FloorHit, environment_nee_pdf},
        intersect_stone::{LostExit, lost_interior_exit},
        scattering::balance_heuristic,
        transport::{PathTermination, bounce::accumulate_miss_radiance},
    },
};
use glam::Vec3;

/// The distance the bounce loop restarts a ray past the facet it crossed, and so the depth below
/// which `intersect_polyhedron_soa` reports no hit.
const RESTART_OFFSET: f32 = 1e-4;

/// The exit of an interior ray of a convex stone the polyhedron intersection lost: the nearest
/// plane the ray faces, at the smallest distance `t >= 0` along it or at most the restart offset
/// outside it (taken as `t = 0`). `None` when no plane lies ahead. The WGSL twin is
/// `interior_exit_hit` in `transport_bounce/05_intersect_and_edge_rounding.wgsl`.
pub fn nearest_facing_plane_exit(planes: &[GpuFacetPlane], ray: Ray) -> Option<HitRecord> {
    let mut nearest: Option<HitRecord> = None;
    for (facet_idx, plane) in planes.iter().enumerate() {
        let normal = Vec3::from_array(plane.normal);
        let denom = normal.dot(ray.dir);
        if denom <= 1e-7 {
            continue;
        }
        let t = -(plane.d + normal.dot(ray.origin)) / denom;
        // A restart point that already sits just outside a facet it faces leaves through it
        // at once.
        if t < -RESTART_OFFSET {
            continue;
        }
        let t = t.max(0.0);
        if nearest.is_none_or(|best| t < best.t) {
            nearest = Some(HitRecord {
                t,
                normal,
                facet_idx,
            });
        }
    }
    nearest
}

impl PathState<'_> {
    /// The exit facet of an interior ray the polyhedron intersection reported as a miss.
    ///
    /// `intersect_polyhedron_soa` finds nothing for a ray inside the stone whose next facet lies
    /// within its `1e-4` restart offset. The nearest plane the ray faces (smallest distance
    /// `t >= 0` along it, or a point at most the restart offset outside it, taken as `t = 0`) is
    /// that facet, and the ray leaves through it. `None` outside the stone and when no plane
    /// lies ahead.
    ///
    /// A stone with tools resolves the lost exit from the intersection's own
    /// boundaries ([`lost_interior_exit`]), because the boundary can be a tool surface. A ray
    /// that is not in the material at all (the `inside_gem` flag of a concave stone can be
    /// stale) clears the flag and gets `None`, so the miss takes the environment lookup.
    pub(super) fn interior_exit_hit(&mut self) -> Option<HitRecord> {
        if !self.inside_gem {
            return None;
        }
        if !self.scene.tools.is_empty() {
            return match lost_interior_exit(
                self.current_ray,
                self.scene.plane_soa,
                self.scene.planes.len(),
                self.scene.tools,
            ) {
                LostExit::Exit(hit) => Some(hit),
                LostExit::Outside => {
                    self.inside_gem = false;
                    None
                }
            };
        }
        nearest_facing_plane_exit(self.scene.planes, self.current_ray)
    }

    /// The ray exited or missed the gemstone: the environment source is sampled and the path
    /// ends as `Escaped` (unless it meets a glossy tray, below). A ray that is still inside the
    /// stone (`inside_gem`) has no exterior direction to look up: the path ends here with no
    /// radiance. (`run_bounce` resolves a stone with tools first: a ray that is not in the
    /// material has `inside_gem` cleared and takes the lookup.) A camera ray that misses the
    /// stone (bounce 0) takes exactly the same lookup as an exit at any later bounce -- the lit
    /// backdrop tray below the horizon is part of the environment function, so a window and the
    /// surround show the same world.
    /// At bounce 0 the Stokes intensity is 1 and the MIS weight 1, so the value is the
    /// environment in that direction bit for bit.
    ///
    /// When a carry reaches escape, the balance heuristic evaluates the light density in
    /// that event's original measure. A volume scatter uses its initial interior direction
    /// through the complete transmission chain. A ground event uses its exterior direction.
    ///
    /// **Tray Reflection.** With a glossy tray (`environment::TrayMirror`)
    /// and a downward escape that meets its plane, the escape is not the end of the path.
    /// The radiance seen at the plane point `P` is
    /// `(1 - F) * tray(P) + F * L(P, reflected)` with the Schlick reflectance `F`
    /// (wavelength independent, unpolarized), and this block evaluates exactly that: the
    /// matte term at once, the mirrored term by following the reflected ray with
    /// throughput `F`:
    ///
    /// 1. the matte part `(1 - F) * tray(P)` is deposited through the ordinary escape lookup
    ///    (so the Stone Shadow is included) with the usual MIS weight times `1 - F`;
    /// 2. everything gathered so far is flushed into `nee_xyz` with this moment's
    ///    `path_pdf`/`compat` ([`PathState::flush_radiance_to_nee`]), so what came before the
    ///    floor is never re-weighted by what follows;
    /// 3. the Stokes vectors are depolarized and scaled by `F` (the floor is modelled
    ///    unpolarized), the plane-of-incidence frame is dropped, and the ray restarts along
    ///    the mirrored direction from the hit point.
    ///
    /// The reflected ray may hit the stone or escape upward. A later escape can meet the floor
    /// again. The MIS carry was consumed by this miss, so the next escape takes weight one. No
    /// termination is recorded and the path goes on (`Flow::Next`). Without a floor hit this is
    /// a plain escape.
    ///
    /// Two documented approximations (physics.md section 9). Surface glare applies at bounce 0
    /// only, so a camera ray that bounces off the floor first reaches the stone at bounce 1
    /// and the stone seen in the tray keeps its full first-surface glare (the GPU twins do the
    /// same). And only bounce 0 captures a primary hit for the denoiser, so the mirrored
    /// stone has none (see `capture_primary_hit`).
    #[inline]
    pub(super) fn handle_miss(
        &mut self,
        bounce: u32,
        phase_pdf_for_mis_this_check: Option<super::LightMis>,
        termination_out: &mut Option<&mut (u32, PathTermination)>,
    ) -> Flow {
        // A ray inside the stone that finds no exit facet has no environment direction: it ends
        // without radiance and without escaping, recorded as `NoExit`. (`run_bounce` resolves
        // the near-facet case, and a concave stone's lost exit, before it gets here.)
        if self.inside_gem {
            record_termination(termination_out, bounce, PathTermination::NoExit);
            return Flow::Stop;
        }
        let environment = self.scene.environment;
        let sun_key_dir = self.nee_ctx.sun_key_dir;
        // A carry of density 0 is no carry: the GPU encodes "no carry" as 0, so both engines
        // give such an escape full weight. This is the light technique's balance weight; the
        // lookup applies it to the light-sampled radiance only (`effective_light_mis`).
        let mis_weight = phase_pdf_for_mis_this_check
            .map(super::LightMis::density_and_direction)
            .filter(|&(phase_pdf, _)| phase_pdf > 0.0)
            .map_or(1.0, |(phase_pdf, interior_dir)| {
                let light_pdf = environment_nee_pdf(environment, sun_key_dir, interior_dir);
                balance_heuristic(phase_pdf, light_pdf)
            });
        let floor = environment
            .tray_mirror()
            .and_then(|mirror| mirror.hit(self.current_ray.origin, self.current_ray.dir));
        let Some(floor) = floor else {
            accumulate_miss_radiance(
                &self.exit_split_ctx,
                self.current_ray,
                &self.lambdas,
                &self.stokes,
                mis_weight,
                1.0,
                &mut self.radiance,
            );
            self.path_escaped = true;
            record_termination(termination_out, bounce, PathTermination::Escaped);
            return Flow::Stop;
        };
        accumulate_miss_radiance(
            &self.exit_split_ctx,
            self.current_ray,
            &self.lambdas,
            &self.stokes,
            mis_weight,
            1.0 - floor.fresnel,
            &mut self.radiance,
        );
        // The reference tracer and the attribution recorder belong to the path cache, which
        // declines a Tray Reflection: a floor bounce breaks the recorder's invariant that a
        // miss after bounce 0 follows a facet event.
        debug_assert!(
            self.reference.is_none() && self.events.is_none(),
            "the path cache (reference tracer and attribution recorder) declines a Tray Reflection"
        );
        self.restart_from_floor(&floor);
        Flow::Next
    }

    /// The mirrored continuation of a Tray Reflection: what was gathered so far is flushed, the
    /// Stokes vectors are depolarized and scaled by `F`, and the ray restarts along the mirrored
    /// direction in the air above the tray.
    pub(super) fn restart_from_floor(&mut self, floor: &FloorHit) {
        self.flush_radiance_to_nee();
        depolarize_and_scale(&mut self.stokes, floor.fresnel);
        self.prev_plane_normal = None;
        self.inside_gem = false;
        self.current_ray = Ray {
            origin: floor.restart(),
            dir: floor.reflected,
        };
        self.current_k = floor.reflected;
    }
}
