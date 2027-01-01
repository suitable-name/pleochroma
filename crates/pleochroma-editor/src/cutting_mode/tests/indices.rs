//! Tests of cutting mode's index texts: a chip reads like the cutting sheet's index column, a
//! tick key keeps its value form so stored ticks survive a display change, and a position
//! listed twice is one chip.

use super::{apply, plan_of, round_brilliant, round_brilliant_with_indexless_star, step_named};
use crate::{
    cut_sheet::{SheetDetails, SheetLayout, SheetMaterials},
    cutting_mode::{
        dial::IndexWheel,
        display::StepPage,
        progress::{MarkChange, Progress, StepState},
    },
    view_model::row_format::format_index_value,
};
use pleochroma_cut_core::Design;

fn sheet_layout(design: &Design) -> SheetLayout {
    let solved = design.solve().expect("every tier is pinned");
    SheetLayout::build(
        design,
        &solved,
        SheetMaterials::default(),
        &SheetDetails::default(),
    )
    .expect("the solve has one entry per tier")
}

/// A chip uses the sheet's label for its tooth. An indexless step has only an index cell.
#[test]
fn a_chip_reads_like_the_sheets_index_column() {
    let design = round_brilliant_with_indexless_star();
    let layout = sheet_layout(&design);
    let plan = plan_of(&design);
    assert_eq!(plan.gear_teeth, 96);
    let mut lines = layout.pavilion_lines();
    lines.extend(layout.crown_lines());
    assert_eq!(plan.steps.len(), lines.len());

    let progress = Progress::default();
    for (position, (step, line)) in plan.steps.iter().zip(&lines).enumerate() {
        let page = StepPage::new(&plan.steps, position, &progress).expect("a page");
        let chips: Vec<&str> = page.chips.iter().map(|chip| chip.text.as_str()).collect();
        assert_eq!(step.code, line.code);
        match step.name.as_str() {
            "Table" | "Culet" | "Star" => {
                let index_cell = if step.name == "Table" { "Table" } else { "-" };
                assert!(chips.is_empty(), "{}", step.name);
                assert_eq!(page.index_cell, index_cell, "{}", step.name);
                assert_eq!(line.indices, index_cell, "{}", step.name);
            }
            _ => {
                assert_eq!(chips.join("-"), line.indices, "{}", step.name);
                assert_eq!(page.index_cell, chips.join(", "), "{}", step.name);
            }
        }
    }
}

#[test]
fn explicitly_listing_zero_gives_one_chip_and_one_index_tick() {
    let mut design = round_brilliant_with_indexless_star();
    let empty_plan = plan_of(&design);
    let empty = step_named(&empty_plan, "Star");

    design.tiers[1].indices.push(0.0);
    let plan = plan_of(&design);
    let position = plan
        .steps
        .iter()
        .position(|step| step.name == "Star")
        .expect("a Star step");
    let step = &plan.steps[position];
    assert_eq!(plan.gear_teeth, 96);
    assert_eq!(step.angle_deg, 15.0);
    assert_eq!(empty.key, step.key);
    assert_ne!(empty.indices, step.indices);
    assert_ne!(empty.signature, step.signature);
    assert_eq!(step.indices.len(), 1);
    let lines = sheet_layout(&design).crown_lines();
    let line = lines
        .iter()
        .find(|line| line.code == step.code)
        .expect("a Star sheet row");
    assert_eq!(line.indices, "96");

    let mut progress = Progress::default();
    let page = StepPage::new(&plan.steps, position, &progress).expect("a page");
    assert_eq!(page.index_cell, "96");
    assert_eq!(page.chips.len(), 1);
    assert_eq!(page.chips[0].text, "96");
    assert!(!page.chips[0].ticked);

    let changes = progress.toggle_chip(step, 0);
    assert_eq!(
        changes,
        [
            MarkChange::Mark {
                key: format!("{}#0", step.key),
                signature: step.signature.clone(),
            },
            MarkChange::Mark {
                key: step.key.clone(),
                signature: step.signature.clone(),
            },
        ]
    );
    apply(&mut progress, &changes);
    assert_eq!(progress.state(step), StepState::Done);
    assert!(progress.chip_ticked(step, 0));
    let wheel = IndexWheel::new(plan.gear_teeth, step, &progress);
    assert_eq!(wheel.spokes.matches('M').count(), 1);
    assert_eq!(wheel.marks.len(), 1);
    assert_eq!(wheel.marks[0].label, "96");
    assert!(wheel.marks[0].ticked);
}

/// The tick key of an index stays in the value form (`<step key>#0`, `<step key>#12`) while the
/// chip prints the sheet's text (`96`), so a tick stored before the display changed is kept.
#[test]
fn a_tick_key_keeps_the_value_form() {
    let plan = plan_of(&round_brilliant());
    let step = step_named(&plan, "Crown Main");
    let step_key = step.key.clone();
    assert_eq!(step.indices[0].value, 0.0);
    assert_eq!(step.indices[0].key, format!("{step_key}#0"));
    assert!(step.indices[1].key.ends_with("#12"));
    assert_eq!(step.indices[0].text, "96");
    let progress = Progress::from_marks([(format!("{step_key}#0"), step.signature.clone())]);
    assert!(
        progress.chip_ticked(step, 0),
        "the stored tick under the value form still ticks chip 0"
    );
    assert!(!progress.chip_ticked(step, 1));
}

/// A position listed twice in a tier's list is one facet: the step has one chip for it and the
/// same fingerprint hash as without the repeat, and ticking every chip in turn completes the
/// step. With a chip per occurrence both share one tick key, so clicking the twin ticks both
/// off and the step ends not done.
#[test]
fn a_position_listed_twice_is_one_chip_and_ticking_it_completes_the_step() {
    let plain = round_brilliant();
    let plain_plan = plan_of(&plain);
    let mut design = plain;
    design.tiers[2].indices.push(12.0);
    let repeated_plan = plan_of(&design);
    let step = step_named(&repeated_plan, "Crown Main");
    assert_eq!(step.indices.len(), 8);
    assert_eq!(
        step.indices,
        step_named(&plain_plan, "Crown Main").indices,
        "the repeat gives one chip per position, in the first-occurrence order"
    );
    let hash = |signature: &str| signature.split(':').nth(1).expect("a hash").to_owned();
    assert_eq!(
        hash(&step.signature),
        hash(&step_named(&plain_plan, "Crown Main").signature),
        "the repeat leaves the fingerprint's hash as it was"
    );

    let mut progress = Progress::default();
    for chip in 0..step.indices.len() {
        let changes = progress.toggle_chip(step, chip);
        apply(&mut progress, &changes);
    }
    assert_eq!(progress.state(step), StepState::Done);
    assert!(
        (0..step.indices.len()).all(|chip| progress.chip_ticked(step, chip)),
        "every chip stays ticked"
    );
}

/// Positions that read the same in the tick key's value form (two decimals) are one facet: a
/// list of 12.001 and 12.004 gives one index, keyed `#12.00`, and keeps the first value.
#[test]
fn two_positions_equal_to_two_decimals_are_one_chip() {
    assert_eq!(format_index_value(12.001), "12.00");
    assert_eq!(format_index_value(12.004), "12.00");
    let indices = crate::cutting_mode::step_indices("t1", &[12.001, 12.004], 96);
    assert_eq!(indices.len(), 1);
    assert_eq!(indices[0].value, 12.001, "the first occurrence stays");
    assert_eq!(indices[0].key, "t1#12.00");
}

fn with_main_indices(indices: &[f64]) -> Design {
    let mut design = round_brilliant();
    design.tiers[2].indices = indices.to_vec();
    design
}

/// The two entries have different keys and labels but represent one chip.
#[test]
fn a_whole_tooth_and_a_fraction_rounding_to_it_keep_the_first_chip() {
    for (listed, key, label, sheet) in [
        ([12.0, 12.001], "t2#12", "12", "12-12.00"),
        ([12.001, 12.0], "t2#12.00", "12.00", "12.00-12"),
    ] {
        let design = with_main_indices(&listed);
        let plan = plan_of(&design);
        let step = step_named(&plan, "Crown Main");
        assert_eq!(step.indices.len(), 1, "{listed:?}");
        assert_eq!(step.indices[0].value, listed[0]);
        assert_eq!(step.indices[0].key, key);
        assert_eq!(step.indices[0].text, label);

        let lines = sheet_layout(&design).crown_lines();
        let line = lines
            .iter()
            .find(|line| line.code == step.code)
            .expect("a Crown Main sheet row");
        assert_eq!(line.indices, sheet);
        assert_eq!(design.tiers[2].indices, listed);
    }
}

#[test]
fn the_next_hundredth_has_its_own_key_and_finishes_the_step_after_reload() {
    let design = with_main_indices(&[12.001, 12.01, 12.0]);
    let plan = plan_of(&design);
    let step = step_named(&plan, "Crown Main");
    assert_eq!(step.indices.len(), 2);
    assert_eq!(step.indices[0].key, "t2#12.00");
    assert_eq!(step.indices[1].key, "t2#12.01");
    assert_eq!(step.indices[1].value, 12.01);
    assert_eq!(step.indices[1].text, "12.01");

    let changes = Progress::default().toggle_chip(step, 0);
    let [MarkChange::Mark { key, signature }] = changes.as_slice() else {
        panic!("expected just the first tick, got {changes:?}");
    };
    assert_eq!(key, "t2#12.00");
    let mut reopened = Progress::from_marks([(key.clone(), signature.clone())]);
    assert!(reopened.chip_ticked(step, 0));
    assert!(!reopened.chip_ticked(step, 1));
    assert_eq!(reopened.state(step), StepState::NotDone);

    let last = reopened.toggle_chip(step, 1);
    reopened.apply(&last);
    let finished = Progress::from_marks([
        ("t2#12.00".to_owned(), FRACTION_FIRST.to_owned()),
        ("t2#12.01".to_owned(), FRACTION_FIRST.to_owned()),
        ("t2".to_owned(), FRACTION_FIRST.to_owned()),
    ]);
    assert_eq!(reopened, finished);
    assert_eq!(finished.state(step), StepState::Done);
    assert!(reopened.chip_ticked(step, 0));
    assert!(reopened.chip_ticked(step, 1));
}

// Independently calculated FNV-1a 64 of the historical Crown Main tokens.
// flat|Crown|34.5000|12.0000,12.0010,12.0100,|0.59000|-|-
const MAIN_V1: &str = "b04678a6dd4c09aa";
// v2|f|C|g96|34.500000|12.000000,12.001000,12.010000|-
const BOTH_V2: &str = "2:67fd452da140ca74:0.590000:-";
// v2|f|C|g96|34.500000|12.000000,12.010000|-
const WHOLE_FIRST: &str = "2:c16facb16fc15122:0.590000:-";
// v2|f|C|g96|34.500000|12.001000,12.010000|-
const FRACTION_FIRST: &str = "2:110fe6f38dd2ab03:0.590000:-";

#[test]
fn either_historical_tick_upgrades_in_place_and_survives_reload() {
    for (listed, current) in [
        ([12.0, 12.001, 12.01], WHOLE_FIRST),
        ([12.001, 12.0, 12.01], FRACTION_FIRST),
    ] {
        let plan = plan_of(&with_main_indices(&listed));
        let step = step_named(&plan, "Crown Main");
        assert_eq!(step.signature, current);
        for key in ["t2#12", "t2#12.00"] {
            for old in [MAIN_V1, BOTH_V2] {
                let mut progress = Progress::from_marks([(key.to_owned(), old.to_owned())]);
                if old == BOTH_V2 {
                    assert!(progress.chip_ticked(step, 0), "{key} on {listed:?}");
                }
                let changes = progress.upgrade(&plan.steps);
                assert_eq!(
                    changes,
                    [MarkChange::Mark {
                        key: key.to_owned(),
                        signature: current.to_owned(),
                    }],
                    "{old} at {key} on {listed:?}"
                );
                progress.apply(&changes);
                let mut reopened = Progress::from_marks([(key.to_owned(), current.to_owned())]);
                assert_eq!(progress, reopened);
                assert_eq!(reopened.upgrade(&plan.steps), [] as [MarkChange; 0]);
                assert_eq!(reopened.state(step), StepState::NotDone);
                assert!(reopened.chip_ticked(step, 0));
                assert!(!reopened.chip_ticked(step, 1));
                let finish = reopened.toggle_chip(step, 1);
                reopened.apply(&finish);
                assert_eq!(reopened.state(step), StepState::Done);
            }
        }
    }
}

#[test]
fn clearing_a_merged_chip_or_step_removes_both_stored_keys() {
    let plan = plan_of(&with_main_indices(&[12.0, 12.001, 12.01]));
    let step = step_named(&plan, "Crown Main");
    let mut progress = Progress::from_marks([
        ("t2#12".to_owned(), BOTH_V2.to_owned()),
        ("t2#12.00".to_owned(), BOTH_V2.to_owned()),
    ]);
    let upgrade = progress.upgrade(&plan.steps);
    progress.apply(&upgrade);
    assert!(progress.chip_ticked(step, 0));
    let mut partial = progress.clone();
    let clear = partial.toggle_chip(step, 0);
    partial.apply(&clear);
    assert_eq!(partial, Progress::default());

    let finish = progress.toggle_chip(step, 1);
    progress.apply(&finish);
    assert_eq!(progress.state(step), StepState::Done);
    let mut undone = progress.clone();
    let undo = undone.toggle_chip(step, 0);
    undone.apply(&undo);
    assert!(!undone.chip_ticked(step, 0));
    assert!(undone.chip_ticked(step, 1));
    let reset = progress.toggle_done(step);
    progress.apply(&reset);
    assert_eq!(progress, Progress::default());
}

#[test]
fn one_historical_tick_covers_the_only_remaining_chip() {
    // v2|f|C|g96|34.500000|12.000000,12.001000|-
    let old = "2:085d5c4d3378e690:0.590000:-";
    let plan = plan_of(&with_main_indices(&[12.0, 12.001]));
    let step = step_named(&plan, "Crown Main");
    let mut progress = Progress::from_marks([("t2#12.00".to_owned(), old.to_owned())]);
    let changes = progress.upgrade(&plan.steps);
    progress.apply(&changes);
    assert_eq!(progress.state(step), StepState::Done);
    let clear = progress.toggle_done(step);
    progress.apply(&clear);
    assert_eq!(progress, Progress::default());
}

#[test]
fn upgrading_a_historical_step_preserves_the_original_mast() {
    let plan = plan_of(&with_main_indices(&[12.0, 12.001, 12.01]));
    let step = step_named(&plan, "Crown Main");
    let old = "2:67fd452da140ca74:0.590040:-";
    let mut progress = Progress::from_marks([("t2".to_owned(), old.to_owned())]);
    let changes = progress.upgrade(&plan.steps);
    assert_eq!(
        changes,
        [MarkChange::Mark {
            key: "t2".to_owned(),
            signature: "2:c16facb16fc15122:0.590040:-".to_owned(),
        }]
    );
    progress.apply(&changes);
    assert_eq!(progress.state(step), StepState::Done);
}

#[test]
fn historical_ticks_require_a_matching_gear_and_valid_fingerprint() {
    let mut design = with_main_indices(&[12.0, 12.001, 12.01]);
    for (gear, stored) in [
        (-96, BOTH_V2),
        (96, "2:67fd452da140ca74:NaN:-"),
        (96, "2:67fd452da140ca74:0.591000:-"),
        (96, "2:67fd452da140ca74:0.590000:-:extra"),
    ] {
        design.meta.gear_teeth = gear;
        let plan = plan_of(&design);
        let step = step_named(&plan, "Crown Main");
        let progress = Progress::from_marks([
            ("t2".to_owned(), stored.to_owned()),
            ("t2#12".to_owned(), stored.to_owned()),
            ("t2#12.00".to_owned(), stored.to_owned()),
        ]);
        assert_eq!(progress.state(step), StepState::Changed);
        assert!(!progress.chip_ticked(step, 0), "{gear} {stored}");
        assert!(progress.upgrade(&plan.steps).is_empty(), "{gear} {stored}");
    }
}
