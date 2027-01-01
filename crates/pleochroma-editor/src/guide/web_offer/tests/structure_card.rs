//! The Play-of-Color and Schiller lessons on the web: the Stone tab's Play-of-Color card
//! (`stone_structure_card.slint`) mirrors the desktop's, so both lessons keep the desktop's
//! lines for the card, outline the Stone tab, and mark the controls the browser draws there.

use super::{
    super::{WebClass, WebLibrary, is_offered_on_web, web_lesson, web_text_problems},
    words,
};
use crate::guide::{Group, Guide, GuideCatalog, GuideStep, StepField};

/// The two lessons of the Play-of-Color / Schiller card.
const LESSONS: [&str; 2] = [
    "materials-opal-play-of-color",
    "materials-labradorite-schiller",
];

/// The step of `guide` titled `title`.
fn step_titled<'a>(guide: &'a Guide, title: &str) -> &'a GuideStep {
    guide
        .steps
        .iter()
        .find(|step| step.title == title)
        .unwrap_or_else(|| panic!("the lesson has the step {title:?}"))
}

/// Every control name the steps of `guide` mark (`[[...]]`), once each, in first-seen order.
fn marked_controls(guide: &Guide) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for step in &guide.steps {
        for name in step.control_names() {
            if !names.iter().any(|seen| seen == name) {
                names.push(name.to_owned());
            }
        }
    }
    names
}

/// Both lessons are offered on every browser: the Stone tab draws the card, so neither is
/// held back or desktop-only any more, and every web line is clean.
#[test]
fn the_play_of_color_and_schiller_lessons_are_offered_on_the_web() {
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

/// The card's steps outline the Stone tab, which the Stone pill draws, and no step has a card
/// target of its own; the shared Path-Traced step names the Render tab's traps instead of the
/// desktop's view buttons.
#[test]
fn the_structure_lessons_outline_the_stone_tab() {
    let catalogue = GuideCatalog::new();
    let opal = catalogue
        .web_guide("materials-opal-play-of-color", WebLibrary::Unavailable)
        .expect("the opal lesson is offered on the web");
    let labradorite = catalogue
        .web_guide("materials-labradorite-schiller", WebLibrary::Unavailable)
        .expect("the labradorite lesson is offered on the web");
    for title in [
        "The flashes are on",
        "Choose Pinfire",
        "Move the color range",
        "Draw the patches again",
        "Try a black opal",
    ] {
        let step = step_titled(&opal, title);
        assert_eq!(step.highlight_target, "stone_tab", "{title}");
        assert!(
            step.allow.contains(&Group::DesignSettings),
            "{title} locks the card it tells the learner to use"
        );
    }
    for title in ["The Schiller is on", "Change the coverage"] {
        let step = step_titled(&labradorite, title);
        assert_eq!(step.highlight_target, "stone_tab", "{title}");
    }
    for guide in [&opal, &labradorite] {
        for step in &guide.steps {
            let target = step.highlight_target.as_str();
            assert!(
                matches!(target, "" | "stone_tab" | "view_modes"),
                "{} / {:?} outlines {target:?}: the card has no target of its own",
                guide.id,
                step.title
            );
        }
        let traced = step_titled(guide, "Look at it in Path-Traced");
        assert_eq!(
            traced.actions,
            [
                "Click the Render tab above the picture, choose Path-Traced under QUALITY in Render Settings, and give the picture a moment to settle."
            ]
        );
        let text = words(guide);
        assert!(
            !text.contains("view buttons"),
            "{} still names the desktop's view buttons: {text}",
            guide.id
        );
    }
}

/// The lessons keep the desktop's lines for the card and mark the controls the browser draws:
/// the card's title and switch, the Pattern pills, the Color Range slider, Purity, Coverage
/// and Reseed.
#[test]
fn the_web_lessons_mark_the_structure_card_controls() {
    let catalogue = GuideCatalog::new();
    let opal = catalogue
        .web_guide("materials-opal-play-of-color", WebLibrary::Unavailable)
        .expect("the opal lesson is offered on the web");
    let labradorite = catalogue
        .web_guide("materials-labradorite-schiller", WebLibrary::Unavailable)
        .expect("the labradorite lesson is offered on the web");
    let opal_marks = marked_controls(&opal);
    for name in [
        "Play-of-Color",
        "Show Play-of-Color",
        "Pattern",
        "Pinfire",
        "Broad Flash",
        "Color Range, Low End",
        "Coverage",
        "Reseed",
    ] {
        assert!(
            opal_marks.iter().any(|marked| marked == name),
            "the opal lesson does not mark {name:?}: {opal_marks:?}"
        );
    }
    let labradorite_marks = marked_controls(&labradorite);
    for name in ["Schiller", "Show Schiller", "Pattern", "Coverage", "Reseed"] {
        assert!(
            labradorite_marks.iter().any(|marked| marked == name),
            "the labradorite lesson does not mark {name:?}: {labradorite_marks:?}"
        );
    }
    let flashes = step_titled(&opal, "The flashes are on");
    assert_eq!(
        flashes.text(StepField::Action(0)),
        "In the Stone tab, open the Play-of-Color card: Show Play-of-Color is on."
    );
    assert_eq!(
        flashes.field_control_names(StepField::Action(0)),
        ["Play-of-Color", "Show Play-of-Color"]
    );
    let schiller = step_titled(&labradorite, "The Schiller is on");
    assert_eq!(
        schiller.text(StepField::Action(0)),
        "In the Stone tab, open the Schiller card: Show Schiller is on."
    );
    assert_eq!(
        schiller.field_control_names(StepField::Action(0)),
        ["Schiller", "Show Schiller"]
    );
}
