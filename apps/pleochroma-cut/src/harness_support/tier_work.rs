//! Harness observations for the virtualized tier table.

use slint::{Model, ModelRc, ModelTracker};
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
};

/// Living instance tokens with their current stable tier identities.
pub type LiveRows = BTreeMap<i32, String>;

/// One transition at the Slint delegate boundary.
#[derive(Debug, PartialEq, Eq)]
pub enum Event {
    /// An instance with its initial identity.
    Mounted(i32, String),
    /// The same instance with its old and new identity.
    Rebound(i32, String, String),
    /// The last identity of the released instance.
    Dropped(i32, String),
}

#[derive(Default)]
struct State {
    next: i32,
    live: LiveRows,
    events: Vec<Event>,
}

/// Observer shared by the delegate factory, its rebind callback, and each model lease.
#[derive(Clone, Default)]
pub struct Probe(Rc<RefCell<State>>);

impl Probe {
    /// Allocates a lifetime token, including for a delegate whose identity has not bound yet.
    #[must_use]
    pub fn mount(&self, identity: &str) -> ModelRc<i32> {
        let mut state = self.0.borrow_mut();
        let token = state.next;
        state.next += 1;
        let identity = identity.to_owned();
        state.live.insert(token, identity.clone());
        state.events.push(Event::Mounted(token, identity));
        ModelRc::new(Lease { token, probe: self.clone() })
    }

    /// Notes when a live instance takes another stable identity.
    pub fn rebind(&self, token: i32, identity: &str) {
        let mut state = self.0.borrow_mut();
        let Some(old) = state.live.get_mut(&token) else {
            return;
        };
        if old != identity {
            let from = std::mem::replace(old, identity.to_owned());
            state.events.push(Event::Rebound(token, from, identity.to_owned()));
        }
    }

    /// The tokens that are still held by their delegates.
    #[must_use]
    pub fn live(&self) -> LiveRows {
        self.0.borrow().live.clone()
    }

    /// Drains the mount, reuse and destruction events so far.
    #[must_use]
    pub fn take_events(&self) -> Vec<Event> {
        std::mem::take(&mut self.0.borrow_mut().events)
    }
}

/// A model, rather than a number, so that the last Slint reference reports destruction.
struct Lease {
    token: i32,
    probe: Probe,
}

impl Model for Lease {
    type Data = i32;

    fn row_count(&self) -> usize {
        1
    }

    fn row_data(&self, row: usize) -> Option<i32> {
        (row == 0).then_some(self.token)
    }

    fn model_tracker(&self) -> &dyn ModelTracker {
        &()
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        let mut state = self.probe.0.borrow_mut();
        if let Some(identity) = state.live.remove(&self.token) {
            state.events.push(Event::Dropped(self.token, identity));
        }
    }
}

/// Compares live leases and actual mounts with the identities intersecting the viewport.
#[must_use]
pub fn delegate_faults(
    visible: &BTreeSet<String>,
    bound: usize,
    live: &LiveRows,
    events: &[Event],
    mounts_per_row: usize,
) -> Vec<&'static str> {
    let live_ids: BTreeSet<_> = live.values().cloned().collect();
    let mut mounts = BTreeMap::new();
    for event in events {
        if let Event::Mounted(_, identity) = event {
            *mounts.entry(identity).or_insert(0) += 1;
        }
    }
    [
        ("remounted", mounts.values().any(|&count| count > mounts_per_row)),
        ("retained", live.len() > bound || live_ids.len() != live.len()
            || !live_ids.is_subset(visible)),
        ("missing", visible.is_empty() || !visible.is_subset(&live_ids)),
    ]
    .into_iter()
    .filter_map(|(name, wrong)| wrong.then_some(name))
    .collect()
}

/// Invalidations and visible raster deliveries stamped with their design generations.
#[derive(Debug)]
pub struct RenderWork {
    /// Generations stamped on actual replan requests.
    pub invalidations: Vec<u64>,
    /// Generations stamped on the images accepted by the Solid viewport.
    pub images: Vec<u64>,
}

impl RenderWork {
    /// Reports generation mismatches against one edit or a quiet interval.
    #[must_use]
    pub fn faults(&self, generation: Option<u64>) -> Vec<&'static str> {
        [
            ("invalidations", self.invalidations.as_slice() != generation.as_slice()),
            ("images", self.images.as_slice() != generation.as_slice()),
        ]
        .into_iter()
        .filter_map(|(name, wrong)| wrong.then_some(name))
        .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::{Event, Model, Probe, RenderWork, delegate_faults};

    #[test]
    fn delegate_lease_distinguishes_reuse_from_a_remount() {
        let probe = Probe::default();
        let first = probe.mount("");
        let token = first.row_data(0).expect("a mounted delegate has a token");
        probe.rebind(token, "tier:two");
        let later = first.clone();
        drop(first);
        assert_eq!(probe.live().get(&token).map(String::as_str), Some("tier:two"));
        drop(later);
        assert!(probe.live().is_empty());
        let second = probe.mount("tier:two");
        assert_eq!(
            probe.take_events(),
            [
                Event::Mounted(token, String::new()),
                Event::Rebound(token, String::new(), "tier:two".into()),
                Event::Dropped(token, "tier:two".into()),
                Event::Mounted(token + 1, "tier:two".into()),
            ],
        );
        assert_eq!(second.row_data(0), Some(token + 1));
    }

    #[test]
    fn delegate_limits_distinguish_remounts_from_retention() {
        let visible = ["tier:one".into(), "tier:two".into()].into();
        let normal = [(1, "tier:one".into()), (2, "tier:two".into())].into();
        assert_eq!(
            delegate_faults(&visible, 3, &normal, &[], 1),
            [] as [&str; 0]
        );
        let events = [
            Event::Mounted(3, "tier:one".into()),
            Event::Mounted(4, "tier:one".into()),
        ];
        assert_eq!(delegate_faults(&visible, 3, &normal, &events, 1), ["remounted"]);
        let mut retained = normal;
        retained.insert(5, "tier:hundred".into());
        assert_eq!(delegate_faults(&visible, 3, &retained, &[], 1), ["retained"]);
    }

    #[test]
    fn one_invalidation_needs_one_matching_image() {
        for (images, expected) in [
            (vec![9], vec![]),
            (vec![8], vec!["images"]),
            (vec![9, 9], vec!["images"]),
            (vec![], vec!["images"]),
        ] {
            let work = RenderWork { invalidations: vec![9], images };
            assert_eq!(work.faults(Some(9)), expected);
        }
    }
}
