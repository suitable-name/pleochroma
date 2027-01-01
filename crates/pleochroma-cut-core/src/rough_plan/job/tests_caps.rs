//! The stone and design limits of a job with locked stones.

use std::collections::BTreeSet;

use super::{fits_assembled_caps, leftover_settings, reduced_design_slots};
use crate::rough_plan::PlanSettings;

#[test]
fn one_lock_exhausts_a_one_stone_cap_and_locked_designs_are_not_charged_twice() {
    let settings = PlanSettings {
        max_designs: 1,
        max_stones: 1,
        ..PlanSettings::default()
    };
    assert_eq!(leftover_settings(&settings, 1, 1), Ok(None));
    assert!(leftover_settings(&settings, 2, 1).is_err());
    let settings = PlanSettings {
        max_designs: 2,
        max_stones: 3,
        ..settings
    };
    let remaining = leftover_settings(&settings, 1, 1)
        .expect("valid")
        .expect("search room");
    assert_eq!(remaining.max_designs, 2);
    assert_eq!(remaining.max_stones, 2);
}

/// The locked designs count once, together with the layout's own, against the design limit;
/// kept stones count against the stone limit.
#[test]
fn the_assembled_caps_count_the_locked_designs_and_stones() {
    let locked = BTreeSet::from([1_i64]);
    let two_designs = PlanSettings {
        max_designs: 2,
        max_stones: 8,
        ..PlanSettings::default()
    };
    assert!(
        fits_assembled_caps([1, 2].into_iter(), &two_designs, 1, &locked),
        "{{A, B}} fits"
    );
    assert!(
        !fits_assembled_caps([2, 3].into_iter(), &two_designs, 1, &locked),
        "{{A, B, C}} is over"
    );
    assert!(
        fits_assembled_caps([1, 1].into_iter(), &two_designs, 1, &locked),
        "the locked design is not charged twice"
    );
    let two_stones = PlanSettings {
        max_designs: 4,
        max_stones: 2,
        ..PlanSettings::default()
    };
    assert!(
        fits_assembled_caps([2].into_iter(), &two_stones, 1, &locked),
        "one kept plus one planned"
    );
    assert!(
        !fits_assembled_caps([2, 3].into_iter(), &two_stones, 1, &locked),
        "a kept stone fills a slot"
    );
}

/// The reduced second search reserves a design slot for each locked design, and exists only
/// while a locked design leaves room.
#[test]
fn the_reduced_search_reserves_the_slots_of_the_locked_designs() {
    let settings = PlanSettings {
        max_designs: 3,
        max_stones: 8,
        ..PlanSettings::default()
    };
    assert_eq!(
        reduced_design_slots(&settings, &BTreeSet::from([1, 2])),
        Some(1)
    );
    assert_eq!(
        reduced_design_slots(&settings, &BTreeSet::from([1])),
        Some(2)
    );
    assert_eq!(
        reduced_design_slots(&settings, &BTreeSet::new()),
        None,
        "nothing locked: no second search"
    );
    assert_eq!(
        reduced_design_slots(&settings, &BTreeSet::from([1, 2, 3])),
        None,
        "no slot left"
    );
}
