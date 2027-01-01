//! The Zone Colors From Variants lesson on the web: offered on every browser, worded for the
//! browser's Stone tab Color Pattern card and its Color Pattern dialog.
//!
//! The browser has the Stone tab's Color Pattern card and the Color Pattern dialog with the
//! layers panel beside the stage, its Start From gallery and its From variant list, so the
//! lesson runs on the web: the place line of the window step reads the browser's dialog, the
//! tracer is the Render tab's QUALITY pill, and the steps, goals, highlights and lock groups
//! are the desktop's.

use super::{
    super::{
        WebClass, WebLibrary, data_viewing::WEB_PATH_TRACED, is_offered_on_web, web_lesson,
        web_text_problems,
    },
    words,
};
use crate::guide::{
    Goal, Group, Guide, GuideCatalog, GuideStep, Platform, StepField, screen_text,
    viewing_events::{PATTERN_EDITOR_OPENED, PATTERN_SAVED, PATTERN_TEMPLATE_PICKED},
};

/// The lesson id of the zone colors lesson.
const ID: &str = "materials-zone-colors-from-variants";

/// The step of `guide` titled `title`.
fn step_titled<'a>(guide: &'a Guide, title: &str) -> &'a GuideStep {
    guide
        .steps
        .iter()
        .find(|step| step.title == title)
        .unwrap_or_else(|| panic!("the zone lesson has the step {title:?}"))
}

/// Every control name the steps of `guide` mark.
fn marked_names(guide: &Guide) -> std::collections::BTreeSet<String> {
    let mut marked = std::collections::BTreeSet::new();
    for step in &guide.steps {
        for name in step.control_names() {
            marked.insert(name.to_owned());
        }
    }
    marked
}

/// The zone lesson is offered on every browser: class D and no library, seven steps holding
/// the desktop's titles, goals, highlights and lock groups, no line naming a desktop-only
/// place or the library, and the controls the dialog draws marked on the web.
#[test]
fn the_zone_colors_lesson_is_offered_on_every_browser() {
    let lesson = web_lesson(ID).expect("the zone lesson is in the offer table");
    assert_eq!(lesson.class, WebClass::D);
    assert!(!lesson.needs_library);
    let catalogue = GuideCatalog::new();
    let desktop = catalogue.get(ID).expect("the desktop zone lesson exists");
    for library in [WebLibrary::Unavailable, WebLibrary::Available] {
        assert!(
            is_offered_on_web(ID, library),
            "the zone lesson is offered with {library:?}"
        );
        let guide = catalogue
            .web_guide(ID, library)
            .expect("the zone lesson is offered with every library state");
        let problems = web_text_problems(&guide, lesson.needs_library);
        assert!(problems.is_empty(), "{problems:#?}");
        let titles: Vec<&str> = guide.steps.iter().map(|step| step.title.as_str()).collect();
        assert_eq!(
            titles,
            [
                "A zone color from a variant",
                "Choose Tourmaline",
                "Open the Color Pattern window",
                "Start from the Watermelon template",
                "Take the zone colors from variants",
                "Look at it in Path-Traced",
                "Color tiles, From variant and typical zoning",
            ]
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
            "Design Settings",
            "Ctrl+Alt+1",
            "View > Stone Properties",
            "view buttons",
            "toast",
            "library",
        ] {
            assert!(
                !text.contains(gone),
                "the web zone lesson still says {gone:?}: {text}"
            );
        }
        let marked = marked_names(&guide);
        for name in [
            "Edit...",
            "From variant",
            "Done",
            "Start From",
            "My Presets",
            "Watermelon",
            "Along c",
            "Across c",
            "Use Color",
        ] {
            assert!(
                marked.contains(name),
                "the web zone lesson does not mark {name:?}: {marked:?}"
            );
        }
    }
}

/// The browser's lines: the Color Pattern dialog opens from the Stone tab's Color Pattern card
/// with the layers panel beside the stage, the template and From variant steps hold as written
/// and mark the dialog's controls, the tracer is the Render tab's QUALITY pill, and the
/// reading step names the Stone tab's Typical Zoning for Tourmaline.
#[test]
fn the_zone_colors_lesson_names_the_browsers_color_pattern_window() {
    let web = GuideCatalog::new()
        .web_guide(ID, WebLibrary::Unavailable)
        .expect("the zone lesson is offered without the library");
    assert_choose_and_open(&web);
    assert_template_and_zones(&web);
    assert_traced_and_reading(&web);
}

/// The Tourmaline pick and the window's opening step: the place rule puts the Stone tab in the
/// inspector, and the dialog's check puts the layers panel beside the stage.
fn assert_choose_and_open(web: &Guide) {
    let choose = step_titled(web, "Choose Tourmaline");
    assert_eq!(
        choose.actions,
        [
            "Open the Stone tab of the inspector, below the tier table.",
            "Set Material to Tourmaline. It applies at once.",
        ]
    );
    assert_eq!(choose.highlight_target, "stone_tab");
    let open = step_titled(web, "Open the Color Pattern window");
    assert_eq!(
        open.actions,
        [
            "In the Stone tab find the Color Pattern card.",
            "Click Edit... on that card. The Color Pattern window opens.",
        ]
    );
    assert_eq!(open.field_control_names(StepField::Action(1)), ["Edit..."]);
    assert_eq!(
        open.check,
        "A window called Color Pattern opens with the stone on a stage, a Layers panel beside the stage and Start From..., Cancel and Done in its frame."
    );
    assert_eq!(open.highlight_target, "stone_tab");
    assert_eq!(open.allow, [Group::DesignSettings, Group::History]);
    assert!(
        matches!(&open.goal, Goal::Event(name) if name == PATTERN_EDITOR_OPENED),
        "{:?}",
        open.goal
    );
}

/// The Watermelon template step and the From variant step hold as the desktop writes them and
/// mark the gallery's and the dialog's controls.
fn assert_template_and_zones(web: &Guide) {
    let template = step_titled(web, "Start from the Watermelon template");
    assert_eq!(
        template.actions,
        [
            "Click Start From... in the header of the window. A gallery opens with Typical for Tourmaline, Templates and My Presets.",
            "Under Typical for Tourmaline click Watermelon, and wait for Solving colors... to end. It is built from the stone's own colors and variants.",
        ]
    );
    assert_eq!(
        template.field_control_names(StepField::Action(0)),
        ["Start From", "My Presets"]
    );
    assert_eq!(
        template.field_control_names(StepField::Action(1)),
        ["Watermelon"]
    );
    assert_eq!(
        template.check,
        "The Layers panel lists a Rim and a Core, top layer first."
    );
    assert!(
        matches!(&template.goal, Goal::Event(name) if name == PATTERN_TEMPLATE_PICKED),
        "{:?}",
        template.goal
    );
    let zones = step_titled(web, "Take the zone colors from variants");
    assert_eq!(
        zones.actions,
        [
            "In the Layers panel click the card named Core. Open its From variant list.",
            "Pick the variant named Rubellite. The card now reads From Rubellite. If the list has no Rubellite, pick any other variant of it.",
            "Click the card named Rim, open From variant and pick the variant named Verdelite.",
            "Click Done.",
        ]
    );
    assert_eq!(
        zones.field_control_names(StepField::Action(0)),
        ["From variant"]
    );
    assert_eq!(
        zones.field_control_names(StepField::Action(2)),
        ["From variant"]
    );
    assert_eq!(zones.field_control_names(StepField::Action(3)), ["Done"]);
    assert!(
        matches!(
            &zones.goal,
            Goal::All(goals)
                if goals.len() == 2
                    && matches!(&goals[0], Goal::Event(name) if name == PATTERN_SAVED)
        ),
        "{:?}",
        zones.goal
    );
    assert_eq!(zones.allow, [Group::DesignSettings, Group::History]);
}

/// The Path-Traced step names the Render tab's QUALITY pill, and the reading step keeps its
/// Color tiles and Typical Zoning lines.
fn assert_traced_and_reading(web: &Guide) {
    let traced = step_titled(web, "Look at it in Path-Traced");
    assert_eq!(
        traced.intro,
        "The zones show where light travels through the stone, so the Path-Traced view is where to look."
    );
    assert_eq!(traced.actions, [screen_text(WEB_PATH_TRACED).into_owned()]);
    assert_eq!(
        traced.field_control_names(StepField::Action(0)),
        ["Render", "Path-Traced", "Render Settings"]
    );
    assert_eq!(
        traced.check,
        "The picture shows the stone lit with traced light, and Path-Traced is chosen under QUALITY."
    );
    assert_eq!(
        traced.why,
        "The Solid tab is flat-shaded and shows none of this."
    );
    assert_eq!(traced.highlight_target, "view_modes");
    let read = step_titled(web, "Color tiles, From variant and typical zoning");
    assert!(matches!(&read.goal, Goal::Manual), "{:?}", read.goal);
    assert!(
        read.highlight_target.is_empty(),
        "the reading step outlines nothing: {:?}",
        read.highlight_target
    );
    assert_eq!(read.field_control_names(StepField::Action(0)), ["Done"]);
    assert_eq!(
        read.field_control_names(StepField::Action(1)),
        ["Along c", "Across c", "Use Color"]
    );
    assert!(
        read.actions[2].contains("Typical Zoning for Tourmaline"),
        "{:?}",
        read.actions
    );
}

/// The desktop keeps its own wording: the desktop's window check still puts the layers panel
/// at the right, and the desktop lesson still names its view buttons.
#[test]
fn the_zone_colors_lesson_keeps_its_desktop_wording() {
    let desktop = GuideCatalog::new()
        .guide_for(ID, Platform::Desktop)
        .expect("the desktop zone lesson exists");
    let open = step_titled(&desktop, "Open the Color Pattern window");
    assert_eq!(
        open.check,
        "A window called Color Pattern opens with the stone on a stage, a Layers panel at the right and Start From..., Cancel and Done in its frame."
    );
    let traced = step_titled(&desktop, "Look at it in Path-Traced");
    assert_eq!(
        traced.check,
        "The picture shows the stone lit with traced light, and the view buttons show Path-Traced as chosen, with Solid chosen as well or on its own."
    );
}
