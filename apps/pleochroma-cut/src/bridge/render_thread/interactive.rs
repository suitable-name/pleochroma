//! Bounded progressive passes and transactional accumulation for the live viewport.

use super::gpu_backend::FrameOutputs;
use crate::bridge::sample_cursor::LiveEpoch;
use glam::Vec3;
use pleochroma_dispatch::SampleRange;
use std::time::Duration;

/// Return an unfinished local claim to its shared epoch, including early exits.
pub(super) struct PassClaim<'a> {
    epoch: Option<&'a LiveEpoch>,
    range: SampleRange,
    committed: bool,
}

impl<'a> PassClaim<'a> {
    pub(super) const fn new(epoch: Option<&'a LiveEpoch>, range: SampleRange) -> Self {
        Self {
            epoch,
            range,
            committed: false,
        }
    }

    pub(super) const fn commit(&mut self) {
        self.committed = true;
    }

    /// The claimed range.
    pub(super) const fn range(&self) -> SampleRange {
        self.range
    }
}

impl Drop for PassClaim<'_> {
    fn drop(&mut self) {
        if !self.committed
            && let Some(epoch) = self.epoch
        {
            epoch.return_to_local(self.range);
        }
    }
}

/// Measures completed passes, independently of the requested final sample count.
/// New views always start with one sample; stationary views grow conservatively.
#[derive(Default)]
pub(super) struct PassBudget {
    seconds_per_sample: Option<f64>,
    previous_samples: u32,
    radiance: Vec<Vec3>,
    depth: Vec<f32>,
    normal: Vec<Vec3>,
    facet: Vec<i32>,
    /// Whether the caller's guide buffers (depth, normal, facet id) already hold this view's
    /// guides. The guides depend on the geometry and camera only, so within one accumulation
    /// epoch the first committed pass writes them and later passes leave them alone.
    guides_in_place: bool,
    /// How many times the guides were copied into the caller's buffers.
    #[cfg(test)]
    guide_copies: u32,
}

impl PassBudget {
    pub(super) const fn reset(&mut self) {
        self.seconds_per_sample = None;
        self.previous_samples = 1;
        // A new epoch: the caller's guide buffers belong to the old view.
        self.guides_in_place = false;
    }

    /// Whether the caller's guide buffers already hold this epoch's guides, for a pass over
    /// `pixels` pixels. The engine then skips its guide work (`GuideDemand::guides_valid`).
    pub(super) const fn guides_valid(&self, pixels: usize) -> bool {
        self.guides_in_place
            && self.depth.len() == pixels
            && self.normal.len() == pixels
            && self.facet.len() == pixels
    }

    /// How many guide copies the committed passes made (for tests of the transfer rule).
    #[cfg(test)]
    pub(super) const fn guide_copies(&self) -> u32 {
        self.guide_copies
    }

    pub(super) fn samples(&mut self, moving: bool, reset: bool, remaining: u32) -> u32 {
        if reset {
            self.reset();
        }
        if moving || self.seconds_per_sample.is_none() {
            return remaining.min(1);
        }
        let seconds = self.seconds_per_sample.unwrap_or(1.0);
        // Prefer a pass under 50 ms. If a single sample exceeds this, GPU chunks
        // and CPU cancellation checks still let a new camera interrupt the pass.
        let ceiling = self.previous_samples.max(1).saturating_mul(2).min(8);
        (1..=ceiling)
            .take_while(|&samples| seconds * f64::from(samples) <= 0.050)
            .last()
            .unwrap_or(1)
            .min(remaining)
    }

    pub(super) fn begin(&mut self, pixels: usize) -> FrameOutputs<'_> {
        self.radiance.resize(pixels, Vec3::ZERO);
        self.radiance.fill(Vec3::ZERO);
        self.depth.resize(pixels, 1.0e6);
        self.normal.resize(pixels, Vec3::ZERO);
        self.facet.resize(pixels, -1);
        FrameOutputs {
            accum: &mut self.radiance,
            depth: &mut self.depth,
            normal: &mut self.normal,
            facet_id: &mut self.facet,
        }
    }

    /// Commit only a whole pass. Cancelled passes never reach this method.
    pub(super) fn commit(
        &mut self,
        outputs: &mut FrameOutputs<'_>,
        samples: u32,
        elapsed: Duration,
    ) {
        assert_eq!(outputs.accum.len(), self.radiance.len());
        assert_eq!(
            outputs.depth.len(),
            self.depth.len(),
            "the guide buffers have the size of the pass"
        );
        assert_eq!(
            outputs.normal.len(),
            self.normal.len(),
            "the guide buffers have the size of the pass"
        );
        assert_eq!(
            outputs.facet_id.len(),
            self.facet.len(),
            "the guide buffers have the size of the pass"
        );
        for (total, contribution) in outputs.accum.iter_mut().zip(&self.radiance) {
            *total += *contribution;
        }
        // A pass of the same view finds the same first hits: only the first pass of an
        // epoch transfers the guides.
        if !self.guides_in_place {
            outputs.depth.copy_from_slice(&self.depth);
            outputs.normal.copy_from_slice(&self.normal);
            outputs.facet_id.copy_from_slice(&self.facet);
            self.guides_in_place = true;
            #[cfg(test)]
            {
                self.guide_copies += 1;
            }
        }
        let seconds = elapsed.as_secs_f64() / f64::from(samples.max(1));
        self.seconds_per_sample = Some(self.seconds_per_sample.map_or(seconds, |previous| {
            // React immediately to a slowdown; smooth improvements to avoid bursts.
            seconds.max(previous.mul_add(0.7, seconds * 0.3))
        }));
        self.previous_samples = samples;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_cost_does_not_grow_with_final_quality() {
        let mut budget = PassBudget::default();
        assert_eq!(budget.samples(true, true, 128), 1);
        assert_eq!(budget.samples(true, true, 1024), 1);
        assert_eq!(budget.samples(false, true, 1024), 1);
        assert_eq!(budget.samples(false, false, 0), 0);
    }

    #[test]
    fn incomplete_pass_is_discarded_without_losing_prior_samples() {
        let mut budget = PassBudget::default();
        let mut accum = [Vec3::ONE];
        budget.begin(1).accum[0] = Vec3::splat(100.0);
        // A new pass replaces the cancelled pass's scratch contribution.
        budget.begin(1).accum[0] = Vec3::splat(2.0);
        budget.commit(
            &mut FrameOutputs {
                accum: &mut accum,
                depth: &mut [0.0],
                normal: &mut [Vec3::ZERO],
                facet_id: &mut [-1],
            },
            1,
            Duration::from_millis(5),
        );
        assert_eq!(accum, [Vec3::splat(3.0)]);
        assert_eq!(budget.samples(false, false, 1024), 2);
        assert_eq!(budget.samples(true, false, 1024), 1);
        // A paused scene change resets pacing before another pass is requested.
        budget.reset();
        assert_eq!(budget.samples(false, false, 1024), 1);
    }

    /// The guides are transferred by the first pass of an epoch
    /// only; a reset (new geometry or camera) transfers them again.
    #[test]
    fn guides_are_copied_once_per_epoch_and_again_after_a_reset() {
        let mut budget = PassBudget::default();
        let mut accum = [Vec3::ZERO];
        let (mut depth, mut normal, mut facet) = ([1.0_f32], [Vec3::ZERO], [-1_i32]);
        let mut pass = |budget: &mut PassBudget, hit: f32| {
            let scratch = budget.begin(1);
            scratch.depth[0] = hit;
            budget.commit(
                &mut FrameOutputs {
                    accum: &mut accum,
                    depth: &mut depth,
                    normal: &mut normal,
                    facet_id: &mut facet,
                },
                1,
                Duration::from_millis(1),
            );
        };
        pass(&mut budget, 2.0);
        pass(&mut budget, 2.0);
        pass(&mut budget, 2.0);
        assert_eq!(budget.guide_copies(), 1);
        budget.reset();
        pass(&mut budget, 5.0);
        assert_eq!(budget.guide_copies(), 2);
        assert!(
            (depth[0] - 5.0).abs() < f32::EPSILON,
            "the new view's guide landed"
        );
    }

    /// Commits one radiance value with `lengths` values in the depth, normal and facet id
    /// buffers into a budget of one pixel.
    fn commit_with_lengths([depths, normals, facets]: [usize; 3]) {
        let mut budget = PassBudget::default();
        budget.begin(1);
        budget.commit(
            &mut FrameOutputs {
                accum: &mut [Vec3::ZERO],
                depth: &mut vec![0.0; depths],
                normal: &mut vec![Vec3::ZERO; normals],
                facet_id: &mut vec![-1; facets],
            },
            1,
            Duration::from_millis(1),
        );
    }

    #[test]
    #[should_panic(expected = "the guide buffers have the size of the pass")]
    fn buffers_of_another_size_are_refused_by_the_commit_depth() {
        commit_with_lengths([2, 1, 1]);
    }

    #[test]
    #[should_panic(expected = "the guide buffers have the size of the pass")]
    fn buffers_of_another_size_are_refused_by_the_commit_normal() {
        commit_with_lengths([1, 2, 1]);
    }

    #[test]
    #[should_panic(expected = "the guide buffers have the size of the pass")]
    fn buffers_of_another_size_are_refused_by_the_commit_facet() {
        commit_with_lengths([1, 1, 2]);
    }

    #[test]
    fn slow_pass_reduces_the_next_batch() {
        let mut budget = PassBudget::default();
        budget.begin(0);
        budget.commit(
            &mut FrameOutputs {
                accum: &mut [],
                depth: &mut [],
                normal: &mut [],
                facet_id: &mut [],
            },
            8,
            Duration::from_secs(2),
        );
        assert_eq!(budget.samples(false, false, 1024), 1);
        assert_eq!(budget.samples(false, true, 1024), 1);
    }

    #[test]
    fn cancelled_local_work_returns_its_sample_range_to_the_shared_epoch() {
        let epoch = LiveEpoch::new(1, 1, 8);
        let range = epoch.claim_local(3).unwrap();
        drop(PassClaim::new(Some(&epoch), range));
        assert_eq!(epoch.claim_local(3), Some(range));
        let next = epoch.claim_local(3).unwrap();
        let mut completed = PassClaim::new(Some(&epoch), next);
        completed.commit();
        drop(completed);
        assert_eq!(epoch.claim_local(8), SampleRange::new(6, 2));
    }
}
