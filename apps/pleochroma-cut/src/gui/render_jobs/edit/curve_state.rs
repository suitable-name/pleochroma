//! The tilt curves of the open edit dialog, and the sweep that measures them.

use super::video_curves::UNMEASURED;
use crate::gui::background::CancelOnDrop;
use pleochroma_render_jobs::job::MetricCurvesData;
use std::sync::{Arc, atomic::AtomicBool};

/// Which measurement of which dialog an answer belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Measurement {
    dialog: u64,
    request: u64,
}

/// A sweep that runs; dropping it stops the sweep.
struct Running {
    ticket: Measurement,
    /// Raised when this value is dropped.
    _stop: CancelOnDrop,
}

/// The tilt curves the open dialog measured: all four axes, for one material.
#[derive(Default)]
pub(super) struct CurveState {
    material: Option<i32>,
    sets: Option<Vec<MetricCurvesData>>,
    running: Option<Running>,
    failed: Option<String>,
    next: u64,
}

impl CurveState {
    /// Keeps everything for the same material and drops everything, the running sweep
    /// included, for another one.
    pub(super) fn follow(&mut self, material_index: i32) {
        if self.material.is_some_and(|held| held != material_index) {
            self.sets = None;
            self.running = None;
            self.failed = None;
        }
        self.material = Some(material_index);
    }

    /// Starts a measurement of dialog `dialog`; returns its ticket and the flag that stops it.
    pub(super) fn begin(&mut self, dialog: u64) -> (Measurement, Arc<AtomicBool>) {
        self.next += 1;
        let ticket = Measurement {
            dialog,
            request: self.next,
        };
        let stop = CancelOnDrop::new();
        let flag = stop.shared();
        self.running = Some(Running {
            ticket,
            _stop: stop,
        });
        (ticket, flag)
    }

    /// Whether a sweep runs.
    pub(super) const fn is_running(&self) -> bool {
        self.running.is_some()
    }

    /// The sentence of the measurement that failed, so it is not started again at once.
    pub(super) fn failed(&self) -> Option<&str> {
        self.failed.as_deref()
    }

    /// Takes the answer of measurement `ticket`; `false` when nothing waits for it.
    pub(super) fn accept(
        &mut self,
        ticket: Measurement,
        result: Result<Vec<MetricCurvesData>, String>,
    ) -> bool {
        if self
            .running
            .as_ref()
            .is_none_or(|running| running.ticket != ticket)
        {
            return false;
        }
        self.running = None;
        match result {
            Ok(sets) => self.sets = Some(sets),
            Err(sentence) => {
                // A measurement that never started already says so; no second heading.
                self.failed = Some(if sentence.starts_with(UNMEASURED) {
                    sentence
                } else {
                    format!("The tilt curves could not be measured: {sentence}")
                });
            }
        }
        true
    }

    /// The curve sets of `axes`, in the order asked; `None` while they are not all measured.
    pub(super) fn for_axes(&self, axes: &[u32]) -> Option<Vec<MetricCurvesData>> {
        let sets = self.sets.as_ref()?;
        axes.iter()
            .map(|&axis| {
                usize::try_from(axis)
                    .ok()
                    .and_then(|at| sets.get(at))
                    .cloned()
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::Ordering;

    fn four_sets() -> Vec<MetricCurvesData> {
        [0.0_f32, 0.1, 0.2, 0.3]
            .map(|value| MetricCurvesData {
                brilliance: vec![value; 181],
                windowing: vec![value; 181],
                extinction: vec![value; 181],
            })
            .to_vec()
    }

    fn started() -> (CurveState, Measurement) {
        let mut state = CurveState::default();
        state.follow(0);
        let ticket = state.begin(7).0;
        (state, ticket)
    }

    #[test]
    fn another_material_drops_the_curves_and_stops_the_sweep() {
        let mut state = CurveState::default();
        state.follow(0);
        let (old, stop) = state.begin(7);
        state.follow(0);
        assert!(!stop.load(Ordering::Relaxed));
        assert!(state.is_running());
        state.follow(1);
        assert!(stop.load(Ordering::Relaxed));
        assert!(!state.is_running());
        assert!(!state.accept(old, Ok(four_sets())));
        state.follow(0);
        assert_eq!(state.for_axes(&[0]), None);
        assert_eq!(state.failed(), None);
    }

    #[test]
    fn a_measurement_lands_once_and_a_failure_is_kept() {
        let (mut state, ticket) = started();
        assert!(state.accept(ticket, Ok(four_sets())));
        assert!(!state.accept(ticket, Ok(four_sets())));
        assert!(!state.is_running());
        let sets = four_sets();
        assert_eq!(
            state.for_axes(&[3, 1]),
            Some(vec![sets[3].clone(), sets[1].clone()])
        );
        assert_eq!(state.for_axes(&[]), Some(Vec::new()));
        assert_eq!(state.for_axes(&[4]), None);

        let (mut state, ticket) = started();
        assert!(state.accept(ticket, Err("no planes".to_string())));
        assert_eq!(
            state.failed(),
            Some("The tilt curves could not be measured: no planes")
        );

        let (mut state, ticket) = started();
        let headed = format!("{UNMEASURED}: x");
        assert!(state.accept(ticket, Err(headed.clone())));
        assert_eq!(state.failed(), Some(headed.as_str()));

        let (mut state, first) = started();
        let _second = state.begin(7);
        assert!(!state.accept(first, Ok(four_sets())));
        assert!(state.is_running());
    }

    #[test]
    fn closing_the_dialog_stops_the_measurement() {
        let mut state = CurveState::default();
        let (_, stop) = state.begin(7);
        drop(state);
        assert!(stop.load(Ordering::Relaxed));
    }
}
