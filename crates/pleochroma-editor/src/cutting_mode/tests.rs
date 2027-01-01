//! Tests for cutting mode's pure model: step order, keys, the done marks and how they count,
//! and the page texts. The signature tests are in `signatures.rs`, the index wheel tests in
//! `wheel.rs` and the index texts in `indices.rs`. No window, database or clock.

use super::{
    CuttingPlan, CuttingStep, StepSide, build_plan,
    display::{StepPage, progress_fraction, progress_line, state_text, stone_caption},
    progress::{MarkChange, Progress, StepState, next_position, previous_position},
    tests_support::{plan_of, round_brilliant},
};
use crate::view_model::row_format::format_index_value;
use pleochroma_cut_core::{Design, design::TierRef, format_sheet_index_on_gear};
fn step_named<'a>(plan: &'a CuttingPlan, name: &str) -> &'a CuttingStep {
    plan.steps
        .iter()
        .find(|step| step.name == name)
        .unwrap_or_else(|| panic!("no step named {name}"))
}

fn codes_of(plan: &CuttingPlan) -> Vec<&str> {
    plan.steps.iter().map(|step| step.code.as_str()).collect()
}

fn step_for(plan: &CuttingPlan, tier: TierRef) -> &CuttingStep {
    plan.steps
        .iter()
        .find(|step| step.tier == tier)
        .expect("every tier has a step")
}

fn apply(progress: &mut Progress, changes: &[MarkChange]) {
    progress.apply(changes);
}

/// Marks the steps at `positions` done, the way the button does.
fn mark_done(progress: &mut Progress, plan: &CuttingPlan, positions: &[usize]) {
    for &position in positions {
        let changes = progress.toggle_done(&plan.steps[position]);
        apply(progress, &changes);
    }
}

// ---- Step order ------------------------------------------------------------------------------

#[test]
fn a_planar_designs_steps_follow_the_sheet_rows() {
    let design = round_brilliant();
    let solved = design.solve().expect("every tier is pinned");
    let sheet = design
        .try_cutting_sheet(&solved)
        .expect("the solve has one entry per tier");
    let plan = build_plan(&design, &solved, &[]).expect("a plan");

    assert_eq!(plan.steps.len(), sheet.rows.len());
    assert_eq!(plan.gear_teeth, 96);
    for (step, row) in plan.steps.iter().zip(&sheet.rows) {
        assert_eq!(step.number, row.sequence);
        assert_eq!(step.code, row.code);
        assert_eq!(step.name, row.name);
        assert_eq!(step.angle_deg, row.angle_deg);
        assert_eq!(step.meet, row.instruction_on_gear(plan.gear_teeth));
        assert_eq!(step.mast, Some(row.mast));
        assert_eq!(step.depth_mm, row.depth_mm);
    }
    let names: Vec<&str> = plan.steps.iter().map(|step| step.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "Girdle",
            "Pavilion Main",
            "Lower Girdle",
            "Culet",
            "Star",
            "Crown Main",
            "Upper Girdle",
            "Table"
        ],
        "a planar design is cut in its cutting order too: pavilion and girdle, crown, table"
    );
    assert_eq!(
        codes_of(&plan),
        ["G1", "P1", "P2", "Culet", "C1", "C2", "C3", "T"]
    );
    let tiers: Vec<TierRef> = plan.steps.iter().map(|step| step.tier).collect();
    assert_eq!(tiers, design.cutting_order());
    assert_eq!(tiers, design.preview_steps());
    assert_eq!(
        super::build_plan_with_default(&design, &solved, &[], None),
        Ok(plan)
    );
}

/// The stored order still decides inside a section: the fixture stored bottom-up is cut
/// culet first, the table last, and the steps and codes follow.
#[test]
fn a_reordered_planar_design_changes_the_steps_not_the_rule() {
    let mut design = round_brilliant();
    design.tiers.reverse();
    design.tier_ids.reverse();
    let plan = plan_of(&design);
    assert_eq!(
        codes_of(&plan),
        ["Culet", "P1", "P2", "G1", "C1", "C2", "C3", "T"]
    );
    let tiers: Vec<TierRef> = plan.steps.iter().map(|step| step.tier).collect();
    assert_eq!(tiers, design.cutting_order());
}

#[test]
fn a_design_with_a_concave_tier_follows_the_cutting_order_of_the_sheet() {
    let design = Design::concave_fixture();
    let solved = design.solve().expect("the fixture's flat tiers solve");
    let sheet = design
        .try_cutting_sheet(&solved)
        .expect("the solve has one entry per tier");
    let plan = build_plan(&design, &solved, &[]).expect("a plan");

    let tiers: Vec<TierRef> = plan.steps.iter().map(|step| step.tier).collect();
    assert_eq!(tiers, design.cutting_order());
    assert_eq!(
        tiers,
        design.preview_steps(),
        "the Cut slider walks the same steps"
    );
    assert_eq!(
        plan.steps.len(),
        design.tiers.len() + design.concave_tiers.len()
    );
    for (step, row) in plan.steps.iter().zip(&sheet.rows) {
        assert_eq!(step.number, row.sequence);
        assert_eq!(step.code, row.code);
        // The fixture's flat tiers have no name: the step shows the table's code for them.
        let expected_name = if row.name.trim().is_empty() {
            row.code.as_str()
        } else {
            row.name.as_str()
        };
        assert_eq!(step.name, expected_name);
        assert_eq!(step.angle_deg, row.angle_deg);
        assert_eq!(step.meet, row.instruction_on_gear(plan.gear_teeth));
    }

    // Pavilion and girdle tiers first, then the groove, the crowns, then the dimple; a concave
    // tier's code continues the P and C counts of the flat tiers.
    let groove = &plan.steps[3];
    assert_eq!(groove.name, "Groove");
    assert_eq!(groove.number, 4);
    assert_eq!(plan.steps[6].name, "Dimple");
    assert_eq!(groove.code, "P3", "two flat pavilion tiers come first");
    assert_eq!(plan.steps[6].code, "C3", "two flat crown tiers come first");
    assert!(
        groove.meet.starts_with("Groove: "),
        "the name leads the instruction: {}",
        groove.meet
    );
    assert_eq!(groove.side, StepSide::Pavilion);
    assert_eq!(plan.steps[6].side, StepSide::Crown);
}

#[test]
fn a_concave_step_carries_its_tool_line_and_no_mast() {
    let design = Design::concave_fixture();
    let plan = plan_of(&design);
    let flat_count = design.tiers.len();

    let codes = design.tier_codes();
    for (position, tier) in design.concave_tiers.iter().enumerate() {
        let step = step_for(&plan, TierRef::Concave(position));
        assert_eq!(step.name, tier.name);
        assert_eq!(step.code, codes.concave[position].code);
        let line = step
            .tool_line
            .as_deref()
            .expect("a concave step has a tool line");
        for field in tier.second_line_fields() {
            assert!(line.contains(&field), "{field:?} missing from {line:?}");
        }
        assert_eq!(step.mast, None);
        assert_eq!(step.depth_mm, None);
        assert_eq!(
            step.table_row,
            flat_count + position,
            "concave rows follow flat rows"
        );
        assert!(
            line.contains("mm"),
            "the fixture has a girdle width, so the tool is also given in millimeters"
        );
    }
    for position in 0..design.tiers.len() {
        let step = step_for(&plan, TierRef::Flat(position));
        assert_eq!(step.tool_line, None);
        assert_eq!(step.table_row, position);
        assert!(step.mast.is_some());
    }
}

/// A tool displacement that rounds to zero prints `0.00`, never `-0.00`: the millimetre
/// figures of the tool line go through the signed-zero-safe formatter.
#[test]
fn a_tool_displacement_that_rounds_to_zero_has_no_sign() {
    let mut design = Design::concave_fixture();
    design.girdle_diameter_mm = Some(6.5);
    design.concave_tiers[1].displacement[0] = -0.00005;
    let plan = plan_of(&design);
    let dimple = step_named(&plan, "Dimple");
    let line = dimple
        .tool_line
        .as_deref()
        .expect("a concave step has a tool line");
    assert!(line.contains("(0.00, "), "{line}");
    assert!(!line.contains("-0.00"), "{line}");
}

#[test]
fn sides_follow_the_solvers_blocks_not_the_sign_of_the_angle() {
    let plan = plan_of(&round_brilliant());
    let sides: Vec<StepSide> = plan.steps.iter().map(|step| step.side).collect();
    assert_eq!(
        sides,
        [
            StepSide::Girdle,
            StepSide::Pavilion,
            StepSide::Pavilion,
            StepSide::Pavilion,
            StepSide::Crown,
            StepSide::Crown,
            StepSide::Crown,
            StepSide::Crown,
        ],
        "the culet sits at a sign-negative zero, which is the pavilion"
    );
    assert_eq!(StepSide::Crown.label(), "Crown");
    assert_eq!(StepSide::Pavilion.label(), "Pavilion");
    assert_eq!(StepSide::Girdle.label(), "Girdle");
}

/// A plan's step sides are the cutting sheet's own blocks: for every row the step's side is
/// the block `row_blocks` classifies that row as, for the planar round brilliant and the
/// concave fixture alike.
#[test]
fn the_plans_sides_are_the_sheets_blocks() {
    use crate::cut_sheet::row_blocks;
    for design in [round_brilliant(), Design::concave_fixture()] {
        let plan = plan_of(&design);
        let blocks = row_blocks(&design);
        assert_eq!(blocks.len(), plan.steps.len());
        for (position, (step, &block)) in plan.steps.iter().zip(&blocks).enumerate() {
            assert_eq!(
                step.side,
                StepSide::from_block(block),
                "step {} ({})",
                position + 1,
                step.code
            );
        }
    }
}

#[test]
fn indexless_tiers_can_be_marked_done_and_reopened_without_a_tick() {
    let plan = plan_of(&round_brilliant_with_indexless_star());
    assert_eq!(plan.gear_teeth, 96);
    for name in ["Table", "Culet", "Star"] {
        let step = step_named(&plan, name);
        assert!(step.indices.is_empty(), "{name}");
        let mut progress = Progress::default();
        assert_eq!(progress.state(step), StepState::NotDone);

        let mark = progress.toggle_done(step);
        assert_eq!(
            mark,
            [MarkChange::Mark {
                key: step.key.clone(),
                signature: step.signature.clone(),
            }],
            "{name}"
        );
        apply(&mut progress, &mark);
        assert_eq!(progress.state(step), StepState::Done);
        assert!(!progress.chip_ticked(step, 0), "{name}");

        let undo = progress.toggle_done(step);
        assert_eq!(
            undo,
            [MarkChange::Unmark {
                key: step.key.clone(),
            }],
            "{name}"
        );
        apply(&mut progress, &undo);
        assert_eq!(progress.state(step), StepState::NotDone);
        assert_eq!(progress, Progress::default());
    }
}

fn round_brilliant_with_indexless_star() -> Design {
    let mut design = round_brilliant();
    design.tiers[1].indices.clear();
    design
}

// ---- Keys ------------------------------------------------------------------------------------

#[test]
fn keys_are_the_stable_tier_ids_and_index_keys_extend_them() {
    let design = Design::concave_fixture();
    let plan = plan_of(&design);

    let mut keys: Vec<&str> = plan.steps.iter().map(|step| step.key.as_str()).collect();
    keys.sort_unstable();
    keys.dedup();
    assert_eq!(keys.len(), plan.steps.len(), "every step has its own key");

    for position in 0..design.tiers.len() {
        let id = design
            .tier_id_at(position)
            .expect("a built design has tier ids");
        assert_eq!(
            step_for(&plan, TierRef::Flat(position)).key,
            format!("t{}", id.value())
        );
    }
    for (position, id) in design.concave_tier_ids.iter().enumerate() {
        assert_eq!(
            step_for(&plan, TierRef::Concave(position)).key,
            format!("c{}", id.value())
        );
    }
    for step in &plan.steps {
        for index in &step.indices {
            assert_eq!(
                index.key,
                format!("{}#{}", step.key, format_index_value(index.value)),
                "the tick key keeps the value form, not the printed sheet's text"
            );
            assert_eq!(
                index.text,
                format_sheet_index_on_gear(index.value, plan.gear_teeth)
            );
        }
    }
}

#[test]
fn a_moved_or_renamed_tier_keeps_its_key() {
    let design = round_brilliant();
    let before = plan_of(&design);
    let star_key = step_named(&before, "Star").key.clone();

    let mut moved = design.clone();
    moved.tiers.swap(1, 2);
    moved.tier_ids.swap(1, 2);
    let after = plan_of(&moved);
    assert_eq!(step_named(&after, "Star").key, star_key);
    assert_ne!(
        after.steps[4].key, before.steps[4].key,
        "the order did change: the crown mains are now cut before the stars"
    );

    let mut renamed = design;
    renamed.tiers[1].name = "Big Star".to_owned();
    let after = plan_of(&renamed);
    assert_eq!(step_named(&after, "Big Star").key, star_key);
}

// ---- Progress --------------------------------------------------------------------------------

#[test]
fn with_nothing_marked_cutting_mode_opens_at_the_first_step() {
    let plan = plan_of(&round_brilliant());
    let progress = Progress::default();
    assert_eq!(progress.done_count(&plan.steps), 0);
    assert_eq!(progress.first_open(&plan.steps), Some(0));
    assert_eq!(progress.resume_position(&plan.steps), 0);
}

#[test]
fn resume_goes_to_the_first_step_not_done() {
    let plan = plan_of(&round_brilliant());
    let mut progress = Progress::default();
    mark_done(&mut progress, &plan, &[0, 1, 2]);
    assert_eq!(progress.done_count(&plan.steps), 3);
    assert_eq!(progress.resume_position(&plan.steps), 3);

    // A gap is resumed at, not skipped over.
    let mut gap = Progress::default();
    mark_done(&mut gap, &plan, &[0, 1, 3]);
    assert_eq!(gap.resume_position(&plan.steps), 2);
}

#[test]
fn with_every_step_done_resume_stays_on_the_last_step() {
    let plan = plan_of(&round_brilliant());
    let mut progress = Progress::default();
    let all: Vec<usize> = (0..plan.steps.len()).collect();
    mark_done(&mut progress, &plan, &all);
    assert_eq!(progress.done_count(&plan.steps), plan.steps.len());
    assert_eq!(progress.first_open(&plan.steps), None);
    assert_eq!(progress.resume_position(&plan.steps), plan.steps.len() - 1);
    assert_eq!(progress.resume_position(&[]), 0);
}

#[test]
fn a_mark_whose_step_changed_does_not_count_and_is_resumed_at() {
    let design = round_brilliant();
    let plan = plan_of(&design);
    let mut progress = Progress::default();
    mark_done(&mut progress, &plan, &[0, 1, 2, 3]);
    assert_eq!(progress.done_count(&plan.steps), 4);

    // The cutter changes the second step's tier (the pavilion main, stored fifth) after
    // marking it.
    let mut edited = design;
    edited.tiers[5].angle_deg = -40.5;
    let now = plan_of(&edited);

    assert_eq!(progress.state(&now.steps[0]), StepState::Done);
    assert_eq!(progress.state(&now.steps[1]), StepState::Changed);
    assert_eq!(progress.state(&now.steps[4]), StepState::NotDone);
    assert_eq!(
        progress.done_count(&now.steps),
        3,
        "the changed step is not done"
    );
    assert_eq!(progress.changed_count(&now.steps), 1);
    assert_eq!(progress.resume_position(&now.steps), 1);

    // Marking it again takes the new values.
    let changes = progress.mark_done(&now.steps[1]);
    apply(&mut progress, &changes);
    assert_eq!(progress.state(&now.steps[1]), StepState::Done);
    assert_eq!(progress.done_count(&now.steps), 4);
    assert_eq!(progress.changed_count(&now.steps), 0);
}

#[test]
fn the_button_marks_and_takes_the_mark_back_with_the_ticks() {
    let plan = plan_of(&round_brilliant());
    let step = &plan.steps[2];
    let mut progress = Progress::default();

    let mark = progress.toggle_done(step);
    apply(&mut progress, &mark);
    assert_eq!(progress.state(step), StepState::Done);
    assert!((0..step.indices.len()).all(|chip| progress.chip_ticked(step, chip)));

    let again = progress.toggle_done(step);
    apply(&mut progress, &again);
    assert_eq!(progress, Progress::default(), "nothing is left behind");
}

#[test]
fn the_key_marks_only_once() {
    let plan = plan_of(&round_brilliant());
    let step = &plan.steps[0];
    let mut progress = Progress::default();
    let first = progress.mark_done(step);
    assert_eq!(first.len(), 1);
    apply(&mut progress, &first);
    assert!(
        progress.mark_done(step).is_empty(),
        "pressing it again takes nothing back"
    );
    assert_eq!(progress.state(step), StepState::Done);
}

#[test]
fn ticking_every_index_marks_the_step_and_unticking_one_reopens_it() {
    let plan = plan_of(&round_brilliant());
    let step = step_named(&plan, "Crown Main");
    assert_eq!(step.indices.len(), 8);
    let mut progress = Progress::default();

    for chip in 0..7 {
        let changes = progress.toggle_chip(step, chip);
        apply(&mut progress, &changes);
        assert_eq!(
            progress.state(step),
            StepState::NotDone,
            "after {} ticks",
            chip + 1
        );
        assert!(progress.chip_ticked(step, chip));
    }
    assert!(!progress.chip_ticked(step, 7));
    let last = progress.toggle_chip(step, 7);
    apply(&mut progress, &last);
    assert_eq!(
        progress.state(step),
        StepState::Done,
        "the last tick completes it"
    );

    // Taking one tick back reopens the step but keeps the other seven.
    let off = progress.toggle_chip(step, 3);
    apply(&mut progress, &off);
    assert_eq!(progress.state(step), StepState::NotDone);
    for chip in 0..8 {
        assert_eq!(progress.chip_ticked(step, chip), chip != 3, "chip {chip}");
    }
    assert_eq!(progress.done_count(&plan.steps), 0);
}

#[test]
fn a_tick_made_before_the_step_changed_is_not_kept() {
    let design = round_brilliant();
    let plan = plan_of(&design);
    let step = step_named(&plan, "Crown Main");
    let mut progress = Progress::default();
    let changes = progress.toggle_chip(step, 0);
    apply(&mut progress, &changes);
    assert!(progress.chip_ticked(step, 0));

    let mut edited = design;
    edited.tiers[2].angle_deg = 35.0;
    let now = plan_of(&edited);
    assert!(!progress.chip_ticked(step_named(&now, "Crown Main"), 0));
}

#[test]
fn a_chip_past_the_last_index_changes_nothing() {
    let plan = plan_of(&round_brilliant());
    let progress = Progress::default();
    for (name, first_missing_chip) in [("Table", 0), ("Crown Main", 8)] {
        let step = step_named(&plan, name);
        assert_eq!(step.indices.len(), first_missing_chip);
        assert_eq!(
            progress.toggle_chip(step, first_missing_chip),
            [] as [MarkChange; 0]
        );
        assert!(!progress.chip_ticked(step, first_missing_chip));
    }
}

#[test]
fn reset_removes_every_mark() {
    let plan = plan_of(&round_brilliant());
    let mut progress = Progress::from_marks([("t1".to_owned(), "abc".to_owned())]);
    mark_done(&mut progress, &plan, &[0, 1]);
    progress.clear();
    assert_eq!(progress, Progress::default());
    assert_eq!(progress.done_count(&plan.steps), 0);
}

#[test]
fn stepping_stops_at_both_ends() {
    assert_eq!(next_position(0, 3), Some(1));
    assert_eq!(next_position(2, 3), None);
    assert_eq!(next_position(0, 0), None);
    assert_eq!(previous_position(2), Some(1));
    assert_eq!(previous_position(0), None);
}

#[test]
fn state_codes_are_what_the_slint_side_expects() {
    assert_eq!(StepState::NotDone.code(), 0);
    assert_eq!(StepState::Done.code(), 1);
    assert_eq!(StepState::Changed.code(), 2);
}

// ---- Page texts ------------------------------------------------------------------------------

#[test]
fn a_page_reads_like_the_cutting_sheet_row() {
    let plan = plan_of(&round_brilliant());
    let progress = Progress::default();
    // The crown main is the sixth step: pavilion and girdle first, then the star.
    let page = StepPage::new(&plan.steps, 5, &progress).expect("a page");

    assert_eq!(page.heading, "Step 6 of 8");
    assert_eq!(page.tier_name, "C2", "the heading is the tier's code");
    assert_eq!(
        page.meet, "Crown Main: Set to mast depth 0.5900",
        "the tier's name leads the instruction (worked out from the stone cut so far: the \
         template's round masts reach none of the points the earlier tiers left, so it prints \
         its mast)"
    );
    assert_eq!(page.side, "Crown");
    assert_eq!(page.angle, "34.50°");
    assert_eq!(page.index_cell, "96, 12, 24, 36, 48, 60, 72, 84");
    assert_eq!(page.chips.len(), 8);
    assert_eq!(
        page.chips[0].text, "96",
        "tooth 0 is the gear's tooth count"
    );
    assert_eq!(page.chips[1].text, "12");
    assert!(page.chips.iter().all(|chip| !chip.ticked));
    assert_eq!(page.depth, "", "no girdle width, so no millimeters");
    assert_eq!(page.mast, "0.5900");
    assert_eq!(page.cheater, "");
    assert_eq!(page.tool, "");
    assert_eq!(page.state, StepState::NotDone);
    assert_eq!(page.state_text, "");
    assert!(page.has_previous && page.has_next);
}

#[test]
fn a_page_shows_depth_in_millimetres_the_cheater_offset_and_the_tool() {
    let mut design = Design::concave_fixture();
    design.cheater_offsets_deg.insert(1, 1.5);
    let plan = plan_of(&design);
    let progress = Progress::default();

    let flat = plan
        .steps
        .iter()
        .position(|step| step.cheater_offset_deg.is_some())
        .expect("the offset tier has a step");
    let page = StepPage::new(&plan.steps, flat, &progress).expect("a page");
    let millimeters = page.depth.strip_suffix(" mm").expect("a depth in millimeters");
    assert!(millimeters.parse::<f64>().is_ok(), "{}", page.depth);
    assert_eq!(page.mast.split_once('.').map(|(_, decimals)| decimals.len()), Some(4));
    assert!(page.mast.parse::<f64>().is_ok(), "{}", page.mast);
    assert_eq!(page.cheater, "+1.50°");
    assert_eq!(page.tool, "");

    let groove = plan
        .steps
        .iter()
        .position(|step| step.name == "Groove")
        .expect("groove");
    let page = StepPage::new(&plan.steps, groove, &progress).expect("a page");
    assert_eq!(page.depth, "", "a tool cut has no mast");
    assert_eq!(page.mast, "");
    assert!(page.tool.starts_with("CYL  ·  azimuth "), "{}", page.tool);
}

/// A cheater offset that rounds to zero prints without a sign: `0.00°`, never `-0.00°`.
#[test]
fn a_cheater_offset_that_rounds_to_zero_has_no_sign() {
    let mut design = Design::concave_fixture();
    design.cheater_offsets_deg.insert(1, -0.001);
    let plan = plan_of(&design);
    let position = plan
        .steps
        .iter()
        .position(|step| step.cheater_offset_deg.is_some())
        .expect("the offset tier has a step");
    assert_eq!(plan.steps[position].cheater_offset_deg, Some(-0.001));
    let page = StepPage::new(&plan.steps, position, &Progress::default()).expect("a page");
    assert_eq!(page.cheater, "0.00°");
}

#[test]
fn the_depth_line_needs_a_girdle_width_for_millimeters() {
    let with = Design::concave_fixture();
    let mut without = with.clone();
    without.girdle_diameter_mm = None;
    for (design, has_width) in [(with, true), (without, false)] {
        let plan = plan_of(&design);
        let progress = Progress::default();
        let page_of = |concave: bool| {
            let position = plan
                .steps
                .iter()
                .position(|step| step.tool_line.is_some() == concave)
                .expect("the fixture has flat and concave steps");
            StepPage::new(&plan.steps, position, &progress).expect("a page")
        };
        let flat = page_of(false);
        if has_width {
            assert!(flat.depth.ends_with(" mm"), "{}", flat.depth);
        } else {
            assert_eq!(flat.depth, "");
        }
        assert!(flat.mast.parse::<f64>().is_ok(), "{}", flat.mast);
        assert_eq!(page_of(true).depth, "");
        assert_eq!(page_of(true).mast, "");
    }
}

#[test]
fn the_stone_caption_names_the_tier_by_its_code() {
    let plan = plan_of(&round_brilliant());
    assert_eq!(
        stone_caption(&plan.steps[1], plan.steps.len()),
        "The stone after step 2 of 8, P1 highlighted"
    );
    assert_eq!(
        stone_caption(&plan.steps[7], plan.steps.len()),
        "The stone after step 8 of 8, T highlighted"
    );
}

#[test]
fn a_page_says_done_and_changed() {
    let design = round_brilliant();
    let plan = plan_of(&design);
    let mut progress = Progress::default();
    mark_done(&mut progress, &plan, &[0, 1]);

    let done = StepPage::new(&plan.steps, 0, &progress).expect("a page");
    assert_eq!(done.state, StepState::Done);
    assert_eq!(done.state_text, "Done");
    assert!(done.chips.iter().all(|chip| chip.ticked));
    assert!(!done.has_previous);

    let mut edited = design;
    edited.tiers[5].angle_deg = -40.5;
    let now = plan_of(&edited);
    let changed = StepPage::new(&now.steps, 1, &progress).expect("a page");
    assert_eq!(changed.state, StepState::Changed);
    assert_eq!(changed.state_text, "Changed since you marked it");
    assert!(changed.chips.iter().all(|chip| !chip.ticked));
    assert_eq!(state_text(StepState::NotDone), "");

    let last = StepPage::new(&now.steps, now.steps.len() - 1, &progress).expect("a page");
    assert!(!last.has_next && last.has_previous);
    assert!(StepPage::new(&now.steps, now.steps.len(), &progress).is_none());
}

#[test]
fn the_progress_line_counts_done_and_changed_steps() {
    let design = round_brilliant();
    let plan = plan_of(&design);
    let mut progress = Progress::default();
    assert_eq!(progress_line(&plan.steps, &progress), "0 of 8 steps done");
    assert_eq!(progress_fraction(&plan.steps, &progress), 0.0);

    mark_done(&mut progress, &plan, &[0, 1, 2, 3]);
    assert_eq!(progress_line(&plan.steps, &progress), "4 of 8 steps done");
    assert_eq!(progress_fraction(&plan.steps, &progress), 0.5);

    // The second step is the pavilion main (stored fifth), the third the lower girdle (stored
    // seventh).
    let mut edited = design;
    edited.tiers[5].angle_deg = -40.5;
    let now = plan_of(&edited);
    assert_eq!(
        progress_line(&now.steps, &progress),
        "3 of 8 steps done  ·  1 step changed since you marked it"
    );
    edited.tiers[6].angle_deg = -43.0;
    let now = plan_of(&edited);
    assert_eq!(
        progress_line(&now.steps, &progress),
        "2 of 8 steps done  ·  2 steps changed since you marked them"
    );
    assert_eq!(progress_fraction(&[], &progress), 0.0);
}

mod counts;
mod indices;
mod refusals;
mod signatures;
mod upgrade;
mod wheel;
