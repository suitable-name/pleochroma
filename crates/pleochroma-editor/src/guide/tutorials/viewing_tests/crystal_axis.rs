//! Walks of the lessons in `viewing/crystal_axis.rs` and `viewing/crystal_axis_rough.rs`.

use super::{Sim, act, event, guide_named, read, viewing_events as events, walk};
use crate::{
    crystal_axis::{as_material, axis_section_with, with_angles, with_geometry_preset},
    guide::{GuideCategory, Perform, StartingState},
    solve_policy::design_to_gpu_planes_from_solved,
    stone_orientation::{orientation_override, width_azimuth_deg_of_planes},
    templates::template_cards,
};
use glam::{DVec3, Vec3};
use pleochroma::{
    geometry::stone_metrics::measure_solid_with_vertices, optics::materials::GemMaterial,
};
use pleochroma_cut_core::{AxisPreset, ColorPresetId, Edit, StoneRenderEffects, color_presets};

const TOURMALINE: &str = "materials-tourmaline-axis-in-table";

/// The five lessons, with the section each sits in.
const LESSONS: [(&str, GuideCategory); 5] = [
    ("materials-orient-sapphire", GuideCategory::Materials),
    (TOURMALINE, GuideCategory::Materials),
    ("materials-best-blue-tanzanite", GuideCategory::Materials),
    ("materials-set-crystal-axis", GuideCategory::Materials),
    (
        "planning-override-orientation",
        GuideCategory::RoughPlanning,
    ),
];

/// The effects the Stone tab's debounced commit writes after a turn of the axis.
fn turned() -> StoneRenderEffects {
    StoneRenderEffects {
        c_axis_override_enabled: true,
        c_axis_tilt_deg: 40.0,
        c_axis_azimuth_deg: 120.0,
        ..StoneRenderEffects::default()
    }
}

#[test]
fn the_sapphire_lesson_shows_the_axis_sets_it_and_picks_a_preset() {
    walk(
        "materials-orient-sapphire",
        vec![
            read(),
            act(|sim| sim.set_material("Sapphire")),
            // The Path-Traced pill of the viewport toolbar.
            act(Sim::click_path),
            event(events::CRYSTAL_AXIS_SHOWN),
            event(events::CRYSTAL_AXIS_SET_FOR_STONE),
            event(events::CRYSTAL_AXIS_THROUGH_TABLE_CHOSEN),
            read(),
        ],
    );
}

fn tourmaline(sim: &Sim) -> GemMaterial {
    let name = sim
        .session
        .design
        .material
        .name
        .as_deref()
        .expect("a material");
    assert_eq!(name, "Tourmaline");
    GemMaterial::by_name(name).expect("a built-in material")
}

fn set_angles(sim: &mut Sim, tilt: f64, azimuth: f64) {
    let effects = with_angles(
        &sim.session.design.render_effects,
        &tourmaline(sim),
        tilt,
        azimuth,
    )
    .expect("Tourmaline has an axis");
    sim.session
        .apply(Edit::SetRenderEffects { effects })
        .expect("the Stone tab saves the angles");
}

fn axis(sim: &Sim) -> Vec3 {
    let effects = &sim.session.design.render_effects;
    assert!(effects.c_axis_override_enabled);
    assert_eq!(effects.c_axis_tilt_deg, 90.0);
    orientation_override(effects, &tourmaline(sim))
        .expect("the stone overrides the material's axis")
        .0
}

/// Measure the principal spans directly from the solved vertices. The Emerald Step Cut's
/// side and end faces are normal to X and Z. Neither expectation comes from the preset.
fn measured_width_azimuth(sim: &Sim) -> f64 {
    let design = &sim.session.design;
    let solved = design.solve().expect("the lesson stone solves");
    let (_, vertices) = measure_solid_with_vertices(&design.planes_from_solved(&solved))
        .expect("the lesson stone is closed");
    let min = vertices
        .iter()
        .copied()
        .reduce(DVec3::min)
        .expect("vertices");
    let max = vertices
        .iter()
        .copied()
        .reduce(DVec3::max)
        .expect("vertices");
    let span = max - min;
    assert!(
        span.x > 0.0 && span.z > 1.2 * span.x,
        "the width must be distinctly shorter than the length, got {span:?}"
    );
    let planes = design_to_gpu_planes_from_solved(design, &solved);
    let width = width_azimuth_deg_of_planes(&planes).expect("a measured girdle width direction");
    assert!(width.to_radians().sin().abs() < 1e-6, "width at {width}°");
    width
}

fn choose_preset(sim: &mut Sim, preset: AxisPreset) {
    let width = Some(measured_width_azimuth(sim));
    let material = tourmaline(sim);
    let current = &sim.session.design.render_effects;
    let presets = color_presets(&material);
    let section = axis_section_with(current, Some(&material), width, &presets);
    assert!(section.offers.available && section.offers.width_preset_available);
    let effects = with_geometry_preset(current, &material, preset, width).expect("a flat preset");
    sim.session
        .apply(Edit::SetRenderEffects { effects })
        .expect("the Stone tab saves the preset");
    sim.fire(events::geometry_preset_event(preset));
}

#[test]
fn the_tourmaline_lesson_tries_the_two_flat_presets() {
    let guide = guide_named(TOURMALINE);
    let StartingState::Template(card) = guide.starting_state else {
        panic!("the lesson must open its own stone");
    };
    assert_eq!(card, 8);
    assert_eq!(template_cards()[card].name, "Emerald Step Cut");
    let titles: Vec<_> = guide.steps.iter().map(|step| step.title.as_str()).collect();
    assert_eq!(
        titles,
        [
            "Where the axis lies decides the color",
            "Choose Tourmaline",
            "Look at it in Path-Traced",
            "Lay the axis in the table plane",
            "Set Azimuth to 90 degrees",
            "Turn it along the width",
            "Compare the two",
        ]
    );
    walk(
        TOURMALINE,
        vec![
            read(),
            act(|sim| sim.set_material("Tourmaline")),
            act(Sim::click_path),
            act(|sim| {
                choose_preset(sim, AxisPreset::InTheTablePlane);
                assert_eq!(sim.session.design.render_effects.c_axis_azimuth_deg, 0.0);
                assert!(axis(sim).abs_diff_eq(Vec3::X, 1e-6));
            }),
            act(|sim| {
                let before = axis(sim);
                let tilt = sim.session.design.render_effects.c_axis_tilt_deg;
                set_angles(sim, tilt, 90.0);
                assert_eq!(sim.session.design.render_effects.c_axis_azimuth_deg, 90.0);
                assert!(axis(sim).abs_diff_eq(Vec3::Z, 1e-6));
                assert!(before.dot(axis(sim)).abs() < 1e-6);
            }),
            act(|sim| {
                let along_length = axis(sim);
                choose_preset(sim, AxisPreset::AlongTheWidth);
                let along_width = axis(sim);
                assert!(along_width.abs().abs_diff_eq(Vec3::X, 1e-6));
                assert!(along_length.dot(along_width).abs() < 1e-6);
            }),
            read(),
        ],
    );
}

#[test]
fn tourmaline_presets_reject_the_wrong_axis_even_with_the_right_event() {
    let guide = guide_named(TOURMALINE);
    for (index, event) in [
        (3, events::CRYSTAL_AXIS_IN_TABLE_PLANE_CHOSEN),
        (5, events::CRYSTAL_AXIS_ALONG_WIDTH_CHOSEN),
    ] {
        let goal = &guide.steps[index].goal;
        let mut sim = Sim::start(&guide.starting_state);
        sim.set_material("Tourmaline");
        // The width event alone must not accept the previous step's lengthwise axis.
        set_angles(&mut sim, 90.0, 90.0);
        sim.fire(event);
        assert!(!sim.met(goal), "{event} with the wrong azimuth");
        set_angles(&mut sim, 60.0, 0.0);
        assert!(!sim.met(goal), "{event} with the wrong tilt");
        set_angles(&mut sim, 90.0, 180.0);
        assert_eq!(
            sim.met(goal),
            index == 5,
            "only Along the Width accepts the opposite end of the width line"
        );
        set_angles(&mut sim, 90.0, 0.0);
        assert!(sim.met(goal), "{event} with the flat width direction");
        let effects = as_material(&sim.session.design.render_effects);
        sim.session
            .apply(Edit::SetRenderEffects { effects })
            .expect("As Material leaves the stored angles in place");
        assert!(!sim.met(goal), "{event} without an override");
    }
}

#[test]
fn the_tourmaline_turn_requires_the_displayed_angles_without_an_event() {
    let guide = guide_named(TOURMALINE);
    let goal = &guide.steps[4].goal;
    assert_eq!(goal.events(), [] as [&str; 0]);
    let mut sim = Sim::start(&guide.starting_state);
    sim.set_material("Tourmaline");
    for (tilt, azimuth, expected) in [
        (90.0, 0.0, false),
        (90.0, 89.49, false),
        (90.0, 89.5, true),
        (90.0, 90.49, true),
        (90.0, 90.5, false),
        (90.0, 270.0, false),
        (89.49, 90.0, false),
        (89.5, 90.0, true),
        (90.0, 90.0, true),
    ] {
        set_angles(&mut sim, tilt, azimuth);
        assert_eq!(sim.met(goal), expected, "tilt {tilt}, azimuth {azimuth}");
    }
    sim.set_material("Sapphire");
    assert!(!sim.met(goal), "the angles belong to the wrong material");
    sim.set_material("Tourmaline");
    assert!(sim.met(goal), "the same angles on Tourmaline");
    let effects = as_material(&sim.session.design.render_effects);
    sim.session
        .apply(Edit::SetRenderEffects { effects })
        .expect("use the material axis");
    assert!(!sim.met(goal), "stored angles need an active override");
}

#[test]
fn the_tanzanite_lesson_sets_the_second_axis_and_two_color_presets() {
    walk(
        "materials-best-blue-tanzanite",
        vec![
            read(),
            act(|sim| sim.set_material("Tanzanite")),
            act(Sim::click_path),
            event(events::CRYSTAL_SECOND_AXIS_CHANGED),
            event(events::color_preset_event(ColorPresetId::BestBlueFaceUp)),
            event(events::color_preset_event(ColorPresetId::VioletFaceUp)),
            read(),
        ],
    );
}

#[test]
fn the_handle_lesson_drags_cancels_undoes_and_returns_to_the_material() {
    let sim = walk(
        "materials-set-crystal-axis",
        vec![
            read(),
            act(|sim| sim.set_material("Sapphire")),
            event(events::CRYSTAL_AXIS_SHOWN),
            // The drag reports its event when it is released, and the debounced commit that
            // follows writes the axis into the design.
            act(|sim| {
                sim.fire(events::CRYSTAL_AXIS_DRAGGED);
                sim.session
                    .apply(Edit::SetRenderEffects { effects: turned() })
                    .expect("the turned axis is written");
            }),
            event(events::CRYSTAL_AXIS_DRAG_CANCELLED),
            act(Sim::undo),
            event(events::CRYSTAL_AXIS_AS_MATERIAL),
        ],
    );
    assert!(
        !sim.session.design.render_effects.c_axis_override_enabled,
        "the lesson ends on the material's own axis"
    );
}

#[test]
fn the_planning_lesson_sets_the_axis_plans_overrides_locks_and_opens_the_stone() {
    walk(
        "planning-override-orientation",
        vec![
            read(),
            act(|sim| sim.set_fact(|f| f.rough_axis_known = Some(true))),
            event(events::ROUGH_AXIS_SET),
            read(),
            event(events::ROUGH_PLAN_FINISHED),
            event(events::ROUGH_STONE_REASON_GIVEN),
            act(|sim| {
                sim.fire(events::ROUGH_STONE_LOCKED);
                sim.fire(events::ROUGH_PLAN_FINISHED);
            }),
            event(events::ROUGH_STONE_OPENED),
        ],
    );
}

#[test]
fn each_crystal_axis_step_waits_for_its_own_event() {
    // (lesson, step, the event the step waits for)
    let own = [
        ("materials-orient-sapphire", 3, events::CRYSTAL_AXIS_SHOWN),
        (
            "materials-orient-sapphire",
            4,
            events::CRYSTAL_AXIS_SET_FOR_STONE,
        ),
        (
            "materials-orient-sapphire",
            5,
            events::CRYSTAL_AXIS_THROUGH_TABLE_CHOSEN,
        ),
        (TOURMALINE, 3, events::CRYSTAL_AXIS_IN_TABLE_PLANE_CHOSEN),
        (TOURMALINE, 5, events::CRYSTAL_AXIS_ALONG_WIDTH_CHOSEN),
        (
            "materials-best-blue-tanzanite",
            3,
            events::CRYSTAL_SECOND_AXIS_CHANGED,
        ),
        (
            "materials-best-blue-tanzanite",
            4,
            events::color_preset_event(ColorPresetId::BestBlueFaceUp),
        ),
        (
            "materials-best-blue-tanzanite",
            5,
            events::color_preset_event(ColorPresetId::VioletFaceUp),
        ),
        ("materials-set-crystal-axis", 2, events::CRYSTAL_AXIS_SHOWN),
        (
            "materials-set-crystal-axis",
            3,
            events::CRYSTAL_AXIS_DRAGGED,
        ),
        (
            "materials-set-crystal-axis",
            4,
            events::CRYSTAL_AXIS_DRAG_CANCELLED,
        ),
        (
            "materials-set-crystal-axis",
            6,
            events::CRYSTAL_AXIS_AS_MATERIAL,
        ),
        ("planning-override-orientation", 2, events::ROUGH_AXIS_SET),
        (
            "planning-override-orientation",
            5,
            events::ROUGH_STONE_REASON_GIVEN,
        ),
    ];
    for (id, step, name) in own {
        let guide = guide_named(id);
        let mut sim = Sim::start(&guide.starting_state);
        if id == TOURMALINE {
            // Hold the correct axis fixed so a missing event is the only reason to wait.
            sim.set_material("Tourmaline");
            set_angles(&mut sim, 90.0, 0.0);
            assert!(!sim.met(&guide.steps[step].goal));
        }
        // Every event of the crystal axis group except this step's own.
        for other in events::ALL.iter().filter(|other| {
            (other.starts_with("crystal_") || other.starts_with("rough_")) && **other != name
        }) {
            sim.events.clear();
            sim.fire(other);
            assert!(
                !sim.met(&guide.steps[step].goal),
                "{id}: {:?} must not finish on {other}",
                guide.steps[step].title
            );
        }
        sim.events.clear();
        sim.fire(name);
        assert!(
            sim.met(&guide.steps[step].goal),
            "{id}: {:?} must finish on {name}",
            guide.steps[step].title
        );
    }
}

/// The Crystal Axis button reports only that it turned the line on: no event reports hiding it,
/// so the "Show the Crystal Axis" step is met only by the line being shown.
#[test]
fn hiding_the_axis_does_not_show_it() {
    assert!(
        events::ALL
            .iter()
            .copied()
            .filter(|name| name.starts_with("crystal_"))
            .all(|name| !name.contains("toggled") && !name.contains("hide")),
        "an event still reports toggling the axis"
    );
    for (id, index) in [
        ("materials-orient-sapphire", 3),
        ("materials-set-crystal-axis", 2),
    ] {
        let guide = guide_named(id);
        let step = &guide.steps[index];
        assert_eq!(step.title, "Show the Crystal Axis", "{id}");
        let mut sim = Sim::start(&guide.starting_state);
        assert!(!sim.met(&step.goal), "{id}: the line is not shown yet");
        sim.fire(events::CRYSTAL_AXIS_SHOWN);
        assert!(
            sim.met(&step.goal),
            "{id}: showing the line finishes the step"
        );
    }
}

#[test]
fn the_look_steps_need_path_traced_and_not_solid() {
    for id in [
        "materials-orient-sapphire",
        TOURMALINE,
        "materials-best-blue-tanzanite",
    ] {
        let guide = guide_named(id);
        let mut sim = Sim::start(&guide.starting_state);
        sim.show(0);
        assert!(!sim.met(&guide.steps[2].goal), "{id}");
        sim.click_path();
        assert!(sim.met(&guide.steps[2].goal), "{id}");
    }
}

#[test]
fn another_material_does_not_finish_a_material_step() {
    for (id, material, other) in [
        ("materials-orient-sapphire", "Sapphire", "Tanzanite"),
        (TOURMALINE, "Tourmaline", "Sapphire"),
        ("materials-best-blue-tanzanite", "Tanzanite", "Tourmaline"),
        ("materials-set-crystal-axis", "Sapphire", "Tanzanite"),
    ] {
        let guide = guide_named(id);
        let mut sim = Sim::start(&guide.starting_state);
        sim.set_material(other);
        assert!(!sim.met(&guide.steps[1].goal), "{id} with {other}");
        sim.set_material(material);
        assert!(sim.met(&guide.steps[1].goal), "{id} with {material}");
    }
}

#[test]
fn the_undo_step_waits_for_a_kept_turn_to_be_undone() {
    let guide = guide_named("materials-set-crystal-axis");
    let step = &guide.steps[5];
    assert_eq!(
        step.perform,
        Some(Perform::undo()),
        "Next undoes the kept turn"
    );
    let mut sim = Sim::start(&guide.starting_state);
    assert!(
        sim.met(&step.goal),
        "a stone that still has the material's own axis has nothing to undo"
    );
    sim.session
        .apply(Edit::SetRenderEffects { effects: turned() })
        .expect("the turned axis is written");
    assert!(!sim.met(&step.goal), "a turned stone has not been undone");
    sim.undo();
    assert!(
        sim.met(&step.goal),
        "one Undo puts the material's axis back"
    );
}

#[test]
fn locking_alone_does_not_finish_the_lock_step() {
    let guide = guide_named("planning-override-orientation");
    let mut sim = Sim::start(&guide.starting_state);
    sim.fire(events::ROUGH_STONE_LOCKED);
    assert!(
        !sim.met(&guide.steps[6].goal),
        "a new plan is still to come"
    );
    sim.fire(events::ROUGH_PLAN_FINISHED);
    assert!(sim.met(&guide.steps[6].goal));
}

/// The Crystal Axis card offers Unknown and Known; the lesson tells the learner to click Known,
/// not a Set control that only the rule editor has.
#[test]
fn the_rough_axis_step_tells_the_learner_to_click_known() {
    let guide = guide_named("planning-override-orientation");
    let step = &guide.steps[1];
    assert_eq!(step.title, "Give the rough an axis");
    assert!(
        step.actions
            .iter()
            .any(|action| action.contains("click Known")),
        "the step tells the learner to click Known: {:?}",
        step.actions
    );
    assert!(
        step.actions
            .iter()
            .all(|action| !crate::guide::screen_text(action).contains("click Set")),
        "the Crystal Axis card has no Set control: {:?}",
        step.actions
    );
    assert!(
        step.why
            .contains("Known starts with the axis along the rough's Y axis"),
        "the why says where Known starts the axis: {:?}",
        step.why
    );
}

/// A rough that already has an axis completes "Give the rough an axis" on entry; the event alone
/// does not, because Known was already lit and clicking it raises nothing.
#[test]
fn the_rough_axis_step_is_met_when_the_rough_already_has_an_axis() {
    let guide = guide_named("planning-override-orientation");
    let step = &guide.steps[1];
    assert_eq!(step.title, "Give the rough an axis");
    let mut known = Sim::start(&guide.starting_state);
    known.set_fact(|f| f.rough_axis_known = Some(true));
    assert!(
        known.met(&step.goal),
        "a rough that already has an axis meets the step with no event"
    );
    let mut unknown = Sim::start(&guide.starting_state);
    unknown.set_fact(|f| f.rough_axis_known = Some(false));
    assert!(
        !unknown.met(&step.goal),
        "a rough without an axis does not meet the step"
    );
    unknown.fire(events::ROUGH_AXIS_SET);
    assert!(
        !unknown.met(&step.goal),
        "the event alone does not meet the state goal"
    );
}

/// The handles over the stone are named by the letters the overlay draws beside them: c-axis on
/// a uniaxial stone, Z (γ) and X (α) on a biaxial one.
#[test]
fn the_handles_are_named_by_their_drawn_labels() {
    let lesson = |id: &str| -> String {
        let guide = guide_named(id);
        let mut lines = vec![guide.title.clone(), guide.summary.clone()];
        for step in &guide.steps {
            lines.push(step.title.clone());
            lines.push(step.intro.clone());
            lines.extend(step.actions.iter().cloned());
            lines.push(step.check.clone());
            lines.push(step.why.clone());
        }
        lines.join("\n")
    };
    for id in ["materials-orient-sapphire", "materials-set-crystal-axis"] {
        let text = lesson(id);
        assert!(text.contains("c-axis"), "{id} names the handle c-axis");
        for gone in ["marked Axis", "round Axis handle"] {
            assert!(!text.contains(gone), "{id} still says {gone:?}");
        }
    }
    let tanzanite = lesson("materials-best-blue-tanzanite");
    assert!(
        tanzanite.contains("X (\u{3b1})"),
        "the tanzanite lesson names the second handle X (α)"
    );
    assert!(
        tanzanite.contains("Z (\u{3b3})"),
        "the tanzanite lesson names the first handle Z (γ)"
    );
    assert!(
        !tanzanite.contains("marked 2nd"),
        "the tanzanite lesson no longer calls the second handle 2nd"
    );
}

/// The direction menu sits behind Find the Axis, the rule choices behind Change.
#[test]
fn the_rule_and_the_axis_menu_are_reached_by_their_buttons() {
    let guide = guide_named("planning-override-orientation");
    let find = &guide.steps[2];
    assert_eq!(find.title, "Find the direction");
    assert!(
        find.actions
            .iter()
            .any(|action| action.contains("Find the Axis")),
        "the direction step opens the menu with Find the Axis: {:?}",
        find.actions
    );
    assert!(
        find.why.contains("From Color Zones"),
        "the why names the last entry of the menu: {:?}",
        find.why
    );
    let rule = &guide.steps[3];
    assert_eq!(rule.title, "Read the rule line");
    assert!(
        rule.actions
            .iter()
            .any(|action| action.contains("Click Change")),
        "the rule step opens the choices with Change: {:?}",
        rule.actions
    );
    assert!(
        rule.actions
            .iter()
            .all(|action| !action.contains("Material Default")),
        "the rule card calls its first choice Default: {:?}",
        rule.actions
    );
    for step in &guide.steps {
        for text in [&step.title, &step.intro, &step.check, &step.why] {
            assert!(
                !text.contains("Rough Color"),
                "{:?} still names Rough Color: {text:?}",
                step.title
            );
        }
        for action in &step.actions {
            assert!(
                !action.contains("Rough Color"),
                "{:?} still names Rough Color: {action:?}",
                step.title
            );
        }
    }
}

#[test]
fn the_axis_pill_is_outlined_and_the_lessons_sit_in_their_sections() {
    for (id, category) in LESSONS {
        let guide = guide_named(id);
        assert_eq!(guide.category, category, "{id}");
        if id == TOURMALINE {
            assert_eq!(guide.starting_state, StartingState::Template(8));
        } else {
            assert!(
                matches!(
                    guide.starting_state,
                    StartingState::CurrentDesign | StartingState::Template(5)
                ),
                "{id} works with the open design or the Rich Teaching Design"
            );
        }
    }
    for id in ["materials-orient-sapphire", "materials-set-crystal-axis"] {
        let guide = guide_named(id);
        assert!(
            guide
                .steps
                .iter()
                .any(|step| step.highlight_target == "crystal_axis_toggle"),
            "{id} outlines the Crystal Axis pill"
        );
    }
}

#[test]
fn no_crystal_axis_lesson_mentions_what_the_manual_keeps_out_of_the_interface() {
    for (id, _) in LESSONS {
        let guide = guide_named(id);
        for step in &guide.steps {
            let text = format!(
                "{} {} {} {} {}",
                step.title,
                step.intro,
                step.actions.join(" "),
                step.check,
                step.why
            )
            .to_lowercase();
            for word in [
                concat!("col", "our"),
                "chromophore",
                concat!("fluor", "escen"),
                concat!("uv", " lamp"),
                concat!(" a", "i "),
            ] {
                assert!(
                    !text.contains(word),
                    "{id}, {:?}: the text contains {word:?}",
                    step.title
                );
            }
        }
    }
}
