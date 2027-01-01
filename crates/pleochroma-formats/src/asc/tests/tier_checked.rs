//! The checked setters of `AscTier`: `name` and `index_names` hold one fact, so no setter may
//! leave them in disagreement.

use super::super::{AscSchedule, AscTier, AscTierError, parse_asc, to_asc_string};

fn two_names() -> AscTier {
    AscTier::new(41.0, 0.5, "C1/C2", vec![0.0, 24.0, 48.0])
}

/// `index_names` that do not fold into `name` are refused and the tier is unchanged.
#[test]
fn index_names_that_do_not_fold_into_the_name_are_refused() {
    let mut tier = two_names();
    let before = tier.clone();
    assert_eq!(
        tier.set_index_names(vec![(0, "C1".to_string()), (1, "X9".to_string())]),
        Err(AscTierError::NamesDoNotFoldIntoName)
    );
    assert_eq!(tier, before);
}

/// A position past the last index is refused, position 0 is always allowed, and the
/// tier is unchanged after a refusal.
#[test]
fn an_index_name_position_past_the_last_index_is_refused() {
    let mut tier = two_names();
    let before = tier.clone();
    assert_eq!(
        tier.set_index_names(vec![(0, "C1".to_string()), (3, "C2".to_string())]),
        Err(AscTierError::PositionOutOfRange {
            position: 3,
            indices: 3
        })
    );
    assert_eq!(tier, before);
    let names = vec![(0, "C1".to_string()), (2, "C2".to_string())];
    tier.set_index_names(names.clone()).expect("agrees");
    assert_eq!(tier.index_names(), names);
}

/// A list whose positions go back is refused although its names fold into
/// `name` in the order listed: the writer would put `C2` first on disk. Names at one index
/// keep their order. Fails when only the fold of the listed order is checked, and when the
/// list is sorted instead.
#[test]
fn placements_out_of_index_order_are_refused() {
    let mut tier = AscTier::new(41.0, 0.5, "C1/C2", vec![0.0, 24.0]);
    tier.set_index_names(vec![(0, "C1".to_string()), (1, "C2".to_string())])
        .expect("in order");
    let before = tier.clone();
    assert_eq!(
        tier.set_index_names(vec![(1, "C1".to_string()), (0, "C2".to_string())]),
        Err(AscTierError::PositionsNotInOrder {
            position: 0,
            previous: 1
        })
    );
    assert_eq!(tier, before);

    let same_index = vec![(1, "C1".to_string()), (1, "C2".to_string())];
    tier.set_index_names(same_index.clone()).expect("one index");
    let schedule = AscSchedule {
        gemcad_version: "5.0".to_string(),
        gear_teeth: 96,
        symmetry_order: 1,
        refractive_index: 1.54,
        tiers: vec![tier],
        ..AscSchedule::default()
    };
    let text = to_asc_string(&schedule).expect("writes");
    let read = parse_asc(&text).expect("reads");
    assert_eq!(read.tiers[0].name(), "C1/C2");
    assert_eq!(read.tiers[0].indices, [0.0, 24.0]);
    assert_eq!(read.tiers[0].index_names(), same_index);
}

/// Renaming drops the placement that described the old name, so name and placement
/// cannot disagree afterwards.
#[test]
fn renaming_a_tier_drops_the_placement_of_the_old_name() {
    let mut tier = two_names();
    tier.set_index_names(vec![(0, "C1".to_string()), (2, "C2".to_string())])
        .expect("agrees");
    tier.set_name("P1");
    assert_eq!(tier.name(), "P1");
    assert_eq!(tier.index_names(), Vec::<(usize, String)>::new());
}
