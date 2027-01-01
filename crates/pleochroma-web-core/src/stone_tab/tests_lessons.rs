//! Goals of the browser's Crystal Axis lessons against the browser's own edits.
//!
//! The lessons are offered on the web with the desktop's goals: the material picks read the
//! design's material, which the browser's material pick sets, and the axis steps wait for the
//! events the Stone tab's Crystal Axis card raises. Through the Table turns the axis straight up
//! through the table, so the HUD's Axis figure reads 0 degrees, the tourmaline lesson's flat
//! presets turn the solved stone's axis in one undoable edit each, and the tanzanite lesson's
//! quoted note is the Crystal Axis card's own note until a color preset sets the Second Axis.
//! The set-axis lesson's Undo step follows the browser's own handle drag: one drag of three
//! moves is one undo step, so one Undo puts the stone back on the material's axis, and a second
//! drag is a step of its own, so Escape during it takes back only that drag. The silk lesson's
//! preset, turn and Cat's-Eye steps read the shared `inclusions` rules over the browser's
//! Stone tab edits: Star Silk, a dragged Silk Turn and Cat's-Eye Silk on a Chrysoberyl whose
//! Second Axis is set.

use std::time::Duration;

use pleochroma::optics::materials::GemMaterial;
use pleochroma_cut_core::{
    AxisPreset, ColorPresetId, Design, Edit, MaterialSelection, StoneRenderEffects,
};
use pleochroma_editor::{
    EditorSession,
    crystal_axis::{
        PresetChoice, SECOND_AXIS_NOTE, as_material, set_for_this_stone, with_angles,
        with_color_preset_from, with_geometry_preset, with_second_axis,
    },
    guide::{
        Guide, GuideCatalog, GuideStep, Perform, StartingState, WebLibrary, lesson_start_spec,
        viewing_events::{
            CRYSTAL_AXIS_SET_FOR_STONE, CRYSTAL_AXIS_THROUGH_TABLE_CHOSEN, geometry_preset_event,
        },
    },
    inclusions,
    manipulate::crystal_axis::{AXIS_DRAG_COALESCE_KEY, AxisHandle, AxisView, begin},
    stone_look::effects_edit,
};

use super::{
    AxisCard, axis_card_with, design_to_gpu_planes_from_solved, width_azimuth_deg_of_planes,
};
use crate::{
    guide_judge::{UiFacts, goal_is_met},
    guide_perform::{Atom, Command, plan},
    material_pick::pick_edit_for,
    settings::{RenderSettings, axis},
};

/// The card as one refresh with a memo of its own builds it.
fn axis_card(design: &Design, custom: &[GemMaterial], width_azimuth: Option<f64>) -> AxisCard {
    let memo = pleochroma_cut_core::crystal_axis::ColorPresetMemo::default();
    axis_card_with(design, custom, width_azimuth, &memo)
}

/// Start on the guide's own template with no material chosen.
fn lesson_session(guide: &Guide) -> EditorSession {
    let StartingState::Template(card) = &guide.starting_state else {
        panic!("the lesson starts from a template");
    };
    let template_index = i32::try_from(*card).expect("a gallery card index");
    EditorSession::try_from_template(lesson_start_spec(template_index), template_index)
        .expect("the lesson's template starts a session")
}

/// "Choose Sapphire" is unmet on Template 5 and met once the browser's material pick applies
/// Sapphire; the axis steps wait for the browser's own events; and after Set for This Stone and
/// Through the Table the HUD's Axis figure reads 0 degrees.
#[test]
fn the_sapphire_goals_follow_the_browsers_own_edits() {
    let catalogue = GuideCatalog::new();
    let guide = catalogue
        .web_guide("materials-orient-sapphire", WebLibrary::Unavailable)
        .expect("the sapphire lesson is offered without the library");
    let mut session = lesson_session(&guide);
    let facts = UiFacts::default();
    let no_events: &[String] = &[];

    let pick = guide
        .steps
        .iter()
        .find(|step| step.title == "Choose Sapphire")
        .expect("the lesson picks the Sapphire material");
    assert!(
        !goal_is_met(pick, Some(&session.design), &facts, no_events),
        "Template 5 starts without a material, not Sapphire"
    );
    session
        .apply(pick_edit_for(
            &session.design,
            MaterialSelection {
                name: Some("Sapphire".to_owned()),
                ..MaterialSelection::none()
            },
        ))
        .expect("the sapphire pick applies");
    assert!(
        goal_is_met(pick, Some(&session.design), &facts, no_events),
        "the material pick completes Choose Sapphire"
    );

    let axis_step = guide
        .steps
        .iter()
        .find(|step| step.title == "Set the axis for this stone")
        .expect("the lesson sets the axis for this stone");
    assert!(
        !goal_is_met(axis_step, Some(&session.design), &facts, no_events),
        "setting the axis waits for the browser's event"
    );
    assert!(
        goal_is_met(
            axis_step,
            Some(&session.design),
            &facts,
            &[CRYSTAL_AXIS_SET_FOR_STONE.to_owned()],
        ),
        "the Stone tab's Set for This Stone completes the axis step"
    );
    let through_step = guide
        .steps
        .iter()
        .find(|step| step.title == "Look through the table")
        .expect("the lesson looks through the table");
    assert!(
        !goal_is_met(through_step, Some(&session.design), &facts, no_events),
        "the preset step waits for the browser's event"
    );
    assert!(
        goal_is_met(
            through_step,
            Some(&session.design),
            &facts,
            &[CRYSTAL_AXIS_THROUGH_TABLE_CHOSEN.to_owned()],
        ),
        "the Crystal Axis card's Through the Table completes the preset step"
    );

    let sapphire = GemMaterial::by_name("Sapphire").expect("a built-in material");
    let set = set_for_this_stone(&session.design.render_effects, &sapphire)
        .expect("a sapphire has a crystal axis");
    let through = with_geometry_preset(&set, &sapphire, AxisPreset::ThroughTheTable, None)
        .expect("Through the Table needs no measured width");
    session.design.render_effects = through;
    let linked = RenderSettings {
        link_material: true,
        ..RenderSettings::default()
    };
    let axes = axis::shown_axes(&linked, &session.design, &[])
        .expect("the linked Sapphire render traces an axis");
    assert_eq!(axis::axis_angle_text(Some(&axes)), "0\u{b0}");
}

/// Follow the web lesson on its own Emerald Step Cut. Both preset events must agree with
/// the committed direction. The intervening slider edit has no event of its own.
#[test]
fn the_tourmaline_goals_follow_the_browsers_own_edits() {
    let catalogue = GuideCatalog::new();
    let guide = catalogue
        .web_guide(
            "materials-tourmaline-axis-in-table",
            WebLibrary::Unavailable,
        )
        .expect("the tourmaline lesson is offered without the library");
    assert_eq!(guide.starting_state, StartingState::Template(8));
    let [_, pick, view, plane, turn, along, _] = guide.steps.as_slice() else {
        panic!("the tourmaline lesson has seven steps");
    };
    assert_eq!(pick.title, "Choose Tourmaline");
    assert_eq!(plane.title, "Lay the axis in the table plane");
    assert_eq!(turn.title, "Set Azimuth to 90 degrees");
    assert_eq!(along.title, "Turn it along the width");

    let mut emerald = lesson_session(&guide);
    let facts = UiFacts::default();
    let met = |step: &GuideStep, session: &EditorSession, events: &[String]| {
        goal_is_met(step, Some(&session.design), &facts, events)
    };
    assert!(!met(pick, &emerald, &[]));
    emerald
        .apply(pick_edit_for(
            &emerald.design,
            MaterialSelection {
                name: Some("Tourmaline".to_owned()),
                ..MaterialSelection::none()
            },
        ))
        .expect("the tourmaline pick applies");
    assert!(met(pick, &emerald, &[]));
    assert!(met(view, &emerald, &[]), "the Render tab is Path-Traced");

    let material = super::stone_material(&emerald.design, &[]).expect("the picked Tourmaline");
    let width = Some(emerald_width(&emerald));
    let plane_event = [geometry_preset_event(AxisPreset::InTheTablePlane).to_owned()];
    let width_event = [geometry_preset_event(AxisPreset::AlongTheWidth).to_owned()];
    let before = emerald.design.render_effects;
    assert!(!met(plane, &emerald, &plane_event), "no override yet");
    let flat = with_geometry_preset(&before, &material, AxisPreset::InTheTablePlane, width)
        .expect("In the Table Plane applies");
    apply_effects(&mut emerald, flat);
    let card = axis_card(&emerald.design, &[], width);
    assert_eq!(
        card.section.active,
        Some(PresetChoice::Geometry(AxisPreset::InTheTablePlane))
    );
    assert_eq!(
        (card.section.tilt_deg, card.section.azimuth_deg),
        (90.0, 0.0)
    );
    assert!(!met(plane, &emerald, &[]));
    assert!(met(plane, &emerald, &plane_event));
    assert!(!met(turn, &emerald, &[]), "the slider still reads zero");

    let turned = with_angles(&flat, &material, flat.c_axis_tilt_deg, 90.0)
        .expect("the Azimuth slider turns the flat axis");
    apply_effects(&mut emerald, turned);
    let card = axis_card(&emerald.design, &[], width);
    assert_eq!(
        (card.section.tilt_deg, card.section.azimuth_deg),
        (90.0, 90.0)
    );
    assert_ne!(
        card.section.active,
        Some(PresetChoice::Geometry(AxisPreset::InTheTablePlane))
    );
    assert!(met(turn, &emerald, &[]));
    assert!(!met(plane, &emerald, &plane_event), "wrong azimuth");
    assert!(!met(along, &emerald, &width_event), "wrong azimuth");

    let aligned = with_geometry_preset(&turned, &material, AxisPreset::AlongTheWidth, width)
        .expect("the measured width sets the preset");
    apply_effects(&mut emerald, aligned);
    assert!(!met(along, &emerald, &[]));
    assert!(!met(along, &emerald, &plane_event));
    assert!(met(along, &emerald, &width_event));

    for previous in [turned, flat, before] {
        emerald
            .undo()
            .expect("undo applies")
            .expect("each axis change is one undo step");
        assert_eq!(emerald.design.render_effects, previous);
    }
}

/// Along the Width appears only after the browser can measure the solved stone.
fn emerald_width(emerald: &EditorSession) -> f64 {
    let unsolved = axis_card(&emerald.design, &[], None);
    assert!(!unsolved.geometry_labels.contains(&"Along the Width"));
    let solved = emerald.design.solve().expect("the emerald step cut solves");
    let planes = design_to_gpu_planes_from_solved(&emerald.design, &solved);
    let width = width_azimuth_deg_of_planes(&planes).expect("the solved stone has a width");
    let card = axis_card(&emerald.design, &[], Some(width));
    assert!(card.geometry_labels.contains(&"Along the Width"));
    assert!(card.section.offers.width_preset_available);
    width
}

/// The note the tanzanite lesson quotes is the one the browser's Crystal Axis card shows: the
/// lesson's material pick leaves the material's color presets, after Set for This Stone the
/// card's note is the shared `SECOND_AXIS_NOTE`, the web guide's "Why the Second Axis matters"
/// step quotes that same note, and after the Violet Face-Up preset the note is gone and Violet
/// is the active preset.
#[test]
fn the_tanzanite_note_is_the_one_the_lesson_quotes() {
    let catalogue = GuideCatalog::new();
    let guide = catalogue
        .web_guide("materials-best-blue-tanzanite", WebLibrary::Unavailable)
        .expect("the tanzanite lesson is offered without the library");
    let mut session = lesson_session(&guide);
    session
        .apply(pick_edit_for(
            &session.design,
            MaterialSelection {
                name: Some("Tanzanite".to_owned()),
                ..MaterialSelection::none()
            },
        ))
        .expect("the tanzanite pick applies");
    let tanzanite = GemMaterial::by_name("Tanzanite").expect("a built-in material");
    let card = axis_card(&session.design, &[], None);
    assert_eq!(
        card.color_labels,
        ["Best Blue Face-Up", "Violet Face-Up"],
        "the lesson's pick leaves the material's color presets, with no body-color override"
    );
    let set = set_for_this_stone(&session.design.render_effects, &tanzanite)
        .expect("a tanzanite has a crystal axis");
    session
        .apply(Edit::SetRenderEffects { effects: set })
        .expect("Set for This Stone applies");
    let card = axis_card(&session.design, &[], None);
    assert_eq!(card.section.note, SECOND_AXIS_NOTE);
    let why = guide
        .steps
        .iter()
        .find(|step| step.title == "Why the Second Axis matters")
        .expect("the lesson explains why the Second Axis matters");
    assert!(
        why.actions[0].contains(SECOND_AXIS_NOTE),
        "the lesson's first action quotes the card's note: {:?}",
        why.actions
    );
    let violet = card
        .section
        .color_presets
        .iter()
        .position(|preset| preset.id == ColorPresetId::VioletFaceUp)
        .expect("Tanzanite offers Violet Face-Up");
    let chosen = with_color_preset_from(
        &session.design.render_effects,
        &tanzanite,
        &card.section.color_presets,
        violet,
    )
    .expect("Violet Face-Up is a color preset of Tanzanite");
    session
        .apply(Edit::SetRenderEffects { effects: chosen })
        .expect("the Violet Face-Up preset applies");
    let card = axis_card(&session.design, &[], None);
    assert_eq!(card.section.note, "");
    assert_eq!(card.section.active, Some(PresetChoice::Color(violet)));
}

/// The set-axis lesson's "Undo the turn" step follows the browser's own drag: on Sapphire as
/// Material a Crystal Axis handle drag of three moves, coalesced under the drag's key at the
/// gesture's own clock reading, is one undo step, so the goal is unmet while the stone is
/// turned and met after one Undo; the desktop's Undo recipe plans as the Undo command.
#[test]
fn the_undo_step_follows_the_browsers_own_drag() {
    let catalogue = GuideCatalog::new();
    let guide = catalogue
        .web_guide("materials-set-crystal-axis", WebLibrary::Unavailable)
        .expect("the set-axis lesson is offered without the library");
    let mut session = lesson_session(&guide);
    session
        .apply(pick_edit_for(
            &session.design,
            MaterialSelection {
                name: Some("Sapphire".to_owned()),
                ..MaterialSelection::none()
            },
        ))
        .expect("the sapphire pick applies");
    let sapphire = GemMaterial::by_name("Sapphire").expect("a built-in material");
    assert!(
        !session.design.render_effects.c_axis_override_enabled,
        "the picked Sapphire is on As Material"
    );
    let undo_step = guide
        .steps
        .iter()
        .find(|step| step.title == "Undo the turn")
        .expect("the lesson undoes the turn");
    assert_eq!(undo_step.perform, Some(Perform::undo()));
    assert_eq!(
        plan(&Perform::undo()),
        Ok(vec![Atom::Command(Command::Undo)]),
        "the Undo recipe plans as the Undo command on the web"
    );
    let facts = UiFacts::default();
    let no_events: &[String] = &[];
    assert!(
        goal_is_met(undo_step, Some(&session.design), &facts, no_events),
        "a stone on As Material has no turn to undo yet"
    );

    // The browser's drag: one gesture begun at the press's clock reading, three pointer
    // points applied as coalesced edits under the drag's key, then the run ended.
    let view = AxisView::Profile {
        center: (200.0, 150.0),
        scale: 40.0,
        offset: (0.0, 0.0),
    };
    let length = 1.0;
    let start = session.design.render_effects;
    let drag = begin(
        AxisHandle::Axis,
        &start,
        &sapphire,
        &view,
        length,
        (0.0, -40.0),
        Duration::from_secs(1),
    )
    .expect("Sapphire has a crystal axis");
    for point in [(240.0, 120.0), (160.0, 120.0), (200.0, 140.0)] {
        let effects = drag
            .effects_at(&sapphire, &view, length, point)
            .expect("the pointer names a direction");
        let Some(edit) = effects_edit(&session.design, effects) else {
            panic!("pointer {point:?} changes the axis");
        };
        session
            .apply_coalescing(edit, AXIS_DRAG_COALESCE_KEY, drag.gesture_now)
            .expect("the turned axis is written");
    }
    session.end_coalesce_run();
    assert!(session.design.render_effects.c_axis_override_enabled);
    assert!(
        !goal_is_met(undo_step, Some(&session.design), &facts, no_events),
        "a turned stone has not been undone"
    );
    session
        .undo()
        .expect("undo works")
        .expect("the drag is one undo step");
    assert!(
        goal_is_met(undo_step, Some(&session.design), &facts, no_events),
        "after one Undo the stone has the material's own axis again"
    );
}

/// Escape during a second Crystal Axis drag drops only that drag: a first drag of two moves,
/// applied and ended, is one history step, and a second drag begun from its result is another
/// step, so the one Undo the page's cancel runs makes the stone look as the first drag left
/// it, not as the material has it.
#[test]
fn escape_drops_only_the_second_drag() {
    let mut session = EditorSession::fresh();
    session
        .apply(pick_edit_for(
            &session.design,
            MaterialSelection {
                name: Some("Sapphire".to_owned()),
                ..MaterialSelection::none()
            },
        ))
        .expect("the sapphire pick applies");
    let sapphire = GemMaterial::by_name("Sapphire").expect("a built-in material");
    let view = AxisView::Profile {
        center: (200.0, 150.0),
        scale: 40.0,
        offset: (0.0, 0.0),
    };
    let length = 1.0;
    let applied = |session: &mut EditorSession,
                   start: StoneRenderEffects,
                   gesture_now: Duration,
                   points: [(f32, f32); 2]| {
        let drag = begin(
            AxisHandle::Axis,
            &start,
            &sapphire,
            &view,
            length,
            (0.0, -40.0),
            gesture_now,
        )
        .expect("Sapphire has a crystal axis");
        for point in points {
            let effects = drag
                .effects_at(&sapphire, &view, length, point)
                .expect("the pointer names a direction");
            let Some(edit) = effects_edit(&session.design, effects) else {
                panic!("pointer {point:?} changes the axis");
            };
            session
                .apply_coalescing(edit, AXIS_DRAG_COALESCE_KEY, drag.gesture_now)
                .expect("the turned axis is written");
        }
        session.end_coalesce_run();
    };
    let start = session.design.render_effects;
    applied(
        &mut session,
        start,
        Duration::from_secs(1),
        [(240.0, 120.0), (160.0, 120.0)],
    );
    let after_first = session.design.render_effects;
    assert!(after_first.c_axis_override_enabled);
    assert_ne!(after_first, start, "the first drag turned the axis");

    applied(
        &mut session,
        after_first,
        Duration::from_secs(30),
        [(200.0, 140.0), (220.0, 100.0)],
    );
    assert_ne!(
        session.design.render_effects, after_first,
        "the second drag turned the axis again"
    );
    session
        .undo()
        .expect("undo works")
        .expect("the second drag is one undo step");
    assert_eq!(
        session.design.render_effects, after_first,
        "the second drag's Undo leaves the first drag's turn in place"
    );
}

/// The step of the silk lesson titled `title`.
fn silk_step<'a>(guide: &'a Guide, title: &str) -> &'a GuideStep {
    guide
        .steps
        .iter()
        .find(|step| step.title == title)
        .unwrap_or_else(|| panic!("the silk lesson has the step {title:?}"))
}

/// Applies `effects` as one Stone tab edit: `stone_look::effects_edit`, which writes nothing
/// when the design already holds them.
fn apply_effects(session: &mut EditorSession, effects: StoneRenderEffects) {
    if let Some(edit) = effects_edit(&session.design, effects) {
        session.apply(edit).expect("the effects apply");
    }
}

/// The silk lesson's goals follow the browser's own edits: "Choose Sapphire" is met by the
/// browser's material pick; after Set for This Stone and Through the Table, Star Silk chosen
/// through the shared Inclusions rule completes "Choose a silk preset"; a Silk Turn of 30
/// degrees completes "Turn the silk" while 0.3 stays under the drag slack; and for a
/// Chrysoberyl (Yellow) the Cat's-Eye Silk preset is refused without the Second Axis and then
/// completes "A Cat's-Eye needs a Second Axis".
#[test]
fn the_silk_goals_follow_the_browsers_own_edits() {
    let catalogue = GuideCatalog::new();
    let guide = catalogue
        .web_guide("materials-silk-sapphire", WebLibrary::Unavailable)
        .expect("the silk lesson is offered without the library");
    let mut session = lesson_session(&guide);
    let facts = UiFacts::default();
    let no_events: &[String] = &[];

    let choose = silk_step(&guide, "Choose Sapphire");
    assert!(
        !goal_is_met(choose, Some(&session.design), &facts, no_events),
        "Template 5 starts without a material, not Sapphire"
    );
    session
        .apply(pick_edit_for(
            &session.design,
            MaterialSelection {
                name: Some("Sapphire".to_owned()),
                ..MaterialSelection::none()
            },
        ))
        .expect("the sapphire pick applies");
    assert!(
        goal_is_met(choose, Some(&session.design), &facts, no_events),
        "the material pick completes Choose Sapphire"
    );

    let axis = silk_step(&guide, "Set the axis for this stone");
    assert!(
        !goal_is_met(axis, Some(&session.design), &facts, no_events),
        "the axis step waits for the browser's event"
    );
    assert!(
        goal_is_met(
            axis,
            Some(&session.design),
            &facts,
            &[CRYSTAL_AXIS_SET_FOR_STONE.to_owned()],
        ),
        "the Stone tab's Set for This Stone completes the axis step"
    );

    silk_axis_preset_and_turn(&guide, &mut session, &facts);
    silk_cats_eye(&guide, &mut session, &facts);
}

/// The silk lesson after the Sapphire pick: with the axis set for this stone and Through the
/// Table, Star Silk is offered and completes the preset step, and a Silk Turn drag of 30
/// degrees completes the turn step while 0.3 degrees stays under the drag slack.
fn silk_axis_preset_and_turn(guide: &Guide, session: &mut EditorSession, facts: &UiFacts) {
    let no_events: &[String] = &[];
    let preset = silk_step(guide, "Choose a silk preset");
    let turn = silk_step(guide, "Turn the silk");
    let cats_eye = silk_step(guide, "A Cat's-Eye needs a Second Axis");
    for (title, step) in [
        ("Choose a silk preset", preset),
        ("Turn the silk", turn),
        ("A Cat's-Eye needs a Second Axis", cats_eye),
    ] {
        assert!(
            !goal_is_met(step, Some(&session.design), facts, no_events),
            "{title} is unmet before any inclusions are chosen"
        );
    }

    let sapphire = GemMaterial::by_name("Sapphire").expect("a built-in material");
    let set = set_for_this_stone(&session.design.render_effects, &sapphire)
        .expect("a sapphire has a crystal axis");
    apply_effects(session, set);
    let through = with_geometry_preset(
        &session.design.render_effects,
        &sapphire,
        AxisPreset::ThroughTheTable,
        None,
    )
    .expect("Through the Table needs no measured width");
    apply_effects(session, through);
    assert!(
        session.design.render_effects.c_axis_override_enabled
            && (
                session.design.render_effects.c_axis_tilt_deg,
                session.design.render_effects.c_axis_azimuth_deg,
            ) == (0.0, 0.0),
        "the axis is set for this stone and stands through the table"
    );
    assert!(
        !goal_is_met(preset, Some(&session.design), facts, no_events),
        "the axis alone does not choose a silk preset"
    );
    let star = inclusions::choose_preset(&session.design.render_effects, "Sapphire", "Star Silk")
        .expect("Star Silk is a preset of Sapphire");
    apply_effects(session, star);
    assert!(
        goal_is_met(preset, Some(&session.design), facts, no_events),
        "Star Silk completes Choose a silk preset"
    );

    let mut controls = inclusions::controls_for(session.design.render_effects.inclusions.as_ref());
    controls.turn_set = true;
    controls.turn_deg = 0.3;
    let small = inclusions::with_controls(&session.design.render_effects, &controls);
    apply_effects(session, small);
    assert!(
        !goal_is_met(turn, Some(&session.design), facts, no_events),
        "0.3 degrees stays under the drag slack"
    );
    controls.turn_deg = 30.0;
    let turned = inclusions::with_controls(&session.design.render_effects, &controls);
    apply_effects(session, turned);
    assert!(
        goal_is_met(turn, Some(&session.design), facts, no_events),
        "Silk Turn 30 degrees completes Turn the silk"
    );
}

/// The silk lesson's closing step: the material pick to Chrysoberyl (Yellow) keeps the render
/// effects; Cat's-Eye Silk is refused while no Second Axis is set and while the axis is handed
/// back to the material, and with both the axis set for this stone and its Second Axis set it
/// is chosen and completes the step.
fn silk_cats_eye(guide: &Guide, session: &mut EditorSession, facts: &UiFacts) {
    let no_events: &[String] = &[];
    let cats_eye = silk_step(guide, "A Cat's-Eye needs a Second Axis");
    session
        .apply(pick_edit_for(
            &session.design,
            MaterialSelection {
                name: Some("Chrysoberyl (Yellow)".to_owned()),
                ..MaterialSelection::none()
            },
        ))
        .expect("the chrysoberyl pick applies");
    assert!(
        session.design.render_effects.inclusions.is_some()
            && session.design.render_effects.c_axis_override_enabled,
        "the material pick keeps the design's render effects"
    );
    assert!(
        !goal_is_met(cats_eye, Some(&session.design), facts, no_events),
        "Star Silk is not Cat's-Eye Silk"
    );
    assert_eq!(
        inclusions::choose_preset(
            &session.design.render_effects,
            "Chrysoberyl (Yellow)",
            "Cat's-Eye Silk",
        ),
        None,
        "Cat's-Eye Silk is refused without a Second Axis"
    );

    let chrysoberyl = GemMaterial::by_name("Chrysoberyl (Yellow)").expect("a built-in material");
    let set = set_for_this_stone(&session.design.render_effects, &chrysoberyl)
        .expect("a chrysoberyl has a crystal axis");
    apply_effects(session, set);
    let second = with_second_axis(&session.design.render_effects, &chrysoberyl, Some(0.0))
        .expect("a chrysoberyl is biaxial");
    apply_effects(session, second);
    let cat = inclusions::choose_preset(
        &session.design.render_effects,
        "Chrysoberyl (Yellow)",
        "Cat's-Eye Silk",
    )
    .expect("Cat's-Eye Silk applies once the Second Axis is set");
    apply_effects(session, cat);
    assert!(
        goal_is_met(cats_eye, Some(&session.design), facts, no_events),
        "Cat's-Eye Silk completes A Cat's-Eye needs a Second Axis"
    );
    let material = as_material(&session.design.render_effects);
    assert_eq!(
        inclusions::choose_preset(&material, "Chrysoberyl (Yellow)", "Cat's-Eye Silk"),
        None,
        "As Material hands the axis back to the material, so Cat's-Eye Silk waits again"
    );
}
