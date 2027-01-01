//! The walks of the History, Variants, Baseline and Compare and Edit as Text lessons, and the
//! premises they state about the design.

use super::{RICH, Sim, act, events, guide_named, read, walk};
use crate::{
    guide::{HistoryView, InspectorTab, StartingState},
    raw_text::{apply_plan, diff_lines, generate_text, plan_apply},
    snapshot::{DesignSnapshot, compare_rows},
};
use pleochroma_cut_core::{Design, Edit, ScheduleState};

/// The text of Edit as Text for `design`, as the dialog first shows it.
fn text_of(design: &Design) -> String {
    let solved = design.solve().expect("the design solves");
    generate_text(design, &solved, &[]).expect("the design writes")
}

/// The lesson's text edit: the `Crown_Main` line's angle changed from 34.5 to 36, planned and
/// applied the way Apply does it.
fn edit_crown_as_text(sim: &mut Sim) {
    let design = sim.session.design.clone();
    let base = text_of(&design);
    let edited = base.replace("a 34.5 ", "a 36 ");
    assert_ne!(base, edited, "the text has a line whose angle is 34.5");
    let plan = plan_apply(&design, &base, &edited, &[]).expect("the text can be used");
    assert!(!plan.is_noop(), "the edit changes the design");
    apply_plan(&mut sim.session, plan).expect("the text applies");
    sim.solved = false;
    // The dialog's Compare With... > Baseline, as a line-by-line list.
    sim.raise(events::RAW_TEXT_DIFF_SHOWN);
}

#[test]
fn the_history_lesson_can_be_played() {
    let guide = guide_named("solving-history");
    let step = &guide.steps[2];
    assert_eq!(step.title, "Change the pavilion");
    assert_eq!(
        step.actions,
        ["Double-click the Angle cell of the Pavilion Main row, type 41 and press Enter."]
    );
    walk(
        "solving-history",
        vec![
            act(|sim| {
                sim.open_tab(InspectorTab::History);
                sim.open_history_view(HistoryView::Steps);
            }),
            act(|sim| sim.set_angle("Crown Main", "36")),
            act(|sim| {
                sim.set_angle("Pavilion Main", "41");
                let stored = sim.session.design.tiers[sim.row("Pavilion Main")].angle_deg;
                assert_eq!(stored.to_bits(), (-41.0_f64).to_bits());
            }),
            // The row under the top one: the step after the crown change.
            act(|sim| sim.jump(1)),
            // The Start row.
            act(|sim| sim.jump(0)),
            // The top row, the newest step.
            act(|sim| sim.jump(2)),
            act(Sim::undo),
            read(),
        ],
    );
}

#[test]
fn the_history_lesson_waits_for_the_steps_view() {
    let guide = guide_named("solving-history");
    let step = &guide.steps[0];
    assert_eq!(step.title, "Open the History tab");
    let mut sim = Sim::start(&guide.starting_state);
    sim.open_tab(InspectorTab::History);
    assert!(!sim.met(&step.goal), "the view is not known yet");
    sim.open_history_view(HistoryView::Variants);
    assert!(!sim.met(&step.goal), "another view is not Steps");
    sim.open_history_view(HistoryView::Trials);
    assert!(!sim.met(&step.goal), "another view is not Steps");
    sim.open_history_view(HistoryView::Steps);
    assert!(
        sim.met(&step.goal),
        "the History tab on Steps meets the step"
    );
}

/// The Baseline lessons reach Set as Baseline, Compare... and Compare Visually... through the
/// command bar's Baseline menu; no solving lesson names a command-bar button that is not there.
#[test]
fn the_baseline_lessons_reach_both_actions_through_the_baseline_menu() {
    let mut set_steps = 0;
    let mut compare_steps = 0;
    for id in ["solving-snapshot-compare", "solving-raw-text"] {
        let guide = guide_named(id);
        for step in &guide.steps {
            let waited = step.goal.events();
            let sets = waited.contains(&events::SNAPSHOT_TAKEN);
            let compares = waited.contains(&events::COMPARE_OPENED)
                || waited.contains(&events::COMPARE_WINDOW_OPENED);
            if !sets && !compares {
                continue;
            }
            let at = format!("{id} / {:?}", step.title);
            assert!(
                step.actions
                    .iter()
                    .any(|action| action.contains("Baseline menu")),
                "{at}: no action opens the Baseline menu: {:?}",
                step.actions
            );
            if sets {
                set_steps += 1;
                assert!(
                    step.actions
                        .iter()
                        .any(|action| action.contains("click Set as Baseline")),
                    "{at}: the Set step does not click Set as Baseline: {:?}",
                    step.actions
                );
            }
            if compares {
                compare_steps += 1;
                assert!(
                    step.actions
                        .iter()
                        .any(|action| action.contains("click Compare...")),
                    "{at}: the compare step does not click Compare...: {:?}",
                    step.actions
                );
            }
        }
    }
    assert_eq!(
        (set_steps, compare_steps),
        (2, 2),
        "both lessons set and compare a Baseline"
    );
    for guide in super::all_guides() {
        for step in &guide.steps {
            for field in step.fields() {
                let text = step.text(field);
                for old in ["click Set Baseline", "Compare to Baseline, next to"] {
                    assert!(
                        !text.contains(old),
                        "{} / {:?} {field:?} names {old:?}: {text:?}",
                        guide.id,
                        step.title
                    );
                }
            }
        }
    }
}

#[test]
fn two_changes_are_two_rows_and_a_jump_dims_the_ones_it_goes_past() {
    let mut sim = Sim::start(&StartingState::Template(RICH));
    assert!(
        sim.session.history_entries().is_empty(),
        "a new design has only Start"
    );
    sim.set_angle("Crown Main", "36");
    sim.set_angle("Pavilion Main", "41");
    let entries = sim.session.history_entries();
    assert_eq!(entries.len(), 2, "one row for each change");
    assert!(entries.iter().all(|entry| !entry.undone));
    sim.jump(1);
    let entries = sim.session.history_entries();
    assert_eq!(entries.len(), 2, "a jump loses nothing");
    assert!(
        !entries[0].undone && entries[1].undone,
        "the top row reads undone"
    );
    assert_eq!(sim.session.history_position(), 1);
}

#[test]
fn a_new_change_after_a_jump_drops_the_steps_that_were_gone_past() {
    let mut sim = Sim::start(&StartingState::Template(RICH));
    sim.set_angle("Crown Main", "36");
    sim.set_angle("Pavilion Main", "41");
    sim.jump(1);
    sim.set_angle("Crown Main", "37");
    assert_eq!(
        sim.session.history_entries().len(),
        2,
        "the undone pavilion step is dropped from the list"
    );
    assert!(
        sim.session
            .history_entries()
            .iter()
            .all(|entry| !entry.undone)
    );
}

#[test]
fn the_variants_lesson_can_be_played() {
    walk(
        "solving-variants",
        vec![
            act(|sim| {
                sim.open_tab(InspectorTab::History);
                sim.open_history_view(HistoryView::Variants);
            }),
            act(|sim| {
                let design = sim.session.design.clone();
                sim.variants.push(design);
                sim.raise(events::VARIANT_SAVED);
            }),
            act(|sim| sim.set_angle("Crown Main", "38")),
            act(|sim| {
                let design = sim.session.design.clone();
                sim.variants.push(design);
                sim.raise(events::VARIANT_SAVED);
            }),
            // Open on the older row: the variant's whole schedule replaces the design's.
            act(|sim| {
                let state = ScheduleState::of(&sim.variants[0]);
                sim.apply(Edit::ReplaceSchedule(Box::new(state)));
            }),
            act(Sim::undo),
            act(|sim| sim.raise(events::VARIANTS_COMPARED)),
            read(),
        ],
    );
}

#[test]
fn the_variants_step_is_judged_from_the_view_shown() {
    let guide = guide_named("solving-variants");
    let step = &guide.steps[0];
    assert_eq!(step.title, "Open the Variants view");
    let mut sim = Sim::start(&guide.starting_state);
    sim.open_tab(InspectorTab::History);
    assert!(!sim.met(&step.goal), "the view is not known yet");
    sim.open_history_view(HistoryView::Steps);
    assert!(!sim.met(&step.goal), "Steps is not the Variants view");
    sim.open_history_view(HistoryView::Variants);
    assert!(
        sim.met(&step.goal),
        "the History tab on Variants meets the step"
    );
}

#[test]
fn opening_a_variant_is_one_undo_step_and_brings_the_crown_back() {
    let mut sim = Sim::start(&StartingState::Template(RICH));
    let first = ScheduleState::of(&sim.session.design);
    sim.set_angle("Crown Main", "38");
    sim.apply(Edit::ReplaceSchedule(Box::new(first)));
    let crown = sim.row("Crown Main");
    assert!((sim.session.design.tiers[crown].angle_deg - 34.5).abs() < 1e-9);
    sim.undo();
    assert!((sim.session.design.tiers[crown].angle_deg - 38.0).abs() < 1e-9);
}

#[test]
fn the_snapshot_lesson_names_the_grading_tray_in_the_compare_window() {
    let guide = guide_named("solving-snapshot-compare");
    let step = guide.steps.last().expect("final reading step");
    assert_eq!(step.title, "Read the compare window");
    assert_eq!(
        step.actions[2],
        "The table under the stones gives each side's table-up brilliance, windowing, extinction, \
         fire and scintillation under Grading Tray lighting in its own material, regardless of \
         the pictures above. The separate Tilt Average rows combine views over the angle range \
         shown in their heading. The table calls each change better, worse or same."
    );
    assert!(
        !step
            .actions
            .join(" ")
            .contains("lighting chosen in the viewport")
    );
}

#[test]
fn the_snapshot_lesson_can_be_played() {
    walk(
        "solving-snapshot-compare",
        vec![
            act(|sim| sim.raise(events::SNAPSHOT_TAKEN)),
            act(|sim| sim.set_angle("Crown Main", "36")),
            act(|sim| sim.raise(events::COMPARE_OPENED)),
            act(|sim| sim.raise(events::COMPARE_WINDOW_OPENED)),
            read(),
        ],
    );
}

#[test]
fn the_compare_table_reads_changed_for_the_crown_and_same_for_the_rest() {
    let mut sim = Sim::start(&StartingState::Template(RICH));
    let before = sim.session.design.clone();
    let baseline = DesignSnapshot {
        solved: Some(before.solve().expect("the Baseline solves")),
        design: before,
        label: "Before editing Crown Main".to_owned(),
        origin: crate::snapshot::SnapshotOrigin::Taken,
    };
    sim.set_angle("Crown Main", "36");
    let after = &sim.session.design;
    let after_solved = after.solve().expect("the design solves");
    let rows = compare_rows(&baseline, after, Some(&after_solved));
    assert_eq!(rows.len(), after.tiers.len());
    let crown = sim.row("Crown Main");
    assert_eq!(rows[crown].position_after, Some(crown));
    assert!(rows[crown].name.trim().eq_ignore_ascii_case("Crown Main"));
    assert_eq!(rows[crown].old_angle, "34.50\u{b0}");
    assert_eq!(rows[crown].new_angle, "36.00\u{b0}");
    for row in &rows {
        let wanted = if row.name.trim().eq_ignore_ascii_case("Crown Main") {
            "Changed"
        } else {
            "Same"
        };
        assert_eq!(row.status.label(), wanted, "{}", row.name);
    }
}

#[test]
fn the_raw_text_lesson_can_be_played() {
    walk(
        "solving-raw-text",
        vec![
            act(|sim| sim.raise(events::SNAPSHOT_TAKEN)),
            act(edit_crown_as_text),
            act(Sim::undo),
            read(),
        ],
    );
}

#[test]
fn the_raw_text_lesson_states_how_apply_matches_tiers() {
    let guide = guide_named("solving-raw-text");
    let step = guide
        .steps
        .iter()
        .find(|step| step.title == "Edit the instructions as text")
        .expect("the text edit step");
    assert_eq!(
        step.why,
        "Apply is one undo step. Apply pairs the text's lines with the design's tiers: a line \
         equal in every field first, then a line by its non-empty name (preferring the same angle \
         and indices), then a renamed line by its angle and indices, and finally the same position \
         when no tier was added or removed. A tier the text keeps retains its note, offset, target \
         and relation unless the change contradicts them. The text never holds the preform, the \
         material or the girdle size, and Apply never changes them. Revert writes the text again \
         from the design, and closing with edits that were not applied asks first."
    );
    // Behaviour the sentence states: a renamed line pairs with its own tier by its angle and
    // indices, so the tier keeps its id and its note.
    let sim = Sim::start(&StartingState::Template(RICH));
    let mut design = sim.session.design.clone();
    let crown = sim.row("Crown Main");
    design
        .tier_notes
        .insert(crown, "polish with care".to_owned());
    let base = text_of(&design);
    let edited = base.replace("Crown_Main", "Crown_Main_Renamed");
    assert_ne!(base, edited, "the text writes the tier's name");
    let plan = plan_apply(&design, &base, &edited, &[]).expect("the text can be used");
    assert_eq!(plan.state.tier_ids[crown], design.tier_ids[crown]);
    assert_eq!(
        plan.state.tier_notes.get(&crown).map(String::as_str),
        Some("polish with care")
    );
    assert_eq!(plan.state.tiers[crown].name, "Crown_Main_Renamed");
}

#[test]
fn the_text_has_the_line_the_lesson_tells_the_learner_to_edit() {
    let sim = Sim::start(&StartingState::Template(RICH));
    let text = text_of(&sim.session.design);
    let crown_lines: Vec<&str> = text
        .lines()
        .filter(|line| line.contains("Crown_Main"))
        .collect();
    assert_eq!(crown_lines.len(), 1, "one line holds Crown_Main:\n{text}");
    assert!(
        crown_lines[0].starts_with("a 34.5 "),
        "the angle is the first number after the a: {}",
        crown_lines[0]
    );
    assert_eq!(
        text.matches("a 34.5 ").count(),
        1,
        "no other tier starts with that angle"
    );
}

#[test]
fn the_text_comparison_shows_the_changed_line_as_added_and_removed() {
    let sim = Sim::start(&StartingState::Template(RICH));
    let base = text_of(&sim.session.design);
    let edited = base.replace("a 34.5 ", "a 36 ");
    let diff = diff_lines(&base, &edited);
    assert_eq!(diff.added, 1, "the new line is marked added");
    assert_eq!(diff.removed, 1, "the old line is marked removed");
    assert!(diff.same > 0, "the rest is unchanged and folded");
}
