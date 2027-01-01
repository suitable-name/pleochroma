//! The Watermelon Tourmaline lesson on the web: its offer row, its browser wording and the
//! controls it marks.
//!
//! The browser has the Gem Material Editor with its Color Pattern section and the Color Pattern
//! window, so the lesson runs on the web once reworded: the pattern is kept in this browser,
//! the tracer is the Render tab's QUALITY pill, the Typical Zoning chips sit in the Stone tab's
//! Color Pattern card, and its text reads as messages. Its steps, goals, highlights and lock
//! groups are the desktop's.

use super::{
    super::{
        STONE_TAB_DESKTOP_PARTS, WebClass, WebLibrary, data_viewing::WEB_PATH_TRACED,
        is_offered_on_web, web_lesson, web_text_problems,
    },
    words,
};
use crate::guide::{Guide, GuideCatalog, GuideCategory, GuideStep, StepField, screen_text};
use std::collections::BTreeSet;

/// The step of `guide` titled `title`.
fn step_titled<'a>(guide: &'a Guide, title: &str) -> &'a GuideStep {
    guide
        .steps
        .iter()
        .find(|step| step.title == title)
        .unwrap_or_else(|| panic!("the color pattern lesson has the step {title:?}"))
}

/// Every control name the steps of `guide` mark.
fn marked_names(guide: &Guide) -> BTreeSet<String> {
    let mut marked = BTreeSet::new();
    for step in &guide.steps {
        for name in step.control_names() {
            marked.insert(name.to_owned());
        }
    }
    marked
}

/// The controls the lesson's steps mark, as the desktop writes them.
const MARKED: &[&str] = &[
    "Add Pattern...",
    "Apply Color",
    "Core",
    "Core and Rim",
    "Edit Pattern...",
    "Hue",
    "Load Preset Template",
    "Material Menu",
    "Material Name",
    "New/Edit Material...",
    "Path-Traced",
    "Pick...",
    "Ray-Traced",
    "Save & Apply",
    "Save to Material",
    "Saturation",
    "Slice",
    "Start From...",
    "Stone",
    "Tone",
    "Watermelon",
];

/// The Watermelon Tourmaline lesson is offered on every browser: its class is D and it needs no
/// library, its steps keep the desktop's goals, highlights and lock groups, and no line of its
/// web view passes `web_text_problems` or names a desktop-only place or the library.
#[test]
fn the_color_pattern_lesson_is_offered_on_every_browser() {
    let id = "viewing-color-pattern";
    let lesson = web_lesson(id).expect("the color pattern lesson is in the offer table");
    assert_eq!(lesson.class, WebClass::D);
    assert!(!lesson.needs_library);
    let catalogue = GuideCatalog::new();
    let desktop = catalogue
        .get(id)
        .expect("the desktop color pattern lesson exists");
    for library in [WebLibrary::Unavailable, WebLibrary::Available] {
        assert!(
            is_offered_on_web(id, library),
            "the color pattern lesson is offered with {library:?}"
        );
        let guide = catalogue
            .web_guide(id, library)
            .expect("the color pattern lesson is offered with every library state");
        assert_eq!(
            web_text_problems(&guide, lesson.needs_library),
            [] as [String; 0]
        );
        assert_eq!(guide.steps.len(), desktop.steps.len());
        for (shown, source) in guide.steps.iter().zip(&desktop.steps) {
            assert_eq!(shown.title, source.title);
            assert_eq!(
                format!("{:?}", shown.goal),
                format!("{:?}", source.goal),
                "{} keeps the desktop's goal on the web",
                shown.title
            );
            assert_eq!(
                shown.highlight_target, source.highlight_target,
                "{} keeps the desktop's highlight on the web",
                shown.title
            );
            assert_eq!(
                shown.allow, source.allow,
                "{} keeps the desktop's lock groups on the web",
                shown.title
            );
        }
        let text = words(&guide);
        for gone in [
            "side panel",
            "Ctrl+Alt+1",
            "View > Stone Properties",
            "toast",
            "library",
        ] {
            assert!(
                !text.contains(gone),
                "the web color pattern lesson still says {gone:?}: {text}"
            );
        }
    }
}

/// The browser's first two steps: the pattern is kept in this browser, the Material Editor
/// opens from the Stone tab's Material Menu, the save asks Overwrite when the name is taken,
/// and the editor's controls are the machine's captions.
#[test]
fn the_color_pattern_lesson_names_the_browsers_material_step() {
    let web = GuideCatalog::new()
        .web_guide("viewing-color-pattern", WebLibrary::Unavailable)
        .expect("the color pattern lesson is offered without the library");
    let pattern = step_titled(&web, "What a Color Pattern is");
    assert_eq!(pattern.highlight_target, "stone_tab");
    assert_eq!(
        pattern.why,
        "A pattern is kept with its material in this browser, so every design that uses the material shows it."
    );
    let material = step_titled(&web, "Make a material with a color");
    assert_eq!(
        material.actions[0],
        "Open the Stone tab of the inspector, below the tier table, open the Material Menu (the \u{2026} button on the material card) and click New/Edit Material..., which opens the Material Editor."
    );
    assert_eq!(
        material.actions[1],
        "Pick a Load Preset Template, for example Quartz, and type a Material Name that no built-in material uses, for example Tutorial tourmaline."
    );
    assert_eq!(
        material.field_control_names(StepField::Action(0)),
        ["Stone", "Material Menu", "New/Edit Material..."]
    );
    assert_eq!(
        material.field_control_names(StepField::Action(1)),
        ["Load Preset Template", "Material Name"]
    );
    assert_eq!(
        material.field_control_names(StepField::Action(2)),
        ["Pick...", "Tone", "Saturation", "Hue", "Apply Color"]
    );
    assert_eq!(
        material.field_control_names(StepField::Action(3)),
        ["Save & Apply"]
    );
    assert_eq!(
        material.check,
        "A message says Saved custom material with the name you typed."
    );
    assert_eq!(
        material.why,
        "A pattern starts from the material's own color, and only a color made with Pick... gives it one. A swatch alone does not: the Color Pattern section then says Pick a color for this material first. If the name is taken, click Overwrite."
    );
}

/// The browser's Watermelon step and Path-Traced step: the Color Pattern section and window
/// open the pattern, the message reads as a browser message, and the tracer is the Render
/// tab's QUALITY pill instead of the desktop's view buttons.
#[test]
fn the_color_pattern_lesson_names_the_browsers_pattern_step() {
    let web = GuideCatalog::new()
        .web_guide("viewing-color-pattern", WebLibrary::Unavailable)
        .expect("the color pattern lesson is offered without the library");
    let watermelon = step_titled(&web, "Add the Watermelon pattern");
    assert_eq!(
        watermelon.intro,
        "The Color Pattern window opens over the editor too, so this step carries everything you need."
    );
    assert_eq!(
        watermelon.field_control_names(StepField::Action(0)),
        ["Stone", "Material Menu", "New/Edit Material..."]
    );
    assert_eq!(
        watermelon.field_control_names(StepField::Action(1)),
        ["Add Pattern..."]
    );
    assert_eq!(
        watermelon.field_control_names(StepField::Action(2)),
        ["Start From...", "Watermelon"]
    );
    assert_eq!(
        watermelon.field_control_names(StepField::Action(3)),
        ["Slice"]
    );
    assert_eq!(
        watermelon.field_control_names(StepField::Action(4)),
        ["Core"]
    );
    assert_eq!(
        watermelon.field_control_names(StepField::Action(5)),
        ["Save to Material"]
    );
    assert_eq!(
        watermelon.check,
        "A message says Saved the color pattern of your material, and the Color Pattern section shows a strip of two colors."
    );
    assert_eq!(watermelon.highlight_target, "pattern_add_button");

    let traced = step_titled(&web, "Look at it in Path-Traced");
    assert_eq!(
        traced.actions,
        [
            "Close the Material Editor if it is still open.".to_owned(),
            screen_text(WEB_PATH_TRACED).into_owned(),
        ]
    );
    assert_eq!(
        traced.field_control_names(StepField::Action(1)),
        ["Render", "Path-Traced", "Render Settings"]
    );
    assert_eq!(
        traced.check,
        "The picture shows a green rim around a pink core."
    );
    assert_eq!(
        traced.why,
        "Ray-Traced shows the zones too; the Solid tab alone shows a flat color."
    );
    assert_eq!(traced.highlight_target, "view_modes");
}

/// The browser's last step: Typical Zoning is chosen in the Stone tab's Color Pattern card,
/// since the browser has no Color pill above the picture.
#[test]
fn the_color_pattern_lesson_names_the_browsers_change_step() {
    let web = GuideCatalog::new()
        .web_guide("viewing-color-pattern", WebLibrary::Unavailable)
        .expect("the color pattern lesson is offered without the library");
    let change = step_titled(&web, "Change or remove the pattern");
    assert_eq!(
        change.field_control_names(StepField::Action(0)),
        ["New/Edit Material...", "Edit Pattern..."]
    );
    assert_eq!(
        change.actions[3],
        "A stone of a species known for its zoning, such as a sapphire or a tourmaline, also offers Typical Zoning in one step: in the Stone tab, below the tier table, pick a pattern under Typical Zoning in the Color Pattern card. It uses the stone's own color, or the material's color variants where it has them."
    );
    assert_eq!(change.field_control_names(StepField::Action(3)), ["Stone"]);
}

/// The desktop keeps its own wording, and the ellipses in its lesson match the captions the
/// Color Pattern window draws.
#[test]
fn the_color_pattern_lesson_keeps_its_desktop_wording() {
    let catalogue = GuideCatalog::new();
    let desktop = catalogue
        .get("viewing-color-pattern")
        .expect("the desktop color pattern lesson exists");
    let pattern = step_titled(desktop, "What a Color Pattern is");
    assert_eq!(
        pattern.why,
        "A pattern is kept with its material in your library on this computer, so every design that uses the material shows it."
    );
    let material = step_titled(desktop, "Make a material with a color");
    assert_eq!(
        material.actions[1],
        "Pick a Load Preset Template, for example Quartz, and type a Material Name that no built-in material uses, for example Tutorial tourmaline."
    );
    assert_eq!(
        material.field_control_names(StepField::Action(1)),
        ["Load Preset Template", "Material Name"]
    );
    assert_eq!(
        material.why,
        "A pattern starts from the material's own color, and only a color made with Pick... gives it one. A swatch alone does not: the Color Pattern section then says Pick a color for this material first."
    );
    assert_eq!(
        material.check,
        "A toast says Saved custom material with the name you typed."
    );
    let watermelon = step_titled(desktop, "Add the Watermelon pattern");
    assert_eq!(
        watermelon.actions[2],
        "Click Start From... in the header. In the gallery under Templates click Watermelon, and wait for Solving colors... to end."
    );
    assert_eq!(
        watermelon.field_control_names(StepField::Action(2)),
        ["Start From...", "Watermelon"]
    );
    assert!(
        watermelon
            .why
            .contains("Start From... replaces the layers"),
        "{:?}",
        watermelon.why
    );
    assert_eq!(
        watermelon.check,
        "A toast says Saved the color pattern of your material, and the Color Pattern section shows a strip of two colors."
    );
    let traced = step_titled(desktop, "Look at it in Path-Traced");
    assert_eq!(
        traced.actions[1],
        "Click Path-Traced among the view buttons at the top left of the picture (it reads Path in a narrow window), and give the picture a moment to settle."
    );
    assert_eq!(
        traced.why,
        "From Solid, the click gives Solid combined with Path-Traced, which shows the zones too; click Solid to turn the flat layer off. Ray-Traced shows the zones too."
    );
    let change = step_titled(desktop, "Change or remove the pattern");
    assert_eq!(
        change.actions[1],
        "Start From... in the Color Pattern window opens the gallery. Its Save Current... tile keeps a pattern under a name, and the tile then sits under My Presets and loads it again for another material. The x on a preset tile deletes it."
    );
    assert_eq!(change.field_control_names(StepField::Action(3)), ["Color"]);
}

/// The lesson marks the controls both UIs draw; on the web the place rule replaces the
/// desktop's way to the Stone tab, and the browser's Stone tab draws the Color Pattern card
/// and its Typical Zoning chips, so neither is a desktop-only part.
#[test]
fn the_color_pattern_lesson_marks_the_controls_the_editor_draws() {
    let catalogue = GuideCatalog::new();
    let desktop = catalogue
        .get("viewing-color-pattern")
        .expect("the desktop color pattern lesson exists");
    let web = catalogue
        .web_guide("viewing-color-pattern", WebLibrary::Unavailable)
        .expect("the color pattern lesson is offered without the library");
    let desktop_marked = marked_names(desktop);
    let web_marked = marked_names(&web);
    for name in MARKED {
        assert!(
            desktop_marked.contains(*name),
            "the desktop lesson does not mark {name:?}: {desktop_marked:?}"
        );
        assert!(
            web_marked.contains(*name),
            "the web lesson does not mark {name:?}: {web_marked:?}"
        );
    }
    for name in ["View", "Stone Properties..."] {
        assert!(
            desktop_marked.contains(name),
            "the desktop lesson does not mark {name:?}: {desktop_marked:?}"
        );
        assert!(
            !web_marked.contains(name),
            "the web lesson still marks {name:?}: {web_marked:?}"
        );
    }
    for drawn in ["Color Pattern", "Typical Zoning"] {
        assert!(
            !STONE_TAB_DESKTOP_PARTS.contains(&drawn),
            "STONE_TAB_DESKTOP_PARTS still lists {drawn}, which the Stone tab draws"
        );
    }
    let sample = Guide::new(
        "pattern-sample",
        "Sample",
        "A sample.",
        GuideCategory::Materials,
    )
    .step(GuideStep::new(
        "Read",
        "In the Stone tab, pick a pattern under Typical Zoning in the Color Pattern card.",
    ));
    assert_eq!(
        web_text_problems(&sample, false),
        [] as [String; 0],
        "a Stone tab line naming the Color Pattern card and Typical Zoning is flagged"
    );
}
