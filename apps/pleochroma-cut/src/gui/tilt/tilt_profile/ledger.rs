//! Which sweep of the four axes is under way and which one is on screen, without a window.

use super::sweep_worker::is_current;
use crate::gui::tilt::extras::SweepExtras;
use pleochroma::optics::materials::GemMaterial;
use std::sync::{
    Arc, Mutex, MutexGuard, PoisonError,
    atomic::{AtomicU64, Ordering},
};

/// Cheap identity for "would recomputing the four full-axis sweeps produce a different
/// result": the stone and its resolved material. The lighting is the fixed tilt standard, so no
/// view setting is part of it (see the doc comment of the module above).
#[derive(Clone, PartialEq)]
pub(super) struct AxesCacheKey {
    /// The fully resolved material (by value), not its display name:
    /// `GemMaterial`'s field-by-field `PartialEq` makes an edit to a custom material's optics
    /// under the same name a cache-key change.
    pub(super) material: GemMaterial,
    pub(super) planes_hash: u64,
}

/// Which sweep is under way and which one is on screen.
#[derive(Default)]
pub(super) struct SweepLedger {
    /// The inputs of the sweep that waits or runs; `None` when none does.
    running: Option<AxesCacheKey>,
    landed: Option<LandedSweep>,
    /// The number of the newest launch or withdrawal, read by the running sweep.
    newest: Arc<AtomicU64>,
    /// The further curves the window's model holds.
    shown: Option<Arc<SweepExtras>>,
}

/// The sweep whose curves are on screen.
#[derive(Clone)]
pub(super) struct LandedSweep {
    /// What it was measured for.
    pub(super) key: AxesCacheKey,
    /// What it yielded besides the three curves; `None` when it had nothing further.
    pub(super) extras: Option<Arc<SweepExtras>>,
}

/// What a request for the curves of some inputs needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Wanted {
    /// The curves on screen describe the inputs.
    OnScreen,
    /// A sweep of the inputs waits or runs.
    Running,
    /// A sweep has to be launched under this number.
    Launch(u64),
}

/// The ledger behind its mutex; a poisoned one is read through.
pub(super) fn locked(ledger: &Mutex<SweepLedger>) -> MutexGuard<'_, SweepLedger> {
    ledger.lock().unwrap_or_else(PoisonError::into_inner)
}

impl SweepLedger {
    /// Decides what a request for `key` needs. With `again` it is always a new launch. A return
    /// to the inputs on screen abandons the sweep that is under way for others.
    pub(super) fn request(&mut self, key: &AxesCacheKey, again: bool) -> Wanted {
        if !again {
            if self.running.as_ref() == Some(key) {
                return Wanted::Running;
            }
            if self.describes(key) {
                if self.running.is_some() {
                    self.withdraw();
                }
                return Wanted::OnScreen;
            }
        }
        self.running = Some(key.clone());
        Wanted::Launch(self.raise())
    }

    /// Abandons the sweep that is under way; returns the new number.
    pub(super) fn withdraw(&mut self) -> u64 {
        self.running = None;
        self.raise()
    }

    /// Takes a finished sweep; `false` when `number` is not the newest, and then nothing is
    /// stored.
    pub(super) fn land(&mut self, number: u64, landed: LandedSweep) -> bool {
        if !self.is_newest(number) {
            return false;
        }
        self.running = None;
        self.landed = Some(landed);
        true
    }

    /// The sweep `number` could not run: it is not under way any more, and the landed one
    /// stays. `false` when `number` is not the newest, and then nothing changes.
    pub(super) fn fail(&mut self, number: u64) -> bool {
        let newest = self.is_newest(number);
        if newest {
            self.running = None;
        }
        newest
    }

    /// The sweep `number` ran and measured nothing: nothing is under way and nothing is on
    /// screen. `false` when `number` is not the newest, and then nothing changes.
    pub(super) fn unmeasured(&mut self, number: u64) -> bool {
        let newest = self.is_newest(number);
        if newest {
            self.running = None;
            self.landed = None;
        }
        newest
    }

    /// Notes that the window's model is to hold `wanted`; `false` when it holds that already.
    pub(super) fn show(&mut self, wanted: Option<Arc<SweepExtras>>) -> bool {
        let same = match (&self.shown, &wanted) {
            (None, None) => true,
            (Some(old), Some(new)) => Arc::ptr_eq(old, new),
            _ => false,
        };
        if !same {
            self.shown = wanted;
        }
        !same
    }

    pub(super) fn is_newest(&self, number: u64) -> bool {
        is_current(&self.newest, number)
    }

    /// The newest number, for the worker to watch.
    pub(super) fn newest(&self) -> Arc<AtomicU64> {
        Arc::clone(&self.newest)
    }

    /// Whether the sweep on screen was measured for `key`.
    pub(super) fn describes(&self, key: &AxesCacheKey) -> bool {
        self.landed.as_ref().is_some_and(|landed| landed.key == *key)
    }

    pub(super) const fn landed(&self) -> Option<&LandedSweep> {
        self.landed.as_ref()
    }

    fn raise(&self) -> u64 {
        self.newest.fetch_add(1, Ordering::SeqCst) + 1
    }
}

#[cfg(test)]
mod tests {
    use super::{LandedSweep, SweepLedger, Wanted};
    use crate::gui::tilt::{
        extras::SweepExtras,
        tilt_profile::{
            AxesCacheKey,
            bench::{axes, key},
        },
    };
    use std::sync::Arc;

    fn sweep_of(key: &AxesCacheKey) -> LandedSweep {
        LandedSweep {
            key: key.clone(),
            extras: None,
        }
    }

    /// A ledger in which the sweep of `key` has landed, under the number 1.
    fn landed_on(key: &AxesCacheKey) -> SweepLedger {
        let mut ledger = SweepLedger::default();
        assert_eq!(ledger.request(key, false), Wanted::Launch(1));
        assert!(ledger.land(1, sweep_of(key)));
        ledger
    }

    #[test]
    fn returning_to_the_curves_on_screen_launches_nothing() {
        let (a, b) = (key("Diamond", 42), key("Diamond", 43));
        let mut ledger = landed_on(&a);
        assert_eq!(ledger.request(&b, false), Wanted::Launch(2));
        assert_eq!(ledger.request(&a, false), Wanted::OnScreen);
        assert!(!ledger.is_newest(2), "the sweep of B is abandoned");
        assert_eq!(ledger.request(&b, false), Wanted::Launch(4));
    }

    #[test]
    fn the_same_inputs_launch_once_and_again_on_demand() {
        let a = key("Diamond", 42);
        let mut ledger = SweepLedger::default();
        assert_eq!(ledger.request(&a, false), Wanted::Launch(1));
        assert_eq!(ledger.request(&a, false), Wanted::Running);
        assert_eq!(ledger.request(&a, true), Wanted::Launch(2));
        assert!(ledger.land(2, sweep_of(&a)));
        assert_eq!(ledger.request(&a, false), Wanted::OnScreen);
        assert!(ledger.is_newest(2), "nothing ran, so nothing is withdrawn");
        assert_eq!(ledger.request(&a, true), Wanted::Launch(3));
        assert_eq!(ledger.request(&a, false), Wanted::Running);
    }

    #[test]
    fn only_the_newest_sweep_lands() {
        let (a, b) = (key("Diamond", 42), key("Diamond", 43));
        let fresh = SweepLedger::default();
        assert!(!fresh.describes(&a));
        assert!(fresh.landed().is_none());

        let mut ledger = SweepLedger::default();
        assert_eq!(ledger.request(&a, false), Wanted::Launch(1));
        assert_eq!(ledger.request(&b, false), Wanted::Launch(2));
        assert!(!ledger.land(1, sweep_of(&a)));
        assert!(!ledger.describes(&a));
        assert!(ledger.land(2, sweep_of(&b)));
        assert!(ledger.describes(&b));
        assert!(!ledger.describes(&a));
        assert!(ledger.landed().is_some_and(|landed| landed.key == b));
    }

    #[test]
    fn an_unmeasurable_input_abandons_the_launched_sweep() {
        let (a, b) = (key("Diamond", 42), key("Diamond", 43));
        let mut ledger = landed_on(&a);
        assert_eq!(ledger.request(&b, false), Wanted::Launch(2));
        assert_eq!(ledger.withdraw(), 3);
        assert!(!ledger.is_newest(2));
        assert_eq!(ledger.request(&b, false), Wanted::Launch(4));
        assert_eq!(ledger.request(&a, false), Wanted::OnScreen);

        let mut empty = SweepLedger::default();
        assert_eq!(empty.request(&a, false), Wanted::Launch(1));
        assert_eq!(empty.withdraw(), 2);
        assert_eq!(empty.request(&a, false), Wanted::Launch(3));
    }

    #[test]
    fn only_a_measured_sweep_is_on_screen() {
        let (a, b) = (key("Diamond", 42), key("Diamond", 43));
        let mut ledger = SweepLedger::default();
        assert_eq!(ledger.request(&a, false), Wanted::Launch(1));
        assert!(ledger.unmeasured(1));
        assert!(!ledger.describes(&a));
        assert_eq!(ledger.request(&a, false), Wanted::Launch(2));
        assert!(ledger.land(2, sweep_of(&a)));
        assert_eq!(ledger.request(&b, false), Wanted::Launch(3));
        assert!(!ledger.fail(2), "an older number");
        assert!(!ledger.unmeasured(2), "an older number");
        assert!(ledger.fail(3));
        assert!(ledger.describes(&a), "the older curves stay");
        assert_eq!(ledger.request(&a, false), Wanted::OnScreen);
        assert_eq!(ledger.request(&b, false), Wanted::Launch(4));
        assert!(ledger.unmeasured(4));
        assert!(!ledger.describes(&a));
    }

    #[test]
    fn the_same_extras_are_shown_once() {
        let extras = || Arc::new(SweepExtras::of(&axes(50.0, true)).expect("a whole sweep"));
        let (a, b) = (extras(), extras());
        assert_eq!(*a, *b);
        let mut ledger = SweepLedger::default();
        assert!(!ledger.show(None));
        assert!(ledger.show(Some(Arc::clone(&a))));
        assert!(!ledger.show(Some(a)));
        assert!(ledger.show(Some(Arc::clone(&b))));
        assert!(ledger.show(None));
        assert!(!ledger.show(None));
        assert!(ledger.show(Some(b)));
    }

    /// The key sees the geometry and the optics, not the name.
    #[test]
    fn another_stone_or_an_edited_material_is_another_sweep() {
        let a = key("Diamond", 42);
        let mut edited = a.clone();
        edited.material.birefringence_delta += 0.01;
        assert_eq!(edited.material.name, a.material.name);
        for (requested, wanted) in [
            (key("Diamond", 43), Wanted::Launch(2)),
            (edited, Wanted::Launch(2)),
            (a.clone(), Wanted::OnScreen),
        ] {
            assert_eq!(landed_on(&a).request(&requested, false), wanted);
        }
    }
}
