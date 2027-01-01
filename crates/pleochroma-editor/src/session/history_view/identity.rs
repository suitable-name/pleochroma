//! Stable identities of the designs at a session's history positions.
//!
//! A [`HistoryDesignId`] names the design at one position independently of the position
//! number and of the step's words, so a caller can keep pictures or other work keyed by
//! it while the bounded history evicts steps. The identity is the document's token
//! together with the point of the design: the history's start before any eviction, the
//! last evicted step's revision for position 0 afterwards, or the revision of the step
//! that reached the design. Undoing and redoing keep a step's identity; a coalesced merge
//! and a new branch give the step a new revision, and an identity of a dropped step or of
//! another document is not found.
use super::{
    super::{EditorSession, saved::Point},
    HistorySnapshot, SharedSteps,
};
use std::{
    fmt,
    hash::{Hash, Hasher},
    sync::Arc,
};

/// Identifies the design at one position of one document's history, independent of the
/// position number and the step's words.
///
/// The identities of a session and of its [`HistorySnapshot`]s compare equal for the same
/// design of the same document, so work kept under a snapshot's identity stays valid in
/// the session while the step is held. Two documents that both number their first step
/// revision 0 never share an identity. A coalesced merge rewrites the newest step's
/// revision, and a new edit after undoing drops the undone steps and gives the new step a
/// new revision: neither an identity a merge replaced nor one of a dropped branch is found
/// again. Use [`EditorSession::history_identities`],
/// [`EditorSession::history_position_of`] or their [`HistorySnapshot`] counterparts to
/// turn between identities and positions.
#[derive(Clone)]
pub struct HistoryDesignId {
    document: Arc<()>,
    point: Point,
}

impl HistoryDesignId {
    /// Whether both identities belong to the same open document.
    #[must_use]
    pub fn same_document(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.document, &other.document)
    }

    /// The revision of the step whose state this design is, or `None` for the history's
    /// start before any step has been evicted.
    #[must_use]
    pub const fn revision(&self) -> Option<u64> {
        match self.point {
            Point::Start => None,
            Point::After(revision) => Some(revision),
        }
    }
}

impl PartialEq for HistoryDesignId {
    fn eq(&self, other: &Self) -> bool {
        self.point == other.point && self.same_document(other)
    }
}

impl Eq for HistoryDesignId {}

impl Hash for HistoryDesignId {
    fn hash<H: Hasher>(&self, state: &mut H) {
        Arc::as_ptr(&self.document).hash(state);
        self.point.hash(state);
    }
}

impl fmt::Debug for HistoryDesignId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HistoryDesignId")
            .field("document", &Arc::as_ptr(&self.document))
            .field("point", &self.point)
            .finish()
    }
}

pub(in crate::session) fn design_now(
    steps: &SharedSteps,
    document: &Arc<()>,
    base: Point,
) -> HistoryDesignId {
    HistoryDesignId {
        document: Arc::clone(document),
        point: steps.newest_done_revision().map_or(base, Point::After),
    }
}

impl EditorSession {
    /// Identifies the current design at its history position.
    #[must_use]
    pub fn current_design_id(&self) -> HistoryDesignId {
        design_now(&self.steps, self.saved.document(), self.saved.base())
    }
}

/// The identity of the design at `position`: the base at position 0 and the step's
/// revision after any held step. `None` when `position` is past the last step.
fn identity_at(
    steps: &SharedSteps,
    document: &Arc<()>,
    base: Point,
    position: usize,
) -> Option<HistoryDesignId> {
    let point = if position == 0 {
        base
    } else {
        Point::After(steps.revision_at(position)?)
    };
    Some(HistoryDesignId {
        document: Arc::clone(document),
        point,
    })
}

/// The identity of every position, oldest first.
fn identities(steps: &SharedSteps, document: &Arc<()>, base: Point) -> Vec<HistoryDesignId> {
    let total = steps.len_total();
    let mut ids = Vec::with_capacity(total + 1);
    ids.push(HistoryDesignId {
        document: Arc::clone(document),
        point: base,
    });
    for revision in steps.revisions() {
        ids.push(HistoryDesignId {
            document: Arc::clone(document),
            point: Point::After(revision),
        });
    }
    ids
}

/// The position of `identity` in this document's history, or `None` for another
/// document's identity or a design its steps no longer hold.
fn position_of(
    steps: &SharedSteps,
    document: &Arc<()>,
    base: Point,
    identity: &HistoryDesignId,
) -> Option<usize> {
    if !Arc::ptr_eq(document, &identity.document) {
        return None;
    }
    if identity.point == base {
        return Some(0);
    }
    match identity.point {
        Point::Start => None,
        Point::After(revision) => steps.position_of_revision(revision),
    }
}

impl EditorSession {
    /// The identity of the design at `position`, or `None` when `position` is past the last
    /// step. Position 0 is the history's start before any step has been evicted, and the
    /// state after the last evicted step once the bounded history has dropped one.
    #[must_use]
    pub fn history_identity_at(&self, position: usize) -> Option<HistoryDesignId> {
        identity_at(
            &self.steps,
            self.saved.document(),
            self.saved.base(),
            position,
        )
    }

    /// The identity of every position, oldest first: `identities()[position]` is the
    /// identity of the design [`Self::designs_along`] gives at `position`.
    #[must_use]
    pub fn history_identities(&self) -> Vec<HistoryDesignId> {
        identities(&self.steps, self.saved.document(), self.saved.base())
    }

    /// The position of the design with `identity` in this session's history, if `identity`
    /// belongs to this document and names a design the history still reaches: position 0,
    /// a done step or an undone (redo) step. An identity of another document or of one
    /// this session replaced, of a dropped branch or of a step a coalesced merge replaced
    /// has no position.
    #[must_use]
    pub fn history_position_of(&self, identity: &HistoryDesignId) -> Option<usize> {
        position_of(
            &self.steps,
            self.saved.document(),
            self.saved.base(),
            identity,
        )
    }
}

impl HistorySnapshot {
    /// The identity of the design at `position` in the snapshot's history, or `None` when
    /// `position` is past the last step.
    #[must_use]
    pub fn identity_at(&self, position: usize) -> Option<HistoryDesignId> {
        identity_at(&self.steps, &self.document, self.base, position)
    }

    /// The identity of every position of the snapshot's history, oldest first.
    #[must_use]
    pub fn identities(&self) -> Vec<HistoryDesignId> {
        identities(&self.steps, &self.document, self.base)
    }

    /// The position in the snapshot's history of the design with `identity`, if that
    /// history holds it: the snapshot keeps answering for the steps it was taken with,
    /// their revisions and its base, after the session has moved on.
    #[must_use]
    pub fn position_of(&self, identity: &HistoryDesignId) -> Option<usize> {
        position_of(&self.steps, &self.document, self.base, identity)
    }
}
