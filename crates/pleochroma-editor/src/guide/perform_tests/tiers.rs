//! What Next must do in each tiers lesson. The titles are the syllabus, independent of
//! the recipe table, derived recipes and skip list. The one file open is checked separately.

use super::{Guide, Perform, Sim, guide_named, static_guides, walk};
use crate::{
    guide::{
        ConcaveEntry, FacetAction, GuideStep, TierAction, resolve_concave,
        tutorials::lesson_fixtures::make_imported,
    },
    loading::{ConcaveTierFormFields, concave_tier_form_fields},
};
use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_cut_core::{
    Design, Edit,
    design::{ConcaveTool, ToolMotion},
};
use std::collections::BTreeSet;

const ADOPT: &str = "tiers-adopt-imported-meets";
const OPEN: &str = "Open an imported design";

const REQUIRED: [(&str, &[&str]); 24] = [
    (
        "tiers-add-a-tier",
        &["Add the girdle", "Add a pavilion tier", "Add a crown tier"],
    ),
    (
        "tiers-edit-a-tier",
        &[
            "Change an angle",
            "Rename it",
            "Change what it meets",
            "Take it back with Undo",
        ],
    ),
    (
        "tiers-index-shorthands",
        &[
            "Count with start:step:stop",
            "Repeat with a fold count",
            "Start a ring anywhere",
        ],
    ),
    (
        "tiers-facet-chips",
        &[
            "Add a facet",
            "Remove a facet",
            "Detach one facet",
            "Remove only that facet",
            "Rotate the tier",
            "Mirror the tier",
        ],
    ),
    (
        "tiers-quick-add",
        &[
            "Quick add a girdle",
            "Quick add a table",
            "Quick add a culet",
        ],
    ),
    (
        "tiers-inline-angle",
        &[
            "Edit an angle in the table",
            "Nudge with the keys",
            "Nudge with the mouse wheel",
        ],
    ),
    (
        "tiers-meets-named-facets",
        &[
            "Meet a named facet",
            "Let the solver choose",
            "Rename a facet others meet",
        ],
    ),
    (
        "tiers-meets-pick-corner",
        &["Leave the table to the solver", "Pick the corner"],
    ),
    (
        "tiers-meets-mm-targets",
        &[
            "Give the stone a size",
            "Cut to a depth",
            "Set the table width",
            "Set the girdle thickness",
        ],
    ),
    (ADOPT, &["Adopt one tier", "Adopt the rest at once"]),
    (
        "tiers-pin-to-mast",
        &["Let the solver decide a depth", "Pin the solved depth"],
    ),
    (
        "tiers-step-series",
        &["Generate a crown ladder", "Edit one rung"],
    ),
    (
        "tiers-linked-series",
        &[
            "Generate a linked ladder",
            "Move the first rung",
            "Free a rung",
        ],
    ),
    (
        "tiers-mirror-to-other-block",
        &[
            "Mirror the pavilion to the crown side",
            "Mirror a crown tier",
        ],
    ),
    (
        "tiers-relations",
        &[
            "Make Pavilion Main follow Crown Main",
            "Move the driver",
            "Stop following",
        ],
    ),
    (
        "tiers-arithmetic",
        &[
            "Calculate an angle",
            "Calculate a scale value",
            "Calculate a facet position",
        ],
    ),
    ("tiers-cheater-offset", &["Set an offset", "Clear it"]),
    ("tiers-tier-notes", &["Add a note", "Clear the note"]),
    ("tiers-duplicate", &["Duplicate a tier", "Change the copy"]),
    ("tiers-move", &["Move a tier up", "Put the pavilion first"]),
    ("tiers-delete", &["Remove a tier", "Take it back"]),
    (
        "tiers-multi-select",
        &[
            "Pick two tiers",
            "Offset them together",
            "Delete them together",
        ],
    ),
    (
        "tiers-concave-cylinder-cone",
        &["Add a cylinder groove", "Add a cone"],
    ),
    (
        "tiers-concave-sphere-disc",
        &[
            "Add a sphere dimple",
            "Add a disc",
            "Switch a tool to plunge",
        ],
    ),
];

#[test]
fn every_tiers_lesson_performs_all_its_named_actions() {
    let guides = static_guides();
    let mut ids: Vec<_> = guides
        .iter()
        .map(|guide| guide.id.as_str())
        .filter(|id| id.starts_with("tiers-"))
        .collect();
    let mut required = REQUIRED.map(|(id, _)| id);
    ids.sort_unstable();
    required.sort_unstable();
    assert_eq!(ids, required);

    let mut total = 0;
    for (id, titles) in REQUIRED {
        let guide = guides.iter().find(|guide| guide.id == id).expect(id);
        let mut actions = guide.steps.iter().filter(|step| !step.is_manual());
        if id == ADOPT {
            let open = actions.next().expect("the file open");
            assert_eq!(open.title, OPEN);
            assert_eq!(open.perform, None);
        }
        let names: Vec<_> = actions.map(|step| step.title.as_str()).collect();
        assert_eq!(names, titles, "{id}");
        let walked = walk(guide).unwrap_or_else(|message| panic!("{message}"));
        assert_eq!(walked.stopped, None, "{id}");
        assert_eq!(walked.verified, titles.len(), "{id}");
        total += walked.verified;
    }
    assert_eq!(total, 66);
}

#[test]
fn losing_any_one_tiers_recipe_fails_the_walk_at_that_action() {
    let mut guides = static_guides();
    let mut removed = 0;
    for (id, titles) in REQUIRED {
        let guide = guides.iter_mut().find(|guide| guide.id == id).expect(id);
        for &title in titles {
            let index = guide
                .steps
                .iter()
                .position(|step| step.title == title)
                .expect(title);
            let recipe = guide.steps[index].perform.take().expect(title);
            let Err(message) = walk(guide) else {
                panic!("{id} accepted a missing recipe for {title}");
            };
            assert!(
                message.contains(title) && message.contains("no recipe"),
                "{message}"
            );
            guide.steps[index].perform = Some(recipe);
            removed += 1;
        }
    }
    assert_eq!(removed, 66);
}

fn start(id: &str) -> (Guide, Sim) {
    let guide = guide_named(id);
    let sim = Sim::start(&guide.starting_state).expect("the lesson starts");
    (guide, sim)
}

fn play(sim: &mut Sim, step: &GuideStep) {
    sim.events.clear();
    assert!(!sim.met(&step.goal), "{} already met", step.title);
    let recipe = step.perform.as_ref().expect("a recipe");
    assert!(sim.play(recipe).expect("the recipe is accepted"));
    assert!(sim.met(&step.goal), "{} still unmet", step.title);
}

#[test]
fn each_move_of_the_move_lesson_changes_the_order() {
    let (guide, mut sim) = start("tiers-move");
    for step in &guide.steps[..2] {
        let Some(Perform::Sequence(parts)) = &step.perform else {
            panic!("{} has no sequence", step.title);
        };
        let moves = parts
            .iter()
            .filter(|part| matches!(part, Perform::Command(id) if id == super::CMD_MOVE_UP))
            .count();
        assert_eq!(moves, 1, "{}", step.title);
        let before = sim.session.history_position();
        play(&mut sim, step);
        assert_eq!(sim.session.history_position() - before, moves, "{}", step.title);
    }
    assert_eq!(
        super::tier_position(&sim.session.design, "Pavilion Main"),
        Some(0)
    );
    sim.session
        .undo()
        .expect("undo succeeds")
        .expect("one edit");
    assert_eq!(
        super::tier_position(&sim.session.design, "Girdle"),
        Some(0)
    );
}

fn undo_to(sim: &mut Sim, expected: &Design) {
    sim.session
        .undo()
        .expect("undo succeeds")
        .expect("one edit");
    assert_eq!(&sim.session.design, expected);
}

const BOTH: &[f64] = &[
    0.0, 6.0, 12.0, 18.0, 24.0, 30.0, 36.0, 42.0, 48.0, 54.0, 60.0, 66.0, 72.0, 78.0, 84.0, 90.0,
];
const MAIN: &[f64] = &[0.0, 12.0, 24.0, 36.0, 48.0, 60.0, 72.0, 84.0];

fn chip(action: FacetAction) -> Perform {
    Perform::TierAction(TierAction::Facet {
        tier: "Crown Main".to_owned(),
        action,
    })
}

#[test]
fn six_chip_actions_change_the_expected_facets_one_edit_at_a_time() {
    let (guide, mut sim) = start("tiers-facet-chips");
    let row = sim.row("Crown Main").expect("the crown");
    let mut before = Vec::new();
    let cases: [(FacetAction, &[f64], &[f64]); 6] = [
        (FacetAction::Add("6".to_owned()), BOTH, &[]),
        (FacetAction::Remove(6.0), MAIN, &[]),
        (FacetAction::Detach(84.0), MAIN, &[84.0]),
        (FacetAction::RemoveDetached(84.0), &MAIN[..7], &[]),
        (
            FacetAction::Rotate(6.0),
            &[6.0, 18.0, 30.0, 42.0, 54.0, 66.0, 78.0],
            &[],
        ),
        (
            FacetAction::Mirror,
            &[18.0, 30.0, 42.0, 54.0, 66.0, 78.0, 90.0],
            &[],
        ),
    ];
    for (index, (action, indices, detached)) in cases.into_iter().enumerate() {
        let step = &guide.steps[index];
        assert_eq!(step.perform, Some(chip(action)), "{}", step.title);
        before.push(sim.session.design.clone());
        play(&mut sim, step);
        let crown = &sim.session.design.tiers[row];
        let mut positions = crown.indices.clone();
        positions.sort_by(f64::total_cmp);
        assert_eq!(positions, indices, "{}", step.title);
        assert_eq!(crown.detached, detached, "{}", step.title);
        assert_eq!(sim.session.history_position(), index + 1);
    }
    for design in before.iter().rev() {
        undo_to(&mut sim, design);
    }
}

#[test]
fn undoing_detach_prevents_remove_only_that_facet_from_removing_the_ring() {
    let (guide, mut sim) = start("tiers-facet-chips");
    play(&mut sim, &guide.steps[0]);
    play(&mut sim, &guide.steps[1]);
    let attached = sim.session.design.clone();
    play(&mut sim, &guide.steps[2]);
    undo_to(&mut sim, &attached);
    let remove = guide.steps[3].perform.as_ref().expect("remove one facet");
    assert_refused(&mut sim, remove);
    // The refusal also leaves Redo available. Restore the detach and remove the single chip.
    sim.session
        .redo()
        .expect("redo succeeds")
        .expect("the detach");
    play(&mut sim, &guide.steps[3]);
}

#[test]
fn arithmetic_add_evaluates_the_literal_expression_on_the_crown() {
    let (guide, mut sim) = start("tiers-arithmetic");
    play(&mut sim, &guide.steps[0]);
    play(&mut sim, &guide.steps[1]);
    let before = sim.session.design.clone();
    let step = &guide.steps[2];
    assert_eq!(
        step.perform,
        Some(chip(FacetAction::Add("96/16".to_owned())))
    );
    play(&mut sim, step);
    let row = sim.row("Crown Main").expect("the crown");
    let mut positions = sim.session.design.tiers[row].indices.clone();
    positions.sort_by(f64::total_cmp);
    assert_eq!(positions, BOTH);
    assert_eq!(sim.session.history_position(), 3);
    undo_to(&mut sim, &before);
}

#[test]
fn adoption_continues_after_open_and_preserves_the_pavilion_anchor() {
    let (guide, mut sim) = start(ADOPT);
    let open = &guide.steps[0];
    assert_eq!(open.title, OPEN);
    assert!(!sim.met(&open.goal));
    let adopt = guide.steps[1].perform.as_ref().expect("single adoption");
    assert_refused(&mut sim, adopt);
    make_imported(&mut sim.session);
    assert!(sim.met(&open.goal));
    assert_eq!(sim.session.history_position(), 0);
    let loaded = sim.session.design.clone();
    let mut expected = loaded.clone();
    let crown = sim.row("Crown Main").expect("the crown");
    let star = sim.row("Star").expect("the star");
    let named = MeetConstraint::MeetNamed(vec!["Girdle".to_owned()]);
    assert_eq!(
        guide.steps[1].perform,
        Some(Perform::TierAction(TierAction::AdoptOne))
    );
    play(&mut sim, &guide.steps[1]);
    expected.tiers[crown].constraint.clone_from(&named);
    assert_eq!(sim.session.design, expected);
    assert_eq!(sim.session.history_position(), 1);
    let single = expected.clone();
    play(&mut sim, &guide.steps[2]);
    expected.tiers[star].constraint = named;
    assert_eq!(sim.session.design, expected);
    assert_eq!(sim.session.history_position(), 2);
    undo_to(&mut sim, &single);
    undo_to(&mut sim, &loaded);
}

#[test]
fn pin_uses_the_mast_solved_after_setting_the_named_meet() {
    let (guide, mut sim) = start("tiers-pin-to-mast");
    let pin = guide.steps[1].perform.as_ref().expect("pin to mast");
    assert_refused(&mut sim, pin);
    play(&mut sim, &guide.steps[0]);
    let before = sim.session.design.clone();
    let row = sim.row("Upper Girdle").expect("the upper girdle");
    let mast = before.solve().expect("the named meet solves")[row].mast;
    assert_eq!(
        guide.steps[1].perform,
        Some(Perform::TierAction(TierAction::PinSolved(
            "Upper Girdle".to_owned()
        )))
    );
    play(&mut sim, &guide.steps[1]);
    assert_eq!(
        sim.session.design.tiers[row].constraint,
        MeetConstraint::ScaleReference(mast)
    );
    assert_eq!(sim.session.history_position(), 2);
    undo_to(&mut sim, &before);
}

fn group_with_notes() -> (Guide, Sim) {
    let (guide, mut sim) = start("tiers-multi-select");
    assert_eq!(sim.session.history_position(), 0);
    let notes = [
        ("Crown Main", "polish last"),
        ("Pavilion Main", "check culet"),
        ("Table", "check width"),
    ];
    let edits = notes.map(|(name, note)| Edit::SetTierNote {
        index: sim.row(name).expect(name),
        note: Some(note.to_owned()),
    });
    sim.apply(Edit::Batch(edits.into())).expect("add the notes");
    for (name, note) in notes {
        assert_eq!(
            sim.session.design.tier_note(sim.row(name).expect(name)),
            Some(note)
        );
    }
    (guide, sim)
}

#[test]
fn selection_is_transient_and_offset_and_delete_each_take_one_undo() {
    let (guide, mut sim) = group_with_notes();
    let base = sim.session.history_position();
    let original = sim.session.design.clone();
    let crown = sim.row("Crown Main").expect("the crown");
    let pavilion = sim.row("Pavilion Main").expect("the pavilion");
    let girdle = sim.row("Girdle").expect("the girdle");
    let table = sim.row("Table").expect("the table");
    let selected = BTreeSet::from([crown, pavilion]);
    // A previous tick must not become an extra row in either batch operation.
    sim.session.multi_selected.insert(girdle);
    let pair = ["Crown Main".to_owned(), "Pavilion Main".to_owned()];
    assert_eq!(
        guide.steps[0].perform,
        Some(Perform::TierAction(TierAction::SelectPair(pair.clone())))
    );
    play(&mut sim, &guide.steps[0]);
    assert_eq!(sim.events, ["tiers_multi_selected"]);
    assert_eq!(sim.session.multi_selected, selected);
    assert_eq!(sim.session.history_position(), base);
    assert_eq!(sim.session.design, original);
    assert_eq!(sim.session.design.tier_ids, original.tier_ids);

    let mut offset = original.clone();
    offset.tiers[crown].angle_deg = 35.5;
    offset.tiers[pavilion].angle_deg = -41.0;
    assert_eq!(
        guide.steps[1].perform,
        Some(Perform::TierAction(TierAction::OffsetSelected {
            tiers: pair.clone(),
            degrees: 1.0,
        }))
    );
    play(&mut sim, &guide.steps[1]);
    assert_eq!(sim.events, [] as [String; 0]);
    assert_eq!(sim.session.design, offset);
    assert_eq!(sim.session.multi_selected, selected);
    assert_eq!(sim.session.design.tier_ids, original.tier_ids);
    assert_eq!(sim.session.history_position(), base + 1);

    assert_eq!(
        guide.steps[2].perform,
        Some(Perform::TierAction(TierAction::DeleteSelected(pair)))
    );
    play(&mut sim, &guide.steps[2]);
    let tiers = &sim.session.design.tiers;
    assert_eq!(tiers.len(), 2);
    assert_eq!(tiers[0], original.tiers[girdle]);
    assert_eq!(tiers[1], original.tiers[table]);
    assert_eq!(
        sim.session.design.tier_ids,
        [original.tier_ids[girdle], original.tier_ids[table]]
    );
    assert_eq!(sim.session.design.tier_note(1), Some("check width"));
    assert_eq!(sim.session.design.tier_notes.len(), 1);
    assert!(sim.session.multi_selected.is_empty());
    assert_eq!(sim.session.history_position(), base + 2);
    undo_to(&mut sim, &offset);
    assert_eq!(sim.session.history_position(), base + 1);
    assert_eq!(sim.session.design.tier_ids, original.tier_ids);
    assert!(sim.session.multi_selected.is_empty());
    undo_to(&mut sim, &original);
    assert_eq!(sim.session.history_position(), base);
    assert_eq!(sim.session.design.tier_ids, original.tier_ids);
}

#[test]
fn the_simulated_offset_is_the_real_edit() {
    let (guide, mut sim) = group_with_notes();
    let base = sim.session.history_position();
    let crown = sim.row("Crown Main").expect("the crown");
    let pavilion = sim.row("Pavilion Main").expect("the pavilion");
    let shown = |sim: &Sim| [crown, pavilion].map(|row| sim.session.design.tiers[row].angle_deg.abs());
    let original = shown(&sim);
    play(&mut sim, &guide.steps[0]);
    play(&mut sim, &guide.steps[1]);
    // The step's goal holds now, so the second press goes without `play`'s goal checks.
    let offset = guide.steps[1].perform.as_ref().expect("a recipe");
    assert!(sim.play(offset).expect("the recipe is accepted"));
    assert_eq!(sim.session.history_position(), base + 2);
    for (now, then) in shown(&sim).into_iter().zip(original) {
        assert!((now - then - 2.0).abs() < 1e-9, "{now} from {then}");
    }
}

fn assert_refused(sim: &mut Sim, recipe: &Perform) -> String {
    let before = sim.session.design.clone();
    let selected = sim.session.multi_selected.clone();
    let generation = sim.session.current_generation();
    let history = sim.session.history_position();
    let revisions = sim.session.history_revisions();
    let message = sim
        .play(recipe)
        .expect_err("the editor must refuse this gesture");
    assert_ne!(message, "");
    assert_eq!(sim.session.design, before);
    assert_eq!(sim.session.design.tier_ids, before.tier_ids);
    assert_eq!(sim.session.multi_selected, selected);
    assert_eq!(sim.session.current_generation(), generation);
    assert_eq!(sim.session.history_position(), history);
    assert_eq!(sim.session.history_revisions(), revisions);
    assert_eq!(sim.events, [] as [String; 0]);
    message
}

#[test]
fn offset_and_delete_refuse_an_incomplete_different_or_larger_group() {
    let (guide, mut sim) = group_with_notes();
    let crown = sim.row("Crown Main").expect("the crown");
    let pavilion = sim.row("Pavilion Main").expect("the pavilion");
    let table = sim.row("Table").expect("the table");
    for selected in [
        BTreeSet::new(),
        BTreeSet::from([crown]),
        BTreeSet::from([crown, table]),
        BTreeSet::from([crown, pavilion, table]),
    ] {
        sim.session.multi_selected = selected;
        for step in &guide.steps[1..=2] {
            assert_refused(&mut sim, step.perform.as_ref().expect("a batch action"));
        }
    }
}

#[test]
fn next_refuses_the_whole_delete_when_table_meets_one_selected_tier() {
    let (guide, mut sim) = group_with_notes();
    play(&mut sim, &guide.steps[0]);
    play(&mut sim, &guide.steps[1]);
    let offset = sim.session.design.clone();
    let history = sim.session.history_position();

    // Only Crown Main has a dependant. Removing Pavilion Main alone would succeed.
    sim.apply(Edit::SetConstraint {
        index: sim.row("Table").expect("the table"),
        constraint: MeetConstraint::MeetNamed(vec!["Crown Main".to_owned()]),
    })
    .expect("the table can meet the crown");
    let delete = &guide.steps[2];
    let message = assert_refused(&mut sim, delete.perform.as_ref().expect("group delete"));
    assert!(
        message.contains("still named as a meet target by") && message.contains("Table"),
        "{message}"
    );
    assert!(!sim.met(&delete.goal));

    // Undo just the dependency. The same selection and recipe now work.
    undo_to(&mut sim, &offset);
    assert_eq!(sim.session.history_position(), history);
    play(&mut sim, delete);
    assert_eq!(sim.session.history_position(), history + 1);
    undo_to(&mut sim, &offset);
}

const DISC: &str = "tiers-concave-sphere-disc";

fn learner_wheel() -> ConcaveTierFormFields {
    ConcaveTierFormFields {
        name: "Wheel".into(),
        angle_deg: "-44.00000000000001".into(),
        indices: "7.123456789012345, 43, 82.75".into(),
        instructions: "wide wheel".into(),
        tool: "DSC".into(),
        tool_azimuth_deg: "10".into(),
        y: "0.1".into(),
        diameter_ratio: "1.5".into(),
        tool_angle_deg: "90".into(),
        reciprocating: true,
        ..ConcaveTierFormFields::default()
    }
}

#[test]
fn the_plunge_recipe_keeps_what_the_learner_typed() {
    let (guide, mut sim) = start(DISC);
    play(&mut sim, &guide.steps[1]);
    sim.concave(None, &learner_wheel())
        .expect("add the learner's disc");
    assert!(sim.met(&guide.steps[2].goal));
    let before = sim.session.design.clone();
    let mut expected = before.concave_tiers.clone();
    assert_eq!(expected.len(), 2);
    assert_eq!(expected[1].name, "Wheel");
    assert_eq!(expected[1].motion, ToolMotion::Reciprocating);
    expected[1].motion = ToolMotion::Plunge;
    let plunge = &guide.steps[3];
    assert_eq!(plunge.title, "Switch a tool to plunge");
    assert_eq!(
        plunge.perform,
        Some(Perform::EditConcaveTier {
            tier: "Wheel".into(),
            change: ConcaveEntry::default().motion(ToolMotion::Plunge),
        })
    );
    play(&mut sim, plunge);
    assert_eq!(sim.session.design.concave_tiers, expected);
    let wheel = &sim.session.design.concave_tiers[1];
    assert_eq!(wheel.diameter_ratio.to_bits(), 1.5_f64.to_bits());
    assert_eq!(wheel.tool_azimuth_deg.to_bits(), 10.0_f64.to_bits());
    assert_eq!(wheel.displacement, [0.0, 0.1, 0.0]);
    assert_eq!(wheel.instructions, "wide wheel");
    undo_to(&mut sim, &before);
}

#[test]
fn a_concave_edit_resolves_against_the_row() {
    let (guide, mut sim) = start(DISC);
    play(&mut sim, &guide.steps[1]);
    let change = ConcaveEntry::default().motion(ToolMotion::Plunge);
    assert_eq!(
        resolve_concave(&sim.session.design, "Nope", &change),
        Err("There is no concave tier called 'Nope' to change.".into())
    );
    let plunge = guide.steps[3].perform.as_ref().expect("plunge recipe");
    assert_eq!(
        assert_refused(&mut sim, plunge),
        "There is no concave tier called 'Wheel' to change."
    );
    sim.concave(None, &learner_wheel()).expect("a second row");
    let design = &sim.session.design;
    let mut expected = concave_tier_form_fields(&design.concave_tiers[1]);
    assert!(expected.reciprocating);
    expected.reciprocating = false;
    assert_eq!(
        resolve_concave(design, " wheel ", &change),
        Ok((1, expected))
    );
}

#[test]
fn plunge_refuses_ambiguous_names_and_unrequested_trimming() {
    let (guide, mut sim) = start(DISC);
    sim.concave(None, &learner_wheel()).expect("a disc");
    let plunge = guide.steps[3].perform.as_ref().expect("plunge recipe");
    let mut other = sim.session.design.concave_tiers[0].clone();
    other.name = " wheel ".into();
    sim.session.design.concave_tiers.push(other);
    assert_eq!(
        assert_refused(&mut sim, plunge),
        "More than one concave tier is called 'Wheel'."
    );
    sim.session.design.concave_tiers.remove(0);
    assert_eq!(
        assert_refused(&mut sim, plunge),
        "Remove the extra spaces around the name 'Wheel' first."
    );
}

#[test]
fn add_a_disc_appends_a_complete_wheel_and_undo_removes_only_it() {
    let (guide, mut sim) = start(DISC);
    play(&mut sim, &guide.steps[1]);
    let before = sim.session.design.clone();
    let add = &guide.steps[2];
    assert_eq!(add.title, "Add a disc");
    assert!(matches!(add.perform, Some(Perform::AddConcaveTier(_))));
    play(&mut sim, add);
    let rows = &sim.session.design.concave_tiers;
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0], before.concave_tiers[0]);
    assert_eq!(rows[1].name, "Wheel");
    assert_eq!(rows[1].indices, [12.0, 36.0, 60.0, 84.0]);
    assert_eq!(rows[1].diameter_ratio.to_bits(), 0.3_f64.to_bits());
    assert_eq!(rows[1].motion, ToolMotion::Reciprocating);
    undo_to(&mut sim, &before);
}

#[test]
fn concave_changes_need_a_row_and_fields_and_use_the_form_parser() {
    let edit = |name: &str, change| Perform::EditConcaveTier {
        tier: name.into(),
        change,
    };
    assert!(edit("Wheel", ConcaveEntry::default()).problem().is_some());
    assert!(
        edit(" ", ConcaveEntry::default().angle("42"))
            .problem()
            .is_some()
    );
    let (_, mut sim) = start(DISC);
    sim.concave(None, &learner_wheel()).expect("a disc");
    assert_refused(&mut sim, &edit("Wheel", ConcaveEntry::default().angle("0")));
    let changed = edit(
        "Wheel",
        ConcaveEntry::default()
            .rename("Bevel")
            .tool(ConcaveTool::Cone)
            .tool_angle("60")
            .angle("-43")
            .indices("1 x4")
            .diameter_ratio("1/4"),
    );
    assert_eq!(changed.problem(), None);
    assert!(sim.play(&changed).expect("a valid save"));
    let row = &sim.session.design.concave_tiers[0];
    assert_eq!(row.name, "Bevel");
    assert_eq!(row.tool, ConcaveTool::Cone);
    assert_eq!(row.tool_angle_deg, Some(60.0));
    assert_eq!(row.angle_deg.to_bits(), (-43.0_f64).to_bits());
    assert_eq!(row.indices, [1.0, 25.0, 49.0, 73.0]);
    assert_eq!(row.diameter_ratio.to_bits(), 0.25_f64.to_bits());
    assert_eq!(row.motion, ToolMotion::Reciprocating);
}

#[test]
fn malformed_position_arithmetic_refuses_the_add_without_editing() {
    let (_, mut sim) = start("tiers-arithmetic");
    let bad = chip(FacetAction::Add("96/".to_owned()));
    assert!(bad.problem().is_some());
    assert_refused(&mut sim, &bad);
}
