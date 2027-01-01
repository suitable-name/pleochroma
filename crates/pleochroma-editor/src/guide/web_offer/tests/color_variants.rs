//! The Color Variants lesson on the web: offered on every browser, worded for the browser's
//! Stone tab, its COLOR tiles, the Custom editor and the variants saved in this browser.

use super::{
    super::{WebClass, WebLibrary, is_offered_on_web, web_lesson, web_text_problems},
    words,
};
use crate::guide::{Goal, Group, Guide, GuideCatalog, GuideStep, Perform, Platform, StepField};

/// The step of `guide` titled `title`.
fn step_titled<'a>(guide: &'a Guide, title: &str) -> &'a GuideStep {
    guide
        .steps
        .iter()
        .find(|step| step.title == title)
        .unwrap_or_else(|| panic!("the color variants lesson has no step titled {title:?}"))
}

/// The look-for line of the browser's Path-Traced step: the desktop's line names the view
/// buttons and the Solid layer, neither of which the browser's Render tab has.
const WEB_TRACED_CHECK: &str =
    "The picture shows the stone lit with traced light, and Path-Traced is chosen under QUALITY.";

/// The material pick holds as written with the place rule's way to the Stone tab, and the pick
/// step holds as written: it names the Yellow tile and outlines the Stone tab.
fn assert_choose_and_pick_steps(guide: &Guide) {
    let choose = step_titled(guide, "Choose Sapphire");
    assert_eq!(
        choose.actions,
        [
            "Open the Stone tab of the inspector, below the tier table.",
            "Set Material to Sapphire. It applies at once.",
        ]
    );
    assert_eq!(choose.highlight_target, "stone_tab");
    let pick = step_titled(guide, "Pick a built-in variant");
    assert_eq!(
        pick.actions,
        [
            "In the Stone tab find the COLOR section, a grid of tiles.",
            "A sapphire shows Default first, then its color variants, and Custom last. The generic colors are not offered, because a sapphire shows a different color in each direction.",
            "Pick the Yellow tile, or any other variant. It applies at once.",
        ]
    );
    assert_eq!(pick.highlight_target, "stone_tab");
}

/// The browser's Path-Traced step names the Render tab's QUALITY and keeps its goal, its recipe
/// and the view tabs the step leaves usable.
fn assert_path_traced_step(guide: &Guide) {
    let traced = step_titled(guide, "Look at it in Path-Traced");
    assert_eq!(
        traced.intro,
        "The color of each direction shows where light travels through the stone, so a path-traced picture is where to look."
    );
    assert_eq!(
        traced.actions,
        [
            "Click the Render tab above the picture, choose Path-Traced under QUALITY in Render Settings, and give the picture a moment to settle."
        ]
    );
    assert_eq!(
        traced.field_control_names(StepField::Action(0)),
        ["Render", "Path-Traced", "Render Settings"]
    );
    assert_eq!(traced.check, WEB_TRACED_CHECK);
    assert_eq!(
        traced.why,
        "The Solid tab is flat-shaded and shows no color of the material."
    );
    assert!(
        matches!(
            &traced.goal,
            Goal::Any(goals)
                if goals.len() == 2
                    && matches!(&goals[0], Goal::ViewMode(1))
                    && matches!(&goals[1], Goal::ViewMode(2))
        ),
        "{:?}",
        traced.goal
    );
    assert_eq!(traced.perform, Some(Perform::ViewMode(1)));
    assert_eq!(traced.highlight_target, "view_modes");
    assert_eq!(traced.allow, [Group::History]);
}

/// The Custom editor: one chip per direction, the sliders and Matching....
fn assert_custom_step(guide: &Guide) {
    let custom = step_titled(guide, "Set the Along color yourself");
    assert_eq!(
        custom.intro,
        "Custom opens an editor with one chip for each direction of the stone."
    );
    assert_eq!(
        custom.actions,
        [
            "In the Stone tab pick the Custom tile of the COLOR section. The color editor opens under the tiles.",
            "A sapphire has two direction chips, Along the Axis and Across the Axis, each with a swatch of its color. Under the sliders, the swatches show the solved colors.",
            "Click the Along the Axis chip, move Tone, Saturation and Hue to a color you like, and wait for Matching... to end.",
            "Click Apply Color.",
        ]
    );
    assert_eq!(
        custom.field_control_names(StepField::Action(2)),
        ["Along the Axis", "Tone", "Saturation", "Hue"]
    );
}

/// Save as Variant... appears once the colors are solved and names the Variant Name box.
fn assert_save_step(guide: &Guide) {
    let save = step_titled(guide, "Save it as a variant");
    assert_eq!(
        save.actions,
        [
            "Click Choose Color..., under the COLOR tiles, to open the editor again.",
            "Move a slider a little and let go, so the colors are matched again, and wait for Matching... to end. Save as Variant... appears once they are.",
            "Click Save as Variant..., type a name in the Variant Name box, for example Sunset Sapphire, and click Save.",
        ]
    );
    assert_eq!(
        save.field_control_names(StepField::Action(2)),
        ["Save as Variant...", "Variant Name", "Save"]
    );
    assert_eq!(
        save.why,
        "The variant is kept in this browser for the material, and it is one step in the history. The design keeps its own copy of the color."
    );
}

/// The last step is retitled and sends the learner to the Material Reference.
fn assert_find_step(guide: &Guide) {
    let find = step_titled(guide, "Find it again");
    assert_eq!(
        find.intro,
        "Your variant stays in the COLOR tiles of every sapphire design in this browser."
    );
    assert_eq!(
        find.actions,
        [
            "Look at the COLOR tiles of the Stone tab: your variant sits after the built-in ones.",
            "Open the Material Menu (the \u{2026} button on the material card) and click Material Reference... to read the built-in variants of every material under COLOR VARIANTS.",
        ]
    );
    assert_eq!(
        find.field_control_names(StepField::Action(1)),
        ["Material Menu", "Material Reference..."]
    );
    assert_eq!(
        find.why,
        "A design keeps its own copy of the color it uses. Every control is unlocked again."
    );
    assert!(
        find.highlight_target.is_empty(),
        "the reading step outlines nothing: {:?}",
        find.highlight_target
    );
    assert!(matches!(&find.goal, Goal::Manual), "{:?}", find.goal);
}

/// The browser offers the Color Variants lesson on the Stone tab's COLOR tiles: it runs once
/// reworded, with the Custom editor's chips, Save as Variant... and the Variant Name box, the
/// variants kept in this browser, and the Material Reference's COLOR VARIANTS list. The pick
/// step holds as written and outlines the Stone tab.
#[test]
fn the_color_variants_lesson_is_offered_on_every_browser() {
    let lesson =
        web_lesson("materials-color-variants").expect("the color variants lesson is classified");
    assert_eq!(lesson.class, WebClass::D);
    assert!(!lesson.needs_library, "the lesson runs without the library");
    let catalogue = GuideCatalog::new();
    for library in [WebLibrary::Unavailable, WebLibrary::Available] {
        assert!(
            is_offered_on_web("materials-color-variants", library),
            "the color variants lesson is offered with {library:?}"
        );
        let guide = catalogue
            .web_guide("materials-color-variants", library)
            .expect("the color variants lesson is offered on every browser");
        let titles: Vec<&str> = guide.steps.iter().map(|step| step.title.as_str()).collect();
        assert_eq!(
            titles,
            [
                "What a color variant is",
                "Choose Sapphire",
                "Pick a built-in variant",
                "Look at it in Path-Traced",
                "Set the Along color yourself",
                "Save it as a variant",
                "Find it again",
            ]
        );
        let problems = web_text_problems(&guide, lesson.needs_library);
        assert!(problems.is_empty(), "{problems:#?}");
        let text = words(&guide);
        for gone in [
            "side panel",
            "Material Editor",
            "Duplicate",
            "computer",
            "dimmed",
            "view buttons",
        ] {
            assert!(
                !text.contains(gone),
                "the color variants lesson still says {gone:?}: {text}"
            );
        }
        assert_choose_and_pick_steps(&guide);
        assert_path_traced_step(&guide);
        assert_custom_step(&guide);
        assert_save_step(&guide);
        assert_find_step(&guide);
    }
    let desktop = catalogue
        .guide_for("materials-color-variants", Platform::Desktop)
        .expect("the desktop lesson exists");
    let desktop_text = words(&desktop);
    for kept in [
        "Find it in Color Variants",
        "Duplicate",
        "on this computer",
        "stays dimmed",
    ] {
        assert!(
            desktop_text.contains(kept),
            "the desktop lesson keeps its own wording, lacking {kept:?}: {desktop_text}"
        );
    }
}
