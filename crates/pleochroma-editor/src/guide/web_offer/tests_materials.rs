//! Tests of the browser pieces for the Materials lessons on the Stone tab: the shared
//! Path-Traced and Show the Crystal Axis steps, and the sapphire, tourmaline, tanzanite,
//! set-axis and silk lessons' offer rows and browser wording.

use super::{
    WebClass, WebLibrary,
    data_materials::{
        WEB_DRAG_CHECK, WEB_PATH_TRACED_CHECK, WEB_PATH_TRACED_WHY, WEB_SHOW_AXIS,
        path_traced_step, show_axis_step,
    },
    data_viewing::WEB_PATH_TRACED,
    is_offered_on_web,
    overlay::{GuideOverlay, adapt_with_overlays},
    tests::words,
    web_lesson, web_text_problems,
};
use crate::{
    crystal_axis::SECOND_AXIS_NOTE,
    guide::{
        Goal, Guide, GuideCatalog, GuideCategory, GuideStep, Perform, StepField, screen_text,
        viewing_events::CRYSTAL_AXIS_DRAGGED,
    },
};

/// The step of `guide` titled `title`.
fn step_titled<'a>(guide: &'a Guide, title: &str) -> &'a GuideStep {
    guide
        .steps
        .iter()
        .find(|step| step.title == title)
        .unwrap_or_else(|| panic!("the lesson has the step {title:?}"))
}

/// The three browser lines name the browser's controls and no desktop-only place, and each one
/// marks the control it tells the learner to use. The shared steps reword the sapphire lesson's
/// own steps with no edit left unmatched.
#[test]
fn the_shared_steps_name_no_desktop_place() {
    let sample = Guide::new("sample", "Sample", "A sample.", GuideCategory::Materials).step(
        GuideStep::new("Read", "Read each line.")
            .actions([WEB_SHOW_AXIS])
            .check(WEB_PATH_TRACED_CHECK)
            .why(WEB_PATH_TRACED_WHY),
    );
    assert_eq!(web_text_problems(&sample, false), [] as [String; 0]);
    let step = &sample.steps[0];
    assert_eq!(
        step.field_control_names(StepField::Action(0)),
        ["Crystal Axis"]
    );
    assert_eq!(step.field_control_names(StepField::Check), ["Path-Traced"]);
    assert_eq!(step.field_control_names(StepField::Why), ["Solid"]);

    let catalogue = GuideCatalog::new();
    let desktop = catalogue
        .get("materials-orient-sapphire")
        .expect("the sapphire lesson exists");
    let overlay = GuideOverlay::new("materials-orient-sapphire")
        .step(path_traced_step())
        .step(show_axis_step());
    let (web, problems) = adapt_with_overlays(desktop, [&overlay]);
    assert!(problems.is_empty(), "{problems:#?}");
    let traced = step_titled(&web, "Look at it in Path-Traced");
    assert_eq!(traced.actions, [screen_text(WEB_PATH_TRACED).into_owned()]);
    assert_eq!(
        traced.check,
        screen_text(WEB_PATH_TRACED_CHECK).into_owned()
    );
    assert_eq!(traced.why, screen_text(WEB_PATH_TRACED_WHY).into_owned());
    assert_eq!(
        traced.field_control_names(StepField::Check),
        ["Path-Traced"]
    );
    assert_eq!(traced.field_control_names(StepField::Why), ["Solid"]);
    let axis = step_titled(&web, "Show the Crystal Axis");
    assert_eq!(axis.actions, [screen_text(WEB_SHOW_AXIS).into_owned()]);
    assert_eq!(
        axis.field_control_names(StepField::Action(0)),
        ["Crystal Axis"]
    );
}

/// The sapphire lesson is offered on every browser: the shared steps and the Doubling step name
/// the browser's Render tab and metrics, the Pick, Set for this Stone and Through the Table
/// steps hold as written, every step keeps the desktop's goal, and the Stone tab step outlines
/// the Stone tab.
#[test]
fn the_sapphire_lesson_is_offered_on_every_browser() {
    let lesson =
        web_lesson("materials-orient-sapphire").expect("the sapphire lesson is in the offer table");
    assert_eq!(lesson.class, WebClass::D);
    let catalogue = GuideCatalog::new();
    let desktop = catalogue
        .get("materials-orient-sapphire")
        .expect("the sapphire lesson exists");
    for library in [WebLibrary::Unavailable, WebLibrary::Available] {
        assert!(
            is_offered_on_web("materials-orient-sapphire", library),
            "the sapphire lesson is offered with {library:?}"
        );
        let guide = catalogue
            .web_guide("materials-orient-sapphire", library)
            .expect("the sapphire lesson is offered with every library state");
        assert_eq!(
            web_text_problems(&guide, lesson.needs_library),
            [] as [String; 0]
        );
        let text = words(&guide);
        for gone in [
            "side panel",
            "FACE-UP card",
            "figures card over the picture",
            "Show menu",
            "view buttons",
        ] {
            assert!(
                !text.contains(gone),
                "the web sapphire lesson still says {gone:?}: {text}"
            );
        }
        let axis = step_titled(&guide, "Set the axis for this stone");
        assert_eq!(axis.highlight_target, "stone_tab");
        assert_eq!(
            axis.actions,
            [
                "In the Stone tab, find Crystal Axis.".to_owned(),
                screen_text("Click [[Set for This Stone]].").into_owned(),
            ]
        );
        let through = step_titled(&guide, "Look through the table");
        assert_eq!(
            through.actions,
            [screen_text("Under the presets, click [[Through the Table]].").into_owned()]
        );
        assert_eq!(guide.steps.len(), desktop.steps.len());
        for (shown, source) in guide.steps.iter().zip(&desktop.steps) {
            assert_eq!(shown.title, source.title);
            assert_eq!(
                format!("{:?}", shown.goal),
                format!("{:?}", source.goal),
                "{} must keep the desktop's goal on the web",
                shown.title
            );
        }
        let doubling = step_titled(&guide, "Read the Doubling");
        assert_eq!(
            doubling.intro,
            screen_text(
                "Two more figures join the metrics over the picture on the [[Render]] tab once a stone has an axis."
            )
            .into_owned()
        );
        assert_eq!(doubling.field_control_names(StepField::Intro), ["Render"]);
        assert_eq!(
            doubling.actions,
            [
                screen_text(
                    "The metrics sit at the bottom left of the [[Render]] tab. In a narrow window, Axis and Doubling share the last row."
                )
                .into_owned(),
                "After Extinction, Axis is the angle between the crystal axis and the table normal. It reads 0\u{b0} here."
                    .to_owned(),
                screen_text(
                    "Doubling is how far apart, in arc-minutes, the two rays of the split light leave the stone. Straight down along the axis the light stays one ray. It splits where it crosses the stone, so the figure is not zero. Choose [[In the Table Plane]] in the Stone tab and watch it change."
                )
                .into_owned(),
            ]
        );
        assert_eq!(
            doubling.field_control_names(StepField::Action(0)),
            ["Render"]
        );
        assert!(
            doubling
                .field_control_names(StepField::Action(1))
                .is_empty(),
            "Axis, Doubling and Extinction are read, not clicked"
        );
        assert_eq!(
            doubling.field_control_names(StepField::Action(2)),
            ["In the Table Plane"]
        );
    }
}

/// The tourmaline lesson is offered on every browser: the shared Path-Traced step names the
/// Render tab's QUALITY pills, the Pick and the preset steps hold as the desktop writes them
/// on the browser's Stone tab and outline that tab, every step keeps the desktop's goal, and
/// no line names "side panel" or "view buttons".
#[test]
fn the_tourmaline_lesson_is_offered_on_every_browser() {
    let lesson = web_lesson("materials-tourmaline-axis-in-table")
        .expect("the tourmaline lesson is in the offer table");
    assert_eq!(lesson.class, WebClass::D);
    let catalogue = GuideCatalog::new();
    let desktop = catalogue
        .get("materials-tourmaline-axis-in-table")
        .expect("the tourmaline lesson exists");
    for library in [WebLibrary::Unavailable, WebLibrary::Available] {
        assert!(
            is_offered_on_web("materials-tourmaline-axis-in-table", library),
            "the tourmaline lesson is offered with {library:?}"
        );
        let guide = catalogue
            .web_guide("materials-tourmaline-axis-in-table", library)
            .expect("the tourmaline lesson is offered with every library state");
        assert_eq!(
            web_text_problems(&guide, lesson.needs_library),
            [] as [String; 0]
        );
        let text = words(&guide);
        for gone in ["side panel", "view buttons"] {
            assert!(
                !text.contains(gone),
                "the web tourmaline lesson still says {gone:?}: {text}"
            );
        }
        let traced = step_titled(&guide, "Look at it in Path-Traced");
        assert_eq!(traced.actions, [screen_text(WEB_PATH_TRACED).into_owned()]);
        assert_eq!(
            traced.check,
            screen_text(WEB_PATH_TRACED_CHECK).into_owned()
        );
        assert_eq!(traced.why, screen_text(WEB_PATH_TRACED_WHY).into_owned());
        assert_eq!(
            traced.field_control_names(StepField::Check),
            ["Path-Traced"]
        );
        assert_eq!(traced.field_control_names(StepField::Why), ["Solid"]);

        let choose = step_titled(&guide, "Choose Tourmaline");
        assert_eq!(
            choose.actions,
            [
                "Open the Stone tab of the inspector, below the tier table.".to_owned(),
                "Set Material to Tourmaline. It applies at once.".to_owned(),
            ]
        );
        assert_eq!(choose.highlight_target, "stone_tab");
        let in_plane = step_titled(&guide, "Lay the axis in the table plane");
        assert_eq!(
            in_plane.actions,
            [
                "In the Stone tab, find Crystal Axis.".to_owned(),
                screen_text("Click [[In the Table Plane]].").into_owned(),
            ]
        );
        assert_eq!(in_plane.highlight_target, "stone_tab");
        let turn = step_titled(&guide, "Set Azimuth to 90 degrees");
        assert_eq!(
            turn.field_control_names(StepField::Action(0)),
            ["Tilt", "Azimuth"]
        );
        assert_eq!(turn.highlight_target, "stone_tab");
        let along = step_titled(&guide, "Turn it along the width");
        assert_eq!(
            along.actions,
            [screen_text(
                "Click [[Along the Width]], the next preset under [[In the Table Plane]]."
            )
            .into_owned()]
        );
        assert_eq!(along.highlight_target, "stone_tab");
        let compare = step_titled(&guide, "Compare the two");
        assert_eq!(
            compare.field_control_names(StepField::Action(1)),
            ["As Material", "Undo"]
        );
        assert_eq!(guide.steps.len(), desktop.steps.len());
        for (shown, source) in guide.steps.iter().zip(&desktop.steps) {
            assert_eq!(shown.title, source.title);
            assert_eq!(
                format!("{:?}", shown.goal),
                format!("{:?}", source.goal),
                "{} must keep the desktop's goal on the web",
                shown.title
            );
        }
    }
}

/// The tanzanite lesson is offered on every browser: the shared Path-Traced step names the
/// Render tab's QUALITY pills, the Pick, Second Axis and preset steps hold as the desktop
/// writes them on the browser's Stone tab and outline that tab, every step keeps the
/// desktop's goal, and the note the lesson quotes is the shared `SECOND_AXIS_NOTE`.
#[test]
fn the_tanzanite_lesson_is_offered_on_every_browser() {
    let lesson = web_lesson("materials-best-blue-tanzanite")
        .expect("the tanzanite lesson is in the offer table");
    assert_eq!(lesson.class, WebClass::D);
    let catalogue = GuideCatalog::new();
    let desktop = catalogue
        .get("materials-best-blue-tanzanite")
        .expect("the tanzanite lesson exists");
    for library in [WebLibrary::Unavailable, WebLibrary::Available] {
        assert!(
            is_offered_on_web("materials-best-blue-tanzanite", library),
            "the tanzanite lesson is offered with {library:?}"
        );
        let guide = catalogue
            .web_guide("materials-best-blue-tanzanite", library)
            .expect("the tanzanite lesson is offered with every library state");
        assert_eq!(
            web_text_problems(&guide, lesson.needs_library),
            [] as [String; 0]
        );
        let text = words(&guide);
        for gone in [
            "side panel",
            "view buttons",
            "FACE-UP card",
            "figures card over the picture",
            "Show menu",
        ] {
            assert!(
                !text.contains(gone),
                "the web tanzanite lesson still says {gone:?}: {text}"
            );
        }
        tanzanite_browser_steps(&guide);
        assert_eq!(guide.steps.len(), desktop.steps.len());
        for (shown, source) in guide.steps.iter().zip(&desktop.steps) {
            assert_eq!(shown.title, source.title);
            assert_eq!(
                format!("{:?}", shown.goal),
                format!("{:?}", source.goal),
                "{} must keep the desktop's goal on the web",
                shown.title
            );
        }
    }
}

/// The web view of the tanzanite lesson's steps: every step but Path-Traced holds the desktop
/// wording on the browser's Stone tab, and the Stone tab steps outline that tab.
fn tanzanite_browser_steps(guide: &Guide) {
    let traced = step_titled(guide, "Look at it in Path-Traced");
    assert_eq!(traced.actions, [screen_text(WEB_PATH_TRACED).into_owned()]);
    assert_eq!(
        traced.check,
        screen_text(WEB_PATH_TRACED_CHECK).into_owned()
    );
    assert_eq!(traced.why, screen_text(WEB_PATH_TRACED_WHY).into_owned());
    assert_eq!(
        traced.field_control_names(StepField::Check),
        ["Path-Traced"]
    );
    assert_eq!(traced.field_control_names(StepField::Why), ["Solid"]);

    let choose = step_titled(guide, "Choose Tanzanite");
    assert_eq!(
        choose.actions,
        [
            "Open the Stone tab of the inspector, below the tier table.".to_owned(),
            "Set Material to Tanzanite. It applies at once.".to_owned(),
        ]
    );
    assert_eq!(choose.highlight_target, "stone_tab");

    let second = step_titled(guide, "Set the Second Axis");
    assert_eq!(second.highlight_target, "stone_tab");
    assert_eq!(
        second.actions,
        [
            screen_text("In the Stone tab, find Crystal Axis and click [[Set for This Stone]].")
                .into_owned(),
            screen_text(
                "Under Second Axis, click [[Set]], and drag the Turn slider a little to the right.",
            )
            .into_owned(),
        ]
    );
    assert_eq!(
        second.field_control_names(StepField::Action(0)),
        ["Set for This Stone"]
    );
    assert_eq!(second.field_control_names(StepField::Action(1)), ["Set"]);
    assert_eq!(
        second.field_control_names(StepField::Check),
        ["Turn", "Second Axis", "X (\u{3b1})", "Z (\u{3b3})"]
    );

    let blue = step_titled(guide, "Choose Best Blue Face-Up");
    assert_eq!(blue.highlight_target, "stone_tab");
    assert_eq!(
        blue.actions,
        [screen_text("Under the presets, click [[Best Blue Face-Up]].").into_owned()]
    );
    let violet = step_titled(guide, "Choose Violet Face-Up");
    assert_eq!(violet.highlight_target, "stone_tab");
    assert_eq!(
        violet.actions,
        [screen_text("Click [[Violet Face-Up]].").into_owned()]
    );

    let why = step_titled(guide, "Why the Second Axis matters");
    assert_eq!(
        why.actions,
        [
            format!("Click Not Set under Second Axis and read the note: {SECOND_AXIS_NOTE}"),
            screen_text(
                "Click [[Violet Face-Up]] again to get the exact color back, and [[Undo]] to take a choice back.",
            )
            .into_owned(),
        ]
    );
    assert!(
        why.actions[0].contains(SECOND_AXIS_NOTE),
        "the lesson quotes the card's note: {:?}",
        why.actions
    );
    assert_eq!(why.field_control_names(StepField::Action(0)), ["Not Set"]);
    assert_eq!(
        why.field_control_names(StepField::Action(1)),
        ["Violet Face-Up", "Undo"]
    );
}

/// The set-axis lesson is offered on every browser: the Crystal Axis step names the browser's
/// toolbar button, the Drag the handle look-for line drops the desktop's Axis angle readout
/// (the browser shows Axis only in the Render tab's metrics while the handle can be dragged
/// on any tab), every step keeps the desktop's goal, and the Undo step keeps the desktop's
/// Undo recipe.
#[test]
fn the_set_axis_lesson_is_offered_on_every_browser() {
    let lesson = web_lesson("materials-set-crystal-axis")
        .expect("the set-axis lesson is in the offer table");
    assert_eq!(lesson.class, WebClass::D);
    let catalogue = GuideCatalog::new();
    let desktop = catalogue
        .get("materials-set-crystal-axis")
        .expect("the set-axis lesson exists");
    for library in [WebLibrary::Unavailable, WebLibrary::Available] {
        assert!(
            is_offered_on_web("materials-set-crystal-axis", library),
            "the set-axis lesson is offered with {library:?}"
        );
        let guide = catalogue
            .web_guide("materials-set-crystal-axis", library)
            .expect("the set-axis lesson is offered with every library state");
        assert_eq!(
            web_text_problems(&guide, lesson.needs_library),
            [] as [String; 0]
        );
        let text = words(&guide);
        for gone in ["side panel", "Show menu"] {
            assert!(
                !text.contains(gone),
                "the web set-axis lesson still says {gone:?}: {text}"
            );
        }
        let reading = step_titled(&guide, "Turn the axis with your hand");
        assert_eq!(
            reading.intro,
            "With the Crystal Axis showing, its handle can be dragged, as well as the sliders in the Stone tab."
        );
        assert_eq!(
            reading.field_control_names(StepField::Action(0)),
            ["c-axis"]
        );

        let show = step_titled(&guide, "Show the Crystal Axis");
        assert_eq!(show.actions, [screen_text(WEB_SHOW_AXIS).into_owned()]);
        assert_eq!(
            show.field_control_names(StepField::Action(0)),
            ["Crystal Axis"]
        );
        assert_eq!(show.field_control_names(StepField::Check), ["c-axis"]);

        let drag = step_titled(&guide, "Drag the handle");
        assert_eq!(drag.check, screen_text(WEB_DRAG_CHECK).into_owned());
        assert!(
            !drag.check.contains("over the picture"),
            "the drag look-for line drops the desktop's Axis angle readout: {:?}",
            drag.check
        );
        assert_eq!(
            drag.field_control_names(StepField::Check),
            ["Stone", "Set for This Stone", "Tilt", "Azimuth"]
        );
        assert_eq!(drag.highlight_target, "solid_viewport");
        assert!(
            matches!(&drag.goal, Goal::Event(name) if name == CRYSTAL_AXIS_DRAGGED),
            "{:?}",
            drag.goal
        );

        let escape = step_titled(&guide, "Escape puts it back");
        assert_eq!(escape.highlight_target, "solid_viewport");

        let undo = step_titled(&guide, "Undo the turn");
        assert_eq!(
            undo.perform,
            Some(Perform::undo()),
            "Next keeps the desktop's Undo recipe"
        );
        assert_eq!(undo.field_control_names(StepField::Action(0)), ["Undo"]);

        let back = step_titled(&guide, "Back to the material's axis");
        assert_eq!(back.highlight_target, "stone_tab");
        assert_eq!(
            back.actions,
            [
                "In the Stone tab, find Crystal Axis.".to_owned(),
                screen_text(
                    "Click [[Set for This Stone]] to give the stone an axis of its own again, then click [[As Material]] to hand it back to the material."
                )
                .into_owned(),
            ]
        );
        assert_eq!(
            back.field_control_names(StepField::Action(1)),
            ["Set for This Stone", "As Material"]
        );

        assert_eq!(guide.steps.len(), desktop.steps.len());
        for (shown, source) in guide.steps.iter().zip(&desktop.steps) {
            assert_eq!(shown.title, source.title);
            assert_eq!(
                format!("{:?}", shown.goal),
                format!("{:?}", source.goal),
                "{} must keep the desktop's goal on the web",
                shown.title
            );
        }
    }
}

/// The silk lesson is offered on every browser: the shared Path-Traced step names the Render
/// tab's QUALITY pills, every other step holds the desktop's wording on the browser's Stone
/// tab (the Sapphire pick, the axis set and Through the Table, the Star Silk preset, the Silk
/// Turn, the Chrysoberyl material change with Cat's-Eye Silk, and the closing reading), every
/// step keeps the desktop's goal, and the Stone tab steps outline the Stone tab.
#[test]
fn the_silk_lesson_is_offered_on_every_browser() {
    let lesson =
        web_lesson("materials-silk-sapphire").expect("the silk lesson is in the offer table");
    assert_eq!(lesson.class, WebClass::D);
    let catalogue = GuideCatalog::new();
    let desktop = catalogue
        .get("materials-silk-sapphire")
        .expect("the silk lesson exists");
    for library in [WebLibrary::Unavailable, WebLibrary::Available] {
        assert!(
            is_offered_on_web("materials-silk-sapphire", library),
            "the silk lesson is offered with {library:?}"
        );
        let guide = catalogue
            .web_guide("materials-silk-sapphire", library)
            .expect("the silk lesson is offered with every library state");
        assert_eq!(
            web_text_problems(&guide, lesson.needs_library),
            [] as [String; 0]
        );
        let text = words(&guide);
        for gone in ["side panel", "view buttons", "top left of the picture"] {
            assert!(
                !text.contains(gone),
                "the web silk lesson still says {gone:?}: {text}"
            );
        }
        let traced = step_titled(&guide, "Look at it in Path-Traced");
        assert_eq!(traced.actions, [screen_text(WEB_PATH_TRACED).into_owned()]);
        assert_eq!(
            traced.check,
            screen_text(WEB_PATH_TRACED_CHECK).into_owned()
        );
        assert_eq!(traced.why, screen_text(WEB_PATH_TRACED_WHY).into_owned());
        assert_eq!(
            traced.field_control_names(StepField::Check),
            ["Path-Traced"]
        );
        assert_eq!(traced.field_control_names(StepField::Why), ["Solid"]);
        assert_eq!(traced.highlight_target, "view_modes");

        let cats_eye = step_titled(&guide, "A Cat's-Eye needs a Second Axis");
        assert_eq!(
            cats_eye.actions[0],
            "In the Stone tab, set Material to Chrysoberyl (Yellow)."
        );
        assert_eq!(cats_eye.highlight_target, "stone_tab");

        assert_eq!(guide.steps.len(), desktop.steps.len());
        for (shown, source) in guide.steps.iter().zip(&desktop.steps) {
            assert_eq!(shown.title, source.title);
            assert_eq!(
                format!("{:?}", shown.goal),
                format!("{:?}", source.goal),
                "{} must keep the desktop's goal on the web",
                shown.title
            );
            assert_eq!(shown.highlight_target, source.highlight_target);
            if shown.title == "Look at it in Path-Traced" {
                continue;
            }
            assert_eq!(shown.intro, source.intro, "{}", shown.title);
            assert_eq!(shown.check, source.check, "{}", shown.title);
            assert_eq!(shown.why, source.why, "{}", shown.title);
            if shown.title == "Choose Sapphire" {
                // The Stone tab place rule rewrites the pick's way to the inspector's tab.
                assert_eq!(
                    shown.actions[0],
                    screen_text("Open the [[Stone]] tab of the inspector, below the tier table.")
                        .into_owned()
                );
                assert_eq!(shown.actions[1..], source.actions[1..]);
            } else {
                assert_eq!(shown.actions, source.actions, "{}", shown.title);
            }
        }
        let on_stone_tab: Vec<&str> = guide
            .steps
            .iter()
            .filter(|step| step.highlight_target == "stone_tab")
            .map(|step| step.title.as_str())
            .collect();
        assert_eq!(
            on_stone_tab,
            [
                "Choose Sapphire",
                "Set the axis for this stone",
                "Choose a silk preset",
                "Turn the silk",
                "A Cat's-Eye needs a Second Axis",
            ],
            "the four silk steps and the Sapphire pick outline the Stone tab"
        );
    }
}
