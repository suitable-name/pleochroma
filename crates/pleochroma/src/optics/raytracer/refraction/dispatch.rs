//! Polished interface dispatch for scalar Fresnel and the coupled crystal response.

use glam::Vec3;

use super::{
    R_UNPOL_SELECT_MAX, R_UNPOL_SELECT_MIN,
    boundary_dispatch::apply_crystal_bounce,
    context::{
        BounceContext, BounceRay, BounceState, ExitCollect, ExitEvent, PathModeState, RngDraw,
    },
    exit_split::{
        ChannelTransmissionInputs, EntryLeaf, ExitLeaves, compute_channel_transmission,
        deposit_entry_leaf, deposit_exit_leaves, restore_densities, transmitting_techniques,
    },
    geometry::BounceRefractionGeometry,
    reflect_refract::{RefractSelection, apply_partial_reflect_bounce, apply_refract_bounce},
};
use crate::optics::{
    fresnel::unpolarized_reflectance,
    polarization::StokesVector,
    raytracer::{
        NUM_CHANNELS,
        sampling::{FRESNEL_BRANCH_STREAM, unit_draw},
    },
    tables::{OpticsTableSet, reflection_amplitudes},
};

#[cfg(test)]
use super::{context::RayMaterialContext, uniaxial_entry::entry_eigenmode_selection};
#[cfg(test)]
use crate::optics::raytracer::sampling::{BIREFRINGENT_SPLIT_STREAM, split_selects_extraordinary};

/// Wave normal, energy direction, side, new crystal mode, and optional analytical mode share.
pub(super) type FresnelBounceResult = (Vec3, Vec3, bool, Option<bool>, Option<f32>);

/// Inputs to the independent Malus-law check for the ground-mode heuristic.
#[cfg(test)]
pub(super) struct EntryModeSelectionInputs<'m, 'b> {
    pub(super) ctx: &'b RayMaterialContext<'m>,
    pub(super) geo: &'b BounceRefractionGeometry,
    pub(super) entering_anisotropic: bool,
    pub(super) current_plane_normal: Vec3,
    pub(super) k_hat: Vec3,
    pub(super) hero_stokes: StokesVector,
    pub(super) is_extraordinary: bool,
    pub(super) rng_seed: u32,
    pub(super) bounce: u32,
}

/// Analytical Malus-law draw retained for the direct polarization and RNG tests.
#[cfg(test)]
pub(super) fn resolve_entry_mode_selection(
    inputs: &EntryModeSelectionInputs<'_, '_>,
) -> (bool, Option<(f32, f32)>) {
    let &EntryModeSelectionInputs {
        ctx,
        geo,
        entering_anisotropic,
        current_plane_normal,
        k_hat,
        hero_stokes,
        is_extraordinary,
        rng_seed,
        bounce,
    } = inputs;
    let entry_selection = if entering_anisotropic && !geo.is_biaxial {
        entry_eigenmode_selection(ctx.c_axis, current_plane_normal, k_hat, hero_stokes)
    } else {
        None
    };
    let p_o = entry_selection.map_or(0.5, |(p, ..)| p);
    let use_extraordinary = if entering_anisotropic {
        let mode_split_rand = unit_draw(rng_seed, bounce, BIREFRINGENT_SPLIT_STREAM);
        split_selects_extraordinary(mode_split_rand, p_o)
    } else {
        is_extraordinary
    };
    let entry_mode_azimuth2 = entry_selection.map(|(_, cos_2psi_o, sin_2psi_o)| {
        if use_extraordinary {
            (-cos_2psi_o, -sin_2psi_o)
        } else {
            (cos_2psi_o, sin_2psi_o)
        }
    });
    (use_extraordinary, entry_mode_azimuth2)
}

/// Channel `k`'s own unpolarized reflectance at this facet (`1` past its own critical angle).
fn channel_reflectance(
    geo: &BounceRefractionGeometry,
    tables: Option<&OpticsTableSet>,
    k: usize,
) -> f32 {
    if geo.sin2_t_ch[k] > 1.0 {
        return 1.0;
    }
    let cos_t = (1.0 - geo.sin2_t_ch[k]).max(0.0).sqrt();
    let (r_s, r_p) = reflection_amplitudes(tables, geo.n1_ch[k], geo.n2_ch[k], geo.cos_i, cos_t);
    unpolarized_reflectance(r_s, r_p)
}

/// The probability of taking the reflect branch at an isotropic facet.
///
/// The proposal clamp `[R_UNPOL_SELECT_MIN, R_UNPOL_SELECT_MAX]` only bounds the `1/p` and
/// `1/(1-p)` weights of a branch that really is random (`0 < R < 1`). The branch is
/// deterministic, and not clamped, only where that is exact for every channel the proposal
/// serves: the hero is past its own critical angle (total internal reflection, as
/// `apply_tir_bounce` treats it), or its `R` and every channel's own `R_k` are all `<= 0` (an
/// index-matched facet always transmits) or all `>= 1` (always reflects). A hero that is exactly
/// matched while a dispersive companion is not keeps the clamped proposal, because the
/// companion's `path_pdf` factor gives the reflect branch weight the hero could not draw.
/// The WGSL twin is
/// `bounce_arm_generic_core` in `08e1_generic_arm_core.wgsl`.
fn scalar_reflect_probability(
    geo: &BounceRefractionGeometry,
    tables: Option<&OpticsTableSet>,
) -> f32 {
    let cos_t = (1.0 - geo.sin2_t).max(0.0).sqrt();
    let (r_s, r_p) = reflection_amplitudes(tables, geo.n1, geo.n2, geo.cos_i, cos_t);
    let reflectance = unpolarized_reflectance(r_s, r_p);
    if geo.sin2_t > 1.0 {
        return 1.0;
    }
    let exact = (reflectance <= 0.0
        && (0..NUM_CHANNELS).all(|k| channel_reflectance(geo, tables, k) <= 0.0))
        || (reflectance >= 1.0
            && (0..NUM_CHANNELS).all(|k| channel_reflectance(geo, tables, k) >= 1.0));
    if exact {
        reflectance.clamp(0.0, 1.0)
    } else {
        reflectance.clamp(R_UNPOL_SELECT_MIN, R_UNPOL_SELECT_MAX)
    }
}

fn scalar_reflect(
    bctx: &BounceContext<'_, '_>,
    ray: BounceRay,
    state: &mut BounceState<'_>,
    probability: f32,
) -> Vec3 {
    apply_partial_reflect_bounce(
        bctx.geo,
        probability,
        ray.k_hat,
        ray.normal,
        state.stokes,
        state.path_pdf,
        bctx.cache.tables.as_deref(),
    )
}

const SCALAR_SELECTION: RefractSelection = RefractSelection {
    use_extraordinary: false,
    entry_mode_azimuth2: None,
};

/// Draws an outgoing polished direction using the hero wavelength. Crystal entry, exit,
/// partial reflection and total internal reflection use the same coupled field solution.
pub(in crate::optics::raytracer) fn apply_partial_fresnel_bounce(
    bctx: &BounceContext<'_, '_>,
    ray: BounceRay,
    mode: PathModeState,
    rng: RngDraw,
    state: &mut BounceState<'_>,
    exit_event: &mut ExitEvent<'_, '_>,
) -> FresnelBounceResult {
    if bctx.ctx.is_anisotropic {
        return apply_crystal_bounce(bctx, ray, mode, rng, state, exit_event, None);
    }
    let p = scalar_reflect_probability(bctx.geo, bctx.cache.tables.as_deref());
    if unit_draw(rng.rng_seed, rng.bounce, FRESNEL_BRANCH_STREAM) < p {
        let k = scalar_reflect(bctx, ray, state, p);
        (k, k, mode.inside_gem, None, None)
    } else {
        let out = apply_refract_bounce(
            bctx,
            p,
            ray,
            mode.inside_gem,
            SCALAR_SELECTION,
            state,
            exit_event,
        );
        (
            out.new_k,
            out.new_s,
            !mode.inside_gem,
            out.is_extraordinary_update,
            None,
        )
    }
}

/// Deposits the air leaf and continues inside the crystal or isotropic dielectric.
/// Each distinct crystal direction has its own conditional continuation probability.
pub(in crate::optics::raytracer) fn apply_collect_bounce(
    bctx: &BounceContext<'_, '_>,
    ray: BounceRay,
    mode: PathModeState,
    rng: RngDraw,
    state: &mut BounceState<'_>,
    exit_event: &mut ExitEvent<'_, '_>,
    collect: &mut ExitCollect<'_>,
) -> FresnelBounceResult {
    debug_assert!(
        exit_event.exit.tools.is_empty(),
        "exit collection runs only for a stone without tools"
    );
    if bctx.ctx.is_anisotropic {
        return apply_crystal_bounce(bctx, ray, mode, rng, state, exit_event, Some(collect));
    }
    let saved = *state.path_pdf;
    if mode.inside_gem {
        let dirs = exit_leaf_dirs(bctx.geo, ray);
        let intensities = scalar_exit_leaf_intensities(bctx, state.stokes);
        deposit_interior_leaves(bctx, state, (exit_event, collect), &dirs, &intensities);
        let k = scalar_reflect(bctx, ray, state, 1.0);
        restore_densities(&saved, state.path_pdf);
        return (k, k, true, None, None);
    }
    let mirror = ray.k_hat - 2.0 * ray.k_hat.dot(ray.normal) * ray.normal;
    let mut leaf_stokes = *state.stokes;
    let mut leaf_pdf = saved;
    apply_partial_reflect_bounce(
        bctx.geo,
        1.0,
        ray.k_hat,
        ray.normal,
        &mut leaf_stokes,
        &mut leaf_pdf,
        bctx.cache.tables.as_deref(),
    );
    deposit_entry_leaf(
        exit_event,
        collect,
        &EntryLeaf {
            dir: mirror,
            lambdas: &bctx.ctx.lambdas,
            stokes: &leaf_stokes,
            path_pdf: state.path_pdf,
            hero: bctx.ctx.hero_idx,
        },
    );
    let out = apply_refract_bounce(bctx, 0.0, ray, false, SCALAR_SELECTION, state, exit_event);
    restore_densities(&saved, state.path_pdf);
    (
        out.new_k,
        out.new_s,
        true,
        out.is_extraordinary_update,
        None,
    )
}

/// Channel k's own refracted wave direction out of the gem at an interior event, `None` where k is
/// totally reflected.
fn exit_leaf_dirs(geo: &BounceRefractionGeometry, ray: BounceRay) -> [Option<Vec3>; NUM_CHANNELS] {
    let BounceRay { k_hat, normal } = ray;
    std::array::from_fn(|k| {
        let sin2_t_k = geo.sin2_t_ch[k];
        if sin2_t_k > 1.0 {
            return None;
        }
        let cos_t_k = (1.0 - sin2_t_k).max(0.0).sqrt();
        let eta_k = geo.n1_ch[k] / geo.n2_ch[k];
        Some((eta_k * k_hat + f32::mul_add(eta_k, geo.cos_i, -cos_t_k) * normal).normalize())
    })
}

/// Each channel's scalar transmitted intensity, as used in an undivided air leaf.
fn scalar_exit_leaf_intensities(
    bctx: &BounceContext<'_, '_>,
    stokes: &[StokesVector; NUM_CHANNELS],
) -> [f32; NUM_CHANNELS] {
    let geo = bctx.geo;
    let tables = bctx.cache.tables.as_deref();
    std::array::from_fn(|k| {
        if geo.sin2_t_ch[k] > 1.0 {
            return 0.0;
        }
        let (transmitted, _) = compute_channel_transmission(
            &ChannelTransmissionInputs {
                n1k: geo.n1_ch[k],
                n2k: geo.n2_ch[k],
                cos_i: geo.cos_i,
                cos_t_k: (1.0 - geo.sin2_t_ch[k]).max(0.0).sqrt(),
                r_unpol: 0.0,
                entering_anisotropic: false,
                entry_mode_azimuth2: None,
                incident_stokes_k: stokes[k],
            },
            tables,
        );
        transmitted.intensity()
    })
}

/// Adds the interior exit leaves `intensities` along `dirs` to `collect`.
fn deposit_interior_leaves(
    bctx: &BounceContext<'_, '_>,
    state: &BounceState<'_>,
    (exit_event, collect): (&ExitEvent<'_, '_>, &mut ExitCollect<'_>),
    dirs: &[Option<Vec3>; NUM_CHANNELS],
    intensities: &[f32; NUM_CHANNELS],
) {
    deposit_exit_leaves(
        exit_event,
        collect,
        &ExitLeaves {
            lambdas: &bctx.ctx.lambdas,
            dirs,
            intensities,
            path_pdf: state.path_pdf,
            hero: bctx.ctx.hero_idx,
            producers: transmitting_techniques(&bctx.geo.sin2_t_ch),
        },
    );
}

#[cfg(test)]
mod numerical_contract_tests {
    use super::*;

    #[test]
    fn scalar_probability_uses_fresnel_power_and_keeps_proposal_clamps() {
        let mut geo = BounceRefractionGeometry {
            cos_i: 1.0,
            n1: 1.0,
            n2: 2.0,
            ..Default::default()
        };
        assert!((scalar_reflect_probability(&geo, None) - 1.0 / 9.0).abs() < 2e-7);
        // A real but small or large reflectance keeps the proposal clamps.
        geo.n2 = 1.05;
        let small = scalar_reflect_probability(&geo, None);
        assert_eq!(small, 0.02, "R = {small}");
        geo.n2 = 2.0;
        geo.cos_i = 0.001;
        geo.sin2_t = 0.25;
        assert_eq!(
            scalar_reflect_probability(&geo, None),
            0.98,
            "near-grazing R is clamped"
        );
    }

    /// Exactly grazing incidence (`cos_i = 0`) has `R == 1`: the ray always reflects, no clamp
    /// to 0.98 (the clamp bounds the weight of a branch that is really random,
    /// and every technique's own `path_pdf` factor is its own proposal of the chosen branch, so
    /// a deterministic branch of one technique is unbiased, as total internal reflection is).
    #[test]
    fn exactly_grazing_incidence_always_reflects() {
        let geo = BounceRefractionGeometry {
            cos_i: 0.0,
            n1: 1.0,
            n2: 2.0,
            sin2_t: 0.25,
            n1_ch: [1.0; NUM_CHANNELS],
            n2_ch: [2.0; NUM_CHANNELS],
            sin2_t_ch: [0.25; NUM_CHANNELS],
            ..Default::default()
        };
        assert_eq!(scalar_reflect_probability(&geo, None), 1.0);
    }

    /// An index-matched facet is deterministic: `R == 0` never reflects, and
    /// total internal reflection (`R == 1`) always does, whatever the proposal clamps say.
    #[test]
    fn an_index_matched_or_total_facet_is_a_deterministic_branch() {
        let matched = BounceRefractionGeometry {
            cos_i: 1.0,
            n1: 1.0,
            n2: 1.0,
            n1_ch: [1.0; NUM_CHANNELS],
            n2_ch: [1.0; NUM_CHANNELS],
            ..Default::default()
        };
        assert_eq!(scalar_reflect_probability(&matched, None), 0.0);
        let total = BounceRefractionGeometry {
            cos_i: 0.5,
            n1: 1.5,
            n2: 1.0,
            sin2_t: 1.5,
            ..Default::default()
        };
        assert_eq!(scalar_reflect_probability(&total, None), 1.0);
    }

    /// A hero that is exactly index-matched (`R == 0`) while a dispersive companion is not
    /// (`0 < R_k < 1`) keeps the clamped proposal, so the reflect branch stays drawable for the
    /// companion's `path_pdf` weight.
    #[test]
    fn a_branch_deterministic_for_the_hero_alone_keeps_the_clamped_proposal() {
        let mut n2_ch = [1.0; NUM_CHANNELS];
        n2_ch[1] = 1.5;
        let matched_hero = BounceRefractionGeometry {
            cos_i: 1.0,
            n1: 1.0,
            n2: 1.0,
            n1_ch: [1.0; NUM_CHANNELS],
            n2_ch,
            ..Default::default()
        };
        assert!(channel_reflectance(&matched_hero, None, 1) > 0.0);
        assert_eq!(
            scalar_reflect_probability(&matched_hero, None),
            R_UNPOL_SELECT_MIN
        );
    }
}
