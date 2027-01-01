//! The hero channel's biaxial eigenmode at one wave normal, solved once and carried along the
//! path.
//!
//! [`SolvedHeroMode::from_boundary`] stores the solved wave, energy and field directions.
//! [`SolvedHeroMode::state_for`] exposes the field for that wave normal and mode during
//! the next segment's absorption.

#[cfg(test)]
use super::{
    context::RayMaterialContext,
    geometry::{BounceRefractionGeometry, poynting_dir_for_mode},
};
use crate::optics::birefringence::{BiaxialIndicatrix, BiaxialModeState};
use glam::Vec3;

/// One solved biaxial mode of the hero channel: the wave normal and the mode it was solved for,
/// and the solve itself.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SolvedHeroMode {
    wave_normal: Vec3,
    want_slow: bool,
    state: BiaxialModeState,
}

impl SolvedHeroMode {
    /// Solves the mode `want_slow` names of `indicatrix` at `wave_normal`.
    #[must_use]
    pub(crate) fn solve(
        indicatrix: &BiaxialIndicatrix,
        wave_normal: Vec3,
        want_slow: bool,
    ) -> Self {
        Self {
            wave_normal,
            want_slow,
            state: indicatrix.mode_state(wave_normal, want_slow),
        }
    }

    pub(crate) fn from_boundary(
        wave_normal: Vec3,
        ray: super::boundary::BoundaryChannel,
    ) -> Option<Self> {
        let (e_hat, want_slow, index) = ray.field?;
        let h = wave_normal.cross(e_hat);
        let d_hat = h.cross(wave_normal).normalize_or_zero();
        Some(Self {
            wave_normal,
            want_slow,
            state: BiaxialModeState {
                index,
                d_hat,
                e_hat,
                poynting: ray.s,
            },
        })
    }

    /// The solve, only when it was made for exactly this wave normal (bit for bit) and mode.
    #[must_use]
    pub(crate) fn state_for(
        &self,
        wave_normal: Vec3,
        want_slow: bool,
    ) -> Option<&BiaxialModeState> {
        let same_normal = self.wave_normal.to_array().map(f32::to_bits)
            == wave_normal.to_array().map(f32::to_bits);
        (self.want_slow == want_slow && same_normal).then_some(&self.state)
    }

    /// The mode's Poynting (energy) direction.
    #[must_use]
    pub(crate) const fn poynting(&self) -> Vec3 {
        self.state.poynting
    }
}

/// [`poynting_dir_for_mode`] that stores the biaxial solve in `carry` (or reads it back when
/// `carry` already holds the solve of this wave normal and mode), so the next segment's
/// absorption does not solve the same mode again. Every other case is
/// [`poynting_dir_for_mode`] unchanged and leaves `carry` alone.
#[must_use]
#[cfg(test)]
fn poynting_dir_carried(
    ctx: &RayMaterialContext,
    geo: &BounceRefractionGeometry,
    k: Vec3,
    inside_gem: bool,
    is_extraordinary: bool,
    carry: &mut Option<SolvedHeroMode>,
) -> Vec3 {
    if inside_gem
        && ctx.is_anisotropic
        && geo.is_biaxial
        && let Some(indicatrix) = geo.hero_indicatrix.as_ref()
    {
        if let Some(state) = carry
            .as_ref()
            .and_then(|solved| solved.state_for(k, is_extraordinary))
        {
            return state.poynting;
        }
        let solved = SolvedHeroMode::solve(indicatrix, k, is_extraordinary);
        let poynting = solved.poynting();
        *carry = Some(solved);
        return poynting;
    }
    poynting_dir_for_mode(ctx, geo, k, inside_gem, is_extraordinary)
}

#[cfg(test)]
mod tests {
    use super::{
        super::{
            geometry::compute_bounce_refraction_geometry,
            wavelength_cache::build_ray_wavelength_cache,
        },
        *,
    };
    use crate::optics::{
        materials::GemMaterial,
        raytracer::{
            NUM_CHANNELS,
            absorption::{AbsorptionAxes, channel_absorption_alphas_solved},
        },
    };

    const LAMBDAS: [f32; NUM_CHANNELS] = [420.0, 460.0, 500.0, 540.0, 580.0, 620.0, 660.0, 700.0];

    fn biaxial_material() -> GemMaterial {
        GemMaterial::all_materials()
            .into_iter()
            .find(|m| m.biaxial_delta_beta_alpha.is_some())
            .expect("some built-in material is biaxial")
    }

    fn bits(v: Vec3) -> [u32; 3] {
        v.to_array().map(f32::to_bits)
    }

    /// The Poynting direction after an event and the
    /// absorption of the next segment are one mode solve, carried between them, for the fast and
    /// the slow mode; both equal the uncarried forms bit for bit and the absorption adds no solve.
    #[test]
    fn a_biaxial_event_solves_its_hero_mode_once_for_poynting_and_absorption() {
        let material = biaxial_material();
        let ctx = RayMaterialContext {
            material: &material,
            lambdas: LAMBDAS,
            hero_idx: 0,
            c_axis: Vec3::Y,
            is_anisotropic: true,
            enable_internal_mode_coupling: false,
        };
        let cache = build_ray_wavelength_cache(&ctx);
        let entry_k = Vec3::new(0.2, -0.9, 0.1).normalize();
        let geo = compute_bounce_refraction_geometry(&ctx, &cache, Vec3::Y, entry_k, true, true);
        let k = Vec3::new(0.4, -0.7, -0.3).normalize();
        for want_slow in [false, true] {
            let mut carry = None;
            let before = BiaxialIndicatrix::wave_index_solves();
            let poynting = poynting_dir_carried(&ctx, &geo, k, true, want_slow, &mut carry);
            let after_poynting = BiaxialIndicatrix::wave_index_solves();
            let alphas =
                channel_absorption_alphas_solved(&ctx, &cache, k, want_slow, carry.as_ref());
            let axes = AbsorptionAxes::of_solved(&ctx, &cache, k, want_slow, carry.as_ref());
            assert_eq!(
                after_poynting - before,
                1,
                "slow={want_slow}: one solve for the direction"
            );
            assert_eq!(
                BiaxialIndicatrix::wave_index_solves() - after_poynting,
                0,
                "slow={want_slow}: the absorption reads the carried solve"
            );

            let direct = poynting_dir_for_mode(&ctx, &geo, k, true, want_slow);
            assert_eq!(bits(poynting), bits(direct), "slow={want_slow}");
            let plain = channel_absorption_alphas_solved(&ctx, &cache, k, want_slow, None);
            assert_eq!(
                alphas.map(f32::to_bits),
                plain.map(f32::to_bits),
                "slow={want_slow}"
            );
            let AbsorptionAxes::Assigned(e_hat) = axes else {
                panic!("a biaxial material reads the assigned mode");
            };
            let indicatrix = cache
                .hero_indicatrix
                .expect("a biaxial material has a hero");
            assert_eq!(
                bits(e_hat),
                bits(indicatrix.mode_state(k, want_slow).e_hat),
                "slow={want_slow}"
            );
        }
    }

    /// A carry solved for another wave normal or another mode is ignored: the read solves
    /// for itself (one solve) and returns the bits of the uncarried read.
    #[test]
    fn a_carried_hero_mode_is_ignored_for_another_wave_normal_or_mode() {
        let material = biaxial_material();
        let ctx = RayMaterialContext {
            material: &material,
            lambdas: LAMBDAS,
            hero_idx: 0,
            c_axis: Vec3::Y,
            is_anisotropic: true,
            enable_internal_mode_coupling: false,
        };
        let cache = build_ray_wavelength_cache(&ctx);
        let indicatrix = cache
            .hero_indicatrix
            .expect("a biaxial material has a hero");
        let k = Vec3::new(0.4, -0.7, -0.3).normalize();
        let turned = glam::Quat::from_axis_angle(Vec3::Z, 0.2) * k;
        let stale = [
            SolvedHeroMode::solve(&indicatrix, turned, true),
            SolvedHeroMode::solve(&indicatrix, k, false),
        ];
        for carry in stale {
            let reference = channel_absorption_alphas_solved(&ctx, &cache, k, true, None);
            let before = BiaxialIndicatrix::wave_index_solves();
            let got = channel_absorption_alphas_solved(&ctx, &cache, k, true, Some(&carry));
            let axes = AbsorptionAxes::of_solved(&ctx, &cache, k, true, Some(&carry));
            let solves = BiaxialIndicatrix::wave_index_solves() - before;
            assert_eq!(
                got.map(f32::to_bits),
                reference.map(f32::to_bits),
                "{carry:?}"
            );
            let AbsorptionAxes::Assigned(e_hat) = axes else {
                panic!("a biaxial material reads the assigned mode");
            };
            assert_eq!(bits(e_hat), bits(indicatrix.mode_state(k, true).e_hat));
            // The alphas of a colorless stone solve nothing; the axes read solves once.
            assert!(
                (1..=2).contains(&solves),
                "a stale carry is ignored by every read that needs the mode: {solves}"
            );
        }
    }
}
