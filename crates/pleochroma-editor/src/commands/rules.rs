//! The requirements a command can have, and the plain-English reason shown when one fails.
//!
//! A command lists its requirements as a short slice of [`Check`]s. The first one that
//! fails is the reason the palette shows under the command. Putting the guide's lock
//! first in every list means a guide-locked command always says "Locked by the guide",
//! whatever else is also missing.

use super::state::{CommandState, Fact, GuideGroup};
use crate::{
    long_jobs::{LongJob, blocking},
    snapshot::NO_BASELINE,
};
use std::borrow::Cow;

/// Why a command cannot run: a fixed sentence, or the one the editor worked out.
pub type Reason = Cow<'static, str>;

/// The reason shown for a command whose controls the worked-example guide has locked.
pub const LOCKED_BY_GUIDE: &str = "Locked by the guide";

/// The reason shown for what only the Advanced interface has a place for.
pub const NEEDS_ADVANCED: &str = "Switch to the Advanced interface first";

/// One requirement of a command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Check {
    /// The editor is available.
    Editor,
    /// A design is open.
    Design,
    /// A tier is selected.
    TierSelected,
    /// The selected tier is a flat one.
    FlatTierSelected,
    /// There is something to undo.
    CanUndo,
    /// There is something to redo.
    CanRedo,
    /// No running job stands in the way of starting this one.
    CanStart(LongJob),
    /// A normal Solve is running.
    SolveRunning,
    /// Deep Solve is running.
    DeepSolveRunning,
    /// Optimize is running.
    OptimizeRunning,
    /// Deep Solve has what it needs to start.
    DeepSolveAvailable,
    /// Optimize has a free tier to move.
    OptimizeAvailable,
    /// A snapshot exists.
    HasSnapshot,
    /// The design has been saved or exported this session.
    HasLastSaved,
    /// A design is selected in the library list.
    LibrarySelected,
    /// The render queue holds at least one job.
    HasJobs,
    /// The picture shows the view of a render job.
    JobViewShown,
    /// The job view on screen can update its job.
    JobViewCanUpdate,
    /// The material check set can be queued.
    CanQueueCheckSet,
    /// The picture shows the editor's design, not a library design or a render job's view.
    EditorDesignShown,
    /// The viewport is not in Diagram mode.
    NotDiagramView,
    /// The picture has the Solid layer: it is not a traced picture alone. Only the desktop
    /// sets the fact; the browser never does.
    NotCleanPicture,
    /// The picture is on the Solid tab.
    SolidTab,
    /// A Baseline is held.
    BaselineSet,
    /// The interface is in Advanced mode, so switching to Simple does something.
    AdvancedInterfaceOn,
    /// The interface is in Simple mode, so switching to Advanced does something.
    SimpleInterfaceOn,
    /// The guide leaves this group of controls usable.
    Guide(GuideGroup),
    /// The interface shows the advanced controls the command's target needs.
    AdvancedShown,
    /// The design library is open.
    LibraryOpen,
    /// No question is waiting for an answer.
    NoQuestion,
    /// No dialog is open.
    NoDialog,
    /// There is something to step through in Cutting Mode.
    CuttingReady,
    /// The side panel can be brought up: the view tabs are free, or its page is on screen.
    PanelReachable,
    /// No worked lesson is being prepared.
    BuildIdle,
    /// A library batch is hidden, so there is one to show.
    BatchHidden,
    /// The design has cutting instructions, so there is something to copy.
    InstructionsReady,
    /// The library shown is the local one, not a coordinator's.
    LibraryIsLocal,
}

impl Check {
    /// Whether the requirement holds in `state`; the error is the reason it does not.
    ///
    /// # Errors
    ///
    /// Returns a short plain-English reason when the requirement does not hold.
    pub fn verdict(self, state: &CommandState) -> Result<(), Reason> {
        let (holds, reason) = self.judge(state);
        if holds {
            Ok(())
        } else {
            Err(self.reason(state, reason))
        }
    }

    /// Whether the requirement holds, and the fixed sentence for when it does not.
    fn judge(self, state: &CommandState) -> (bool, &'static str) {
        match self {
            Self::Editor => (state.has(Fact::Editor), "The editor is not ready yet"),
            Self::Design => (state.has(Fact::Design), "Open or create a design first"),
            Self::TierSelected => (state.has(Fact::TierSelected), "Select a tier first"),
            Self::FlatTierSelected => (
                state.has(Fact::FlatTierSelected),
                "A concave tier cannot be split or merged",
            ),
            Self::CanUndo => (state.has(Fact::CanUndo), "Nothing to undo"),
            Self::CanRedo => (state.has(Fact::CanRedo), "Nothing to redo"),
            // The sentence is the running job's own, see `reason`.
            Self::CanStart(job) => (blocking(job, state.running()).is_none(), ""),
            Self::SolveRunning => (state.has(Fact::SolveRunning), "No solve is running"),
            Self::DeepSolveRunning => (
                state.has(Fact::DeepSolveRunning),
                "Deep Solve is not running",
            ),
            Self::OptimizeRunning => (state.has(Fact::OptimizeRunning), "Optimize is not running"),
            Self::DeepSolveAvailable => (
                state.has(Fact::DeepSolveAvailable),
                "Needs a library design with printed proportions",
            ),
            Self::OptimizeAvailable => (
                state.has(Fact::OptimizeAvailable),
                "Needs at least one free tier",
            ),
            Self::HasSnapshot => (state.has(Fact::HasSnapshot), "Set a Baseline first"),
            Self::HasLastSaved => (state.has(Fact::HasLastSaved), "Nothing has been saved yet"),
            Self::LibrarySelected => (
                state.has(Fact::LibrarySelected),
                "Select a design in the library first",
            ),
            Self::HasJobs => (state.has(Fact::HasJobs), "No render jobs yet"),
            Self::JobViewShown => (state.has(Fact::JobViewShown), "No job view is showing"),
            Self::JobViewCanUpdate => (
                state.has(Fact::JobViewCanUpdate),
                "The job cannot be updated from this view right now",
            ),
            Self::CanQueueCheckSet => (
                state.has(Fact::CanQueueCheckSet),
                "The material check set cannot be queued right now",
            ),
            Self::EditorDesignShown => (
                state.has(Fact::EditorDesignShown),
                "Go back to your own design first",
            ),
            Self::NotDiagramView => (
                !state.has(Fact::DiagramView),
                "Leave the Diagram view first",
            ),
            Self::NotCleanPicture => (
                !state.has(Fact::CleanPicture),
                "Select Solid in the view switch first",
            ),
            Self::SolidTab => (state.has(Fact::SolidTab), "Open the Solid tab first"),
            Self::BaselineSet => (state.has(Fact::BaselineSet), NO_BASELINE),
            Self::AdvancedInterfaceOn => (
                !state.has(Fact::SimpleInterface),
                "Already using the Simple interface",
            ),
            Self::SimpleInterfaceOn => (
                state.has(Fact::SimpleInterface),
                "Already using the Advanced interface",
            ),
            Self::Guide(group) => (state.has(Fact::Allows(group)), LOCKED_BY_GUIDE),
            Self::AdvancedShown => (
                state.has(Fact::AdvancedShown),
                NEEDS_ADVANCED,
            ),
            Self::LibraryOpen => (state.has(Fact::LibraryOpen), "The library is not open yet"),
            Self::NoQuestion => (
                !state.has(Fact::QuestionOpen),
                "Answer the open question first",
            ),
            Self::NoDialog => (!state.has(Fact::DialogOpen), "Close the open dialog first"),
            Self::CuttingReady => (state.has(Fact::CuttingReady), "There is nothing to cut yet"),
            Self::PanelReachable => (
                state.has(Fact::Allows(GuideGroup::ViewTabs)) || state.has(Fact::EditView),
                LOCKED_BY_GUIDE,
            ),
            Self::BuildIdle => (!state.has(Fact::BuildBusy), "A lesson is being prepared"),
            Self::BatchHidden => (state.has(Fact::BatchHidden), "No hidden library batch"),
            Self::InstructionsReady => (
                state.has(Fact::InstructionsReady),
                "Solve the design first",
            ),
            Self::LibraryIsLocal => (
                !state.has(Fact::LibraryIsRemote),
                "Switch to the local library first",
            ),
        }
    }

    /// The reason of a failed check: the editor's own sentence where `state` has one for
    /// this check, the name of the open dialog for [`Self::NoDialog`], the running job's for
    /// [`Self::CanStart`], else `fixed`.
    fn reason(self, state: &CommandState, fixed: &'static str) -> Reason {
        let explained = |fact| state.explanation(fact);
        let sentence = match self {
            Self::DeepSolveAvailable => explained(Fact::DeepSolveAvailable).map(str::to_owned),
            Self::OptimizeAvailable => explained(Fact::OptimizeAvailable).map(str::to_owned),
            Self::CuttingReady => explained(Fact::CuttingReady).map(str::to_owned),
            Self::NoDialog => {
                explained(Fact::DialogOpen).map(|name| format!("Close \"{name}\" first"))
            }
            Self::CanStart(job) => blocking(job, state.running()).map(LongJob::wait_reason),
            _ => None,
        };
        sentence.map_or(Cow::Borrowed(fixed), Cow::Owned)
    }
}

/// The first requirement in `checks` that fails in `state`, as its reason.
///
/// # Errors
///
/// Returns the reason of the first failing check.
pub fn first_failure(checks: &[Check], state: &CommandState) -> Result<(), Reason> {
    checks.iter().try_for_each(|check| check.verdict(state))
}

#[cfg(test)]
mod tests;
