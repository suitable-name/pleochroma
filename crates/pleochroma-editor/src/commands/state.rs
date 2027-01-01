//! A plain snapshot of everything that decides whether a command can run right now.
//!
//! The palette never asks the window directly whether a command is available. A front end
//! captures one [`CommandState`] (a set of true-or-false [`Fact`]s) from its window, and the
//! rules in `rules` read only that. This keeps every rule a pure function that tests can
//! feed with a hand-built state, with no window and no GUI toolkit involved.

use crate::long_jobs::LongJob;
use std::collections::{BTreeMap, HashSet};

/// One group of controls the worked-example guide can lock.
///
/// Each front end reads the groups from its own guide's allow helpers, so a command that
/// needs a group is locked exactly when the controls of that group are.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum GuideGroup {
    /// New Design... (the command bar's File menu and Ctrl+N).
    NewDesign,
    /// Add Tier and the inspector's Tier tab.
    TierForm,
    /// The tier table's toolbar and each tier row's buttons.
    TierTable,
    /// The Design Settings panel.
    DesignSettings,
    /// Solve, F5 and the auto-solve budget.
    Solve,
    /// The inspector's Preform tab.
    PreformTab,
    /// Deep Solve, Optimize, Retarget, Baseline, Compare, Tilt Curves and Preferences.
    Advanced,
    /// The Design place's side panel tabs, the Cutting Instructions tab and the Files tab.
    ViewTabs,
    /// Load, Open, Save and every export.
    FileOps,
    /// Undo and Redo.
    History,
    /// Adding and editing concave tiers.
    ConcaveTier,
}

impl GuideGroup {
    /// Every group, in the guide's order.
    pub const ALL: [Self; 11] = [
        Self::NewDesign,
        Self::TierForm,
        Self::TierTable,
        Self::DesignSettings,
        Self::Solve,
        Self::PreformTab,
        Self::Advanced,
        Self::ViewTabs,
        Self::FileOps,
        Self::History,
        Self::ConcaveTier,
    ];
}

/// One true-or-false statement about the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Fact {
    /// The editor is available.
    Editor,
    /// A real design is open.
    Design,
    /// A tier is selected in the tier table.
    TierSelected,
    /// The selected tier is a flat one, not a concave tier.
    FlatTierSelected,
    /// There is an edit to undo.
    CanUndo,
    /// There is an edit to redo.
    CanRedo,
    /// A normal Solve is running.
    SolveRunning,
    /// Deep Solve is running.
    DeepSolveRunning,
    /// Optimize is running.
    OptimizeRunning,
    /// Deep Solve can start (it has printed proportions and a tier to repair).
    DeepSolveAvailable,
    /// Optimize can start (it has a free tier to move).
    OptimizeAvailable,
    /// A snapshot was taken this session.
    HasSnapshot,
    /// The design has been saved or exported at least once this session.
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
    /// The Simple interface is on (otherwise Advanced).
    SimpleInterface,
    /// The Design place is on screen.
    EditView,
    /// The picture shows the editor's design, not a library design or a render job's view.
    EditorDesignShown,
    /// The Cutting Instructions tab is on screen.
    CuttingTablePage,
    /// The Files & Downloads tab is on screen.
    FilesPage,
    /// The picture is in Diagram mode.
    DiagramView,
    /// A traced picture without the Solid layer is on screen. Only the desktop sets it; the
    /// browser never does.
    CleanPicture,
    /// The picture is on the Solid tab.
    SolidTab,
    /// A Baseline is held (Set as Baseline).
    BaselineSet,
    /// The guide leaves this group of controls usable (always true while it is closed).
    Allows(GuideGroup),
    /// The advanced controls are shown (the Advanced interface, or a guide step that needs them).
    AdvancedShown,
    /// The design library is open.
    LibraryOpen,
    /// A question is waiting for an answer.
    QuestionOpen,
    /// A dialog is open; its name is the explanation.
    DialogOpen,
    /// Cutting Mode has steps to show.
    CuttingReady,
    /// A worked lesson is being prepared.
    BuildBusy,
    /// A library batch runs, or waits with its summary, while its dialog is hidden.
    BatchHidden,
    /// The design has cutting instructions to copy.
    InstructionsReady,
    /// The library shown is a coordinator's, not the local one.
    LibraryIsRemote,
}

/// The facts that hold right now, and the long jobs that run.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CommandState {
    facts: HashSet<Fact>,
    explained: BTreeMap<Fact, String>,
    running: Vec<LongJob>,
}

impl CommandState {
    /// Whether `fact` holds.
    #[must_use]
    pub fn has(&self, fact: Fact) -> bool {
        self.facts.contains(&fact)
    }

    /// Records that `fact` holds when `on` is true, and that it does not otherwise.
    pub fn set(&mut self, fact: Fact, on: bool) {
        if on {
            self.facts.insert(fact);
        } else {
            self.facts.remove(&fact);
        }
    }

    /// Gives `fact` the sentence a failed check shows instead of its fixed one; an empty
    /// `text` removes it.
    pub fn explain(&mut self, fact: Fact, text: &str) {
        if text.is_empty() {
            self.explained.remove(&fact);
        } else {
            self.explained.insert(fact, text.to_owned());
        }
    }

    /// The sentence given to `fact` by [`Self::explain`].
    #[must_use]
    pub fn explanation(&self, fact: Fact) -> Option<&str> {
        self.explained.get(&fact).map(String::as_str)
    }

    /// The long jobs that run, in start order.
    #[must_use]
    pub fn running(&self) -> &[LongJob] {
        &self.running
    }

    /// Records the long jobs that run, in start order.
    pub fn set_running(&mut self, running: Vec<LongJob>) {
        self.running = running;
    }

    /// The same state with `running` as the long jobs that run.
    #[must_use]
    pub fn with_running(mut self, running: Vec<LongJob>) -> Self {
        self.set_running(running);
        self
    }

    /// The same state with `fact` switched on or off.
    #[must_use]
    pub fn with(mut self, fact: Fact, on: bool) -> Self {
        self.set(fact, on);
        self
    }

    /// The same state with every guide lock lifted, for a command the guide runs itself (Next
    /// on an unfinished step): the app acts for the learner, so the locks do not apply.
    #[must_use]
    pub fn without_guide_locks(mut self) -> Self {
        for group in GuideGroup::ALL {
            self.set(Fact::Allows(group), true);
        }
        self
    }
}

#[cfg(any(test, feature = "test-fixtures"))]
impl CommandState {
    /// A state in which every ordinary command is available: a design is open with a tier
    /// selected, nothing is running, the guide is closed and the Design place is showing the
    /// editor's design.
    /// "Running" facts are on so the cancel commands are available too, while the list of
    /// running jobs is empty, so that nothing is refused.
    #[must_use]
    pub fn ready() -> Self {
        let mut state = Self::default();
        for fact in [
            Fact::Editor,
            Fact::Design,
            Fact::TierSelected,
            Fact::FlatTierSelected,
            Fact::CanUndo,
            Fact::CanRedo,
            Fact::SolveRunning,
            Fact::DeepSolveRunning,
            Fact::OptimizeRunning,
            Fact::DeepSolveAvailable,
            Fact::OptimizeAvailable,
            Fact::HasSnapshot,
            Fact::HasLastSaved,
            Fact::LibrarySelected,
            Fact::HasJobs,
            Fact::JobViewShown,
            Fact::JobViewCanUpdate,
            Fact::CanQueueCheckSet,
            Fact::EditView,
            Fact::EditorDesignShown,
            Fact::SolidTab,
            Fact::BaselineSet,
            Fact::AdvancedShown,
            Fact::LibraryOpen,
            Fact::CuttingReady,
            Fact::BatchHidden,
            Fact::InstructionsReady,
        ] {
            state.set(fact, true);
        }
        for group in GuideGroup::ALL {
            state.set(Fact::Allows(group), true);
        }
        state
    }
}

#[cfg(test)]
mod tests;
