//! The Simple | Advanced interface-mode lesson on the web: offered on every browser, worded
//! for the browser's pill, Preferences choices and the controls its Simple interface parks.

use super::{
    super::{DESKTOP_ONLY_PHRASES, WebClass, WebLibrary, is_offered_on_web, web_lesson},
    words,
};
use crate::guide::{
    Goal, Group, Guide, GuideCatalog, GuideStep, StepField, viewing_events::INTERFACE_MODE_CHANGED,
};

/// The step of `guide` titled `title`.
fn step_titled<'a>(guide: &'a Guide, title: &str) -> &'a GuideStep {
    guide
        .steps
        .iter()
        .find(|step| step.title == title)
        .unwrap_or_else(|| panic!("the lesson has the step {title:?}"))
}

/// The browser has the Simple | Advanced pill in the header, the Interface choices in
/// Preferences and every parked control behind `GuideModel.shows-advanced()`, so the
/// interface-mode lesson is offered on every browser and lists what browser Simple hides.
/// The two switch steps name only the pill, outline it, and keep the desktop's events.
#[test]
fn the_interface_lesson_is_offered_on_every_browser() {
    for phrase in ["Stone tab", "menu of the command bar"] {
        assert!(
            !DESKTOP_ONLY_PHRASES.contains(&phrase),
            "the browser has the Stone tab and the Baseline menu on the command bar, so \
             {phrase:?} is not desktop-only"
        );
    }
    let lesson =
        web_lesson("prefs-interface-mode").expect("the interface lesson is in the offer table");
    assert_eq!(lesson.class, WebClass::D);
    let catalogue = GuideCatalog::new();
    for library in [WebLibrary::Unavailable, WebLibrary::Available] {
        assert!(
            is_offered_on_web("prefs-interface-mode", library),
            "the interface lesson is offered with {library:?}"
        );
        let guide = catalogue
            .web_guide("prefs-interface-mode", library)
            .expect("the interface lesson is offered on every browser");
        let titles: Vec<&str> = guide.steps.iter().map(|step| step.title.as_str()).collect();
        assert_eq!(
            titles,
            [
                "Two interfaces",
                "Switch the interface",
                "Switch back",
                "What Simple hides"
            ]
        );
        let text = words(&guide);
        for gone in ["side panel", "Preview As", "Viewer", "installation"] {
            assert!(
                !text.contains(gone),
                "the interface lesson still says {gone:?}: {text}"
            );
        }
        for wanted in [
            "The page starts in Simple until you choose Advanced.",
            "Simple hides Export .gcs in the File menu, the Baseline menu of the command bar, the Tilt Chart buttons, the Deep Solve part and the Evaluation Budget / Seed, Polish, Only Selected Tiers and Vary Anchored Tiers rows of the Optimize tab, the tier table's filter box, Adopt All, Steps / Mirror and Adopt Sel., and the rarely used rows of the Tier, Preform and Stone tabs, Design Settings, Retarget and Render Settings.",
            "When one of those settings is not at its default, the tab says Some advanced settings are in use.",
            "The command palette has Use the Simple Interface and Use the Advanced Interface as well.",
            "While this step is open, the advanced controls stay on screen, so you can see what Simple hides.",
        ] {
            assert!(
                text.contains(wanted),
                "the interface lesson lacks {wanted:?}: {text}"
            );
        }
        let hides = step_titled(&guide, "What Simple hides");
        assert_eq!(
            hides.field_control_names(StepField::Action(0)),
            [
                "Export .gcs",
                "File",
                "Baseline",
                "Tilt Chart",
                "Evaluation Budget / Seed",
                "Polish",
                "Only Selected Tiers",
                "Vary Anchored Tiers",
                "Optimize",
                "Adopt All",
                "Steps / Mirror",
                "Adopt Sel."
            ]
        );
        assert!(
            hides.allow.contains(&Group::Advanced),
            "the step that names the parked controls shows them: {:?}",
            hides.allow
        );
        // Only the pill is named as the way to switch the interface.
        assert_eq!(
            step_titled(&guide, "Switch the interface").actions,
            ["Switch with the half of the Simple | Advanced pill that is not lit."]
        );
        assert_eq!(
            step_titled(&guide, "Switch back").actions,
            ["Switch back with the other half of the pill."]
        );
        for title in ["Switch the interface", "Switch back"] {
            let step = step_titled(&guide, title);
            assert_eq!(step.highlight_target, "mode_switch", "{title}");
            assert!(
                matches!(&step.goal, Goal::Event(name) if name == INTERFACE_MODE_CHANGED),
                "{title}: {:?}",
                step.goal
            );
            assert!(step.perform.is_none(), "{title} has no Do It For Me");
        }
    }
}

/// The browser has the Simple | Advanced switch (the header's pill and the Interface section
/// of Preferences), so the words naming those modes are no longer desktop-only.
#[test]
fn the_interface_mode_words_are_no_longer_desktop_only() {
    for phrase in ["Simple interface", "Advanced interface"] {
        assert!(
            !DESKTOP_ONLY_PHRASES.contains(&phrase),
            "the browser has the Simple | Advanced switch, so {phrase:?} is not desktop-only"
        );
    }
}
