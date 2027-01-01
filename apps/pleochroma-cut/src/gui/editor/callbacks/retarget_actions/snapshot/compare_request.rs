//! One press of Compare to Baseline: what it was asked for, which solved depths it still lacks,
//! and what happens next. Everything here works without a window.

use super::ComparedData;
use crate::{
    MainWindow,
    gui::{
        background::Asked,
        editor::{
            guide::{GuideCompare, track_guide_compare, tracks_guide_compare},
            native_io::SolveFailure,
        },
    },
};
use pleochroma::{geometry::meet_solver::SolvedTier, optics::materials::GemMaterial};
use pleochroma_cut_core::Design;
use pleochroma_editor::{
    EditorSession,
    session::{DesignWatch, HistoryDesignId},
    snapshot::DesignSnapshot,
};
use std::{borrow::Cow, rc::Rc, sync::Arc};

/// Told when the design changed before the comparison was ready.
pub(super) const DESIGN_MOVED_TEXT: &str =
    "The design changed before the comparison was ready. Choose Compare to Baseline again.";

/// Told when the Baseline changed before the comparison was ready.
pub(super) const BASELINE_REPLACED_TEXT: &str =
    "The Baseline changed before the comparison was ready. Choose Compare to Baseline again.";

/// Told when another solve took the place of the one the comparison waited for.
pub(super) const SUPERSEDED_TEXT: &str = "The comparison could not be worked out this time, \
     because another solve came first. Choose Compare to Baseline again.";

/// What a comparison was asked about, kept until its table is on screen.
pub(in crate::gui::editor) struct CompareQuestion {
    guide: Option<GuideCompare>,
    /// The press: a newer one makes this one unwanted.
    asked: Asked,
    /// The epoch of the Baseline.
    epoch: u64,
    /// The design the press was made on.
    design_id: HistoryDesignId,
    /// Reads the design that is open now.
    watch: DesignWatch,
    /// The label of the design at the press.
    pub(super) label: String,
    /// The label of the Baseline.
    pub(super) baseline_label: String,
}

impl CompareQuestion {
    /// A guide's comparison needs its step and the original question at each reply.
    pub(super) fn may_reply(&self, ui: &MainWindow, baseline_epoch: u64) -> bool {
        self.guide.is_none() || self.guide_is_waiting(ui, baseline_epoch)
    }

    /// The live run is still waiting for this exact design, Baseline and press.
    pub(in crate::gui::editor) fn guide_is_waiting(&self, ui: &MainWindow, epoch: u64) -> bool {
        self.guide.as_ref().is_some_and(|guide| guide.holds(ui))
            && tracks_guide_compare(self)
            && self.standing(epoch) == Standing::Wanted
    }

    /// Whether the question still stands while the Baseline is `baseline_epoch`: the press
    /// first, then the design, then the Baseline.
    #[must_use]
    pub(super) fn standing(&self, baseline_epoch: u64) -> Standing {
        if !self.asked.still_wanted() {
            Standing::NewerPress
        } else if self.watch.now() != self.design_id {
            Standing::DesignMoved
        } else if baseline_epoch != self.epoch {
            Standing::BaselineReplaced
        } else {
            Standing::Wanted
        }
    }
}

/// One press of Compare to Baseline, until its table is on screen.
pub(super) struct CompareRequest {
    question: Rc<CompareQuestion>,
    baseline: DesignSnapshot,
    design: Arc<Design>,
    baseline_masts: SideMasts,
    design_masts: SideMasts,
}

/// The solved depths of one side of a comparison.
pub(super) enum SideMasts {
    /// Not asked for yet.
    Unknown,
    /// Solved.
    Known(Vec<SolvedTier>),
    /// The design does not solve: the table has no depths for this side.
    NoSolve,
}

impl SideMasts {
    fn from_cached(masts: Option<Vec<SolvedTier>>) -> Self {
        masts.map_or(Self::Unknown, Self::Known)
    }

    fn into_known(self) -> Option<Vec<SolvedTier>> {
        match self {
            Self::Known(masts) => Some(masts),
            Self::Unknown | Self::NoSolve => None,
        }
    }
}

/// Whether a comparison is still wanted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Standing {
    /// The design and the Baseline of the press are still the ones asked for.
    Wanted,
    /// A newer press asked again.
    NewerPress,
    /// The design changed since the press.
    DesignMoved,
    /// The Baseline was replaced since the press.
    BaselineReplaced,
}

/// A side whose solved depths are missing.
pub(super) enum Missing {
    /// The Baseline's design.
    Baseline(Arc<Design>),
    /// The design at the press.
    Design(Arc<Design>),
}

/// The next move of a request.
pub(super) enum Step {
    /// A newer press took over.
    Drop,
    /// The question does not stand any more: tell why.
    Tell(&'static str),
    /// Solve this side.
    Solve(Missing),
    /// Everything is there: show the table.
    Show,
}

/// Why a request ends without a table.
pub(super) enum Ended {
    /// Tell the sentence.
    Say(Cow<'static, str>),
    /// Nothing to tell here.
    Silent,
}

impl CompareRequest {
    /// The request of one press: `baseline` and the design of `session` named `label`, with the
    /// design's masts when they are at hand. `epoch` is the Baseline's.
    pub(super) fn new(
        asked: Asked,
        epoch: u64,
        session: &EditorSession,
        label: String,
        baseline: DesignSnapshot,
        design_masts: Option<Vec<SolvedTier>>,
        guide: Option<GuideCompare>,
    ) -> Self {
        let question = Rc::new(CompareQuestion {
            guide,
            asked,
            epoch,
            design_id: session.current_design_id(),
            watch: session.design_watch(),
            label,
            baseline_label: baseline.label.clone(),
        });
        if question.guide.is_some() {
            track_guide_compare(&question);
        }
        let baseline_masts = SideMasts::from_cached(baseline.solved.clone());
        Self {
            question,
            design: Arc::new(session.design.clone()),
            baseline,
            baseline_masts,
            design_masts: SideMasts::from_cached(design_masts),
        }
    }

    /// A departed guide or displaced question cannot resume this request after a mast solve.
    pub(super) fn may_reply(&self, ui: &MainWindow, baseline_epoch: u64) -> bool {
        self.question.may_reply(ui, baseline_epoch)
    }

    /// The epoch of the Baseline this request compares with.
    #[must_use]
    pub(super) fn epoch(&self) -> u64 {
        self.question.epoch
    }

    /// The first side without masts, the Baseline before the design.
    #[must_use]
    pub(super) fn missing(&self) -> Option<Missing> {
        if matches!(self.baseline_masts, SideMasts::Unknown) {
            return Some(Missing::Baseline(Arc::new(self.baseline.design.clone())));
        }
        matches!(self.design_masts, SideMasts::Unknown)
            .then(|| Missing::Design(Arc::clone(&self.design)))
    }

    /// Files the answer of the solve of `side`. A solve that says nothing about the design ends
    /// the request.
    ///
    /// # Errors
    ///
    /// The request ends: what is to be told about it.
    pub(super) fn land(
        &mut self,
        side: &Missing,
        result: Result<Vec<SolvedTier>, SolveFailure>,
    ) -> Result<(), Ended> {
        let masts = match result {
            Ok(solved) => {
                if self.baseline.design.solves_like(&self.design) {
                    self.baseline_masts = SideMasts::Known(solved.clone());
                    self.design_masts = SideMasts::Known(solved);
                    return Ok(());
                }
                SideMasts::Known(solved)
            }
            Err(SolveFailure::Failed(_)) => SideMasts::NoSolve,
            Err(SolveFailure::Superseded) => {
                return Err(Ended::Say(Cow::Borrowed(SUPERSEDED_TEXT)));
            }
            Err(SolveFailure::NotStarted(sentence)) => {
                return Err(Ended::Say(Cow::Owned(sentence)));
            }
            Err(SolveFailure::WindowClosed) => return Err(Ended::Silent),
        };
        match side {
            Missing::Baseline(_) => self.baseline_masts = masts,
            Missing::Design(_) => self.design_masts = masts,
        }
        Ok(())
    }

    /// What to do next while the Baseline is `baseline_epoch`.
    #[must_use]
    pub(super) fn step(&self, baseline_epoch: u64) -> Step {
        match self.question.standing(baseline_epoch) {
            Standing::NewerPress => Step::Drop,
            Standing::DesignMoved => Step::Tell(DESIGN_MOVED_TEXT),
            Standing::BaselineReplaced => Step::Tell(BASELINE_REPLACED_TEXT),
            Standing::Wanted => self.missing().map_or(Step::Show, Step::Solve),
        }
    }

    /// The question, and the data the worker measures against `custom` materials.
    #[must_use]
    pub(super) fn into_parts(
        self,
        custom: Arc<Vec<GemMaterial>>,
    ) -> (Rc<CompareQuestion>, ComparedData) {
        let mut baseline = self.baseline;
        baseline.solved = self.baseline_masts.into_known();
        let data = ComparedData {
            baseline,
            design: self.design,
            design_masts: self.design_masts.into_known(),
            custom,
        };
        (self.question, data)
    }
}

#[cfg(test)]
mod tests {
    use super::{
        BASELINE_REPLACED_TEXT, CompareRequest, DESIGN_MOVED_TEXT, Ended, Missing, SUPERSEDED_TEXT,
        SideMasts, Standing, Step,
    };
    use crate::gui::{background::Question, editor::native_io::SolveFailure};
    use pleochroma::geometry::meet_solver::{SolveStrategy, SolvedTier};
    use pleochroma_cut_core::{
        ConstraintTier, Design, Edit, History, PreformSpec, ScheduleMeta,
    };
    use pleochroma_editor::{
        EditorSession,
        snapshot::{DesignSnapshot, SnapshotOrigin},
    };

    fn brilliant(pavilion_deg: f64) -> Design {
        let mut design = Design::new(
            PreformSpec::block(2.0, 1.0, 2.0),
            ScheduleMeta::standard_round_brilliant(),
            ConstraintTier::standard_round_brilliant(),
        );
        design.tiers[5].angle_deg = pavilion_deg;
        design.ensure_tier_ids();
        design
    }

    fn session() -> EditorSession {
        EditorSession::with_history(brilliant(-41.0), History::new())
    }

    fn masts(count: usize) -> Vec<SolvedTier> {
        (0..count)
            .map(|_| SolvedTier {
                mast: 1.0,
                strategy: SolveStrategy::DependencyOrder,
                detail: String::new(),
            })
            .collect()
    }

    fn held(design: Design, solved: Option<Vec<SolvedTier>>) -> DesignSnapshot {
        DesignSnapshot {
            design,
            solved,
            label: "Start".to_owned(),
            origin: SnapshotOrigin::Taken,
        }
    }

    /// A request against a Baseline that differs from the session's design.
    fn request(session: &EditorSession, question: &Question, epoch: u64) -> CompareRequest {
        CompareRequest::new(
            question.ask(),
            epoch,
            session,
            "Now".to_owned(),
            held(brilliant(-43.0), None),
            None,
            None,
        )
    }

    fn edit(session: &mut EditorSession) {
        session
            .apply(Edit::SetGirdleDiameterMm {
                girdle_diameter_mm: Some(6.0),
            })
            .expect("the edit applies");
    }

    #[test]
    fn a_comparison_request_knows_whether_it_is_still_wanted() {
        /// The changes made after the press.
        struct Change {
            press_again: bool,
            edit: bool,
            undo: bool,
            epoch: u64,
        }
        let change = |press_again, edit, undo, epoch| Change {
            press_again,
            edit,
            undo,
            epoch,
        };
        let table = [
            (change(false, false, false, 5), Standing::Wanted),
            (change(true, false, false, 5), Standing::NewerPress),
            (change(false, true, false, 5), Standing::DesignMoved),
            (change(false, true, true, 5), Standing::Wanted),
            (change(false, false, false, 6), Standing::BaselineReplaced),
            (change(false, true, false, 6), Standing::DesignMoved),
            (change(true, true, false, 6), Standing::NewerPress),
        ];
        for (row, (change, expected)) in table.into_iter().enumerate() {
            let question = Question::default();
            let mut session = session();
            let request = request(&session, &question, 5);
            if change.press_again {
                let _newer = question.ask();
            }
            if change.edit {
                edit(&mut session);
            }
            if change.undo {
                session.undo().expect("the edit is undone");
            }
            assert_eq!(
                request.question.standing(change.epoch),
                expected,
                "row {row}"
            );
        }
    }

    #[test]
    fn a_comparison_asks_for_each_missing_side_once() {
        let session = session();
        let tiers = session.design.tiers.len();
        let question = Question::default();

        let mut unlike = request(&session, &question, 5);
        let Step::Solve(side @ Missing::Baseline(_)) = unlike.step(5) else {
            panic!("the Baseline is solved first");
        };
        assert!(unlike.land(&side, Ok(masts(tiers))).is_ok());
        let Step::Solve(side @ Missing::Design(_)) = unlike.step(5) else {
            panic!("then the design");
        };
        assert!(unlike.land(&side, Ok(masts(tiers))).is_ok());
        assert!(matches!(unlike.step(5), Step::Show));

        let mut alike = CompareRequest::new(
            question.ask(),
            5,
            &session,
            "Now".to_owned(),
            held(session.design.clone(), None),
            None,
            None,
        );
        let Step::Solve(side @ Missing::Baseline(_)) = alike.step(5) else {
            panic!("the Baseline is solved first");
        };
        assert!(alike.land(&side, Ok(masts(tiers))).is_ok());
        assert!(matches!(alike.step(5), Step::Show));

        let known = CompareRequest::new(
            question.ask(),
            5,
            &session,
            "Now".to_owned(),
            held(brilliant(-43.0), Some(masts(tiers))),
            Some(masts(tiers)),
            None,
        );
        assert!(matches!(known.step(5), Step::Show));

        let mut without = CompareRequest::new(
            question.ask(),
            5,
            &session,
            "Now".to_owned(),
            held(brilliant(-43.0), None),
            Some(masts(tiers)),
            None,
        );
        without.baseline_masts = SideMasts::NoSolve;
        assert!(matches!(without.step(5), Step::Show));
    }

    #[test]
    fn a_comparison_that_does_not_stand_drops_or_tells() {
        let question = Question::default();
        let mut session = session();

        let replaced = request(&session, &question, 5);
        assert!(matches!(
            replaced.step(6),
            Step::Tell(text) if text == BASELINE_REPLACED_TEXT
        ));
        edit(&mut session);
        assert!(matches!(
            replaced.step(5),
            Step::Tell(text) if text == DESIGN_MOVED_TEXT
        ));
        let _newer = question.ask();
        assert!(matches!(replaced.step(5), Step::Drop));
    }

    #[test]
    fn a_failed_solve_ends_the_request_for_the_right_reason() {
        let session = session();
        let question = Question::default();
        let side = || Missing::Design(std::sync::Arc::new(session.design.clone()));
        let land = |failure| {
            let mut request = request(&session, &question, 5);
            let landed = request.land(&side(), Err(failure));
            (request, landed)
        };

        let (request_failed, landed) = land(SolveFailure::Failed("x".into()));
        assert!(landed.is_ok());
        assert!(matches!(request_failed.design_masts, SideMasts::NoSolve));
        assert!(matches!(
            land(SolveFailure::Superseded).1,
            Err(Ended::Say(text)) if text == SUPERSEDED_TEXT
        ));
        assert!(matches!(
            land(SolveFailure::WindowClosed).1,
            Err(Ended::Silent)
        ));
        assert!(matches!(
            land(SolveFailure::NotStarted("y".into())).1,
            Err(Ended::Say(text)) if text == "y"
        ));
    }
}
