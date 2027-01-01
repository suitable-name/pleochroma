//! Total Internal Reflection: the phase-retardation formula and the hero-forced TIR
//! bounce applier.

use super::{
    R_UNPOL_PDF_MAX, R_UNPOL_PDF_MIN, UNIAXIAL_AXIS_GATE_SIN2, context::RayMaterialContext,
    geometry::BounceRefractionGeometry,
};
use crate::optics::{
    polarization::{MuellerMatrix, StokesVector},
    raytracer::{NUM_CHANNELS, uniaxial_fresnel},
    tables::{OpticsTableSet, reflection_amplitudes},
};
use glam::Vec3;

/// The wave normal `k` and the Poynting (energy-propagation) direction `S` coincide
/// exactly in an isotropic medium (air, or a cubic material) and for the uniaxial
/// ordinary eigenmode (no walk-off by definition); they diverge only for the
/// extraordinary/mode-B eigenmode of a genuinely anisotropic material while inside it,
/// by the walk-off angle (order 1-2 degrees for zircon-class birefringence). Snell's
/// law and Fresnel phase matching apply to `k`, not `S`, so this module threads both
/// through the bounce loop: `S` (== `Ray::dir` / `current_ray.dir` in `transport`)
/// for intersection/advancement and path length, `k` (== `current_k` in `transport`)
/// for every index lookup, `cos_i`/`sin_i`, Snell refraction, Fresnel coefficients, the
/// TIR decision and phase, and the Stokes plane-of-incidence frame. `poynting_dir_for_mode`
/// recovers `S` from a freshly-reflected/refracted `k`.
///
/// Total Internal Reflection phase retardation delta = `delta_p` - `delta_s` (Fresnel
/// rhomb formula) for a wave whose channel index `n1k` puts it past its own critical
/// angle at this interface (`n1k * sin_i > 1`). Shared by the hero-past-critical
/// (deterministic reflect) branch and the partial-reflection branch's per-channel loop,
/// where an individual channel k can be past its own critical angle even though the
/// hero isn't.
#[inline]
pub(crate) fn tir_phase_delta(n1k: f32, cos_i: f32, sin_i: f32) -> f32 {
    let tan_half_delta_k = (cos_i * (n1k * n1k * sin_i).mul_add(sin_i, -1.0).max(0.0).sqrt())
        / (n1k * sin_i * sin_i).max(1e-6);
    2.0 * tan_half_delta_k.atan()
}

/// What [`apply_tir_bounce`] reads about the bounce: the context, the refraction geometry and the
/// optics tables, the incoming mode and wave normal, and the facet normal.
#[derive(Clone, Copy)]
pub(in crate::optics::raytracer) struct TirBounce<'a> {
    /// The material context of the ray.
    pub(in crate::optics::raytracer) ctx: &'a RayMaterialContext<'a>,
    /// The refraction geometry of this bounce.
    pub(in crate::optics::raytracer) geo: &'a BounceRefractionGeometry,
    /// The render's optics lookup tables (`None` uses the closed forms).
    pub(in crate::optics::raytracer) tables: Option<&'a OpticsTableSet>,
    /// Whether the incoming eigenmode is the extraordinary one.
    pub(in crate::optics::raytracer) is_extraordinary: bool,
    /// The incoming wave normal.
    pub(in crate::optics::raytracer) k_hat: Vec3,
    /// The facet normal.
    pub(in crate::optics::raytracer) normal: Vec3,
}

/// Total Internal Reflection for the hero channel forces a deterministic reflect for
/// the shared path (probability 1, no pdf division needed). Each channel still gets its
/// own physically-correct outcome for that reflect event: if channel k is itself past
/// its own (wavelength-dependent) critical angle it gets the exact TIR phase
/// retardation at its own index; otherwise -- since the critical angle depends on
/// n(lambda), a channel can be below the hero's critical angle even though the hero
/// isn't -- it gets its own ordinary partial-reflectance Fresnel matrix. No probability
/// division is needed here: the hero's own selection probability for this action is 1
/// (forced), and each channel's Stokes value already carries the correct
/// importance-sampling division from whichever earlier decision had a nontrivial hero
/// probability. The reflection law acts on the wave normal `k_hat`, not `S` -- returns
/// the reflected wave normal `k'`; the caller derives the reflected Poynting direction
/// `S'` via `poynting_dir_for_mode` and sets `current_ray.origin` itself.
///
/// `tables` is the render's optics lookup tables (`None` computes the reflection amplitudes of a
/// channel below its own critical angle by the closed forms).
pub(in crate::optics::raytracer) fn apply_tir_bounce(
    bounce: TirBounce<'_>,
    stokes: &mut [StokesVector; NUM_CHANNELS],
    path_pdf: &mut [f32; NUM_CHANNELS],
) -> (Vec3, Option<f32>) {
    let TirBounce {
        ctx,
        geo,
        tables,
        is_extraordinary,
        k_hat,
        normal,
    } = bounce;
    // Degenerate wave normal parallel to the optic axis (`k x c_axis ~ 0`): the closed-form
    // boundary system is singular there, so this falls through to the scalar per-channel
    // loop below, as `dispatch::try_dispatch_uniaxial_bounce` does for internal events.
    if let Some(frame) = geo.uniaxial_frame
        && k_hat.cross(ctx.c_axis).length_squared() > UNIAXIAL_AXIS_GATE_SIN2
    {
        // Uniaxial closed-form solve. `apply_tir_bounce` is reachable only from inside
        // the gem, so every channel's incident state is a single eigenmode (o or e,
        // whichever `is_extraordinary` names) -- the propagating Stokes vector is
        // therefore always fully linearly polarized along that mode's own fixed axis
        // in the current `(s_axis, p_axis)` frame. Reflecting a single real-valued mode
        // amplitude by a complex coefficient only rescales its magnitude -- an overall
        // phase on a one-component state is unobservable, so no `tir_retardation`-style
        // rotation is needed here (unlike the isotropic case, where s and p genuinely
        // retard relative to each other). The energy that couples into the other mode
        // is not represented in this Stokes vector at all -- it is instead captured by
        // `apply_internal_mode_coupling`'s own Poynting-weighted relabeling probability
        // for the next bounce.
        //
        // The hero channel's own `R_o`/`R_e` split (`pow_ord`/`pow_ext` below) is also
        // the exact o<->e relabeling probability `transport::apply_internal_mode_coupling`
        // needs for the path's next bounce (`p_o = R_o / (R_o + R_e)`, both
        // Poynting-flux-weighted) -- captured here from the same closed-form solve this
        // loop already runs for the energy accounting.
        let mut exact_p_o = None;
        for k in 0..NUM_CHANNELS {
            // Past its own critical angle a channel reflects all of its energy (the
            // transmitted wave is evanescent, so the solve's total reflectance is exactly
            // 1): its solve is skipped. The hero still solves, for `exact_p_o`.
            if geo.sin2_t_ch[k] > 1.0 && k != ctx.hero_idx {
                continue;
            }
            let n_inc = geo.n1_ch[k];
            let n_ord_k = geo.n_o_ch[k];
            let n_ext_k = geo.n_e_ch[k];
            let sol = uniaxial_fresnel::internal_solve(
                n_inc,
                n_ord_k,
                n_ext_k,
                ctx.c_axis,
                &frame,
                !is_extraordinary,
            );
            let flux_inc = sol.flux_inc.max(1e-12);
            let pow_ord = sol.r_o.norm_sqr() * sol.flux_ro;
            let pow_ext = sol.r_e.norm_sqr() * sol.flux_re;
            let r_total_k = ((pow_ord + pow_ext) / flux_inc).min(1.0);
            if geo.sin2_t_ch[k] <= 1.0 {
                // Channel k is genuinely below its own critical angle here even though
                // the hero forced a reflect -- under k's own technique, reflecting has
                // probability r_total_k.
                stokes[k] = stokes[k].scale(r_total_k);
                path_pdf[k] *= r_total_k.clamp(R_UNPOL_PDF_MIN, R_UNPOL_PDF_MAX);
            }
            if k == ctx.hero_idx {
                exact_p_o = Some(pow_ord / (pow_ord + pow_ext).max(1e-12));
            }
        }
        return (k_hat - 2.0 * k_hat.dot(normal) * normal, exact_p_o);
    }

    for k in 0..NUM_CHANNELS {
        let n1k = geo.n1_ch[k];
        let n2k = geo.n2_ch[k];
        if geo.sin2_t_ch[k] > 1.0 {
            let delta_k = tir_phase_delta(n1k, geo.cos_i, geo.sin_i);
            let tir_matrix_k = MuellerMatrix::tir_retardation(delta_k);
            stokes[k] = stokes[k].apply_matrix(&tir_matrix_k);
            // Channel k is also past its own critical angle here, so under k's own
            // technique this reflect is also forced (probability 1); reflection
            // direction never depends on wavelength, so channel k's path-pdf factor
            // here is exactly 1, a no-op left unwritten.
        } else {
            let cos_t_k = (1.0 - geo.sin2_t_ch[k]).max(0.0).sqrt();
            let (r_perp_k, r_par_k) = reflection_amplitudes(tables, n1k, n2k, geo.cos_i, cos_t_k);
            let refl_matrix_k = MuellerMatrix::fresnel_reflection(r_perp_k, r_par_k);
            stokes[k] = stokes[k].apply_matrix(&refl_matrix_k);
            // Channel k is genuinely below its own critical angle here even though
            // the hero forced a reflect -- under k's own technique, reflecting (the
            // observed outcome) has probability equal to k's own unpolarized
            // reflectance. Direction still matches trivially (reflection is never
            // dispersive), so no chromatic-termination check applies at a reflect
            // event.
            let r_unpol_k = (0.5 * r_par_k.mul_add(r_par_k, r_perp_k * r_perp_k))
                .clamp(R_UNPOL_PDF_MIN, R_UNPOL_PDF_MAX);
            path_pdf[k] *= r_unpol_k;
        }
    }
    (k_hat - 2.0 * k_hat.dot(normal) * normal, None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::optics::{materials::GemMaterial, raytracer::uniaxial_fresnel::UniaxialFrame};

    /// In the uniaxial branch a channel past its own critical angle reflects all of its energy, so
    /// its Stokes state and `path_pdf` stay untouched; the hero still reports the o/e split.
    #[test]
    fn uniaxial_tir_leaves_a_channel_past_its_critical_angle_unchanged() {
        let zircon = GemMaterial::by_name("Zircon").expect("Zircon must be a built-in material");
        let n_o = zircon.dispersion.evaluate(589.3);
        let n_e = zircon.extraordinary_index_at(589.3, n_o);
        let c_axis = Vec3::Y;
        // 70 degrees is far past the critical angle of zircon (about 31 degrees).
        let (sin_i, cos_i) = 70.0f32.to_radians().sin_cos();
        let k_hat = Vec3::new(sin_i, 0.0, cos_i);
        let normal = Vec3::new(0.0, 0.0, -1.0);
        let frame = UniaxialFrame::build(k_hat, normal, c_axis, cos_i);
        let ctx = RayMaterialContext {
            material: &zircon,
            lambdas: [589.3f32; NUM_CHANNELS],
            hero_idx: 0,
            c_axis,
            is_anisotropic: true,
            enable_internal_mode_coupling: true,
        };
        let geo = BounceRefractionGeometry {
            cos_i,
            sin_i,
            n1_ch: [n_o; NUM_CHANNELS],
            n2_ch: [1.0; NUM_CHANNELS],
            n_o_ch: [n_o; NUM_CHANNELS],
            n_e_ch: [n_e; NUM_CHANNELS],
            sin2_t_ch: [2.0; NUM_CHANNELS],
            uniaxial_frame: Some(frame),
            ..BounceRefractionGeometry::default()
        };
        let start = StokesVector::new(1.0, 0.5, 0.25, 0.1);
        let mut stokes = [start; NUM_CHANNELS];
        let mut path_pdf = [0.7f32; NUM_CHANNELS];
        let (new_k, p_o) = apply_tir_bounce(
            TirBounce {
                ctx: &ctx,
                geo: &geo,
                tables: None,
                is_extraordinary: false,
                k_hat,
                normal,
            },
            &mut stokes,
            &mut path_pdf,
        );
        assert_eq!(new_k, k_hat - 2.0 * k_hat.dot(normal) * normal);
        let p_o = p_o.expect("the hero reports the exact ordinary probability");
        assert!((0.0..=1.0).contains(&p_o), "p_o {p_o}");
        for k in 0..NUM_CHANNELS {
            assert_eq!(stokes[k].i.to_bits(), start.i.to_bits(), "channel {k} i");
            assert_eq!(stokes[k].q.to_bits(), start.q.to_bits(), "channel {k} q");
            assert_eq!(stokes[k].u.to_bits(), start.u.to_bits(), "channel {k} u");
            assert_eq!(stokes[k].v.to_bits(), start.v.to_bits(), "channel {k} v");
            assert_eq!(path_pdf[k].to_bits(), 0.7f32.to_bits(), "channel {k} pdf");
        }
    }

    /// With the tables on, a channel below its own critical angle gets its reflectance from
    /// `reflection_amplitudes(tables, ..)` in the hero-TIR bounce, the same function the
    /// partial-reflect path uses, not from an inline closed form.
    #[test]
    fn tir_companion_channel_reflectance_comes_from_the_tables() {
        use crate::optics::tables::closed_form_reflection;

        let zircon = GemMaterial::by_name("Zircon").expect("Zircon must be a built-in material");
        let tables = OpticsTableSet::for_index_range(1.4, 1.6);
        assert!(
            tables.exit().is_some(),
            "test premise: the exit branch is built"
        );
        // Hero index 2.0 is past its critical angle (30 degrees) at 35 degrees, a channel of
        // index 1.5 (critical angle 41.8 degrees) is not. The hero never looks up a table, so
        // its index stays out of the range: a range wider than about 0.69 builds no Fresnel
        // branch and the closed form would run.
        let (sin_i, cos_i) = 35.0f32.to_radians().sin_cos();
        let (n_hero, n_companion) = (2.0f32, 1.5f32);
        let mut n1_ch = [n_companion; NUM_CHANNELS];
        n1_ch[0] = n_hero;
        let sin2_t_ch = n1_ch.map(|n| n * n * sin_i * sin_i);
        assert!(sin2_t_ch[0] > 1.0 && sin2_t_ch[1] < 1.0, "test premise");
        let ctx = RayMaterialContext {
            material: &zircon,
            lambdas: [589.3f32; NUM_CHANNELS],
            hero_idx: 0,
            c_axis: Vec3::Y,
            is_anisotropic: false,
            enable_internal_mode_coupling: false,
        };
        let geo = BounceRefractionGeometry {
            cos_i,
            sin_i,
            n1_ch,
            n2_ch: [1.0; NUM_CHANNELS],
            sin2_t_ch,
            ..BounceRefractionGeometry::default()
        };
        let cos_t = (1.0 - sin2_t_ch[1]).max(0.0).sqrt();
        let (r_s, r_p) = reflection_amplitudes(Some(&tables), n_companion, 1.0, cos_i, cos_t);
        let closed = closed_form_reflection(n_companion, 1.0, cos_i, cos_t);
        assert!(
            r_s.to_bits() != closed.0.to_bits() || r_p.to_bits() != closed.1.to_bits(),
            "test premise: the table result differs from the closed form"
        );

        let start = StokesVector::new(1.0, 0.5, 0.25, 0.1);
        let mut stokes = [start; NUM_CHANNELS];
        let mut path_pdf = [1.0f32; NUM_CHANNELS];
        let k_hat = Vec3::new(sin_i, 0.0, cos_i);
        let normal = Vec3::new(0.0, 0.0, -1.0);
        let _ = apply_tir_bounce(
            TirBounce {
                ctx: &ctx,
                geo: &geo,
                tables: Some(&tables),
                is_extraordinary: false,
                k_hat,
                normal,
            },
            &mut stokes,
            &mut path_pdf,
        );

        let expected = start.apply_matrix(&MuellerMatrix::fresnel_reflection(r_s, r_p));
        let r_unpol = (0.5 * r_p.mul_add(r_p, r_s * r_s)).clamp(R_UNPOL_PDF_MIN, R_UNPOL_PDF_MAX);
        assert_eq!(path_pdf[1].to_bits(), r_unpol.to_bits());
        assert_eq!(stokes[1].i.to_bits(), expected.i.to_bits());
        assert_eq!(stokes[1].q.to_bits(), expected.q.to_bits());
    }
}
