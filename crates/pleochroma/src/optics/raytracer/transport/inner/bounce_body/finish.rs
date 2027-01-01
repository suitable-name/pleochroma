//! The end of a path: the spectral integration, the staged exit-split commit, the reference
//! tracer's branch signature and the final sample.

use super::{HERO_IDX, PathState, floor::floor_keeping_nan};
use crate::{
    optics::raytracer::{
        NUM_CHANNELS,
        color::{
            apply_von_kries_white_balance, integrate_channels_to_xyz,
            integrate_channels_to_xyz_families, integrate_collected_to_xyz,
        },
        environment::{EnvironmentSource, environment_white_balance},
        transport::{path_events::event_kind, reference::ReferenceSample},
    },
    renderer::path_cache::signature::{BRANCH_SIG_SEED, branch_step, pack_sig},
};
use glam::Vec3;

impl PathState<'_> {
    /// Folds the staged exit-split contributions in, integrates the channels to XYZ and applies
    /// the Von Kries white balance (see [`Self::finish_with_mask`]).
    ///
    /// The split contributions count only if the hero path reached its own environment lookup
    /// (`ExitSplitCtx::split_radiance`). `nee_xyz` is already XYZ and is added directly.
    ///
    /// The white balance is skipped for `HdrMap`. The round trip is not exact in f32 (the two
    /// Bradford matrices are not exact inverses, `max|B*A - I| ~= 5.2e-7`), and the WGSL twin
    /// applies the transform only for the studio rig, so skipping it keeps hybrid CPU/GPU HDR
    /// frames exact. The final floor at zero keeps `xyz` non-negative, since the Bradford LMS
    /// matrices have negative off-diagonal entries; it leaves a NaN component as it is.
    #[inline]
    pub(super) fn finish(self) -> Vec3 {
        self.finish_with_mask().0
    }

    /// Integrates the current `radiance` to XYZ with the current `path_pdf` and `compat`: the
    /// one spectral integration of the bounce loop, shared by [`Self::finish_with_mask`] (the
    /// end of the path) and [`Self::flush_radiance_to_nee`] (a bounce off the glossy tray).
    ///
    /// Each channel's MIS family is final after the last interior dispersive event, so the
    /// `compat` read here is the one in force at the moment of the call. With splitting
    /// enabled every channel is weighted over its own family instead of the hero's.
    #[inline]
    fn integrate_radiance(&self) -> Vec3 {
        let compat = self.exit_split_ctx.compat;
        let hero_idx = HERO_IDX;
        if self.modes.exit_splitting {
            integrate_channels_to_xyz_families(
                &self.radiance,
                &self.camera_lambdas,
                &self.path_pdf,
                hero_idx,
                compat,
            )
        } else {
            integrate_channels_to_xyz(
                &self.radiance,
                &self.camera_lambdas,
                &self.path_pdf,
                hero_idx,
            )
        }
    }

    /// Commits everything gathered so far into `nee_xyz` at a bounce off the glossy tray (a
    /// Tray Reflection). The staged split contributions join `radiance` as in
    /// [`Self::finish_with_mask`]. The sum is integrated with this moment's `path_pdf`/`compat`
    /// and both accumulators restart at zero for the reflected continuation. A deposit made
    /// before the floor must not be weighted by the densities acquired after it. `path_escaped`
    /// stays false, since the path has not escaped.
    #[inline]
    pub(super) fn flush_radiance_to_nee(&mut self) {
        self.commit_split_radiance();
        let xyz = self.integrate_radiance();
        self.nee_xyz += xyz;
        self.radiance = [0.0f32; NUM_CHANNELS];
        *self.exit_split_ctx.split_radiance = [0.0f32; NUM_CHANNELS];
    }

    /// Adds the staged exit-split contributions to `radiance`: the hero path reached an
    /// environment lookup (an escape, or the tray), so what its companions gathered counts.
    #[inline]
    fn commit_split_radiance(&mut self) {
        for k in 0..NUM_CHANNELS {
            self.radiance[k] += self.exit_split_ctx.split_radiance[k];
        }
    }

    /// Folds one facet event into the reference tracer's branch signature. A no-op for a
    /// production trace.
    ///
    /// `facet` is the original facet index and `is_ext` the mode after the event (the outgoing
    /// mode, as the path cache reads it). No variable holds the event kind, so it is derived: a
    /// transmission toggled the inside flag, anything else is the merged reflect code.
    #[inline]
    pub(super) fn accumulate_signature(&mut self, facet: usize, inside_before: bool) {
        let (inside_after, is_ext) = (self.inside_gem, self.is_extraordinary);
        let Some(reference) = self.reference.as_mut() else {
            return;
        };
        let kind = event_kind(inside_before, inside_after);
        let facet = u32::try_from(facet).unwrap_or(u32::MAX);
        reference.sig = branch_step(reference.sig, facet, kind, is_ext);
        reference.events += 1;
    }

    /// [`Self::finish_with_mask`] packaged as the reference tracer's sample.
    pub(super) fn finish_reference(self) -> ReferenceSample {
        let signature = self
            .reference
            .as_ref()
            .map_or(BRANCH_SIG_SEED, |reference| reference.sig);
        let (xyz, live_mask) = self.finish_with_mask();
        ReferenceSample {
            xyz,
            signature,
            live_mask,
        }
    }

    /// The reference tracer's `kept` zeroing: returns the live mask (bit `k` set when channel
    /// `k`'s `path_pdf` is positive) and zeroes the radiance of every live channel `kept`
    /// claims at this path's signature. Returns 0 and touches nothing for a production trace.
    fn zero_kept_channels(&mut self) -> u8 {
        let Some(reference) = self.reference.as_ref() else {
            return 0;
        };
        let packed = pack_sig(reference.sig);
        let offered = reference.events > 0;
        let kept = reference.kept;
        let mut live_mask = 0u8;
        for k in 0..NUM_CHANNELS {
            if self.path_pdf[k] > 0.0 {
                live_mask |= 1u8 << k;
                if offered
                    && let Some(kept) = kept
                    && kept(packed, self.camera_lambdas[k])
                {
                    self.radiance[k] = 0.0;
                }
            }
        }
        live_mask
    }

    /// [`Self::finish`] and the live mask of a reference trace (0 for a production trace).
    #[inline]
    fn finish_with_mask(mut self) -> (Vec3, u8) {
        if self.path_escaped {
            self.commit_split_radiance();
        }
        let live_mask = self.zero_kept_channels();
        let environment = self.scene.environment;
        let xyz = self.integrate_radiance();
        let xyz = xyz + self.nee_xyz;
        // The collected exit leaves are already weighted: they join as a plain comb sum.
        let xyz = if self.modes.collect_active {
            xyz + integrate_collected_to_xyz(&self.collected, &self.camera_lambdas)
        } else {
            xyz
        };
        let xyz = if self.fluorescence_flags.on {
            xyz * self.camera_weight
        } else {
            xyz
        };
        let xyz = match environment {
            EnvironmentSource::Studio { .. } => {
                apply_von_kries_white_balance(xyz, environment_white_balance(environment))
            }
            EnvironmentSource::HdrMap { .. } => xyz,
        };
        (floor_keeping_nan(xyz), live_mask)
    }
}
