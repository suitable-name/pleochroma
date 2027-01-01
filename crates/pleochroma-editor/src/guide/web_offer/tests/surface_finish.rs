//! The surface finish lessons on the web: Polish Quality and Haze, and Scratch Direction.
//!
//! Both are reworded. The browser's Surface Finish list is in the inspector's Tier tab, the
//! haze slider is in the Stone tab, the Surface Finish view pill sits at the top of the Solid
//! tab and at the top right of the Render tab, and Preferences is a dialog the guide panel
//! stays above.

use super::{
    super::{WebClass, WebLibrary, is_offered_on_web, web_lesson, web_text_problems},
    words,
};
use crate::guide::{
    Goal, Group, Guide, GuideCatalog, GuideStep, Platform, StepField,
    viewing_events::STONE_HAZE_CHANGED,
};

/// The two lessons of the surface finish pair.
const LESSONS: [&str; 2] = ["materials-polish-quality", "materials-scratch-direction"];

/// The step of `guide` titled `title`.
fn step_titled<'a>(guide: &'a Guide, title: &str) -> &'a GuideStep {
    guide
        .steps
        .iter()
        .find(|step| step.title == title)
        .unwrap_or_else(|| panic!("the lesson has the step {title:?}"))
}

/// Every text of `step` a learner reads, one per line.
fn step_words(step: &GuideStep) -> String {
    let mut text = step.title.clone();
    for field in step.fields() {
        text.push('\n');
        text.push_str(step.text(field));
    }
    text
}

/// Both lessons are offered on every browser, since the Surface Finish list, the view aid and
/// the Faceting Machine preference are the browser's own, and no line names a desktop place.
#[test]
fn the_surface_lessons_are_offered_on_the_web() {
    let catalogue = GuideCatalog::new();
    for id in LESSONS {
        let lesson = web_lesson(id).unwrap_or_else(|| panic!("{id} is in the offer table"));
        assert_eq!(lesson.class, WebClass::D, "{id}");
        for library in [WebLibrary::Unavailable, WebLibrary::Available] {
            assert!(is_offered_on_web(id, library), "{id} with {library:?}");
            let guide = catalogue
                .web_guide(id, library)
                .unwrap_or_else(|| panic!("{id} is offered with {library:?}"));
            let problems = web_text_problems(&guide, lesson.needs_library);
            assert!(problems.is_empty(), "{id}: {problems:#?}");
        }
    }
}

/// The haze step outlines the browser's Stone tab, whose Clarity card holds the Inclusion Haze
/// slider, and keeps the desktop's goal event the browser raises from that slider.
#[test]
fn the_surface_lessons_send_the_haze_to_the_stone_tab() {
    let catalogue = GuideCatalog::new();
    let guide = catalogue
        .web_guide("materials-polish-quality", WebLibrary::Unavailable)
        .expect("the polish lesson is offered on the web");
    let step = step_titled(&guide, "Add haze inside");
    assert_eq!(step.highlight_target, "stone_tab");
    assert!(
        step.actions
            .iter()
            .any(|action| action.contains("Inclusion Haze")),
        "{:?}",
        step.actions
    );
    assert_eq!(
        step.actions[0],
        "Open the Stone tab of the inspector, below the tier table."
    );
    assert_eq!(step.field_control_names(StepField::Action(0)), ["Stone"]);
    assert!(
        matches!(&step.goal, Goal::Event(name) if name == STONE_HAZE_CHANGED),
        "{:?}",
        step.goal
    );
    assert!(
        step.allow.contains(&Group::DesignSettings),
        "{:?}",
        step.allow
    );
    let text = step_words(step);
    for gone in ["Render Settings", "side panel", "Ctrl+Alt"] {
        assert!(
            !text.contains(gone),
            "the haze step still says {gone:?}: {text}"
        );
    }
}

/// The viewing step names the Surface Finish pill in both toolbars and the inspector's Show
/// Surface Finish checkbox, drops the desktop's Show menu and names the Diagram tab.
#[test]
fn the_scratch_lesson_names_both_toolbars_and_no_show_menu() {
    let catalogue = GuideCatalog::new();
    let guide = catalogue
        .web_guide("materials-scratch-direction", WebLibrary::Unavailable)
        .expect("the scratch lesson is offered on the web");
    let step = step_titled(&guide, "Show Surface Finish");
    assert_eq!(
        step.actions[0],
        "Click Surface Finish among the buttons at the top of the Solid tab, or at the top right of the Render tab. In the inspector, the Show Surface Finish checkbox does the same."
    );
    assert_eq!(
        step.field_control_names(StepField::Action(0)),
        ["Surface Finish", "Show Surface Finish"]
    );
    assert!(
        step.allow.contains(&Group::Advanced),
        "the step shows the inspector's Advanced Show Surface Finish checkbox in Simple: {:?}",
        step.allow
    );
    assert_eq!(
        step.why,
        "The overlay is for looking only. It is not saved, and it is hidden in the Diagram tab."
    );
    let text = step_words(step);
    for gone in ["Show menu", "right-click", "toolbar above the picture"] {
        assert!(
            !text.contains(gone),
            "the viewing step still says {gone:?}: {text}"
        );
    }
}

/// The polish step keeps the inspector's Surface Finish list and drops the desktop's
/// right-click row menu; its explanation already names the header's Simple | Advanced pill the
/// browser draws.
#[test]
fn the_polish_lesson_drops_the_right_click_row_menu_on_the_web() {
    let catalogue = GuideCatalog::new();
    let guide = catalogue
        .web_guide("materials-polish-quality", WebLibrary::Unavailable)
        .expect("the polish lesson is offered on the web");
    let step = step_titled(&guide, "Polish the crown");
    assert_eq!(
        step.actions,
        [
            "Click the Crown Main row in the tier table.",
            "In the inspector's Tier tab, find Surface Finish and open its list. Choose Commercial.",
        ]
    );
    assert_eq!(
        step.field_control_names(StepField::Action(1)),
        ["Surface Finish", "Commercial"]
    );
    assert!(step.allow.contains(&Group::Advanced), "{:?}", step.allow);
    assert!(
        step.why.contains("Simple | Advanced pill in the header"),
        "the explanation names the browser's pill: {}",
        step.why
    );
    let text = words(&guide);
    for gone in ["right-click", "view buttons"] {
        assert!(
            !text.contains(gone),
            "the polish lesson still says {gone:?}: {text}"
        );
    }
    let desktop = catalogue
        .guide_for("materials-polish-quality", Platform::Desktop)
        .expect("the desktop lesson exists");
    assert!(
        words(&desktop).contains(
            "You can also right-click the row and choose Surface Finish, then Commercial."
        ),
        "the desktop lesson keeps its own wording"
    );
}

/// The Faceting Machine step names the Preferences menu entry and Done as the browser draws
/// them, keeps the panel explanation because the guide panel stays above the dialog, and waits
/// for the close of the dialog.
#[test]
fn the_scratch_lesson_rewords_the_preferences_step_for_the_dialog() {
    let catalogue = GuideCatalog::new();
    let guide = catalogue
        .web_guide("materials-scratch-direction", WebLibrary::Unavailable)
        .expect("the scratch lesson is offered on the web");
    let step = step_titled(&guide, "Set the Faceting Machine");
    assert_eq!(
        step.actions,
        [
            "Choose Edit, then Preferences... (Ctrl+,). Find the Faceting Machine section.",
            "Click Mast to the Side and, under it, set the Mast Position. The small picture of the lap seen from above shows the white ticks turn.",
            "Click Arm Points at the Lap Center to go back, then choose a Sweep Range: Narrow, Typical or Wide. A wider range fans the scratches out more.",
            "Click Reset to the Plain Machine if you only wanted to look, then close the dialog with Done.",
        ]
    );
    assert_eq!(
        step.field_control_names(StepField::Action(0)),
        ["Edit", "Preferences... (Ctrl+,)"]
    );
    assert_eq!(
        step.field_control_names(StepField::Action(3)),
        ["Reset to the Plain Machine", "Done"]
    );
    assert_eq!(
        step.check,
        "After closing the dialog, the ticks over the stone follow the machine you left set."
    );
    assert_eq!(
        step.intro,
        "While the Preferences dialog is open this panel stays visible at the top right of the window, so you can keep reading it."
    );
    assert!(step.allow.contains(&Group::Advanced), "{:?}", step.allow);
    let text = words(&guide);
    assert!(
        !text.contains("After Done"),
        "the step still waits for Done: {text}"
    );
}

/// Both lessons rewrite the shared Path-Traced step for the browser's Render tab and Render
/// Settings.
#[test]
fn the_surface_lessons_rewrite_the_shared_path_traced_step() {
    let catalogue = GuideCatalog::new();
    for id in LESSONS {
        let guide = catalogue
            .web_guide(id, WebLibrary::Unavailable)
            .unwrap_or_else(|| panic!("{id} is offered on the web"));
        let step = step_titled(&guide, "Look at it in Path-Traced");
        assert_eq!(
            step.actions,
            [
                "Click the Render tab above the picture, choose Path-Traced under QUALITY in Render Settings, and give the picture a moment to settle."
            ],
            "{id}"
        );
        assert_eq!(
            step.field_control_names(StepField::Action(0)),
            ["Render", "Path-Traced", "Render Settings"],
            "{id}"
        );
        assert_eq!(
            step.check,
            "The picture shows the stone lit with traced light, and Path-Traced is chosen under QUALITY.",
            "{id}"
        );
        assert_eq!(
            step.why, "The Solid tab is flat-shaded and shows none of this.",
            "{id}"
        );
    }
}
