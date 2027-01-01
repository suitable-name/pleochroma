//! Tests of `Registry::adopt`: which ids keep a built copy, and which are only passed through.

use std::{
    collections::{BTreeMap, VecDeque},
    sync::Arc,
};

use glam::DVec3;

use super::{Entry, HullShape, Registry, Scaled, SourceFrame};

/// A shape with nothing in it; `adopt` never looks inside.
fn empty_shape() -> Arc<HullShape> {
    Arc::new(HullShape {
        planes: Vec::new(),
        vertices: Vec::new(),
        mesh: None,
        outline_faces: None,
        source: SourceFrame::IDENTITY,
    })
}

fn empty_registry() -> Registry {
    Registry {
        derived: BTreeMap::new(),
        entries: BTreeMap::new(),
        recent: VecDeque::new(),
        recent_edited: VecDeque::new(),
    }
}

/// An id that is not a scaled copy or an edited mesh (a root, or an id that is
/// not registered) gets the fresh shape back and nothing is kept for it: no entry is made, the
/// root stays what it was and neither list of built copies grows. That is right: a root is held
/// for the session by its entry, and an unknown id has nothing to attach a copy to.
#[test]
fn adopt_hands_back_a_fresh_shape_for_a_root_or_unknown_id_and_keeps_nothing() {
    let mut registry = empty_registry();
    let root = empty_shape();
    registry.entries.insert(1, Entry::Root(Arc::clone(&root)));

    let fresh = empty_shape();
    let got = registry.adopt(1, Arc::clone(&fresh));
    assert!(
        Arc::ptr_eq(&got, &fresh),
        "a root id returns the fresh shape"
    );
    let got = registry.adopt(99, Arc::clone(&fresh));
    assert!(
        Arc::ptr_eq(&got, &fresh),
        "an unknown id returns the fresh shape"
    );

    assert_eq!(
        registry.entries.len(),
        1,
        "no entry was made for the unknown id"
    );
    assert!(
        matches!(registry.entries.get(&1), Some(Entry::Root(kept)) if Arc::ptr_eq(kept, &root)),
        "the root entry is unchanged"
    );
    assert!(registry.recent.is_empty() && registry.recent_edited.is_empty());
}

/// A scaled copy, unlike a root, shares one built copy: the second adopt
/// returns the copy the first one registered while it is alive.
#[test]
fn adopt_shares_the_built_copy_of_a_scaled_id() {
    let mut registry = empty_registry();
    let first = empty_shape();
    registry.entries.insert(
        7,
        Entry::Scaled(Scaled {
            root: 1,
            factor: 2.0,
            extents: DVec3::ONE,
            built: std::sync::Weak::new(),
        }),
    );
    let got = registry.adopt(7, Arc::clone(&first));
    assert!(
        Arc::ptr_eq(&got, &first),
        "nothing was held: the fresh shape is adopted"
    );
    let second = empty_shape();
    let got = registry.adopt(7, second);
    assert!(
        Arc::ptr_eq(&got, &first),
        "a live copy is shared, not replaced"
    );
}
