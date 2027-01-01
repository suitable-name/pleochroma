//! The Slice tool's part of the desktop manipulation session: where the line gesture and
//! the provisional session are held.

use pleochroma_editor::manipulate::ProvisionalSlice;

/// The Slice tool's part of the manipulation session.
pub(in super::super) struct SliceState {
    /// The line gesture in progress: where the press started (logical).
    pub(super) gesture: Option<(f32, f32)>,
    /// The provisional tier, if there is one. Set only through [`Self::begin`].
    pub(super) provisional: Option<ProvisionalSlice>,
    /// The revision the next session starts at: one past the last session's, so a frame of an
    /// ended session never carries a revision a later one holds.
    revision_floor: u32,
}

impl SliceState {
    /// No gesture, no session.
    pub(in super::super) const fn new() -> Self {
        Self {
            gesture: None,
            provisional: None,
            revision_floor: 0,
        }
    }

    /// Installs `session`, replacing any earlier one, at a revision no earlier session of this
    /// tool has held.
    pub(super) fn begin(&mut self, session: ProvisionalSlice) {
        let revision =
            ProvisionalSlice::next_revision(self.provisional.as_ref(), self.revision_floor);
        self.provisional = Some(session.with_revision(revision));
    }

    /// Takes the session out, remembering where its revisions ended.
    pub(super) const fn end(&mut self) -> Option<ProvisionalSlice> {
        let taken = self.provisional.take();
        if let Some(session) = &taken {
            self.revision_floor = session.successor_revision();
        }
        taken
    }
}
