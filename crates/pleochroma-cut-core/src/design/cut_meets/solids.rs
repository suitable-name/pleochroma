//! The targets of the stone cut so far, kept by stone so that every walk over the same stone
//! builds each position's solid once.
//!
//! # What is kept
//!
//! The targets of a cutting position are a pure function of the walk's closing planes, its facet
//! planes (per tier, in order), its cutting order and its size. A [`StoneKey`] holds exactly those
//! numbers, as bits, and two keys are equal only when every number is: there is no hash that
//! could collide. A [`SharedSolids`] is the value behind a key: one slot per cutting position,
//! each filled on first use, so two threads asking for the same position build it once and a
//! walk that never asks for a position never builds it.
//!
//! # How many stones
//!
//! The store keeps the [`KEPT_STONES`] most recently used stones. A small number is enough: an
//! editor refresh, a Retarget and a cutting-sheet build each work on one stone, or two (the
//! design as it is and the one a snap or a re-anchor moves), and run one call after the other.
//! A stone that falls out of the store costs its solids again on the next walk, never a wrong
//! answer.
//!
//! # Locking
//!
//! The store sits behind a [`std::sync::Mutex`] that is held only to look a key up or insert it;
//! a poisoned lock is recovered, since the store holds no half-written state. A solid is built
//! outside the lock, inside the slot's [`OnceLock`].
//!
//! The crate's own tests keep one store per thread instead, so that a test that counts the solids
//! a call builds is not disturbed by another test running at the same time.

use super::Target;
use glam::DVec3;
use std::sync::{Arc, OnceLock};

/// How many stones the store keeps.
const KEPT_STONES: usize = 4;

/// The targets of one cutting position, shared by every walk over the stone.
pub(super) type Targets = Arc<[Target]>;

/// No targets.
pub(super) fn no_targets() -> Targets {
    Arc::from(Vec::<Target>::new())
}

/// One plane as the bits of its normal and its offset.
type PlaneBits = [u64; 4];

/// The bits of `plane`.
const fn plane_bits(plane: &(DVec3, f64)) -> PlaneBits {
    let (normal, offset) = *plane;
    [
        normal.x.to_bits(),
        normal.y.to_bits(),
        normal.z.to_bits(),
        offset.to_bits(),
    ]
}

/// Everything the targets of a stone depend on, compared for equality.
#[derive(PartialEq, Eq)]
struct StoneKey {
    /// The planes that close the stone cut so far.
    closing: Vec<PlaneBits>,
    /// Per tier, its facet planes.
    facets: Vec<Vec<PlaneBits>>,
    /// The flat tiers in cutting order.
    order: Vec<usize>,
    /// The bits of the finished stone's size.
    size: u64,
}

/// The targets of one stone, a slot per cutting position.
pub(super) struct SharedSolids {
    /// What the targets were built for.
    key: StoneKey,
    /// The targets of each cutting position, empty until first asked for.
    slots: Vec<OnceLock<Targets>>,
}

impl SharedSolids {
    /// The slot of the tier at `position` of the cutting order, `None` past the last one.
    pub(super) fn slot(&self, position: usize) -> Option<&OnceLock<Targets>> {
        self.slots.get(position)
    }
}

/// The most recently used stones, the oldest first.
struct Stones {
    /// The kept stones.
    recent: Vec<Arc<SharedSolids>>,
}

impl Stones {
    /// A store with no stone.
    const fn new() -> Self {
        Self { recent: Vec::new() }
    }

    /// The stone of `key` with `slots` slots: the kept one, or a new one that pushes out the
    /// least recently used stone when the store is full. Either way it is now the most recent.
    fn handle(&mut self, key: StoneKey, slots: usize) -> Arc<SharedSolids> {
        if let Some(at) = self.recent.iter().position(|stone| stone.key == key) {
            let kept = self.recent.remove(at);
            self.recent.push(Arc::clone(&kept));
            return kept;
        }
        let fresh = Arc::new(SharedSolids {
            key,
            slots: (0..slots).map(|_| OnceLock::new()).collect(),
        });
        if self.recent.len() >= KEPT_STONES {
            self.recent.remove(0);
        }
        self.recent.push(Arc::clone(&fresh));
        fresh
    }
}

/// The process-wide store.
#[cfg(not(test))]
static STONES: std::sync::Mutex<Stones> = std::sync::Mutex::new(Stones::new());

#[cfg(test)]
thread_local! {
    /// The store of this test thread.
    static STONES: std::cell::RefCell<Stones> = const { std::cell::RefCell::new(Stones::new()) };
}

/// Runs `work` on the store.
#[cfg(not(test))]
fn with_stones<R>(work: impl FnOnce(&mut Stones) -> R) -> R {
    let mut stones = STONES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    work(&mut stones)
}

/// Runs `work` on the store of this thread.
#[cfg(test)]
fn with_stones<R>(work: impl FnOnce(&mut Stones) -> R) -> R {
    STONES.with(|stones| work(&mut stones.borrow_mut()))
}

/// The shared solids of the stone with these `closing` planes, per-tier `facets`, cutting `order`
/// and `size`, with a slot for every position of the order and one past it.
pub(super) fn shared(
    closing: &[(DVec3, f64)],
    facets: &[Vec<(DVec3, f64)>],
    order: &[usize],
    size: f64,
) -> Arc<SharedSolids> {
    let key = StoneKey {
        closing: closing.iter().map(plane_bits).collect(),
        facets: facets
            .iter()
            .map(|tier| tier.iter().map(plane_bits).collect())
            .collect(),
        order: order.to_vec(),
        size: size.to_bits(),
    };
    with_stones(|stones| stones.handle(key, order.len() + 1))
}

/// Empties the store of this thread, so the next walk builds every solid again.
#[cfg(test)]
pub(in crate::design) fn clear_store() {
    with_stones(|stones| stones.recent.clear());
}
