//! The toast that follows an Adopt: how far each adopted tier's meet lands from the depth it
//! was pinned to (`pleochroma_editor::adoption`).
//!
//! An Adopt refreshes the editor without waiting for a solve, so the depths the meets land on
//! are not known when its callback returns. [`announce`] asks for the solve of the design as it
//! is right after the edit ([`resolve_solve_at`]: the solve cached for that generation, else a
//! background solve) and shows the toast when it lands.

use crate::{
    MainWindow,
    gui::{editor::native_io::resolve_solve_at, show_toast},
};
use pleochroma_cut_core::Design;
use pleochroma_editor::adoption::{AdoptionBaseline, AdoptionReport};
use std::sync::Arc;

/// What was adopted, for the first words of the toast.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Adopted {
    /// One row's own Adopt.
    Tier,
    /// "Adopt All": this many imported meets.
    All(usize),
    /// "Adopt Sel.": this many imported meets of the selection.
    Selection(usize),
}

impl Adopted {
    /// The first sentence of the toast; empty for one row's Adopt, whose report names the tier.
    fn lead(self) -> String {
        let (count, from) = match self {
            Self::Tier => return String::new(),
            Self::All(count) => (count, ""),
            Self::Selection(count) => (count, " from the selection"),
        };
        let plural = if count == 1 { "" } else { "s" };
        format!("Adopted {count} imported meet{plural}{from}.")
    }
}

/// The toast for an Adopt, with its kind (`"info"` or `"warning"`): the lead, then what the
/// solve says about the depths. `outcome` is the report of the solve (`None`: nothing to
/// compare), or why the design has no solve. `None` when there is nothing to say.
fn toast(
    adopted: Adopted,
    outcome: Result<Option<&AdoptionReport>, &str>,
) -> Option<(String, &'static str)> {
    let lead = adopted.lead();
    let (rest, kind) = match outcome {
        Ok(Some(report)) => (
            report.sentence(),
            if report.is_notable() {
                "warning"
            } else {
                "info"
            },
        ),
        Ok(None) => (String::new(), "info"),
        Err(why) => (
            format!("The depths are not compared, because the design has no solve: {why}"),
            "warning",
        ),
    };
    let text = [lead, rest]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    (!text.is_empty()).then_some((text, kind))
}

/// Shows the toast for an Adopt once `design` (the design right after the edit, at
/// `generation`) is solved. `baseline` holds the pinned depths from before the edit.
///
/// The toast describes that one edit: it is shown even when the design has changed again by
/// the time the solve lands.
pub(super) fn announce(
    ui: &MainWindow,
    design: Design,
    generation: u64,
    baseline: AdoptionBaseline,
    adopted: Adopted,
) {
    resolve_solve_at(
        ui,
        Arc::new(design),
        generation,
        move |ui, design, result| {
            let shown = match &result {
                Ok(solved) => {
                    let report = baseline.report(&design, solved);
                    toast(adopted, Ok(report.as_ref()))
                }
                Err(failure) => toast(adopted, Err(&failure.to_string())),
            };
            if let Some((text, kind)) = shown {
                show_toast(ui, &text, kind);
            }
        },
    );
}

#[cfg(test)]
mod tests {
    use super::{Adopted, toast};
    use pleochroma_editor::adoption::{AdoptionReport, AdoptionShift};

    /// A report of one tier, `P3`, that landed `shift` design units from its pinned depth, on
    /// a stone of size 2 at 5 mm per unit.
    fn report(shift: f64) -> AdoptionReport {
        AdoptionReport {
            shifts: vec![AdoptionShift {
                tier: 0,
                label: "P3".to_string(),
                shift,
            }],
            unsolved: 0,
            unpinned: 0,
            kept: Vec::new(),
            size: 2.0,
            mm_per_unit: Some(5.0),
        }
    }

    #[test]
    fn one_row_shows_the_report_alone() {
        let on = report(0.0);
        assert_eq!(
            toast(Adopted::Tier, Ok(Some(&on))),
            Some(("P3's meet lands on its pinned depth.".to_string(), "info"))
        );
        let off = report(-0.04);
        assert_eq!(
            toast(Adopted::Tier, Ok(Some(&off))),
            Some((
                "P3's meet lands 0.20 mm deeper than its pinned depth.".to_string(),
                "warning"
            ))
        );
    }

    #[test]
    fn adopt_all_leads_with_the_count() {
        let on = report(0.0);
        assert_eq!(
            toast(Adopted::All(1), Ok(Some(&on))),
            Some((
                "Adopted 1 imported meet. P3's meet lands on its pinned depth.".to_string(),
                "info"
            ))
        );
        assert_eq!(
            toast(Adopted::Selection(3), Ok(None)),
            Some((
                "Adopted 3 imported meets from the selection.".to_string(),
                "info"
            ))
        );
    }

    #[test]
    fn the_tiers_that_stay_pinned_are_named_after_the_depths() {
        let mut kept = report(0.0);
        kept.kept = vec!["P1".to_string(), "G1".to_string()];
        assert_eq!(
            toast(Adopted::All(1), Ok(Some(&kept))),
            Some((
                "Adopted 1 imported meet. P3's meet lands on its pinned depth. P1 and G1 stay \
                 pinned, because every block needs one fixed depth."
                    .to_string(),
                "info"
            ))
        );
    }

    #[test]
    fn a_design_without_a_solve_says_why_nothing_is_compared() {
        assert_eq!(
            toast(Adopted::All(2), Err("Add a scale anchor to the crown.")),
            Some((
                "Adopted 2 imported meets. The depths are not compared, because the design has \
                 no solve: Add a scale anchor to the crown."
                    .to_string(),
                "warning"
            ))
        );
    }

    #[test]
    fn one_row_with_nothing_to_compare_shows_nothing() {
        assert_eq!(toast(Adopted::Tier, Ok(None)), None);
    }
}
