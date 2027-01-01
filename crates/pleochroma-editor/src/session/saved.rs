//! Saved history identity is local to one document. The document token and base tracked
//! here also name each history position through [`crate::HistoryDesignId`].

use super::{EditorSession, history_view::SharedSteps};
use std::sync::Arc;

/// A captured history state for one asynchronous save.
///
/// Obtain this from [`EditorSession::save_point`] alongside the snapshot being
/// written. Consume it with [`EditorSession::mark_saved_at`] only if that write succeeds.
#[derive(Debug)]
pub struct SavePoint {
    document: Arc<()>,
    point: Point,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Point {
    Start,
    After(u64),
}

#[cfg_attr(test, derive(Clone, Debug, PartialEq, Eq))]
pub(super) struct SavedState {
    document: Arc<()>,
    saved: Option<Point>,
    oldest: Option<u64>,
    depth: usize,
    // Position zero is the design after the last step dropped by History.
    base: Point,
    // Every new revision is dirty. Only saves and replay need to look up
    // the current revision, so polling and ordinary edits need no entry list.
    clean: bool,
}

impl SavedState {
    #[cfg(test)]
    pub(super) fn document_identity(&self) -> *const () {
        Arc::as_ptr(&self.document)
    }

    /// The document token that every history position identity of this session carries.
    pub(super) const fn document(&self) -> &Arc<()> {
        &self.document
    }

    /// The design at position 0: the start, or the state after the last evicted step.
    pub(super) const fn base(&self) -> Point {
        self.base
    }

    pub(super) fn loaded(steps: &SharedSteps) -> Self {
        let mut state = Self {
            document: Arc::new(()),
            saved: None,
            base: Point::Start,
            oldest: None,
            depth: 0,
            clean: true,
        };
        state.saved = Some(state.observe_position(steps));
        state
    }

    // Save, load or replay can expose any position including the base. Remember
    // the oldest applied step, excluding redo entries that a branch will drop.
    fn observe_position(&mut self, steps: &SharedSteps) -> Point {
        self.depth = steps.position();
        let Some(oldest) = steps.oldest_done_revision() else {
            self.oldest = None;
            return self.base;
        };
        self.oldest = Some(oldest);
        steps.newest_done_revision().map_or(self.base, Point::After)
    }

    pub(super) fn edited(&mut self, steps: &SharedSteps) {
        let depth = steps.position();
        // An ordinary push above the first step cannot change the oldest
        // revision. At unchanged depth, compare revisions to distinguish a
        // merge from an eviction without depending on History's private cap.
        if (depth == 1 || depth == self.depth)
            && let Some(first) = steps.oldest_done_revision()
            && let Some(previous) = self.oldest.replace(first)
            && depth > 1
            && previous != first
        {
            self.base = Point::After(previous);
        }
        self.depth = depth;
        self.clean = false;
    }

    pub(super) fn replayed(&mut self, steps: &SharedSteps) {
        let reached = self.observe_position(steps);
        self.clean = self.saved == Some(reached);
    }
}

impl EditorSession {
    /// Whether this document has no saved state or is away from that state.
    /// Undo, redo and jumps can return to it, even after its step becomes the
    /// base of the bounded history. A new branch at the same depth is distinct.
    #[must_use]
    pub const fn is_dirty(&self) -> bool {
        !self.saved.clean
    }

    /// Records a successful synchronous save and ends the current nudge or
    /// drag run so undo can return to the saved design.
    pub fn mark_saved(&mut self) {
        self.end_coalesce_run();
        self.saved.saved = Some(self.saved.observe_position(&self.steps));
        self.saved.clean = true;
    }

    /// Captures the current state and ends coalescing. Take the design snapshot
    /// at the same time, before any further edits. On failure drop the token.
    /// Capturing alone leaves the previous successful save in force.
    #[must_use]
    pub fn save_point(&mut self) -> SavePoint {
        self.end_coalesce_run();
        SavePoint {
            document: Arc::clone(&self.saved.document),
            point: self.saved.observe_position(&self.steps),
        }
    }

    /// Records the snapshot actually persisted. A token from another document,
    /// including one this session replaced, has no effect. Any later nudge run
    /// continues uninterrupted. This operation never advances generation.
    pub fn mark_saved_at(&mut self, captured: SavePoint) {
        let SavePoint { document, point } = captured;
        if Arc::ptr_eq(&self.saved.document, &document) {
            self.saved.saved = Some(point);
            self.saved.clean = self.saved.observe_position(&self.steps) == point;
        }
    }

    /// Marks a restored autosave or user-created design unsaved until a save
    /// succeeds. This changes neither history nor the freshness of results.
    pub const fn mark_unsaved_without_edit(&mut self) {
        self.saved.saved = None;
        self.saved.clean = false;
    }

    /// Equivalent to [`Self::mark_unsaved_without_edit`].
    pub const fn mark_unsaved(&mut self) {
        self.mark_unsaved_without_edit();
    }

    /// Marks a newly built design as user-created. This mark survives
    /// [`Self::replace_with`]. Leave startup placeholders and file loads clean.
    #[must_use]
    pub const fn created_by_user(mut self) -> Self {
        self.mark_unsaved();
        self
    }
}
