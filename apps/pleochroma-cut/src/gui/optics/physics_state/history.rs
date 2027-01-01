//! Undo and redo for a recipe and the editor values it determines.

use super::{OpticsProposal, PhysicsState, SolveSummary, Target, host_prefill};
use pleochroma::optics::chromophore::{ChromophoreCatalogue, ColorRecipe};
use pleochroma_cut_core::material::RecipeHistory;
use std::collections::{BTreeSet, VecDeque};

/// The dialog's validated optics snapshot.
#[derive(Debug, Clone, PartialEq)]
pub(in crate::gui::optics) struct DraftOptics(DraftOpticsParts);

/// The form lists that travel in a snapshot.
#[derive(Debug, Clone, PartialEq)]
pub(in crate::gui::optics) struct DraftOpticsParts {
    pub values: Vec<f32>,
    pub choices: Vec<i32>,
    pub coefficients: Vec<String>,
    /// Simple values that the main curve (0) and per-axis curves (1) were left with.
    pub left_at: [Vec<f32>; 2],
}

impl DraftOptics {
    /// The numbers of the dialog's optics form.
    pub const VALUES: usize = 5;
    /// The choices of the dialog's optics form.
    pub const CHOICES: usize = 9;
    /// The coefficient texts of the dialog's optics form.
    pub const COEFFICIENTS: usize = 30;

    /// Validates the form lengths. Each curve comparison can independently be absent.
    #[must_use]
    pub fn new(
        values: Vec<f32>,
        choices: Vec<i32>,
        coefficients: Vec<String>,
        left_at: [Vec<f32>; 2],
    ) -> Option<Self> {
        (values.len() == Self::VALUES
            && choices.len() == Self::CHOICES
            && coefficients.len() == Self::COEFFICIENTS
            && matches!(left_at[0].len(), 0 | 2)
            && matches!(left_at[1].len(), 0 | 5))
            .then_some(Self(DraftOpticsParts {
                values,
                choices,
                coefficients,
                left_at,
            }))
    }

    /// The form lists, ready to restore to the dialog.
    #[must_use]
    pub fn into_parts(self) -> DraftOpticsParts {
        self.0
    }
}

#[derive(Debug)]
pub(super) struct Snapshot {
    pub(super) recipe: ColorRecipe,
    host: String,
    optics: Option<DraftOptics>,
    locked: BTreeSet<String>,
    target: Option<Target>,
    summary: Option<SolveSummary>,
    found: Vec<ColorRecipe>,
}

#[derive(Debug, Default)]
pub(super) struct History {
    undo: VecDeque<Snapshot>,
    redo: Vec<Snapshot>,
}

impl History {
    pub(super) fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub(super) const fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub(super) fn push(&mut self, snapshot: Snapshot) {
        if self.undo.len() == RecipeHistory::CAPACITY {
            self.undo.pop_front();
        }
        self.undo.push_back(snapshot);
        self.redo.clear();
    }
}

impl PhysicsState {
    pub(super) fn snapshot(&self) -> Option<Snapshot> {
        Some(Snapshot {
            recipe: self.recipe()?.clone(),
            host: self.host_id.clone(),
            optics: self.shown_optics.clone(),
            locked: self.locked.clone(),
            target: self.target,
            summary: self.summary,
            found: self.found.clone(),
        })
    }

    fn restore(&mut self, snapshot: Snapshot, catalogue: &ChromophoreCatalogue) {
        self.cancel_solves();
        self.host_id = snapshot.host;
        self.locked = snapshot.locked;
        self.target = snapshot.target;
        self.summary = snapshot.summary;
        self.found = snapshot.found;
        self.pending_prefill = None;
        if snapshot.optics.is_none()
            && let Some(host) = catalogue.host(&self.host_id)
        {
            self.propose(OpticsProposal::Host(host_prefill(
                host,
                Some(&snapshot.recipe),
            )));
        }
        self.pending_restore = snapshot.optics;
        self.mode.last_recipe = Some(snapshot.recipe);
    }

    /// Restore the recipe and optics before the last recipe edit.
    pub fn undo(&mut self, catalogue: &ChromophoreCatalogue) -> bool {
        self.release();
        let Some(current) = self.snapshot() else {
            return false;
        };
        let Some(previous) = self.history.undo.pop_back() else {
            return false;
        };
        self.history.redo.push(current);
        self.restore(previous, catalogue);
        true
    }

    /// Restore the recipe and optics from before the last undo.
    pub fn redo(&mut self, catalogue: &ChromophoreCatalogue) -> bool {
        self.release();
        let Some(current) = self.snapshot() else {
            return false;
        };
        let Some(next) = self.history.redo.pop() else {
            return false;
        };
        self.history.undo.push_back(current);
        self.restore(next, catalogue);
        true
    }

    pub(in crate::gui::optics) fn note_optics(&mut self, optics: DraftOptics) {
        self.shown_optics = Some(optics);
    }

    pub(in crate::gui::optics) const fn take_restore(&mut self) -> Option<DraftOptics> {
        self.pending_restore.take()
    }
}
