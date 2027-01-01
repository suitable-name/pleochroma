//! Walks of the lessons in `tiers/editing.rs`.

use super::{Sim, act, guide_named, read, walk, walk_from};
use crate::{
    cut_sheet::{SheetDetails, SheetLayout, SheetMaterials},
    guide::{GoalContext, StartingState, TIERS_MULTI_SELECTED, goal_met},
};
use pleochroma_cut_core::Edit;

#[test]
fn a_cheater_offset_is_set_and_cleared() {
    let sim = walk(
        "tiers-cheater-offset",
        vec![
            read(),
            act(|sim| {
                let index = sim.row("Crown Main");
                sim.apply(Edit::SetCheaterOffset {
                    index,
                    offset_deg: Some(0.5),
                });
            }),
            act(|sim| {
                let index = sim.row("Crown Main");
                sim.apply(Edit::SetCheaterOffset {
                    index,
                    offset_deg: None,
                });
            }),
        ],
    );
    assert_eq!(
        sim.session.design.cheater_offset_deg(sim.row("Crown Main")),
        None
    );
}

#[test]
fn a_tier_note_is_written_and_cleared() {
    let sim = walk(
        "tiers-tier-notes",
        vec![
            act(|sim| {
                let index = sim.row("Pavilion Main");
                sim.apply(Edit::SetTierNote {
                    index,
                    note: Some("check the meet here".to_owned()),
                });
            }),
            act(|sim| {
                let index = sim.row("Pavilion Main");
                sim.apply(Edit::SetTierNote { index, note: None });
            }),
            read(),
        ],
    );
    assert_eq!(sim.session.design.tier_note(sim.row("Pavilion Main")), None);
}

/// The lesson's first step says that the cutting sheet prints the note with the tier.
#[test]
fn the_cutting_sheet_prints_the_note_of_the_lesson() {
    walk(
        "tiers-tier-notes",
        vec![
            act(|sim| {
                let index = sim.row("Pavilion Main");
                sim.apply(Edit::SetTierNote {
                    index,
                    note: Some("check the meet here".to_owned()),
                });
            }),
            act(|sim| {
                let design = &sim.session.design;
                let solved = design.solve().expect("the lesson's design solves");
                let sheet = SheetLayout::build(
                    design,
                    &solved,
                    SheetMaterials::default(),
                    &SheetDetails::default(),
                )
                .expect("the sheet builds");
                let printed = sheet
                    .pavilion_lines()
                    .into_iter()
                    .filter(|line| line.instruction.ends_with("check the meet here"))
                    .count();
                assert_eq!(printed, 1);
                let index = sim.row("Pavilion Main");
                sim.apply(Edit::SetTierNote { index, note: None });
            }),
            read(),
        ],
    );
}

#[test]
fn a_duplicate_sits_below_its_source_and_can_be_changed() {
    let sim = walk(
        "tiers-duplicate",
        vec![
            act(|sim| {
                let row = sim.row("Crown Main");
                sim.session
                    .duplicate_tier(row)
                    .expect("the tier duplicates")
                    .expect("the tier exists");
            }),
            act(|sim| sim.set_angle("Crown Main (2)", "30")),
            read(),
        ],
    );
    assert_eq!(
        sim.row("Crown Main (2)"),
        sim.row("Crown Main") + 1,
        "the copy sits right below the original"
    );
}

#[test]
fn moving_a_tier_changes_the_cutting_order() {
    let sim = walk(
        "tiers-move",
        vec![
            act(|sim| {
                let row = sim.row("Girdle");
                sim.session
                    .move_tier(row, -1)
                    .expect("the tier moves")
                    .expect("the tier is not at the top");
            }),
            act(|sim| {
                let row = sim.row("Pavilion Main");
                sim.session
                    .move_tier(row, -1)
                    .expect("the tier moves")
                    .expect("the tier is not at the top");
            }),
            read(),
        ],
    );
    assert_eq!(sim.row("Pavilion Main"), 0);
    assert!(
        sim.row("Girdle") < sim.row("Crown Main"),
        "the girdle stays above the crown"
    );
}

#[test]
fn a_removed_tier_comes_back_with_undo() {
    walk(
        "tiers-delete",
        vec![
            act(|sim| {
                let row = sim.row("Table");
                sim.session
                    .remove_tier(row)
                    .expect("nothing meets the table");
            }),
            act(Sim::undo),
            read(),
        ],
    );
}

#[test]
fn picking_two_tiers_needs_the_event_and_the_exact_live_pair() {
    let guide = guide_named("tiers-multi-select");
    let goal = &guide.steps[0].goal;
    let mut sim = Sim::start(&guide.starting_state);
    let crown = sim.row("Crown Main");
    let pavilion = sim.row("Pavilion Main");
    let table = sim.row("Table");

    sim.session.multi_selected = [crown, pavilion].into();
    assert!(!sim.met(goal), "the pair alone is not a new gesture");
    sim.events.push(TIERS_MULTI_SELECTED.to_owned());
    let unknown = GoalContext::new(&sim.session.design).events(&sim.events);
    assert!(!goal_met(goal, &unknown), "an event without a live report");
    sim.session.multi_selected = [crown, table].into();
    assert!(!sim.met(goal), "two rows, but the wrong pair");
    sim.session.multi_selected = [crown, pavilion].into();
    assert!(sim.met(goal), "the taught pair and the event");

    // The event remains in the current step even as the tick boxes change.
    sim.session.multi_selected.insert(table);
    assert!(!sim.met(goal), "the pair plus another row");
    sim.session.multi_selected.remove(&table);
    sim.session.multi_selected.remove(&crown);
    assert!(!sim.met(goal), "only one tick left");
    sim.session.multi_selected.clear();
    assert!(!sim.met(goal), "stale event after Clear");
}

#[test]
fn a_group_of_tiers_is_offset_and_deleted_together() {
    let guide = guide_named("tiers-multi-select");
    assert_eq!(
        guide.steps[2].why,
        "Delete removes the group in one Undo step. Press Ctrl+Z to bring both tiers back together."
    );
    let mut sim = Sim::start(&guide.starting_state);
    let crown = sim.row("Crown Main");
    let pavilion = sim.row("Pavilion Main");
    let girdle = sim.row("Girdle");
    let table = sim.row("Table");
    sim.apply(Edit::Batch(vec![
        Edit::SetTierNote {
            index: crown,
            note: Some("polish last".to_owned()),
        },
        Edit::SetCheaterOffset {
            index: pavilion,
            offset_deg: Some(0.5),
        },
    ]));
    assert_eq!(sim.session.history_position(), 1);
    let original = sim.session.design.clone();
    assert_eq!(original.tier_note(crown), Some("polish last"));
    assert_eq!(original.cheater_offset_deg(pavilion), Some(0.5));
    let mut offset = original.clone();
    offset.tiers[crown].angle_deg = 35.5;
    offset.tiers[pavilion].angle_deg = -41.0;
    let mut sim = walk_from(
        &guide,
        sim,
        vec![
            act(|sim| {
                let crown = sim.row("Crown Main");
                let pavilion = sim.row("Pavilion Main");
                sim.session.multi_selected.extend([crown, pavilion]);
                sim.events.push(TIERS_MULTI_SELECTED.to_owned());
                assert_eq!(sim.session.history_position(), 1);
            }),
            act(|sim| {
                let group: Vec<usize> = sim.session.multi_selected.iter().copied().collect();
                let now = sim.tick();
                sim.session
                    .nudge_displayed_angles(&group, 1.0, now)
                    .expect("the offset applies");
                assert_eq!(sim.session.history_position(), 2);
            }),
            act(|sim| {
                let removed = sim
                    .session
                    .remove_multi_selected()
                    .expect("nothing else meets the group")
                    .expect("the group was selected");
                assert_eq!(removed.count, 2);
                assert_eq!(sim.session.history_position(), 3);
            }),
            read(),
        ],
    );
    let remaining = &sim.session.design;
    let names: Vec<_> = remaining
        .tiers
        .iter()
        .map(|tier| tier.name.as_str())
        .collect();
    assert_eq!(names, ["Girdle", "Table"]);
    assert_eq!(remaining.tiers[0], original.tiers[girdle]);
    assert_eq!(remaining.tiers[1], original.tiers[table]);
    assert_eq!(
        remaining.tier_ids,
        [original.tier_ids[girdle], original.tier_ids[table]]
    );
    assert!(sim.session.multi_selected.is_empty());

    sim.undo();
    assert_eq!(sim.session.history_position(), 2);
    assert_eq!(sim.session.design.tier_ids, original.tier_ids);
    assert_eq!(sim.session.design, offset);
    sim.undo();
    assert_eq!(sim.session.history_position(), 1);
    assert_eq!(sim.session.design.tier_ids, original.tier_ids);
    assert_eq!(sim.session.design, original);
}

/// The delete lesson's check quotes the note the tier table shows after the removal, which the
/// session builds from the removed tier itself; the step that removes a tier others meet quotes
/// the removal question's title.
#[test]
fn the_delete_step_quotes_the_toast() {
    let mut sim = Sim::start(&StartingState::Template(5));
    let row = sim.row("Table");
    let removed = sim
        .session
        .remove_tier(row)
        .expect("nothing meets the table");
    assert_eq!(
        removed.toast_text(),
        "Removed Table (1 facet), Undo",
        "one facet takes the singular"
    );
    let guide = guide_named("tiers-delete");
    let step = guide
        .steps
        .iter()
        .find(|step| step.title == "Remove a tier")
        .expect("the delete step");
    assert!(
        step.check.contains(&removed.toast_text()),
        "the step quotes the note {:?}: {:?}",
        removed.toast_text(),
        step.check
    );
    let warning = guide
        .steps
        .iter()
        .find(|step| step.title == "Removing a tier others meet")
        .expect("the warning step");
    assert!(
        warning
            .actions
            .iter()
            .any(|action| action.contains(crate::session::REMOVE_ANYWAY_TITLE)),
        "the step quotes the question's title {:?}: {:?}",
        crate::session::REMOVE_ANYWAY_TITLE,
        warning.actions
    );
    assert_eq!(crate::session::REMOVE_ANYWAY_TITLE, "Remove Anyway?");
    assert_eq!(
        crate::session::removal_toast_text("Girdle", 16),
        "Removed Girdle (16 facets), Undo",
        "more than one facet takes the plural"
    );
}
