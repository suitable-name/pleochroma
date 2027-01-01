//! One bounce of the deterministic branch tree.
//!
//! Each child carries the physical Stokes contribution of an outgoing channel. The tree
//! sums these contributions directly. The path tracer can instead sample them with a
//! separate proposal and divide by its selection probability.
//!
//! Crystal interfaces use the tracer's coupled, flux-normalized field solution. Isotropic
//! interfaces use its table-aware Fresnel coefficients. Both use the same per-hit Stokes
//! rotation and interior segment absorption as the path tracer.

use glam::Vec3;

use super::{
    build::HeroContext,
    record::{COMB_LEN, DEPTH_LEN},
};
use crate::{
    geometry::GpuFacetPlane,
    optics::{
        birefringence::{BirefringenceParams, assigned_mode_e_field_uniaxial},
        polarization::{MuellerMatrix, StokesVector},
        raytracer::{
            FieldSolveFailures, Ray,
            absorption::{apply_segment_absorption_solved, rotate_stokes_to_plane_of_incidence},
            camera::HitRecord,
            refraction::{
                BounceRefractionGeometry, RayMaterialContext, RayWavelengthCache, SolvedHeroMode,
                compute_bounce_refraction_geometry, tir_phase_delta,
            },
            shading_normal_near_edge,
        },
        tables::{OpticsTableSet, reflection_amplitudes},
    },
};

mod crystal_bounce;
mod scalar_bounce;

/// What produced a child.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EventKind {
    /// A partial Fresnel reflection.
    Reflect,
    /// A forced total internal reflection.
    TotalReflect,
    /// A refraction through the surface.
    Transmit,
}

impl EventKind {
    /// A small stable code, mixed into the branch signature.
    #[must_use]
    pub const fn code(self) -> u64 {
        match self {
            Self::Reflect => 1,
            Self::TotalReflect => 2,
            Self::Transmit => 3,
        }
    }
}

/// The part of a branch's state a bounce reads and writes.
#[derive(Clone, Copy, Debug)]
pub struct PathState {
    /// Wave normal.
    pub k: Vec3,
    /// Inside the stone.
    pub inside: bool,
    /// Eigenmode label (extraordinary / mode B).
    pub is_ext: bool,
    /// Stokes vector of every comb channel.
    pub stokes: [StokesVector; COMB_LEN],
    /// The hero's field at this wave normal, carried from the producing boundary.
    pub(crate) hero_mode: Option<SolvedHeroMode>,
}

/// One outcome of a bounce.
#[derive(Clone, Copy, Debug)]
pub struct Child {
    /// The state after the bounce.
    pub state: PathState,
    /// Poynting (ray) direction after the bounce.
    pub s: Vec3,
    /// What happened.
    pub kind: EventKind,
    /// A channel took a different reflect / transmit decision than the hero channel here.
    pub diverged: bool,
}

/// Everything one bounce needs.
pub struct BounceInput<'x, 'a> {
    /// The hero context (material context and wavelength cache).
    pub hero: &'x HeroContext<'a>,
    /// State before the bounce, with the interior segment's absorption already applied.
    pub state: PathState,
    /// Facet normal facing the incoming ray (flipped inside the stone).
    pub normal: Vec3,
    /// Normal of the plane of incidence (the Stokes reference frame).
    pub plane_normal: Vec3,
    /// The path tracer's refraction geometry for this bounce.
    pub(crate) geo: Option<BounceRefractionGeometry>,
}

/// The weights of the three principal absorption spectra in a segment with wave normal `k_hat`
/// in eigenmode `is_extraordinary`, in slots `DEPTH_O`, `DEPTH_E`, `DEPTH_BETA` of `record`.
///
/// The channel absorption is the quadratic form `e . A . e` in a tensor that is diagonal in
/// wavelength-independent axes, so the absorption is `w_o a_o + w_e a_e + w_beta a_beta` with the
/// squared components of the field direction along those axes as weights. An anisotropic
/// material uses the assigned mode's field; otherwise the mean over the two eigen polarizations.
#[must_use]
pub(crate) fn principal_weights(
    ctx: &RayMaterialContext<'_>,
    cache: &RayWavelengthCache,
    k_hat: Vec3,
    is_extraordinary: bool,
    solved: Option<&SolvedHeroMode>,
) -> [f32; DEPTH_LEN] {
    let c_axis = ctx.c_axis;
    let to_principal = cache.tensor_ch[ctx.hero_idx].axes.transpose();
    let squares = |e_hat: Vec3| {
        let local = to_principal * e_hat;
        local * local
    };
    let weights = if ctx.is_anisotropic {
        let e_mode_hat = solved
            .and_then(|m| m.state_for(k_hat, is_extraordinary))
            .map_or_else(
                || {
                    cache.hero_indicatrix.map_or_else(
                        || {
                            assigned_mode_e_field_uniaxial(
                                k_hat,
                                c_axis,
                                is_extraordinary,
                                cache.n_o_ch[ctx.hero_idx],
                                cache.n_e_ch[ctx.hero_idx],
                            )
                        },
                        |ind| ind.assigned_mode_e_field(k_hat, is_extraordinary),
                    )
                },
                |mode| mode.e_hat,
            );
        squares(e_mode_hat)
    } else {
        let (eigen_a, eigen_b) = cache.hero_indicatrix.map_or_else(
            || {
                (
                    BirefringenceParams::ordinary_eigen_polarization(k_hat, c_axis),
                    BirefringenceParams::extraordinary_eigen_polarization(k_hat, c_axis),
                )
            },
            |ind| ind.eigen_polarizations(k_hat),
        );
        (squares(eigen_a) + squares(eigen_b)) * 0.5
    };
    if cache.hero_indicatrix.is_some() && ctx.material.absorption.beta_ray.is_some() {
        [weights.x, weights.z, weights.y]
    } else {
        [weights.x + weights.y, weights.z, 0.0]
    }
}

/// The optical-depth coefficients of the interior segment a bounce ends: the segment's length in
/// absorption-length units times [`principal_weights`].
///
/// `state` is the state before the bounce, `side` the intersection's verdict as in
/// [`prepare_bounce`], `path_len` the segment's length in model units (`hit.t`). All zero outside
/// the stone. The caller passes a material that is neither zoned nor scattering (the cache
/// refuses both, `eligibility::check_material`).
#[must_use]
pub fn segment_principal_depths(
    hero: &HeroContext<'_>,
    state: &PathState,
    side: Option<bool>,
    path_len: f32,
) -> [f32; DEPTH_LEN] {
    let (ctx, cache) = (&hero.ctx, &hero.cache);
    let inside = side.map_or(state.inside, |entering| !entering);
    if !inside {
        return [0.0; DEPTH_LEN];
    }
    let scaled = path_len * ctx.material.absorption_path_scale;
    principal_weights(ctx, cache, state.k, state.is_ext, state.hero_mode.as_ref())
        .map(|weight| weight * scaled)
}

/// The path tracer's per-hit set-up for one bounce, in the tracer's own order.
///
/// The order is `bounce_body`'s prelude: the Stokes vectors are rotated into the plane of
/// incidence (`prev_plane` is the previous bounce's plane normal), the normal is flipped inside
/// the stone, the interior segment's absorption is applied (`ray` is the segment, `hit.t` its
/// length; skipped for a scattering material), and the refraction geometry is computed.
/// `side` is the intersection's own verdict on entering (`Some(true)`) or leaving (`Some(false)`)
/// the stone and overrides `state.inside` when present.
///
/// Returns the input for [`expand`].
#[must_use]
pub fn prepare_bounce<'x, 'a>(
    hero: &'x HeroContext<'a>,
    planes: &[GpuFacetPlane],
    state: PathState,
    ray: Ray,
    hit: &HitRecord,
    side: Option<bool>,
    prev_plane: Option<Vec3>,
) -> BounceInput<'x, 'a> {
    prepare_bounce_with(hero, planes, (state, ray, hit), side, prev_plane, true)
}

/// [`prepare_bounce`] for the path cache's own tree build: no absorption applied to the Stokes vectors.
///
/// The tree carries the absorption-free Stokes vectors of a branch and its optical-depth
/// coefficients ([`segment_principal_depths`]), and evaluates the absorbed intensity from them, so
/// a channel absorbed to nothing keeps its absorption-free weight.
#[must_use]
pub fn prepare_bounce_input<'x, 'a>(
    hero: &'x HeroContext<'a>,
    planes: &[GpuFacetPlane],
    state: PathState,
    ray: Ray,
    hit: &HitRecord,
    side: Option<bool>,
    prev_plane: Option<Vec3>,
) -> BounceInput<'x, 'a> {
    prepare_bounce_with(hero, planes, (state, ray, hit), side, prev_plane, false)
}

/// The body of [`prepare_bounce`]; `with_absorption` `false` skips the absorption of the Stokes
/// vectors.
fn prepare_bounce_with<'x, 'a>(
    hero: &'x HeroContext<'a>,
    planes: &[GpuFacetPlane],
    (state, ray, hit): (PathState, Ray, &HitRecord),
    side: Option<bool>,
    prev_plane: Option<Vec3>,
    with_absorption: bool,
) -> BounceInput<'x, 'a> {
    let (ctx, cache) = (&hero.ctx, &hero.cache);
    let mut state = state;
    // At close boundaries the restart offset may cross another face: the intersection's own
    // side is authoritative.
    if let Some(entering) = side {
        state.inside = !entering;
    }
    let hit_point = ray.origin + hit.t * ray.dir;
    let mut normal = shading_normal_near_edge(
        planes,
        hit_point,
        hit.facet_idx,
        hit.normal,
        ctx.material.edge_rounding_radius,
        ray.dir,
    );
    let plane_normal =
        rotate_stokes_to_plane_of_incidence(state.k, normal, prev_plane, &mut state.stokes);
    if state.inside {
        normal = -normal;
        if with_absorption && !ctx.material.scatters() {
            apply_segment_absorption_solved(
                ctx,
                cache,
                (state.k, state.is_ext, state.hero_mode.as_ref()),
                (ray, hit.t),
                &mut state.stokes,
            );
        }
    }
    let geo = (!ctx.is_anisotropic).then(|| {
        compute_bounce_refraction_geometry(ctx, cache, normal, state.k, state.inside, state.is_ext)
    });
    BounceInput {
        hero,
        state,
        normal,
        plane_normal,
        geo,
    }
}

fn reflect(k: Vec3, normal: Vec3) -> Vec3 {
    k - 2.0 * k.dot(normal) * normal
}

/// The mean of the comb channels' intensities.
fn mean_intensity(stokes: &[StokesVector; COMB_LEN]) -> f32 {
    stokes.iter().map(StokesVector::intensity).sum::<f32>() / COMB_LEN as f32
}

fn refracted(k: Vec3, normal: Vec3, eta: f32, cos_i: f32) -> Vec3 {
    let sin2_t = (eta * eta * cos_i.mul_add(-cos_i, 1.0)).min(1.0);
    let cos_t = (1.0 - sin2_t).max(0.0).sqrt();
    (eta * k + f32::mul_add(eta, cos_i, -cos_t) * normal).normalize()
}

/// Every outcome of the bounce, in a fixed order: reflections first, then transmissions.
#[must_use]
pub fn expand(b: &BounceInput<'_, '_>) -> Vec<Child> {
    expand_reporting(b).0
}

/// Expands all propagating hero channels and reports spectral power for which the
/// hero provides no geometry. No proposal or probability floor affects these weights.
#[must_use]
pub fn expand_reporting(b: &BounceInput<'_, '_>) -> (Vec<Child>, f32) {
    if let Some(geo) = &b.geo {
        return (scalar_bounce::scalar(b, geo), 0.0);
    }
    let (children, dropped, _) = crystal_bounce::expand_crystal(b);
    (children, dropped)
}

/// [`expand`] with the channels whose field solve failed: their energy is in no child.
pub(super) fn expand_counted(b: &BounceInput<'_, '_>) -> (Vec<Child>, FieldSolveFailures) {
    if let Some(geo) = &b.geo {
        return (scalar_bounce::scalar(b, geo), FieldSolveFailures::NONE);
    }
    let (children, _, failed) = crystal_bounce::expand_crystal(b);
    (children, failed)
}

/// The scalar-Fresnel reflection of every channel, and whether a channel's total-internal
/// decision differs from the hero's.
///
/// The amplitudes are the tracer's table-aware `reflection_amplitudes`: `tables` (the render's
/// optics lookup tables, `None` by default) serves them where it can, else the closed form.
fn reflection_stokes(
    geo: &BounceRefractionGeometry,
    stokes: &[StokesVector; COMB_LEN],
    tables: Option<&OpticsTableSet>,
) -> ([StokesVector; COMB_LEN], bool) {
    let hero_total = geo.sin2_t > 1.0;
    let mut out = *stokes;
    let mut diverged = false;
    for (k, slot) in out.iter_mut().enumerate() {
        let (n1k, n2k) = (geo.n1_ch[k], geo.n2_ch[k]);
        let channel_total = geo.sin2_t_ch[k] > 1.0;
        diverged |= channel_total != hero_total;
        let matrix = if channel_total {
            MuellerMatrix::tir_retardation(tir_phase_delta(n1k, geo.cos_i, geo.sin_i))
        } else {
            let cos_t_k = (1.0 - geo.sin2_t_ch[k]).max(0.0).sqrt();
            let (r_s, r_p) = reflection_amplitudes(tables, n1k, n2k, geo.cos_i, cos_t_k);
            MuellerMatrix::fresnel_reflection(r_s, r_p)
        };
        *slot = slot.apply_matrix(&matrix);
    }
    (out, diverged)
}

/// The render's optics lookup tables, if any.
fn ctx_tables<'b>(b: &'b BounceInput<'_, '_>) -> Option<&'b OpticsTableSet> {
    b.hero.cache.tables.as_deref()
}
