//! The bar, the stage and the time left of one picture, read from its messages:
//! [`PictureTimeline`].

use crate::{bridge::export_thread::ExportProgress, gui::progress_eta::EtaEstimator};
use pleochroma_render_jobs::JobStage;
use std::time::{Duration, Instant};

/// What a display shows of one picture, kept over its messages.
#[derive(Debug, Clone, Default)]
pub struct PictureTimeline {
    fraction: f32,
    stage: Option<JobStage>,
    eta: EtaEstimator,
}

impl PictureTimeline {
    /// Takes one message of the picture, received at `now`.
    pub fn take(&mut self, now: Instant, message: &ExportProgress) {
        match message {
            // The build is no part of the bar or of the estimate.
            ExportProgress::Shadow { fraction } => {
                self.stage = (*fraction < 1.0).then_some(JobStage::StoneShadow {
                    fraction: *fraction,
                });
            }
            ExportProgress::Tracing(tick) => {
                self.stage = None;
                // No samples after the bar had moved: the picture starts again, at its own rate.
                if tick.samples_done == 0 && self.fraction > 0.0 {
                    self.eta.reset();
                }
                self.fraction = tick.fraction;
                self.eta.observe(now, f64::from(tick.fraction));
            }
            ExportProgress::Diagnostics { fraction } => {
                self.stage = Some(JobStage::Diagnostics);
                self.fraction = *fraction;
                self.eta.observe(now, f64::from(*fraction));
            }
            ExportProgress::Note(_) | ExportProgress::LostLight => {}
        }
    }

    /// The picture's bar, 0 to 1.
    #[must_use]
    pub const fn fraction(&self) -> f32 {
        self.fraction
    }

    /// What runs instead of the samples.
    #[must_use]
    pub const fn stage(&self) -> Option<JobStage> {
        self.stage
    }

    /// The time left; none during the shadow stage and while there is no estimate.
    #[must_use]
    pub fn time_left(&self, now: Instant) -> Option<Duration> {
        if matches!(self.stage, Some(JobStage::StoneShadow { .. })) {
            return None;
        }
        self.eta.eta(now)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bridge::export_thread::TracingTick;

    fn tick(fraction: f32, done: u32) -> ExportProgress {
        ExportProgress::Tracing(TracingTick {
            fraction,
            samples_done: done,
            samples_total: 100,
            preview: None,
        })
    }

    #[test]
    fn the_bar_and_the_time_left_ignore_the_shadow_build() {
        let base = Instant::now();
        let secs = |s: f32| base + Duration::from_secs_f32(s);
        let mut timeline = PictureTimeline::default();
        for i in 0..64_u8 {
            let at = secs(f32::from(i) * 0.625);
            let fraction = f32::from(i) / 64.0;
            timeline.take(at, &ExportProgress::Shadow { fraction });
            assert_eq!(timeline.fraction(), 0.0);
            assert_eq!(timeline.stage(), Some(JobStage::StoneShadow { fraction }));
            assert_eq!(timeline.time_left(at), None);
        }
        timeline.take(secs(40.0), &ExportProgress::Shadow { fraction: 1.0 });
        assert_eq!(timeline.stage(), None);
        assert_eq!(timeline.fraction(), 0.0);
        assert_eq!(timeline.time_left(secs(40.0)), None);
        for k in 1..=10_u8 {
            timeline.take(
                secs(40.0 + f32::from(k)),
                &tick(0.01 * f32::from(k), u32::from(k)),
            );
        }
        assert_eq!(timeline.stage(), None);
        assert!((timeline.fraction() - 0.1).abs() < 1e-6);
        let left = timeline.time_left(secs(50.0)).expect("an estimate");
        assert!((left.as_secs_f64() - 90.0).abs() < 1.0, "{left:?}");
    }

    #[test]
    fn a_restart_drops_the_old_rate_and_an_empty_first_tick_does_not() {
        let base = Instant::now();
        let secs = |s: f32| base + Duration::from_secs_f32(s);
        let mut timeline = PictureTimeline::default();
        for k in 0..=10_u8 {
            timeline.take(
                secs(f32::from(k)),
                &tick(0.05 * f32::from(k), u32::from(k) * 5),
            );
        }
        timeline.take(secs(20.0), &tick(0.0, 0));
        assert_eq!(timeline.fraction(), 0.0);
        assert_eq!(timeline.time_left(secs(20.0)), None);
        for k in 1..=6_u8 {
            timeline.take(
                secs(20.0 + f32::from(k)),
                &tick(0.02 * f32::from(k), u32::from(k)),
            );
        }
        let left = timeline.time_left(secs(26.0)).expect("an estimate");
        assert!((left.as_secs_f64() - 44.0).abs() < 0.5, "{left:?}");

        let mut timeline = PictureTimeline::default();
        timeline.take(secs(0.0), &tick(0.0, 0));
        timeline.take(secs(6.0), &tick(0.0, 0));
        timeline.take(secs(12.0), &tick(0.5, 5));
        let left = timeline.time_left(secs(12.0)).expect("an estimate");
        // The unchanged empty tick adds nothing: half the picture took 12 s.
        assert!((left.as_secs_f64() - 12.0).abs() < 0.5, "{left:?}");
    }

    #[test]
    fn a_note_after_the_picture_moves_nothing() {
        let t0 = Instant::now();
        let after = t0 + Duration::from_secs(10);
        let mut timeline = PictureTimeline::default();
        timeline.take(t0, &tick(0.5, 50));
        timeline.take(after, &tick(1.0, 100));
        let left = timeline.time_left(after);

        timeline.take(
            after,
            &ExportProgress::Note("The picture lost light.".to_owned()),
        );
        assert_eq!(timeline.fraction(), 1.0);
        assert_eq!(timeline.stage(), None);
        assert_eq!(timeline.time_left(after), left);
    }

    #[test]
    fn the_diagnostics_have_a_stage_and_a_bar_and_a_note_changes_nothing() {
        let base = Instant::now();
        let secs = |s: f32| base + Duration::from_secs_f32(s);
        let mut timeline = PictureTimeline::default();
        timeline.take(secs(0.0), &tick(0.0, 0));
        timeline.take(secs(6.0), &tick(0.3, 30));
        timeline.take(secs(10.0), &ExportProgress::Diagnostics { fraction: 0.5 });
        assert_eq!(timeline.stage(), Some(JobStage::Diagnostics));
        assert_eq!(timeline.fraction(), 0.5);
        let left = timeline.time_left(secs(10.0)).expect("an estimate");
        assert!((left.as_secs_f64() - 10.0).abs() < 0.5, "{left:?}");

        let before = timeline.clone();
        for message in [
            ExportProgress::Note("Slow.".to_owned()),
            ExportProgress::LostLight,
        ] {
            timeline.take(secs(11.0), &message);
            assert_eq!(timeline.fraction(), before.fraction());
            assert_eq!(timeline.stage(), before.stage());
            assert_eq!(timeline.time_left(secs(11.0)), before.time_left(secs(11.0)));
        }

        timeline.take(secs(12.0), &ExportProgress::Shadow { fraction: 0.5 });
        assert_eq!(
            timeline.stage(),
            Some(JobStage::StoneShadow { fraction: 0.5 })
        );
        assert_eq!(timeline.fraction(), 0.5);
        assert_eq!(timeline.time_left(secs(12.0)), None);

        timeline.take(secs(13.0), &tick(0.65, 65));
        assert_eq!(timeline.stage(), None);
    }
}
