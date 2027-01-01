//! What an upgrade of the database creates for a version of an older release.

use super::*;

/// The pattern-presets store is created by every upgrade from a version before it existed,
/// and an upgrade from the custom-material version creates it before the later stores.
#[test]
fn the_pattern_presets_store_is_created_on_upgrade() {
    assert_eq!(
        stores_for_upgrade(4),
        vec![
            "pattern_presets",
            "rough_plans",
            "still_jobs",
            "still_scenes",
            "still_maps",
            "still_ids",
            "plan_heads"
        ],
        "the upgrade from the custom-material version creates the later stores"
    );
    for old_version in 0..5 {
        assert!(
            stores_for_upgrade(old_version).contains(&"pattern_presets"),
            "an upgrade from version {old_version} creates the store"
        );
    }
    assert_eq!(stores_for_upgrade(DB_VERSION).len(), 0);
    assert_eq!(stores_for_upgrade(0).first(), Some(&"designs"));
}

/// A database of the released version 6 gains the still queue's four stores and the later
/// ones, so no store of an existing user is recreated or dropped.
#[test]
fn the_still_queue_stores_are_created_on_upgrade() {
    assert_eq!(
        stores_for_upgrade(6),
        vec![
            "still_jobs",
            "still_scenes",
            "still_maps",
            "still_ids",
            "plan_heads"
        ]
    );
}

/// The released version 7 gains exactly the store of the plan heads.
#[test]
fn the_heads_store_is_created_on_upgrade() {
    assert_eq!(DB_VERSION, 8);
    assert_eq!(stores_for_upgrade(7), vec!["plan_heads"]);
    let all = stores_for_upgrade(0);
    assert_eq!(all.len(), 15);
    assert_eq!(all.first(), Some(&"designs"));
    assert_eq!(stores_for_upgrade(DB_VERSION).len(), 0);
}
