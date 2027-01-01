//! What the two apps say when a comparison or one of its pictures fails.

use super::{CompareOrigin, Renderer};

impl Renderer {
    /// The name of this renderer on the switch over the pictures.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Solid => "Solid",
            Self::Traced => "Path-Traced",
            Self::Ray => "Ray-Traced",
        }
    }
}

/// How the solve of a comparison was lost.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SolveFailure {
    /// The solve stopped after an internal error.
    Stopped,
    /// The solve thread could not be started.
    NotStarted,
}

/// The status line after the drawing of `renderer`'s picture panicked.
#[must_use]
pub fn picture_stopped_text(renderer: Renderer) -> String {
    format!(
        "The {} picture stopped after an internal error. Change the view to try again.",
        renderer.label()
    )
}

/// The status line of a `renderer` picture that cannot be drawn for `reason`.
#[must_use]
pub fn picture_unavailable_text(renderer: Renderer, reason: &str) -> String {
    format!("The {} picture is unavailable: {reason}", renderer.label())
}

/// The status line of a comparison whose sides will never be solved, with the step that
/// `origin` offers to try again.
#[must_use]
pub fn comparison_failed_text(what: SolveFailure, origin: CompareOrigin) -> String {
    let lost = match what {
        SolveFailure::Stopped => "The comparison stopped after an internal error.",
        SolveFailure::NotStarted => "The comparison could not be started.",
    };
    let next = if origin == CompareOrigin::Retarget {
        "Change a setting to try again."
    } else {
        "Open the comparison again to retry."
    };
    format!("{lost} {next}")
}
