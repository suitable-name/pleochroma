//! `EditorState` unit tests: [`history`] (undo/redo, coalescing, dirty and epoch tracking through
//! the desktop's session wrapper).
//!
//! View-model, material and banner tests live in `pleochroma_editor::view_model`.

mod history;

use pleochroma_cut_core::{ObjectiveComponents, OptimizeOutcome};

/// An Optimize result of four evaluations that changes nothing, for tests of which design a
/// result describes.
pub(in crate::gui::editor) fn outcome_for_test() -> OptimizeOutcome {
    let components = ObjectiveComponents {
        windowing_pct: 10.0,
        extinction_pct: 10.0,
        tilt_brilliance_pct: 80.0,
    };
    OptimizeOutcome {
        provenance: None,
        before: components,
        before_score: 10.0,
        before_yield_loss_pct: 0.0,
        after: components,
        after_score: 10.0,
        after_yield_loss_pct: 0.0,
        evaluations: 4,
        changes: Vec::new(),
        cancelled: false,
        polish_evaluations: 0,
        polish_improvement: 0.0,
    }
}
