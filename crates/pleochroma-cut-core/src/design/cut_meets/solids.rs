//! The targets of the stone cut so far, held by the walk over that stone.
//!
//! # What is held
//!
//! The targets of a cutting position are a pure function of the walk's closing planes, its facet
//! planes (per tier, in order), its cutting order and its size, which the walk owns. A
//! [`Solids`] is one slot per cutting position of one walk, each filled on first use, so two
//! threads asking a walk for the same position build it once and a walk that never asks for a
//! position never builds it.
//!
//! There is no store beyond the walk (no process-wide or thread-wide table): a caller that makes
//! more than one call over one stone builds a [`super::StoneWalk`] once and asks it, and a walk
//! whose facets move (a snap) takes a new, empty [`Solids`], so it can never read a solid of a
//! stone it no longer is.

use super::Target;
use std::sync::{Arc, OnceLock};

/// The targets of one cutting position, shared by the calls of one walk.
pub(super) type Targets = Arc<[Target]>;

/// No targets.
pub(super) fn no_targets() -> Targets {
    Arc::from(Vec::<Target>::new())
}

/// The targets of one walk's stone, a slot per cutting position.
pub(super) struct Solids {
    /// The targets of each cutting position, empty until first asked for.
    slots: Vec<OnceLock<Targets>>,
}

impl Solids {
    /// Empty solids for a walk with `positions` cutting positions (one slot past the order
    /// too, as the walk asks for the position after its last tier).
    pub(super) fn new(positions: usize) -> Self {
        Self {
            slots: (0..=positions).map(|_| OnceLock::new()).collect(),
        }
    }

    /// The slot of the tier at `position` of the cutting order, `None` past the last one.
    pub(super) fn slot(&self, position: usize) -> Option<&OnceLock<Targets>> {
        self.slots.get(position)
    }
}
