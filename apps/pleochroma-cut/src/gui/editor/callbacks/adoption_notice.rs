//! The toast that follows an Adopt: how far each adopted tier's meet lands from the depth it
//! was pinned to (`pleochroma_editor::adoption`).
//!
//! An Adopt refreshes the editor without waiting for a solve, so the depths the meets land on
//! are not known when its callback returns. [`announce`] arms the notice, and the solve the
//! Adopt's own refresh runs delivers it through [`deliver_solved`] / [`deliver_unsolved`]: one
//! solve after an Adopt, not a second one for the displacement figures.
//! Only when no such solve is coming (Auto-Solve Off with a one-row
//! Adopt), or when the design changed again before it landed, does the notice ask for its own
//! ([`resolve_solve_at`]: the solve cached for that generation, else a background solve).

use crate::{
    MainWindow,
    gui::{
        editor::{
            auto_solve,
            native_io::{SolveFailure, resolve_solve_at},
        },
        messages::MessageKind,
        show_toast,
    },
};
use pleochroma::geometry::meet_solver::SolvedTier;
use pleochroma_cut_core::Design;
use pleochroma_editor::adoption::{AdoptionBaseline, AdoptionReport};
use std::sync::Arc;

/// An Adopt's notice waiting for the solve its refresh runs. One is armed at a time (see
/// [`announce`]); `auto_solve`'s runtime holds it until a completion delivers it.
pub(in crate::gui::editor) struct PendingAdoption {
    /// The design right after the edit.
    design: Design,
    /// Its generation, for the notice's own solve when no completion delivers it.
    generation: u64,
    /// The pinned depths from before the edit.
    baseline: AdoptionBaseline,
    adopted: Adopted,
}

#[cfg(test)]
impl PendingAdoption {
    /// A notice of an "Adopt All" of `count` tiers, on a design without tiers.
    #[must_use]
    pub(in crate::gui::editor) fn for_test(count: usize) -> Self {
        Self {
            design: Design::fresh(
                pleochroma_cut_core::PreformSpec::block(2.0, 1.0, 2.0),
                96,
                8,
                1.54,
            ),
            generation: 1,
            baseline: AdoptionBaseline::default(),
            adopted: Adopted::All(count),
        }
    }
}

/// What a finished solve does with an armed notice.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Completion {
    /// The solve is of the adopted design: its masts answer the notice, with no solve of its own.
    Report,
    /// The design changed again, so the solve describes another design: the notice asks for the
    /// solve of its own design.
    Resolve,
}

/// Whether the solve of `completed` answers a notice armed for `pending`.
fn completion_for(pending: &Design, completed: &Design) -> Completion {
    if pending.solves_like(completed) {
        Completion::Report
    } else {
        Completion::Resolve
    }
}

/// What was adopted, for the first words of the toast.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::gui::editor) enum Adopted {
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

/// Why the notice has no depths to compare.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NotCompared<'a> {
    /// The design has no solve; the text says why.
    NoSolve(&'a str),
    /// Other solves came first; it says nothing about the design.
    Displaced,
}

/// The reason to give for a solve that failed, or `None` to show nothing.
fn not_compared(failure: &SolveFailure) -> Option<NotCompared<'_>> {
    match failure {
        SolveFailure::Failed(message) => Some(NotCompared::NoSolve(message)),
        SolveFailure::Superseded => Some(NotCompared::Displaced),
        // The window that asked is closing: there is nobody to tell about depths.
        // A refused worker is worded by `untold_failure`.
        SolveFailure::WindowClosed | SolveFailure::NotStarted(_) => None,
    }
}

/// The message for a solve that could not start; `None` for every other failure.
fn untold_failure(failure: &SolveFailure) -> Option<(String, MessageKind)> {
    match failure {
        SolveFailure::NotStarted(sentence) => Some((sentence.clone(), MessageKind::Error)),
        SolveFailure::Failed(_) | SolveFailure::Superseded | SolveFailure::WindowClosed => None,
    }
}

/// The toast for an Adopt, with its kind: the lead, then what the solve says about the depths.
/// `outcome` is the report of the solve (`None`: nothing to compare), or why there are no
/// depths to compare. `None` when there is nothing to say.
fn toast(
    adopted: Adopted,
    outcome: Result<Option<&AdoptionReport>, NotCompared<'_>>,
) -> Option<(String, MessageKind)> {
    let lead = adopted.lead();
    let (rest, kind) = match outcome {
        Ok(Some(report)) => (
            report.sentence(),
            if report.is_notable() {
                MessageKind::Warning
            } else {
                MessageKind::Info
            },
        ),
        Ok(None) => (String::new(), MessageKind::Info),
        Err(NotCompared::NoSolve(why)) => (
            format!("The depths are not compared, because the design has no solve: {why}"),
            MessageKind::Warning,
        ),
        Err(NotCompared::Displaced) => (
            "The depths could not be compared this time, because other solves came first."
                .to_string(),
            MessageKind::Info,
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
/// Call it BEFORE the refresh that solves the adopted design, so that solve finds the notice
/// armed and delivers it ([`deliver_solved`]).
///
/// The toast describes that one edit: it is shown even when the design has changed again by
/// the time the solve lands.
pub(in crate::gui::editor) fn announce(
    ui: &MainWindow,
    design: Design,
    generation: u64,
    baseline: AdoptionBaseline,
    adopted: Adopted,
) {
    let pending = PendingAdoption {
        design,
        generation,
        baseline,
        adopted,
    };
    // A one-row Adopt is solved by the preview worker, whose frame pushes nothing while
    // Auto-Solve is Off and the design reads "Not solved": no solve is coming, so the notice asks
    // for its own.
    if adopted == Adopted::Tier && !auto_solve::preview_may_push_status(ui) {
        resolve_and_show(ui, pending);
        return;
    }
    // An earlier notice that never met its solve is not lost: it asks for its own now.
    if let Some(displaced) = auto_solve::arm_pending_adoption(pending) {
        resolve_and_show(ui, displaced);
    }
}

/// A solve of `completed` finished with `solved`: answers the armed notice, if there is one.
/// Called by every path that pushes a design's solved fields (the background solve's
/// completion, the solid-preview frame, the inline refresh).
pub(in crate::gui::editor) fn deliver_solved(
    ui: &MainWindow,
    completed: &Design,
    solved: &[SolvedTier],
) {
    deliver(ui, completed, Ok(solved));
}

/// [`deliver_solved`] for a design that does not solve: the notice says why nothing is compared.
pub(in crate::gui::editor) fn deliver_unsolved(ui: &MainWindow, completed: &Design, why: &str) {
    deliver(ui, completed, Err(why));
}

/// What a completion does with the armed notice: shows its toast, or hands the notice back
/// because the solve was of another design and the notice needs a solve of its own.
enum Settled {
    Toast(Option<(String, MessageKind)>),
    Resolve(Box<PendingAdoption>),
}

/// Settles `pending` against the completion of `completed` (`outcome`: its masts, or why it
/// has none). Only [`Settled::Resolve`] costs another solve: a completion of the adopted
/// design answers from its own masts.
fn settle(
    pending: PendingAdoption,
    completed: &Design,
    outcome: Result<&[SolvedTier], &str>,
) -> Settled {
    if completion_for(&pending.design, completed) == Completion::Resolve {
        return Settled::Resolve(Box::new(pending));
    }
    let shown = match outcome {
        Ok(solved) => {
            let report = pending.baseline.report(&pending.design, solved);
            toast(pending.adopted, Ok(report.as_ref()))
        }
        Err(why) => toast(pending.adopted, Err(NotCompared::NoSolve(why))),
    };
    Settled::Toast(shown)
}

fn deliver(ui: &MainWindow, completed: &Design, outcome: Result<&[SolvedTier], &str>) {
    let Some(pending) = auto_solve::take_pending_adoption() else {
        return;
    };
    match settle(pending, completed, outcome) {
        Settled::Resolve(pending) => resolve_and_show(ui, *pending),
        Settled::Toast(Some((text, kind))) => show_toast(ui, &text, kind),
        Settled::Toast(None) => {}
    }
}

/// The notice's own solve, used only when no completion delivers the notice. A solve that
/// fails is worded by [`not_compared`], one that could not start by [`untold_failure`].
fn resolve_and_show(ui: &MainWindow, pending: PendingAdoption) {
    let PendingAdoption {
        design,
        generation,
        baseline,
        adopted,
    } = pending;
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
                Err(failure) => not_compared(failure)
                    .and_then(|why| toast(adopted, Err(why)))
                    .or_else(|| untold_failure(failure)),
            };
            if let Some((text, kind)) = shown {
                show_toast(ui, &text, kind);
            }
        },
    );
}

#[cfg(test)]
mod tests {
    use super::{
        Adopted, Completion, MessageKind, NotCompared, SolveFailure, completion_for, not_compared,
        toast, untold_failure,
    };
    use pleochroma_cut_core::{Design, PreformSpec};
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
            Some((
                "P3's meet lands on its pinned depth.".to_string(),
                MessageKind::Info
            ))
        );
        let off = report(-0.04);
        assert_eq!(
            toast(Adopted::Tier, Ok(Some(&off))),
            Some((
                "P3's meet lands 0.20 mm deeper than its pinned depth.".to_string(),
                MessageKind::Warning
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
                MessageKind::Info
            ))
        );
        assert_eq!(
            toast(Adopted::Selection(3), Ok(None)),
            Some((
                "Adopted 3 imported meets from the selection.".to_string(),
                MessageKind::Info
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
                MessageKind::Info
            ))
        );
    }

    #[test]
    fn a_design_without_a_solve_says_why_nothing_is_compared() {
        use super::{PendingAdoption, Settled, settle};
        use pleochroma_editor::adoption::AdoptionBaseline;
        let why = "Add a scale anchor to the crown.";
        let expected = Some((
            "Adopted 2 imported meets. The depths are not compared, because the design has no \
             solve: Add a scale anchor to the crown."
                .to_string(),
            MessageKind::Warning,
        ));
        assert_eq!(
            toast(Adopted::All(2), Err(NotCompared::NoSolve(why))),
            expected
        );
        let design = Design::fresh(PreformSpec::block(2.0, 1.0, 2.0), 96, 8, 1.54);
        let pending = PendingAdoption {
            design: design.clone(),
            generation: 1,
            baseline: AdoptionBaseline::default(),
            adopted: Adopted::All(2),
        };
        let Settled::Toast(shown) = settle(pending, &design, Err(why)) else {
            panic!("the adopted design's own completion shows the toast");
        };
        assert_eq!(shown, expected);
    }

    #[test]
    fn a_displaced_solve_is_not_reported_as_a_design_without_a_solve() {
        let sentence =
            "The depths could not be compared this time, because other solves came first.";
        assert_eq!(
            toast(Adopted::All(2), Err(NotCompared::Displaced)),
            Some((
                format!("Adopted 2 imported meets. {sentence}"),
                MessageKind::Info
            ))
        );
        assert_eq!(
            toast(Adopted::Tier, Err(NotCompared::Displaced)),
            Some((sentence.to_string(), MessageKind::Info))
        );
    }

    #[test]
    fn each_failure_of_a_solve_has_its_reason_or_none() {
        assert_eq!(
            not_compared(&SolveFailure::Failed("m".into())),
            Some(NotCompared::NoSolve("m"))
        );
        assert_eq!(
            not_compared(&SolveFailure::Superseded),
            Some(NotCompared::Displaced)
        );
        assert_eq!(not_compared(&SolveFailure::WindowClosed), None);
        assert_eq!(not_compared(&SolveFailure::NotStarted("t".into())), None);
    }

    #[test]
    fn a_refused_solve_is_told_by_the_notice() {
        assert_eq!(
            untold_failure(&SolveFailure::NotStarted("x".into())),
            Some(("x".to_owned(), MessageKind::Error))
        );
        assert_eq!(untold_failure(&SolveFailure::WindowClosed), None);
        assert_eq!(untold_failure(&SolveFailure::Failed("y".into())), None);
        assert_eq!(untold_failure(&SolveFailure::Superseded), None);
    }

    #[test]
    fn one_row_with_nothing_to_compare_shows_nothing() {
        assert_eq!(toast(Adopted::Tier, Ok(None)), None);
    }

    /// An armed notice is handed to exactly one completion (so one solve
    /// follows an Adopt, not one for the refresh and one for the notice), and a second arming
    /// returns the notice it displaces instead of dropping it.
    #[test]
    fn an_armed_notice_goes_to_one_completion_and_a_displaced_one_is_returned() {
        use super::{PendingAdoption, auto_solve};
        let pending = PendingAdoption::for_test;
        assert!(auto_solve::arm_pending_adoption(pending(1)).is_none());
        let displaced = auto_solve::arm_pending_adoption(pending(2));
        assert!(
            matches!(displaced, Some(old) if old.adopted == Adopted::All(1)),
            "a second Adopt must hand back the notice it displaces"
        );
        assert!(
            auto_solve::take_pending_adoption().is_some(),
            "the first completion gets it"
        );
        assert!(
            auto_solve::take_pending_adoption().is_none(),
            "a second completion finds nothing: the notice is delivered once"
        );
    }

    /// After an Adopt exactly the one solve of the refresh runs. The
    /// completion of the adopted design settles the notice with a toast and asks for no solve;
    /// only a completion of an edited design hands the notice back for its own single solve, and
    /// the notice is gone once settled.
    #[test]
    fn an_adopt_costs_one_solve_unless_the_design_changed_before_it_landed() {
        use super::{PendingAdoption, Settled, auto_solve, settle};
        use pleochroma_editor::adoption::AdoptionBaseline;
        let adopted = Design::fresh(PreformSpec::block(2.0, 1.0, 2.0), 96, 8, 1.54);
        let pending = || PendingAdoption {
            design: adopted.clone(),
            generation: 1,
            baseline: AdoptionBaseline::default(),
            adopted: Adopted::All(2),
        };
        // The refresh's own solve answers the notice: no further solve is asked for.
        let mut extra_solves = 0;
        match settle(pending(), &adopted, Ok(&[])) {
            Settled::Toast(shown) => assert_eq!(
                shown,
                Some((
                    "Adopted 2 imported meets.".to_string(),
                    MessageKind::Info
                ))
            ),
            Settled::Resolve(_) => extra_solves += 1,
        }
        assert_eq!(
            extra_solves, 0,
            "one solve after an Adopt, none for the notice"
        );
        // A design edited before the solve landed: the notice asks for its own, once.
        let mut edited = adopted.clone();
        edited.preform = PreformSpec::block(3.0, 1.0, 2.0);
        match settle(pending(), &edited, Ok(&[])) {
            Settled::Resolve(_) => extra_solves += 1,
            Settled::Toast(_) => {}
        }
        assert_eq!(extra_solves, 1);
        // Armed once, delivered once: the second completion finds nothing.
        assert!(auto_solve::arm_pending_adoption(pending()).is_none());
        assert!(auto_solve::take_pending_adoption().is_some());
        assert!(auto_solve::take_pending_adoption().is_none());
    }

    /// The solve of the adopted design answers the notice with its own
    /// masts (no second solve), and the solve of a design edited since does not.
    #[test]
    fn only_the_solve_of_the_adopted_design_answers_the_notice() {
        let adopted = Design::fresh(PreformSpec::block(2.0, 1.0, 2.0), 96, 8, 1.54);
        assert_eq!(
            completion_for(&adopted, &adopted.clone()),
            Completion::Report
        );
        let mut edited = adopted.clone();
        edited.preform = PreformSpec::block(3.0, 1.0, 2.0);
        assert_eq!(completion_for(&adopted, &edited), Completion::Resolve);
    }
}
