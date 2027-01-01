//! Walks of the lessons in `tiers/concave.rs`.

use super::{Sim, act, guide_named, read, walk};
use crate::{
    guide::Group,
    loading::{ConcaveTierFormFields, concave_tier_form_fields, parse_concave_tier_form},
    tier_save::{concave_tier_add_edit, concave_tier_save_edit},
    view_model::solid_status::status_text_and_is_problem,
};
use pleochroma_cut_core::{
    DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2, ManufacturabilityWarning, check_manufacturability,
    design::{ConcaveTool, ToolMotion},
};

/// The concave form with the fields the lessons fill in; the rest stays blank.
fn fields(
    name: &str,
    angle: &str,
    tool: &str,
    ratio: &str,
    reciprocating: bool,
) -> ConcaveTierFormFields {
    ConcaveTierFormFields {
        name: name.to_owned(),
        angle_deg: angle.to_owned(),
        indices: "0, 24, 48, 72".to_owned(),
        tool: tool.to_owned(),
        diameter_ratio: ratio.to_owned(),
        reciprocating,
        ..ConcaveTierFormFields::default()
    }
}

/// The concave form's gear: the design's own.
fn gear(sim: &Sim) -> i32 {
    i32::try_from(sim.session.design.meta.gear_teeth_abs()).expect("a small gear")
}

/// "Add Concave Tier" with `form` typed in.
fn add_concave(sim: &mut Sim, form: &ConcaveTierFormFields) {
    let tier = parse_concave_tier_form(form, gear(sim))
        .unwrap_or_else(|message| panic!("the concave form is refused: {message}"));
    let edit = concave_tier_add_edit(&sim.session.design, tier);
    sim.apply(edit);
}

fn add_groove(sim: &mut Sim) {
    add_concave(sim, &fields("Groove", "-42", "CYL", "0.25", true));
}

fn add_bevel(sim: &mut Sim) {
    let mut form = fields("Bevel", "-44", "CON", "0.3", false);
    form.indices = "6, 30, 54, 78".to_owned();
    form.tool_angle_deg = "60".to_owned();
    add_concave(sim, &form);
}

fn add_dimple(sim: &mut Sim) {
    add_concave(sim, &fields("Dimple", "-42", "SPH", "0.2", false));
}

fn add_wheel(sim: &mut Sim) {
    let mut form = fields("Wheel", "-44", "DSC", "0.3", true);
    form.indices = "12, 36, 60, 84".to_owned();
    form.tool_angle_deg = "90".to_owned();
    add_concave(sim, &form);
}

/// Click the Wheel row, set Stroke to One Way, Save Concave Tier.
fn plunge_the_wheel(sim: &mut Sim) {
    let at = sim
        .session
        .design
        .concave_tiers
        .iter()
        .position(|tier| tier.name == "Wheel")
        .expect("the Wheel is there");
    let mut form = concave_tier_form_fields(&sim.session.design.concave_tiers[at]);
    form.reciprocating = false;
    let tier = parse_concave_tier_form(&form, gear(sim)).expect("the form is accepted");
    let edit = concave_tier_save_edit(&sim.session.design, Some(at), tier)
        .expect("the stroke changed");
    sim.apply(edit);
}

/// The Simple interface hides the command bar's + Concave button; the lessons name the Concave
/// Tier item of the Add Tier menu above the tier list, which both interfaces show, and every
/// step that clicks it must leave the tier form and the tier table unlocked.
#[test]
fn the_lessons_name_the_add_button_that_both_interfaces_show() {
    let mut clicking = 0;
    for id in ["tiers-concave-cylinder-cone", "tiers-concave-sphere-disc"] {
        let guide = guide_named(id);
        for step in &guide.steps {
            for text in [&step.title, &step.intro, &step.check, &step.why]
                .into_iter()
                .chain(&step.actions)
            {
                assert!(
                    !text.contains("+ Concave") && !text.contains("command bar"),
                    "{id}, step {:?} names a control the Simple interface hides: {text:?}",
                    step.title
                );
            }
            let Some(action) = step
                .actions
                .iter()
                .find(|action| action.contains("click Concave Tier"))
            else {
                continue;
            };
            assert!(
                action.contains("Add Tier menu"),
                "{id}, step {:?} does not say where the item is: {action:?}",
                step.title
            );
            assert!(
                step.allow.contains(&Group::TierForm) && step.allow.contains(&Group::TierTable),
                "{id}, step {:?} locks the button it tells the learner to click",
                step.title
            );
            clicking += 1;
        }
    }
    assert_eq!(
        clicking, 4,
        "every lesson step that adds a concave tier is checked"
    );
}

#[test]
fn a_cylinder_and_a_cone_are_cut_as_concave_tiers() {
    let sim = walk(
        "tiers-concave-cylinder-cone",
        vec![read(), act(add_groove), act(add_bevel), read()],
    );
    let tiers = &sim.session.design.concave_tiers;
    assert_eq!(tiers.len(), 2);
    assert_eq!(tiers[0].tool, ConcaveTool::Cylinder);
    assert_eq!(tiers[1].tool, ConcaveTool::Cone);
    assert_eq!(tiers[1].tool_angle_deg, Some(60.0));
}

#[test]
fn a_sphere_and_a_disc_and_the_plunging_motion() {
    let sim = walk(
        "tiers-concave-sphere-disc",
        vec![
            read(),
            act(add_dimple),
            act(add_wheel),
            act(plunge_the_wheel),
            read(),
        ],
    );
    let tiers = &sim.session.design.concave_tiers;
    assert_eq!(tiers.len(), 2);
    assert!(tiers.iter().all(|tier| tier.motion == ToolMotion::Plunge));
}

/// After the plunge walk the field behind the Stroke control reads One Way: the walk clears
/// `reciprocating` and saves the form.
#[test]
fn the_plunge_walk_sets_stroke_to_one_way() {
    let sim = walk(
        "tiers-concave-sphere-disc",
        vec![
            read(),
            act(add_dimple),
            act(add_wheel),
            act(plunge_the_wheel),
            read(),
        ],
    );
    let wheel = sim
        .session
        .design
        .concave_tiers
        .iter()
        .find(|tier| tier.name == "Wheel")
        .expect("the Wheel row");
    assert!(
        !concave_tier_form_fields(wheel).reciprocating,
        "the Stroke control shows One Way"
    );
}

/// The lesson cuts a closed carved stone at every step: the tools sit on the girdle rim
/// and stay small enough that no tool cuts clean through the stone, so the status strip
/// never reports a failed solve and Cut Mode stays available after the Wheel is switched to
/// plunge. The four dimple placements also cut four distinct dimples rather than piling on
/// the culet.
#[test]
fn the_sphere_and_disc_lesson_keeps_a_closed_carved_stone_at_every_step() {
    fn assert_closed(sim: &Sim, when: &str) {
        let design = &sim.session.design;
        let solved = design
            .solve()
            .unwrap_or_else(|error| panic!("{when}: the design does not solve: {error}"));
        let (status, is_problem) = status_text_and_is_problem(design);
        assert!(
            !is_problem && status.starts_with("Closed solid"),
            "{when}: the status strip reports {status:?}"
        );
        let breaking: Vec<ManufacturabilityWarning> =
            check_manufacturability(design, &solved, DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2)
                .into_iter()
                .filter(|warning| {
                    matches!(warning, ManufacturabilityWarning::ToolBreaksThrough { .. })
                })
                .collect();
        assert!(
            breaking.is_empty(),
            "{when}: a tool cuts clean through the stone: {breaking:?}"
        );
    }

    fn tool_count(sim: &Sim) -> usize {
        let design = &sim.session.design;
        let solved = design.solve().expect("the design solves");
        design
            .concave_tools_from_solved(&solved)
            .expect("the concave tiers resolve")
            .0
            .len()
    }

    let mut sim = Sim::start(&guide_named("tiers-concave-sphere-disc").starting_state);
    assert_closed(&sim, "at the start");
    add_dimple(&mut sim);
    assert_closed(&sim, "after the Dimple");
    assert_eq!(tool_count(&sim), 4, "four distinct dimples");
    add_wheel(&mut sim);
    assert_closed(&sim, "after the Wheel");
    assert_eq!(tool_count(&sim), 8, "four dimples and four wheels");
    plunge_the_wheel(&mut sim);
    assert_closed(&sim, "after the Wheel is switched to plunge");
    assert_eq!(tool_count(&sim), 8, "the plunge moves no tool");
}
