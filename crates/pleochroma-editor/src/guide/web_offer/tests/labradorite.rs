//! The labradorite Schiller lesson on the web: its offer row, its browser wording and its
//! goals against the browser's own Stone tab edits.
//!
//! The browser's Stone tab draws the Play-of-Color card titled Schiller for a labradorite
//! (`stone_structure_card.slint`), and its material list applies the shared pick rule
//! (`material_pick_edit`), which switches the Schiller on in the same edit. The card's edits go
//! through the shared structure rules (`effects_from_controls`) and `stone_look::effects_edit`,
//! so the lesson's goal is judged on the same design the browser writes.

use super::{
    super::{
        WebClass, WebLibrary, data_viewing::WEB_PATH_TRACED, is_offered_on_web, web_lesson,
        web_text_problems,
    },
    words,
};
use crate::{
    EditorSession,
    guide::{
        GoalContext, Guide, GuideCatalog, GuideStep, StartingState, StepField, goal_met,
        lesson_start_spec, screen_text,
    },
    material_pick::material_pick_edit,
    stone_look::effects_edit,
    structure_card::{
        StructureControls, card_shown, controls_for, effects_from_controls, title_for,
    },
};
use pleochroma_cut_core::{Design, MaterialSelection, StoneRenderEffects};

/// The step of `guide` titled `title`.
fn step_titled<'a>(guide: &'a Guide, title: &str) -> &'a GuideStep {
    guide
        .steps
        .iter()
        .find(|step| step.title == title)
        .unwrap_or_else(|| panic!("the labradorite lesson has the step {title:?}"))
}

/// Whether `step`'s goal is met by `design` alone: no UI events and no UI facts.
fn met(step: &GuideStep, design: &Design) -> bool {
    goal_met(&step.goal, &GoalContext::new(design))
}

/// Commits the Schiller card's `controls` to the session the way the browser's Stone tab
/// does: the shared `effects_from_controls` builds the structure, `effects_edit` makes the
/// one undoable edit, and the session applies it.
fn commit_card(session: &mut EditorSession, controls: &StructureControls) {
    let base = session.design.render_effects;
    let structure = effects_from_controls(controls, base.structure.as_ref());
    let next = StoneRenderEffects { structure, ..base };
    if let Some(edit) = effects_edit(&session.design, next) {
        session.apply(edit).expect("the card edit applies");
    }
}

/// Picks `material` in the Stone tab through the shared material-pick edit.
fn pick(session: &mut EditorSession, material: &str) {
    let selection = MaterialSelection {
        name: Some(material.to_owned()),
        ..MaterialSelection::none()
    };
    let edit = material_pick_edit(&session.design, selection);
    session.apply(edit).expect("the material pick applies");
}

/// The labradorite lesson is offered on every browser: its class is D and it needs no
/// library, its steps keep the desktop's goals, highlights and lock groups, its card steps
/// outline the Stone tab and mark the Schiller card's controls, its Path-Traced step names
/// the Render tab's QUALITY pills, and no line names a desktop-only place.
#[test]
fn the_labradorite_lesson_is_offered_on_every_browser() {
    let lesson = web_lesson("materials-labradorite-schiller")
        .expect("the labradorite lesson is in the offer table");
    assert_eq!(lesson.class, WebClass::D);
    let catalogue = GuideCatalog::new();
    let desktop = catalogue
        .get("materials-labradorite-schiller")
        .expect("the desktop labradorite lesson exists");
    for library in [WebLibrary::Unavailable, WebLibrary::Available] {
        assert!(
            is_offered_on_web("materials-labradorite-schiller", library),
            "the labradorite lesson is offered with {library:?}"
        );
        let guide = catalogue
            .web_guide("materials-labradorite-schiller", library)
            .expect("the labradorite lesson is offered with every library state");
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
        let schiller = step_titled(&guide, "The Schiller is on");
        assert_eq!(schiller.highlight_target, "stone_tab");
        assert_eq!(
            schiller.text(StepField::Action(0)),
            "In the Stone tab, open the Schiller card: Show Schiller is on."
        );
        assert_eq!(
            schiller.field_control_names(StepField::Action(0)),
            ["Schiller", "Show Schiller"]
        );
        assert_eq!(
            schiller.field_control_names(StepField::Action(1)),
            ["Pattern"]
        );
        let coverage = step_titled(&guide, "Change the coverage");
        assert_eq!(coverage.highlight_target, "stone_tab");
        assert_eq!(
            coverage.field_control_names(StepField::Action(0)),
            ["Coverage"]
        );
        let traced = step_titled(&guide, "Look at it in Path-Traced");
        assert_eq!(traced.actions, [screen_text(WEB_PATH_TRACED).into_owned()]);
        let text = words(&guide);
        for gone in ["under MATERIAL", "side panel", "view buttons"] {
            assert!(
                !text.contains(gone),
                "the web labradorite lesson still says {gone:?}: {text}"
            );
        }
    }
}

/// The labradorite lesson's goals follow the browser's own Stone tab edits, on the web guide
/// and a Diamond design: the browser's material pick of Labradorite switches the Schiller on
/// in the same edit, with the card titled Schiller, and completes the pick step while "Change
/// the coverage" stays unmet; lowering Coverage by 0.1, applied through the shared card rules
/// (`effects_from_controls`, `effects_edit`), completes "Change the coverage".
#[test]
fn the_labradorite_lesson_goals_follow_the_browsers_card_edits() {
    let catalogue = GuideCatalog::new();
    let guide = catalogue
        .web_guide("materials-labradorite-schiller", WebLibrary::Unavailable)
        .expect("the labradorite lesson is offered without the library");
    assert_eq!(guide.starting_state, StartingState::Template(5));
    let mut session = EditorSession::from_template(lesson_start_spec(5), 5);
    session.design.material.name = Some("Diamond".to_owned());
    assert!(
        session.design.render_effects.structure.is_none(),
        "the Diamond design starts without a play-of-color"
    );

    let choose = step_titled(&guide, "Choose Labradorite");
    let coverage = step_titled(&guide, "Change the coverage");
    assert!(
        !met(choose, &session.design),
        "Choose Labradorite is unmet before the labradorite is picked"
    );
    assert!(
        !met(coverage, &session.design),
        "Change the coverage is unmet before the labradorite is picked"
    );

    pick(&mut session, "Labradorite");
    assert!(
        session.design.render_effects.structure.is_some(),
        "the browser's pick switches the Schiller on in the same edit"
    );
    let picked = session.design.material.name.as_deref().unwrap_or_default();
    assert_eq!(
        title_for(picked),
        "Schiller",
        "the Stone tab's card is titled Schiller for the picked labradorite"
    );
    assert!(
        card_shown(picked, &session.design.render_effects),
        "the Stone tab draws the Schiller card for the picked labradorite"
    );
    assert!(
        met(choose, &session.design),
        "the material pick completes Choose Labradorite"
    );
    assert!(
        !met(coverage, &session.design),
        "Change the coverage is unmet by the material's own default Schiller"
    );

    let mut controls = controls_for(session.design.render_effects.structure.as_ref());
    assert!(controls.on, "the card reads its switch as on");
    controls.coverage -= 0.1;
    commit_card(&mut session, &controls);
    assert!(
        met(coverage, &session.design),
        "lowering Coverage by 0.1 through the card completes Change the coverage"
    );
}
