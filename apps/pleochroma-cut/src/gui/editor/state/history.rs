//! [`EditorState`]'s own entry points into the shared [`pleochroma_editor::EditorSession`]:
//! the edits that need the desktop's clock ([`coalesce_timestamp`]) or its signature.
//! Everything else (Undo, Redo, jumps, `apply_optimize_outcome`) is the session's own and is
//! reached through `Deref`.

use super::core::EditorState;
use pleochroma_cut_core::{Edit, EditError, TierId};
use pleochroma_editor::{
    EditorSession, NudgeOutcome, manipulate::DragHost, scratch::ScratchGroups,
};
use std::{
    sync::OnceLock,
    time::{Duration, Instant},
};

/// The monotonic timestamp [`pleochroma_editor::EditorSession::apply_coalescing`]
/// takes: time elapsed since a process-wide origin, fixed on the first call. Only
/// differences between successive values matter to `History`, so the origin itself
/// never does.
pub(in crate::gui::editor) fn coalesce_timestamp() -> Duration {
    static ORIGIN: OnceLock<Instant> = OnceLock::new();
    ORIGIN.get_or_init(Instant::now).elapsed()
}

/// The identity text of the flat tier `id` of the design of `epoch`: how the tier form and the
/// Tune view name a tier, also after the tier list moved.
#[must_use]
pub(in crate::gui::editor) fn flat_tier_identity(epoch: u64, id: TierId) -> String {
    format!("{epoch}:flat:{}", id.0)
}

impl EditorState {
    pub(in crate::gui::editor) fn tier_form_identity(&self, row: usize) -> String {
        let epoch = self.design_epoch.load(std::sync::atomic::Ordering::Relaxed);
        self.design.tier_id_at(row).map_or_else(
            || {
                row.checked_sub(self.design.tiers.len())
                    .and_then(|index| self.design.concave_tier_ids.get(index))
                    .map_or_else(String::new, |id| format!("{epoch}:concave:{}", id.0))
            },
            |id| flat_tier_identity(epoch, id),
        )
    }

    /// The table row of the flat tier whose [`Self::tier_form_identity`] is `identity`; `None`
    /// for an empty text, a concave tier or a tier that is gone.
    #[must_use]
    pub(in crate::gui::editor) fn row_of_tier_identity(&self, identity: &str) -> Option<usize> {
        if identity.is_empty() {
            return None;
        }
        (0..self.design.tiers.len()).find(|&row| self.tier_form_identity(row) == identity)
    }

    /// Applies `edit` through the session, which records it in the history. See this group's
    /// `mod.rs` doc comment.
    pub(in crate::gui::editor) fn apply(&mut self, edit: Edit) -> Result<(), EditError> {
        self.session.apply(edit).map(|_| ())
    }

    /// Like [`Self::apply`], but through
    /// [`pleochroma_cut_core::History::apply_coalescing`] instead -- what the
    /// angle-nudge keyboard/wheel handlers use so several nudges typed in quick
    /// succession (`key`, matched against the history's coalescing window) collapse
    /// into one undo step. See `angle_nudge_coalesce_key` for how the editor derives
    /// `key` from the nudge's target tier(s).
    ///
    /// Test-only: production nudges go through [`Self::nudge_angles`], which adds the
    /// zero-crossing clamp.
    ///
    /// # Errors
    ///
    /// Propagates [`pleochroma_cut_core::History::apply_coalescing`]'s error
    /// verbatim.
    #[cfg(test)]
    pub(in crate::gui::editor) fn apply_coalescing(
        &mut self,
        edit: Edit,
        key: u64,
    ) -> Result<(), EditError> {
        self.session
            .apply_coalescing(edit, key, coalesce_timestamp())
            .map(|_| ())
    }

    /// Nudges the angle every tier in `targets` SHOWS by `delta_deg` as one coalescing
    /// edit, each clamped to its own side of zero. The tier table prints a pavilion
    /// tier's angle without its minus sign, so a positive `delta_deg` makes the shown
    /// number bigger for a crown and a pavilion tier alike -- see
    /// [`pleochroma_editor::EditorSession::nudge_displayed_angles`].
    ///
    /// # Errors
    ///
    /// The session's error, verbatim.
    pub(in crate::gui::editor) fn nudge_angles(
        &mut self,
        targets: &[usize],
        delta_deg: f64,
    ) -> Result<Option<NudgeOutcome>, EditError> {
        self.session
            .nudge_displayed_angles(targets, delta_deg, coalesce_timestamp())
    }

    /// Compares `self.design`'s current settings/preform/yield-relevant fields
    /// against the scratch snapshot recorded the last time this ran, records a fresh
    /// snapshot, and returns which groups actually changed -- see
    /// [`pleochroma_editor::scratch::PushedScratch::record`]. Called once per editor
    /// refresh (`view::panel::refresh_editor_panel`, `push_stale_content`).
    pub(in crate::gui::editor) fn record_scratch_push(&self) -> ScratchGroups {
        self.last_pushed_scratch
            .borrow_mut()
            .record(
                &self.session.design,
                self.session.printed_proportions().as_ref(),
            )
    }
}

/// A handle drag edits the session; its revert and cancel undo through the session's undo.
impl DragHost for EditorState {
    fn session_mut(&mut self) -> &mut EditorSession {
        &mut self.session
    }
}
