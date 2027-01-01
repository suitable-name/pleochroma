//! The messages of one Final stone-shadow build: [`ShadowSteps`].

use crate::bridge::export_thread::ExportProgress;

/// The messages of one Final shadow build: a start, at most one per percent, an end.
#[derive(Default)]
pub(super) struct ShadowSteps {
    last_percent: Option<u32>,
}

impl ShadowSteps {
    /// The message for the build's `fraction`, when it reaches a new whole percent.
    pub(super) fn step(&mut self, fraction: f32) -> Option<ExportProgress> {
        let fraction = if fraction.is_nan() {
            0.0
        } else {
            fraction.clamp(0.0, 1.0)
        };
        let percent = pleochroma::cast::f32_to_u32((fraction * 100.0).floor());
        if self.last_percent.is_some_and(|last| percent <= last) {
            return None;
        }
        self.last_percent = Some(percent);
        Some(ExportProgress::Shadow { fraction })
    }

    /// The end of the stage, when a step was sent and none reached 100 percent.
    pub(super) const fn finish(&mut self) -> Option<ExportProgress> {
        match self.last_percent {
            Some(last) if last < 100 => {
                self.last_percent = Some(100);
                Some(ExportProgress::Shadow { fraction: 1.0 })
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fraction_of(message: Option<ExportProgress>) -> Option<f32> {
        let ExportProgress::Shadow { fraction } = message? else {
            panic!("only shadow messages");
        };
        Some(fraction)
    }

    #[test]
    fn a_shadow_build_reports_each_percent_once() {
        let mut steps = ShadowSteps::default();
        let sent: Vec<f32> = (0..=3000_u16)
            .filter_map(|i| fraction_of(steps.step(f32::from(i) / 3000.0)))
            .collect();
        assert_eq!(sent.len(), 101);
        assert_eq!(sent[0], 0.0);
        assert_eq!(sent[100], 1.0);
        assert!(sent.windows(2).all(|pair| pair[0] < pair[1]));
        assert!(steps.finish().is_none());
    }

    #[test]
    fn a_build_gets_one_end_only_when_it_started_and_did_not_reach_the_end() {
        let mut steps = ShadowSteps::default();
        assert_eq!(fraction_of(steps.finish()), None);

        let mut steps = ShadowSteps::default();
        assert_eq!(fraction_of(steps.step(0.0)), Some(0.0));
        assert_eq!(fraction_of(steps.step(0.4)), Some(0.4));
        assert_eq!(fraction_of(steps.finish()), Some(1.0));
        assert_eq!(fraction_of(steps.finish()), None);
        assert_eq!(fraction_of(steps.step(0.9)), None);

        let mut steps = ShadowSteps::default();
        assert_eq!(fraction_of(steps.step(0.0)), Some(0.0));
        assert_eq!(fraction_of(steps.step(1.0)), Some(1.0));
        assert_eq!(fraction_of(steps.finish()), None);

        let mut steps = ShadowSteps::default();
        assert_eq!(fraction_of(steps.step(0.5)), Some(0.5));
        assert_eq!(fraction_of(steps.step(0.3)), None);
        assert_eq!(fraction_of(steps.step(0.5)), None);
        assert_eq!(fraction_of(steps.step(0.509)), None);
        assert_eq!(fraction_of(steps.step(0.515)), Some(0.515));
        assert_eq!(fraction_of(steps.step(7.0)), Some(1.0));

        let mut steps = ShadowSteps::default();
        assert_eq!(fraction_of(steps.step(f32::NAN)), Some(0.0));
        assert_eq!(fraction_of(steps.step(-1.0)), None);
    }
}
