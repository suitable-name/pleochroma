//! The coordinator's own lane as a live setting.
//!
//! Whether this computer renders, with which engines and how many CPU threads can change while
//! the coordinator runs. [`OwnLaneSlot`] holds all three (and the GPU backend the engines use)
//! behind one lock, so a reader sees the lane as it was or as it is, never half changed, and the
//! read-modify-write of a change is one step ([`OwnLaneSlot::update`]).
//!
//! Every user reads the slot when it needs the lane: a job when it takes its lanes, the batch
//! router when it opens its own lane, a viewer connection when it is accepted. What a user has
//! already taken keeps running as it was; the change counts from the next assignment.

use super::OwnLaneSetup;
use crate::{blocks::lock::lock, cli::ComputeMode};
use pleochroma::renderer::gpu_backend::GpuBackend;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};

impl OwnLaneSetup {
    /// What a lane that is switched off holds until it is switched on: no GPU, automatic
    /// threads, both engines.
    #[must_use]
    pub fn idle() -> Self {
        Self {
            gpu: Arc::new(GpuBackend::disabled()),
            threads: 0,
            compute_mode: ComputeMode::Hybrid,
        }
    }

    /// Whether `other` makes a lane that traces exactly like this one.
    #[must_use]
    pub fn same_as(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.gpu, &other.gpu)
            && self.threads == other.threads
            && self.compute_mode == other.compute_mode
    }
}

/// The own lane at one moment.
#[derive(Clone)]
pub struct OwnLaneState {
    /// Whether this computer renders with its own lane.
    pub enabled: bool,
    /// The lane's engines and threads; kept while the lane is off, so it comes back as it was.
    pub setup: OwnLaneSetup,
    /// Counts the changes: a user that started something from an older state sees that it is
    /// out of date.
    pub generation: u64,
}

/// The own lane of a coordinator, changeable while it runs (see the module documentation).
pub struct OwnLaneSlot {
    /// The lane now. Held only for a copy or a store, never across a slow step.
    state: Mutex<OwnLaneState>,
    /// Serialises the changes: one at a time reads the lane, decides and stores.
    writer: Mutex<()>,
    /// Whether the lane can be switched on later although it is off now (the coordinator
    /// opens its machinery for it).
    switchable: AtomicBool,
}

impl OwnLaneSlot {
    /// A lane that is on with `own`, or off (with [`OwnLaneSetup::idle`]) without.
    #[must_use]
    pub fn new(own: Option<OwnLaneSetup>) -> Self {
        Self {
            state: Mutex::new(OwnLaneState {
                enabled: own.is_some(),
                setup: own.unwrap_or_else(OwnLaneSetup::idle),
                generation: 0,
            }),
            writer: Mutex::new(()),
            switchable: AtomicBool::new(false),
        }
    }

    /// Marks the lane as one that can be switched on later, and keeps `idle` as what it comes
    /// back as while it is off.
    pub fn make_switchable(&self, idle: OwnLaneSetup) {
        self.switchable.store(true, Ordering::Release);
        let mut state = lock(&self.state);
        if !state.enabled {
            state.setup = idle;
        }
    }

    /// Whether the lane can be switched on later although it is off now.
    #[must_use]
    pub fn is_switchable(&self) -> bool {
        self.switchable.load(Ordering::Acquire)
    }

    /// The lane now, switched on or off.
    #[must_use]
    pub fn state(&self) -> OwnLaneState {
        lock(&self.state).clone()
    }

    /// The lane while it is on.
    #[must_use]
    pub fn current(&self) -> Option<OwnLaneSetup> {
        let state = lock(&self.state);
        state.enabled.then(|| state.setup.clone())
    }

    /// Changes the lane: `decide` gets the lane as it is and answers what it becomes.
    ///
    /// The change is one read-modify-write: another `update` waits for this one, so two
    /// changes at once cannot lose each other's fields. `decide` may be slow (it can acquire a
    /// GPU); readers are not held up meanwhile, they see the old lane until the new one is
    /// stored. Returns whether the lane changed; an answer equal to the lane stores nothing and
    /// leaves the generation alone.
    pub fn update(&self, decide: impl FnOnce(&OwnLaneState) -> (bool, OwnLaneSetup)) -> bool {
        let _one_at_a_time = lock(&self.writer);
        let before = self.state();
        let (enabled, setup) = decide(&before);
        if enabled == before.enabled && setup.same_as(&before.setup) {
            return false;
        }
        let mut state = lock(&self.state);
        state.enabled = enabled;
        state.setup = setup;
        state.generation += 1;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup(threads: usize, compute_mode: ComputeMode) -> OwnLaneSetup {
        OwnLaneSetup {
            gpu: Arc::new(GpuBackend::disabled()),
            threads,
            compute_mode,
        }
    }

    /// A lane that starts off is off, keeps the setup it is given for later, and the
    /// facts of a lane that starts on are what it was given.
    #[test]
    fn a_lane_starts_as_it_was_given_and_an_off_lane_keeps_its_setup_for_later() {
        let on = OwnLaneSlot::new(Some(setup(3, ComputeMode::OnlyCpu)));
        assert!(on.state().enabled);
        assert_eq!(on.current().map(|own| own.threads), Some(3));

        let off = OwnLaneSlot::new(None);
        assert!(!off.state().enabled && off.current().is_none());
        assert!(!off.is_switchable());
        off.make_switchable(setup(5, ComputeMode::Hybrid));
        assert!(off.is_switchable());
        let state = off.state();
        assert_eq!(state.setup.threads, 5);
        assert_eq!(state.generation, 0, "marking it switchable is no change");
    }

    /// A change that leaves the lane as it was stores nothing; a real one counts.
    #[test]
    fn a_change_that_changes_nothing_keeps_the_generation() {
        let slot = OwnLaneSlot::new(Some(setup(2, ComputeMode::OnlyCpu)));
        let same = slot.update(|now| (now.enabled, now.setup.clone()));
        assert!(!same);
        assert_eq!(slot.state().generation, 0);
        assert!(slot.update(|now| (false, now.setup.clone())));
        assert_eq!(slot.state().generation, 1);
        assert!(slot.current().is_none(), "switched off");
        assert_eq!(
            slot.state().setup.threads,
            2,
            "the setup is kept while the lane is off"
        );
        assert!(slot.update(|now| (true, now.setup.clone())));
        assert_eq!(slot.current().map(|own| own.threads), Some(2));
    }

    /// The read-modify-write of a change holds the writer lock, so a
    /// second change waits for it; readers are not held up and see the lane as it was.
    #[test]
    fn a_change_holds_the_writer_lock_while_readers_still_read() {
        let slot = OwnLaneSlot::new(Some(setup(2, ComputeMode::OnlyCpu)));
        let changed = slot.update(|now| {
            assert!(
                slot.writer.try_lock().is_err(),
                "the lane is locked for writers while the change is decided"
            );
            assert_eq!(
                slot.current().map(|own| own.threads),
                Some(2),
                "a reader sees the lane as it was"
            );
            (
                now.enabled,
                OwnLaneSetup {
                    threads: 9,
                    ..now.setup.clone()
                },
            )
        });
        assert!(changed);
        assert_eq!(slot.current().map(|own| own.threads), Some(9));
        assert!(
            slot.writer.try_lock().is_ok(),
            "the writer lock is free again afterwards"
        );
    }
}
