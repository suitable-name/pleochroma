//! What a test reads of the editor's own stores, and the one it can hold busy.

use pleochroma::geometry::meet_solver::SolvedTier;
use pleochroma_cut_core::Design;
use pleochroma_editor::{snapshot::DesignSnapshot, sweep::RowMetrics, trials::Trial};

use super::Page;
use crate::editor::{baseline, compare, trials};

impl Page {
    /// Runs `action` while the Trials list is in use, as it is while a callback of its own
    /// pumps the event loop: whatever asks to record a trial meanwhile is turned down.
    ///
    /// # Panics
    ///
    /// When the list is already in use.
    pub fn while_trials_busy<R>(&self, action: impl FnOnce() -> R) -> R {
        trials::with_store(|_| action()).expect("the Trials list is free")
    }

    /// The trials the list keeps, oldest first.
    #[must_use]
    pub fn kept_trials(&self) -> Vec<Trial> {
        trials::with_store(|store| store.book.list.iter().cloned().collect()).unwrap_or_default()
    }

    /// The design and masts the Solid view previews on the stone instead of the open one,
    /// when it does.
    #[must_use]
    pub fn previewed(&self) -> Option<(Design, Vec<SolvedTier>)> {
        crate::views::VIEWS.with(|cell| {
            cell.borrow()
                .candidate
                .as_ref()
                .map(|candidate| ((*candidate.design).clone(), candidate.masts.clone()))
        })
    }

    /// The held Baseline with the epoch that marks it.
    #[must_use]
    pub fn baseline(&self) -> Option<(u64, DesignSnapshot)> {
        baseline::current()
    }

    /// The key and figures the Baseline strip holds for the Baseline.
    #[must_use]
    pub fn baseline_figures(&self) -> Option<(String, Option<RowMetrics>)> {
        baseline::baseline_figures()
    }

    /// Whether each side of the open comparison has its figures, before first.
    #[must_use]
    pub fn compared_sides(&self) -> Option<[bool; 2]> {
        compare::with_session(|session| {
            [
                session.sides[0].figures.is_some(),
                session.sides[1].figures.is_some(),
            ]
        })
    }
}
