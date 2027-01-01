//! The two answers to a full GPU pass: the plain one and the one that lost light.
//!
//! The GPU Worker builds one of them and the page takes it apart again. Both ends are kept here,
//! outside the wasm-only code, so that native tests cover them.

use pleochroma::optics::raytracer::FrameSolveReport;

use super::FromWorker;

impl FromWorker {
    /// The answer to the full pass `(scene_id, pass_id, sample_offset, spp)`: with what was lost
    /// when a crystal boundary solve failed, else the plain result.
    #[must_use]
    pub fn full_pass(
        (scene_id, pass_id, sample_offset, spp): (u64, u64, u32, u32),
        sums: Vec<[f32; 3]>,
        elapsed_ms: f64,
        lost: &FrameSolveReport,
    ) -> Self {
        if lost.is_clean() {
            return Self::FullPassResult {
                scene_id,
                pass_id,
                sample_offset,
                spp,
                sums,
                elapsed_ms,
            };
        }
        Self::FullPassResultIncomplete {
            scene_id,
            pass_id,
            sample_offset,
            spp,
            sums,
            elapsed_ms,
            pixels_failed: u32::try_from(lost.pixel_count()).unwrap_or(u32::MAX),
            solves_failed: lost.solve_count(),
        }
    }

    /// An incomplete full pass as the plain result, with its `(pixels, solves)`; every other
    /// message unchanged, with `None`. The sums of an incomplete pass hold the valid
    /// contributions, so it is merged like any other.
    #[must_use]
    pub fn split_incomplete_pass(self) -> (Self, Option<(u32, u64)>) {
        let Self::FullPassResultIncomplete {
            scene_id,
            pass_id,
            sample_offset,
            spp,
            sums,
            elapsed_ms,
            pixels_failed,
            solves_failed,
        } = self
        else {
            return (self, None);
        };
        let plain = Self::FullPassResult {
            scene_id,
            pass_id,
            sample_offset,
            spp,
            sums,
            elapsed_ms,
        };
        (plain, Some((pixels_failed, solves_failed)))
    }
}

#[cfg(test)]
mod tests {
    use super::{FrameSolveReport, FromWorker};

    fn answer(lost: &FrameSolveReport) -> FromWorker {
        FromWorker::full_pass((9, 3, 17, 8), vec![[0.5, 1.0, 2.0]], 2.0, lost)
    }

    /// Fails when the GPU Worker sends a lossy pass as a complete one, or when the page loses
    /// the counts or the sums while taking it apart.
    #[test]
    fn a_lossy_pass_travels_with_its_counts_and_a_clean_one_without() {
        let clean = answer(&FrameSolveReport::default());
        assert!(matches!(clean, FromWorker::FullPassResult { .. }));
        assert_eq!(clean.clone().split_incomplete_pass(), (clean.clone(), None));

        let mut lost = FrameSolveReport::default();
        lost.add_counts(5, 2);
        let message = answer(&lost);
        assert!(matches!(
            message,
            FromWorker::FullPassResultIncomplete {
                pixels_failed: 2,
                solves_failed: 5,
                ..
            }
        ));
        assert_eq!(message.split_incomplete_pass(), (clean, Some((2, 5))));
    }
}
