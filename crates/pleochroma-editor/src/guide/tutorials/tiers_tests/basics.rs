//! Walks of the lessons in `tiers/basics.rs`.

use super::{Form, Sim, act, guide_named, read, walk};
use crate::{
    guide::{Group, Perform, StartingState, resolve_tier, static_guides},
    view_model::{
        row_format::tier_form_fields, rows::tier_items_stale,
        solid_status::status_text_and_is_problem,
    },
};
use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_cut_core::Design;

// Independent of the recipe table and the lesson's goal.
const RING: &str = "0, 12, 24, 36, 48, 60, 72, 84";

fn assert_angle(sim: &Sim, name: &str, stored: f64, field: &str, cell: &str) {
    let design = &sim.session.design;
    let row = sim.row(name);
    let angle = design.tiers[row].angle_deg;
    assert_eq!(angle.to_bits(), stored.to_bits(), "{name} stored {angle}");
    let form = tier_form_fields(design, row).expect("the saved row has a form");
    assert_eq!(form.angle, field, "{name} in the inspector");
    let rows = tier_items_stale(design, design.effective_refractive_index());
    assert_eq!(rows[row].angle_deg, cell, "{name} in the tier table");
}

#[test]
fn add_a_tier_builds_the_girdle_pavilion_and_crown() {
    walk(
        "tiers-add-a-tier",
        vec![
            read(),
            act(|sim| sim.add(&Form::new("90", 2, "1", "G1", RING))),
            act(|sim| {
                sim.add(&Form::new("41", 1, "G1", "P1", RING));
                assert_angle(sim, "P1", -41.0, "41", "41.00");
                let tier = &sim.session.design.tiers[sim.row("P1")];
                assert_eq!(
                    tier.constraint,
                    MeetConstraint::MeetNamed(vec!["G1".to_owned()])
                );
                assert_eq!(
                    tier.indices,
                    [0.0, 12.0, 24.0, 36.0, 48.0, 60.0, 72.0, 84.0]
                );
            }),
            act(|sim| {
                sim.add(&Form::new("34.5", 1, "G1", "C1", RING));
                assert_angle(sim, "C1", 34.5, "34.5", "34.50");
            }),
            read(),
        ],
    );
}

#[test]
fn next_uses_the_fields_printed_in_add_a_tier() {
    let guide = static_guides()
        .into_iter()
        .find(|guide| guide.id == "tiers-add-a-tier")
        .expect("the catalog includes Add a Tier");
    let mut sim = Sim::start(&guide.starting_state);
    sim.add(&Form::new("90", 2, "1", "G1", RING));
    for (at, angle, name) in [(2, "41", "P1"), (3, "34.5", "C1")] {
        let step = &guide.steps[at];
        assert_eq!(
            &step.actions[1..5],
            [
                format!("Angle (deg): {angle}"),
                "Meets: Named Facet(s) (Facets segment), Facet Names: G1".to_owned(),
                format!("Name: {name}"),
                format!("Indices: {RING}"),
            ]
        );
        let Some(Perform::Tier(entry)) = &step.perform else {
            panic!("Next needs a tier form for {}", step.title);
        };
        let save = resolve_tier(&sim.session.design, entry).expect("Next fills the form");
        assert_eq!(save.index, -1);
        assert_eq!(save.angle, angle);
        assert_eq!(save.constraint_kind, 1);
        assert_eq!(save.constraint_text, "G1");
        assert_eq!(save.name, name);
        assert_eq!(save.indices, RING);
        assert!(!sim.met(&step.goal));
        sim.add(&Form::new(
            &save.angle,
            save.constraint_kind,
            &save.constraint_text,
            &save.name,
            &save.indices,
        ));
        assert!(sim.met(&step.goal));
    }
}

/// Run the crown control even when the pavilion step of the full walk fails.
#[test]
fn the_crown_step_keeps_a_plain_positive_angle() {
    let guide = guide_named("tiers-add-a-tier");
    let mut sim = Sim::start(&guide.starting_state);
    sim.add(&Form::new("90", 2, "1", "G1", RING));
    let crown = &guide.steps[3];
    assert!(!sim.met(&crown.goal));
    sim.add(&Form::new("34.5", 1, "G1", "C1", RING));
    assert_angle(&sim, "C1", 34.5, "34.5", "34.50");
    assert!(sim.met(&crown.goal));
}

#[test]
fn a_pavilion_name_signs_zero_and_a_scale_edit_keeps_that_side() {
    let mut sim = Sim::start(&StartingState::NewEmpty);
    sim.add(&Form::new("0", 2, "0.88", "P1", ""));
    assert_angle(&sim, "P1", -0.0, "0", "0.00");
    sim.edit_tier("P1", |form| {
        assert_eq!(form.angle, "0");
        form.text = "0.9".to_owned();
    });
    assert_angle(&sim, "P1", -0.0, "0", "0.00");
}

#[test]
fn a_minus_sets_the_pavilion_side_and_plain_edits_keep_it_through_undo() {
    let mut sim = Sim::start(&StartingState::NewEmpty);
    sim.add(&Form::new("-39", 2, "0.6", "Break", RING));
    assert_angle(&sim, "Break", -39.0, "39", "39.00");
    sim.edit_tier("Break", |form| {
        assert_eq!(form.angle, "39");
        form.angle = "42".to_owned();
    });
    assert_angle(&sim, "Break", -42.0, "42", "42.00");
    sim.undo();
    assert_angle(&sim, "Break", -39.0, "39", "39.00");
}

#[test]
fn edit_a_tier_changes_the_angle_the_name_and_the_meet_then_undoes() {
    let sim = walk(
        "tiers-edit-a-tier",
        vec![
            act(|sim| {
                sim.edit_tier("Pavilion Main", |form| form.angle = "41".to_owned());
                assert_angle(sim, "Pavilion Main", -41.0, "41", "41.00");
            }),
            act(|sim| sim.edit_tier("Pavilion Main", |form| form.name = "P1".to_owned())),
            act(|sim| {
                sim.edit_tier("P1", |form| {
                    form.kind = 1;
                    form.text = "Girdle".to_owned();
                });
            }),
            act(Sim::undo),
            read(),
        ],
    );
    assert_angle(&sim, "P1", -41.0, "41", "41.00");
}

/// The Meets step of the edit lesson makes the Rich Teaching Design's only pavilion tier meet the
/// Girdle, which leaves the pavilion without an exact scale value. The status strip shows that
/// solve error, so the step has to say so and that the next step undoes it. Every other state of
/// the lesson solves and closes.
#[test]
fn the_edit_lesson_solves_everywhere_but_the_meets_step_which_says_why() {
    fn assert_solves(sim: &Sim, when: &str) {
        let design = &sim.session.design;
        design
            .solve()
            .unwrap_or_else(|error| panic!("{when}: the design does not solve: {error}"));
        let (strip, is_problem) = status_text_and_is_problem(design);
        assert!(!is_problem, "{when}: the status strip says: {strip}");
    }

    let guide = guide_named("tiers-edit-a-tier");
    assert_eq!(guide.steps[2].title, "Change what it meets");
    let mut sim = Sim::start(&guide.starting_state);
    assert_solves(&sim, "at the start");
    sim.edit_tier("Pavilion Main", |form| form.angle = "41".to_owned());
    assert_solves(&sim, "after the angle change");
    sim.edit_tier("Pavilion Main", |form| form.name = "P1".to_owned());
    assert_solves(&sim, "after the rename");

    sim.edit_tier("P1", |form| {
        form.kind = 1;
        form.text = "Girdle".to_owned();
    });
    let design = &sim.session.design;
    design
        .solve()
        .expect_err("the pavilion has no exact scale value left");
    let (strip, is_problem) = status_text_and_is_problem(design);
    assert!(is_problem, "the strip reports the failed solve: {strip}");
    assert!(strip.starts_with("Pavilion has no anchor"), "{strip}");
    let step = &guide.steps[2];
    assert!(
        step.check.contains(&strip),
        "the step quotes the strip's sentence {strip:?}, not {:?}",
        step.check
    );
    assert!(
        step.why.contains("expected") && step.why.contains("undoes"),
        "the step says the message is expected and that the next step undoes it: {:?}",
        step.why
    );

    sim.undo();
    assert_solves(&sim, "after Undo");
    assert!(
        guide.steps[3].check.contains("no anchor"),
        "the Undo step says the message is gone: {:?}",
        guide.steps[3].check
    );
}

#[test]
fn index_shorthands_write_the_ring_for_you() {
    walk(
        "tiers-index-shorthands",
        vec![
            read(),
            act(|sim| sim.add(&Form::new("90", 2, "1", "G1", "0:12:96"))),
            act(|sim| sim.add(&Form::new("41", 1, "G1", "P1", "12 x8"))),
            act(|sim| sim.add(&Form::new("34.5", 1, "G1", "C1", "6 x8"))),
            read(),
        ],
    );
}

#[test]
fn facet_chips_add_remove_detach_rotate_and_mirror() {
    let sim = walk(
        "tiers-facet-chips",
        vec![
            act(|sim| {
                sim.orbit("Crown Main", |design, row| {
                    design.add_orbit_member(row, 6.0)
                });
            }),
            act(|sim| {
                sim.orbit("Crown Main", |design, row| {
                    design.remove_orbit_member(row, 6.0)
                });
            }),
            act(|sim| {
                sim.orbit("Crown Main", |design, row| {
                    design.detach_orbit_member(row, 84.0)
                });
            }),
            act(|sim| {
                sim.orbit("Crown Main", |design, row| {
                    design.remove_orbit_member(row, 84.0)
                });
            }),
            act(|sim| sim.orbit("Crown Main", |design, row| design.rotate_indices(row, 6.0))),
            act(|sim| sim.orbit("Crown Main", Design::mirror_indices)),
        ],
    );
    let crown = &sim.session.design.tiers[sim.row("Crown Main")];
    assert_eq!(crown.indices.len(), 7, "the ring lost one facet");
    assert!(
        crown.detached.is_empty(),
        "the detached facet went with its chip"
    );
}

#[test]
fn quick_add_writes_a_girdle_a_table_and_a_culet() {
    let sim = walk(
        "tiers-quick-add",
        vec![
            act(|sim| sim.add(&Form::new("90", 2, "1", "Girdle", ""))),
            act(|sim| sim.add(&Form::new("0", 2, "0.32", "Table", ""))),
            act(|sim| sim.add(&Form::new("-0", 2, "0.88", "Culet", ""))),
            read(),
        ],
    );
    assert_angle(&sim, "Table", 0.0, "0", "0.00");
    assert_angle(&sim, "Culet", -0.0, "0", "0.00");
    let culet = &sim.session.design.tiers[sim.row("Culet")];
    assert!(
        culet.angle_deg.is_sign_negative(),
        "the culet keeps its minus sign"
    );
    assert!(culet.indices.is_empty(), "a quick add tier has no indices");
}

#[test]
fn the_inline_angle_cell_edits_and_nudges() {
    walk(
        "tiers-inline-angle",
        vec![
            act(|sim| sim.set_angle("Pavilion Main", "41")),
            act(|sim| {
                for _ in 0..3 {
                    sim.nudge("Crown Main", 0.1);
                }
            }),
            act(|sim| {
                for _ in 0..3 {
                    sim.nudge("Crown Main", -0.1);
                }
            }),
            read(),
        ],
    );
}

/// The nudge step says each press applies at once and Enter only closes the cell: one press
/// of 0.1 degrees is short of the goal, two presses meet it.
#[test]
fn the_nudge_step_says_each_press_applies_at_once() {
    let guide = guide_named("tiers-inline-angle");
    let step = guide
        .steps
        .iter()
        .find(|step| step.title == "Nudge with the keys")
        .expect("the nudge step");
    assert!(
        step.actions.iter().any(|action| action.contains("at once")),
        "{:?}",
        step.actions
    );
    assert!(
        step.actions
            .iter()
            .any(|action| action.contains("close the cell")),
        "{:?}",
        step.actions
    );
    let mut sim = Sim::start(&guide.starting_state);
    assert!(!sim.met(&step.goal), "the start is below the nudge goal");
    sim.nudge("Crown Main", 0.1);
    assert!(
        !sim.met(&step.goal),
        "one press is 0.1 degrees, short of the 0.2 the step asks for"
    );
    sim.nudge("Crown Main", 0.1);
    assert!(sim.met(&step.goal), "the second press meets the nudge goal");
}

/// The Add Tier button of the tier table is drawn dimmed while the tier form is locked, so
/// every step that tells the learner to open the Add Tier menu must leave the tier form
/// unlocked too.
#[test]
fn a_step_that_opens_the_add_tier_menu_leaves_its_button_unlocked() {
    let mut opening = 0;
    for id in super::IDS {
        let guide = guide_named(id);
        for step in &guide.steps {
            let opens_menu = step
                .actions
                .iter()
                .any(|action| action.contains("Open the Add Tier menu"));
            if opens_menu {
                opening += 1;
                assert!(
                    step.allow.contains(&Group::TierForm),
                    "{id}, step {:?}: the Add Tier button is dimmed while TierForm is locked",
                    step.title
                );
            }
        }
    }
    assert_eq!(
        opening, 7,
        "the Quick Add and concave add steps that open the menu"
    );
}

/// The Edit a Tier lesson's first why describes the line at the top of the Tier form with the
/// real numbers of the lesson design: the row it picks is the first of four, the pavilion block,
/// with eight facets.
#[test]
fn the_edit_step_quotes_the_form_line() {
    let sim = Sim::start(&StartingState::Template(5));
    let design = &sim.session.design;
    let rows = tier_items_stale(design, design.effective_refractive_index());
    let first = rows.first().expect("the design has tiers");
    assert_eq!(first.name, "Pavilion Main");
    assert_eq!(first.block, "Pavilion");
    let tiers = design.tiers.len();
    let facets = design.tiers[0].indices.len();
    assert_eq!((tiers, facets), (4, 8));
    let line = format!(
        "{} \u{b7} tier 1 of {tiers} \u{b7} {facets} facets",
        first.block
    );
    let guide = guide_named("tiers-edit-a-tier");
    let step = guide
        .steps
        .iter()
        .find(|step| step.title == "Change an angle")
        .expect("the edit step");
    assert!(
        step.why.contains(&line),
        "the step quotes the form line {line:?}: {:?}",
        step.why
    );
}

/// The solver's "no anchor" sentence and the Add a Tier lesson's anchor sentence say the same
/// thing: a tier set to Center Point, or one given a depth or a girdle thickness.
#[test]
fn the_anchor_sentence_matches_the_solver() {
    let mut sim = Sim::start(&StartingState::Template(5));
    sim.edit_tier("Pavilion Main", |form| {
        form.kind = 1;
        form.text = "Girdle".to_owned();
    });
    let error = sim
        .session
        .design
        .solve()
        .expect_err("the pavilion has no anchor");
    let error = format!("{error}");
    assert!(
        error.contains(
            "Pavilion has no anchor: set one of its tiers to Center Point, or give one a depth or a girdle thickness"
        ),
        "the solver says: {error}"
    );
    let guide = guide_named("tiers-add-a-tier");
    let step = guide
        .steps
        .iter()
        .find(|step| step.title == "Add a pavilion tier")
        .expect("the pavilion step");
    assert!(step.why.contains("Center Point"), "{:?}", step.why);
    assert!(
        step.why.contains("a depth or a girdle thickness"),
        "{:?}",
        step.why
    );
}
