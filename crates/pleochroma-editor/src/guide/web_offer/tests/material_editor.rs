//! The browser's Gem Material Editor in the web lessons: the custom-materials lesson runs as
//! the desktop writes it, with the browser's place words, and "Material Editor" and
//! "New/Edit" are no longer desktop-only words.

use super::{
    super::{DESKTOP_ONLY_PHRASES, WebClass, WebLibrary, is_offered_on_web, web_lesson},
    words,
};
use crate::guide::{GuideCatalog, StepField};

#[test]
fn the_custom_material_lesson_names_the_material_editor_on_the_web() {
    let catalogue = GuideCatalog::new();
    let guide = catalogue
        .web_guide("viewing-custom-material", WebLibrary::Available)
        .expect("the custom material lesson is offered on the web");
    let text = words(&guide);
    for wanted in ["New/Edit Material...", "Material Editor"] {
        assert!(
            text.contains(wanted),
            "the web custom-material lesson lacks {wanted:?}: {text}"
        );
    }
    assert!(
        guide
            .steps
            .iter()
            .any(|step| step.actions.iter().any(|action| action
                == "Open the Stone tab of the inspector, below the tier table, open the Material Menu (the \u{2026} button on the material card) and click New/Edit Material..., which opens the Material Editor.")),
        "the lesson does not open the editor from the Stone tab's Material Menu: {:?}",
        guide.steps.iter().map(|step| &step.actions).collect::<Vec<_>>()
    );
    assert!(
        guide
            .steps
            .iter()
            .any(|step| step.actions.iter().any(|action| action
                == "To change or remove it later, pick it in the Material list, open the Gem Material Editor from the Material Menu and use Save or Delete.")),
        "the lesson does not say how the browser reopens and deletes the material: {:?}",
        guide.steps.iter().map(|step| &step.actions).collect::<Vec<_>>()
    );
    for gone in [
        "Custom material",
        "Save and Use",
        "Rough Planner",
        "after the built-ins",
    ] {
        for line in text.lines() {
            assert!(
                !line.contains(gone),
                "a web line of the custom-material lesson still says {gone:?}: {line}"
            );
        }
    }
    assert!(
        !DESKTOP_ONLY_PHRASES.contains(&"New/Edit"),
        "\"New/Edit\" is no longer a desktop-only phrase"
    );
    assert!(
        !DESKTOP_ONLY_PHRASES.contains(&"Material Editor"),
        "\"Material Editor\" is no longer a desktop-only phrase"
    );
}

/// Materials from Coefficients is offered on every browser.
///
/// The Gem Material Editor has the Refractive Index Curve section, so only the desktop toast
/// becomes a browser message and the way to the Stone tab is the inspector's.
#[test]
fn the_coefficients_lesson_is_offered_on_every_browser() {
    let lesson = web_lesson("viewing-material-coefficients")
        .expect("the coefficients lesson is in the offer table");
    assert_eq!(lesson.class, WebClass::D);
    let catalogue = GuideCatalog::new();
    for library in [WebLibrary::Unavailable, WebLibrary::Available] {
        assert!(
            is_offered_on_web("viewing-material-coefficients", library),
            "the coefficients lesson is offered with {library:?}"
        );
        let guide = catalogue
            .web_guide("viewing-material-coefficients", library)
            .expect("the coefficients lesson is offered on every browser");
        let text = words(&guide);
        for gone in [
            "side panel",
            "Ctrl+Alt+1",
            "View > Stone Properties",
            "toast",
        ] {
            assert!(
                !text.contains(gone),
                "the coefficients lesson still says {gone:?}: {text}"
            );
        }
        let curve = guide
            .steps
            .iter()
            .find(|step| step.title == "Type a curve")
            .expect("the coefficients lesson has its curve step");
        assert_eq!(
            curve.actions,
            [
                "Open the Stone tab of the inspector, below the tier table, open the Material Menu (the \u{2026} button on the material card) and click New/Edit Material..., which opens the Material Editor.",
                "Switch Refractive Index Curve from Simple to Coefficients.",
                "Choose the Sellmeier, 3 Terms model, then pick Glass (N-BK7) in Copy From to fill the six fields.",
                "Change one number a little and watch the readout under the fields: nd, nF, nC, the spread and the Abbe number.",
                "Type a Material Name that no built-in material uses, for example Tutorial coefficients, and click Save.",
            ]
        );
        assert_eq!(
            curve.check,
            "A message says Saved custom material with the name you typed."
        );
        assert_eq!(
            curve.field_control_names(StepField::Action(0)),
            ["Stone", "Material Menu", "New/Edit Material..."]
        );
        assert_eq!(
            curve.field_control_names(StepField::Action(1)),
            ["Coefficients"]
        );
        assert_eq!(
            curve.field_control_names(StepField::Action(2)),
            ["Sellmeier, 3 Terms", "Glass (N-BK7)", "Copy From"]
        );
        assert_eq!(
            curve.field_control_names(StepField::Action(4)),
            ["Material Name", "Save"]
        );
        let reading = &guide.steps[0];
        let reading_text = reading.actions.join("\n");
        assert!(
            reading_text.contains("Sellmeier, 3 Terms: n squared is 1 plus three terms"),
            "{:?}",
            reading.actions
        );
        assert!(
            !reading_text.contains("Sellmeier, 3 terms"),
            "{:?}",
            reading.actions
        );
    }
}

/// The browser's Ametrine lesson names the Gem Material Editor and its Color Pattern section,
/// which the browser has, and the Color Pattern window its pattern opens in.
#[test]
fn the_ametrine_lesson_names_the_material_editor_on_the_web() {
    let catalogue = GuideCatalog::new();
    let guide = catalogue
        .web_guide("viewing-ametrine", WebLibrary::Available)
        .expect("the Ametrine lesson is offered on the web");
    let text = words(&guide);
    for wanted in ["New/Edit Material...", "Color Pattern window"] {
        assert!(
            text.contains(wanted),
            "the web Ametrine lesson lacks {wanted:?}: {text}"
        );
    }
}
