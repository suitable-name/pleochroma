//! The library designs two lessons are recorded on, chosen on the data.
//!
//! The video target cannot run a test, so the choices stand here. The caller reads the library
//! and hands each entry over as a [`LessonDesign`].

pub mod adopt;
pub mod deep_solve;

use pleochroma::geometry::{meet_solver::MeetConstraint, stone_metrics::ExternalProportions};
use pleochroma_cut_core::Design;
use pleochroma_editor::adoption::{AdoptionBaseline, adoptable};

/// How many rows from the top of the library list are tried (about 30 ms each).
pub const MAX_ROWS: usize = 200;

/// A library design as the choices look at it.
#[derive(Clone, Debug)]
pub struct LessonDesign {
    /// The design a click on its library row opens.
    pub design: Design,
    /// The proportions its source printed, if it printed any.
    pub printed: Option<ExternalProportions>,
}

/// The row whose Adopt a lesson clicks: the first tier pinned to a depth whose row offers Adopt.
fn first_adopt_row(design: &Design) -> Option<usize> {
    adoptable(design)
        .into_iter()
        .zip(&design.tiers)
        .position(|(offered, tier)| {
            offered && matches!(tier.constraint, MeetConstraint::ScaleReference(_))
        })
}

/// What the toast after an Adopt says about the pinned depths.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Toast {
    /// A meet lands far off its pinned depth or has no exact solve, or the design does not
    /// solve: the app warns.
    Warning,
    /// A meet lands a little off its pinned depth: a plain notice that says so.
    Notice,
    /// Every adopted meet lands on its pinned depth.
    Quiet,
}

/// The toast after an Adopt that started from `baseline`, read from a solve of `design` (after
/// the edit) by the app's own kind decision (`AdoptionReport::is_notable`), with the sentence
/// the toast shows (`AdoptionReport::sentence`) and how many adopted tiers have no exact solve.
fn toast_after(baseline: &AdoptionBaseline, design: &Design) -> (Toast, String) {
    let solved = match design.solve() {
        Ok(solved) => solved,
        Err(error) => {
            return (
                Toast::Warning,
                format!("the design has no solve: {error:?}"),
            );
        }
    };
    match baseline.report(design, &solved) {
        Some(report) if report.is_notable() => (
            Toast::Warning,
            format!(
                "{} ({} without an exact solve)",
                report.sentence(),
                report.unsolved
            ),
        ),
        Some(report) if !report.off().is_empty() => (Toast::Notice, report.sentence()),
        _ => (Toast::Quiet, String::new()),
    }
}

/// The Standard Round Brilliant as its template builds it: every tier pinned, no imported meet.
#[cfg(test)]
fn plain_template() -> Design {
    let spec = &pleochroma_cut_core::templates::TEMPLATES[0];
    pleochroma_editor::session::EditorSession::from_template(
        spec.fresh_spec(pleochroma_cut_core::MaterialSelection::none()),
        1,
    )
    .design
}
