//! Stored cutting progress from before gear-aware fingerprints. The v1 literals below
//! are FNV-1a 64 of the indicated UTF-8 strings, calculated independently.

use super::{Design, MarkChange, Progress, StepState, plan_of, round_brilliant, step_named};
use std::collections::BTreeMap;

// flat|Crown|0.0000|0.0000,|0.32000|-|-
const TABLE_V1: &str = "2442f7903c115d02";
// flat|Crown|34.5000|0.0000,12.0000,24.0000,24.0000,36.0000,|0.59000|-|1.5000
const MAIN_V1: &str = "47581e6b7f350ce2";
const TABLE_V2: &str = "2:a354eb12e4eb9915:0.320000:-";
const MAIN_V2: &str = "2:c3f6ac06fb22cbf4:0.590000:-";

fn with_duplicate_index() -> Design {
    let mut design = round_brilliant();
    design.tiers[2].indices = vec![24.0, 0.0, 12.0, 24.0, 36.0];
    design.cheater_offsets_deg.insert(2, 1.5);
    design
}

#[test]
fn a_v1_step_and_partial_tick_upgrade_once_and_expire_on_a_reversed_gear() {
    let mut design = with_duplicate_index();
    let plan = plan_of(&design);
    let table = step_named(&plan, "Table");
    let main = step_named(&plan, "Crown Main");
    assert_eq!(table.indices, [] as [crate::cutting_mode::StepIndex; 0]);
    assert_eq!(main.indices.len(), 4);
    assert_eq!(main.indices[0].key, "t2#24");

    // The historical zero for an indexless tier belongs only to its hash. Neither
    // that stale tick key nor a removed tier should be rewritten, even on a hash hit.
    let mut stored = BTreeMap::from([
        ("t0".to_owned(), TABLE_V1.to_owned()),
        ("t2#24".to_owned(), MAIN_V1.to_owned()),
        ("t0#0".to_owned(), TABLE_V1.to_owned()),
        ("t99".to_owned(), MAIN_V1.to_owned()),
    ]);
    let mut progress = Progress::from_marks(stored.clone());
    let changes = progress.upgrade(&plan.steps);
    assert_eq!(changes.len(), 2, "{changes:?}");
    for change in &changes {
        let MarkChange::Mark { key, signature } = change else {
            panic!("upgrade removed a mark: {change:?}");
        };
        stored.insert(key.clone(), signature.clone());
    }
    assert_eq!(stored["t0"], TABLE_V2);
    assert_eq!(stored["t2#24"], MAIN_V2);
    assert_eq!(stored["t0#0"], TABLE_V1);
    assert_eq!(stored["t99"], MAIN_V1);
    progress.apply(&changes);
    assert_eq!(progress.upgrade(&plan.steps), [] as [MarkChange; 0]);

    let reopened = Progress::from_marks(stored);
    assert_eq!(progress, reopened);
    assert_eq!(reopened.upgrade(&plan.steps), [] as [MarkChange; 0]);
    assert_eq!(reopened.state(table), StepState::Done);
    assert_eq!(reopened.state(main), StepState::NotDone);
    assert!(reopened.chip_ticked(main, 0));
    assert!(!reopened.chip_ticked(main, 1));

    design.meta.gear_teeth = -96;
    let reversed = plan_of(&design);
    assert_eq!(reopened.upgrade(&reversed.steps), [] as [MarkChange; 0]);
    assert_eq!(
        reopened.state(step_named(&reversed, "Table")),
        StepState::Changed
    );
    let reversed_main = step_named(&reversed, "Crown Main");
    assert_eq!(reversed_main.indices[0].key, "t2#24");
    assert!(!reopened.chip_ticked(reversed_main, 0));
}

#[test]
fn mismatched_and_malformed_v1_marks_and_ticks_stay_stale_beside_valid_v2_rows() {
    let plan = plan_of(&with_duplicate_index());
    let main = step_named(&plan, "Crown Main");
    for stale in [
        "eca1496b2a6a35ce", // The same v1 row with only one 24.
        "47581E6B7F350CE2", // The old writer used lowercase only.
        "47581e6b7f350ce2!",
        "47581e6b7f350cez",
    ] {
        let progress = Progress::from_marks([
            ("t2".to_owned(), stale.to_owned()),
            ("t2#24".to_owned(), stale.to_owned()),
            ("t0".to_owned(), TABLE_V2.to_owned()),
            ("t2#12".to_owned(), MAIN_V2.to_owned()),
        ]);
        assert!(progress.upgrade(&plan.steps).is_empty(), "{stale}");
        assert_eq!(progress.state(main), StepState::Changed, "{stale}");
        assert!(!progress.chip_ticked(main, 0), "{stale}");
        assert_eq!(progress.state(step_named(&plan, "Table")), StepState::Done);
        assert!(progress.chip_ticked(main, 2));
    }
}

// Concatenate the two lines below.
// concave|Pavilion|42.0000|0.0000,2.0000,4.0000,6.0000,8.0000,10.0000,12.0000,14.0000,
// |0.00000|-|-|CYL|0.00°|X = 0.000, Y = 0.150, Z = 0.030|D/W = 0.250, reciprocating|6.5000
#[test]
fn a_v1_concave_mark_upgrades_with_the_historical_tool_fields() {
    let plan = plan_of(&Design::concave_fixture());
    let groove = step_named(&plan, "Groove");
    let mut progress = Progress::from_marks([(groove.key.clone(), "2f6e11a3a86717f5".to_owned())]);
    let changes = progress.upgrade(&plan.steps);
    assert_eq!(changes.len(), 1);
    progress.apply(&changes);
    assert_eq!(progress.state(groove), StepState::Done);
    assert_eq!(progress.upgrade(&plan.steps), [] as [MarkChange; 0]);
}
