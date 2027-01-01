//! The Color Pattern editor's own Undo and Redo: a stack of pattern snapshots.
//!
//! The material dialog has no undo, so this stack and Cancel are the only way back before Save.
//! A slider drag changes its value many times a second; consecutive changes of the same control
//! within [`COALESCE_MS`] of each other are one step. A button press, a template, a drag of a
//! handle (one step for the whole drag, see [`UndoStack::begin_group`]) is one step each.
//!
//! The stack reads no clock: every call takes the caller's time in milliseconds.

use super::order::LayerIds;
use pleochroma_cut_core::material::pattern::ColorPattern;

/// Changes of one control closer together than this many milliseconds are one undo step.
pub const COALESCE_MS: f64 = 700.0;

/// The most steps kept; the oldest is dropped beyond it.
const MAX_STEPS: usize = 100;

/// Which control made a change, so a run of changes of one control is one step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditKey {
    /// Parameter row `row` of zone `zone` (Advanced).
    Param { zone: usize, row: usize },
    /// The Size slider of zone `zone`.
    Size { zone: usize },
    /// The boundary softness slider.
    Softness,
    /// The Tilt and Turn sliders of the Custom axis.
    TiltTurn,
}

/// A pattern with the identities its layers had.
#[derive(Debug)]
pub struct Snapshot {
    /// The pattern.
    pub pattern: ColorPattern,
    /// The identities of its layers.
    pub layers: LayerIds,
}

/// Undo and Redo stacks of pattern snapshots.
#[derive(Debug, Default)]
pub struct UndoStack {
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
    last: Option<(EditKey, f64)>,
}

/// Whether a change at `now_ms` joins a run whose last change was at `last_ms`.
///
/// A clock that reads earlier than the last change counts as no time passed, as a saturating
/// duration does; a non-finite time never joins.
fn within_run(last_ms: f64, now_ms: f64) -> bool {
    if !now_ms.is_finite() || !last_ms.is_finite() {
        return false;
    }
    now_ms < last_ms || now_ms - last_ms <= COALESCE_MS
}

impl UndoStack {
    /// An empty history.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Records that `before` is about to be replaced. With a `key` equal to the previous change's
    /// and at most [`COALESCE_MS`] after it, no step is added (the first change of the run already
    /// holds the state to return to). Always clears Redo.
    pub fn record(&mut self, before: Snapshot, key: Option<EditKey>, now_ms: f64) {
        self.redo.clear();
        let joins_run = key.is_some_and(|key| {
            self.last
                .is_some_and(|(last, at)| last == key && within_run(at, now_ms))
        });
        self.last = key.map(|key| (key, now_ms));
        if joins_run {
            return;
        }
        self.undo.push(before);
        if self.undo.len() > MAX_STEPS {
            self.undo.remove(0);
        }
    }

    /// Starts a step that several changes make (a handle drag): `before` is stored once and
    /// the changes that follow add nothing.
    pub fn begin_group(&mut self, before: Snapshot, now_ms: f64) {
        self.record(before, None, now_ms);
    }

    /// Ends a run of coalescing changes, so the next change starts a new step.
    pub const fn break_run(&mut self) {
        self.last = None;
    }

    /// The state to go back to, with `current` moved to Redo; `None` when there is nothing to
    /// undo.
    #[must_use]
    pub fn undo(&mut self, current: Snapshot) -> Option<Snapshot> {
        let previous = self.undo.pop()?;
        self.redo.push(current);
        self.last = None;
        Some(previous)
    }

    /// The state to bring back, with `current` moved to Undo; `None` when there is nothing to
    /// redo.
    #[must_use]
    pub fn redo(&mut self, current: Snapshot) -> Option<Snapshot> {
        let next = self.redo.pop()?;
        self.undo.push(current);
        self.last = None;
        Some(next)
    }

    /// Whether there is a step to take back.
    #[must_use]
    pub const fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    /// Whether there is a step to bring back.
    #[must_use]
    pub const fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma_cut_core::material::pattern::{PatternAxis, TemplateId, template};

    fn snapshot(softness: f32) -> Snapshot {
        Snapshot {
            pattern: ColorPattern {
                softness,
                ..template(TemplateId::Watermelon, PatternAxis::TABLE_NORMAL)
            },
            layers: LayerIds::default(),
        }
    }

    #[test]
    fn undo_coalesces_by_the_callers_clock() {
        let key = Some(EditKey::Softness);
        let mut close = UndoStack::new();
        close.record(snapshot(0.0), key, 1_000.0);
        close.record(snapshot(0.1), key, 1_100.0);
        let back = close.undo(snapshot(0.2)).unwrap().pattern;
        assert!(
            (back.softness - 0.0).abs() < f32::EPSILON,
            "two changes 100 ms apart are one step"
        );
        assert!(!close.can_undo());

        let mut far = UndoStack::new();
        far.record(snapshot(0.0), key, 1_000.0);
        far.record(snapshot(0.1), key, 3_000.0);
        let latest = far.undo(snapshot(0.2)).unwrap();
        assert!(
            (latest.pattern.softness - 0.1).abs() < f32::EPSILON,
            "two changes 2000 ms apart are two steps"
        );
        let first = far.undo(latest).unwrap().pattern;
        assert!((first.softness - 0.0).abs() < f32::EPSILON);
        assert!(!far.can_undo());
    }

    #[test]
    fn a_non_finite_clock_never_joins_a_run() {
        for (last, now) in [
            (1_000.0, f64::NAN),
            (f64::NAN, 1_000.0),
            (1_000.0, f64::NEG_INFINITY),
            (f64::INFINITY, 1_000.0),
            (1_000.0, f64::INFINITY),
        ] {
            assert!(
                !within_run(last, now),
                "a non-finite clock reading ({last}, {now}) must not join a run"
            );
        }
        assert!(within_run(1_000.0, 1_100.0));
        assert!(
            within_run(1_100.0, 1_000.0),
            "an earlier clock reading counts as no gap"
        );
    }

    #[test]
    fn a_run_of_one_slider_is_one_step() {
        let mut stack = UndoStack::new();
        let start = 1_000.0;
        let key = Some(EditKey::Softness);
        stack.record(snapshot(0.0), key, start);
        stack.record(snapshot(0.1), key, start + 100.0);
        stack.record(snapshot(0.2), key, start + 200.0);
        let back = stack.undo(snapshot(0.3)).unwrap().pattern;
        assert!((back.softness - 0.0).abs() < f32::EPSILON);
        assert!(!stack.can_undo());
        assert!(stack.can_redo());
    }

    #[test]
    fn another_control_or_a_pause_starts_a_new_step() {
        let mut stack = UndoStack::new();
        let start = 1_000.0;
        stack.record(snapshot(0.0), Some(EditKey::Softness), start);
        stack.record(snapshot(0.1), Some(EditKey::TiltTurn), start + 50.0);
        stack.record(snapshot(0.2), Some(EditKey::TiltTurn), start + 5_000.0);
        let mut steps = 0;
        while stack.undo(snapshot(0.3)).is_some() {
            steps += 1;
        }
        assert_eq!(steps, 3);
    }

    #[test]
    fn a_change_without_a_key_is_its_own_step_and_clears_redo() {
        let mut stack = UndoStack::new();
        let now = 1_000.0;
        stack.record(snapshot(0.0), None, now);
        let undone = stack.undo(snapshot(0.1)).unwrap();
        assert!(stack.can_redo());
        stack.record(undone, None, now);
        assert!(!stack.can_redo());
        assert!(stack.can_undo());
    }

    #[test]
    fn redo_brings_back_what_undo_took() {
        let mut stack = UndoStack::new();
        stack.record(snapshot(0.0), None, 1_000.0);
        let back = stack.undo(snapshot(0.5)).unwrap();
        let forward = stack.redo(back).unwrap().pattern;
        assert!((forward.softness - 0.5).abs() < f32::EPSILON);
        assert!(stack.can_undo());
        assert!(!stack.can_redo());
    }

    #[test]
    fn the_history_is_bounded() {
        let mut stack = UndoStack::new();
        let now = 1_000.0;
        for _ in 0..(MAX_STEPS + 20) {
            stack.record(snapshot(0.0), None, now);
        }
        assert_eq!(stack.undo.len(), MAX_STEPS);
    }
}
