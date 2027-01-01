//! The opal Play-of-Color lesson on the web: its offer row, its browser wording and its
//! goals against the browser's own Stone tab edits.
//!
//! The browser's Stone tab draws the Play-of-Color card (`stone_structure_card.slint`), and
//! its material list applies the shared pick rule (`material_pick_edit`), which switches the
//! play-of-color on in the same edit. The card's edits go through the shared structure rules
//! (`effects_from_controls`, `reseed`) and `stone_look::effects_edit`, so the lesson's goals
//! are judged on the same design the browser writes.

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
        GoalContext, Guide, GuideCatalog, GuideStep, StartingState, goal_met, lesson_start_spec,
        screen_text,
    },
    material_pick::material_pick_edit,
    stone_look::effects_edit,
    structure_card::{
        StructureControls, controls_for, effects_from_controls, pattern_index, reseed,
    },
};
use pleochroma::optics::inclusions::bragg::StructurePattern;
use pleochroma_cut_core::{Design, MaterialSelection, StoneRenderEffects};

/// The step of `guide` titled `title`.
fn step_titled<'a>(guide: &'a Guide, title: &str) -> &'a GuideStep {
    guide
        .steps
        .iter()
        .find(|step| step.title == title)
        .unwrap_or_else(|| panic!("the opal lesson has the step {title:?}"))
}

/// Whether `step`'s goal is met by `design` alone: no UI events and no UI facts.
fn met(step: &GuideStep, design: &Design) -> bool {
    goal_met(&step.goal, &GoalContext::new(design))
}

/// Commits the Play-of-Color card's `controls` to the session the way the browser's Stone tab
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

/// The opal lesson is offered on every browser: its class is D and it needs no library, its
/// steps keep the desktop's goals, highlights and lock groups, its card steps outline the
/// Path-Traced step names the Render tab's QUALITY pills, its closing figures sentence names
/// the stone effects and Play-of-Color, and no line names a desktop-only place.
#[test]
fn the_opal_lesson_is_offered_on_every_browser() {
    let lesson =
        web_lesson("materials-opal-play-of-color").expect("the opal lesson is in the offer table");
    assert_eq!(lesson.class, WebClass::D);
    let catalogue = GuideCatalog::new();
    let desktop = catalogue
        .get("materials-opal-play-of-color")
        .expect("the desktop opal lesson exists");
    for library in [WebLibrary::Unavailable, WebLibrary::Available] {
        assert!(
            is_offered_on_web("materials-opal-play-of-color", library),
            "the opal lesson is offered with {library:?}"
        );
        let guide = catalogue
            .web_guide("materials-opal-play-of-color", library)
            .expect("the opal lesson is offered with every library state");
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
        let flashes = step_titled(&guide, "The flashes are on");
        assert_eq!(flashes.highlight_target, "stone_tab");
        let traced = step_titled(&guide, "Look at it in Path-Traced");
        assert_eq!(traced.actions, [screen_text(WEB_PATH_TRACED).into_owned()]);
        let black = step_titled(&guide, "Try a black opal");
        assert_eq!(
            black.why,
            "Figures ignore the stone effects and Play-of-Color, so the numbers do not change with the flashes."
        );
        let text = words(&guide);
        for gone in ["under MATERIAL", "side panel", "Surface Finish"] {
            assert!(
                !text.contains(gone),
                "the web opal lesson still says {gone:?}: {text}"
            );
        }
    }
}

/// The opal lesson's goals follow the browser's own Stone tab edits, on the web guide and a
/// Diamond design: the browser's material pick of Precious Opal (White) switches the
/// structure on in the same edit and completes the pick step while "Choose Pinfire" stays
/// unmet; Pinfire, a raised Color Range Low End and Reseed, applied through the shared card
/// rules (`effects_from_controls`, `effects_edit`), complete their steps one by one; and
/// picking Precious Opal (Black) completes "Try a black opal" with the structure still on.
#[test]
fn the_opal_lesson_goals_follow_the_browsers_card_edits() {
    let catalogue = GuideCatalog::new();
    let guide = catalogue
        .web_guide("materials-opal-play-of-color", WebLibrary::Unavailable)
        .expect("the opal lesson is offered without the library");
    assert_eq!(guide.starting_state, StartingState::Template(5));
    let mut session = EditorSession::from_template(lesson_start_spec(5), 5);
    session.design.material.name = Some("Diamond".to_owned());
    assert!(
        session.design.render_effects.structure.is_none(),
        "the Diamond design starts without a play-of-color"
    );

    let choose = step_titled(&guide, "Choose Precious Opal (White)");
    let pinfire = step_titled(&guide, "Choose Pinfire");
    let range = step_titled(&guide, "Move the color range");
    let again = step_titled(&guide, "Draw the patches again");
    let black = step_titled(&guide, "Try a black opal");
    let steps = [
        ("Choose Precious Opal (White)", choose),
        ("Choose Pinfire", pinfire),
        ("Move the color range", range),
        ("Draw the patches again", again),
        ("Try a black opal", black),
    ];
    for (title, step) in steps {
        assert!(
            !met(step, &session.design),
            "{title} is unmet before the opal is picked"
        );
    }

    pick(&mut session, "Precious Opal (White)");
    assert!(
        session.design.render_effects.structure.is_some(),
        "the browser's pick switches the play-of-color on in the same edit"
    );
    assert!(
        met(choose, &session.design),
        "the material pick completes Choose Precious Opal (White)"
    );
    for (title, step) in steps.into_iter().skip(1) {
        assert!(
            !met(step, &session.design),
            "{title} is unmet by the material's own default play-of-color"
        );
    }

    let mut controls = controls_for(session.design.render_effects.structure.as_ref());
    assert!(controls.on, "the card reads its switch as on");
    controls.pattern = pattern_index(StructurePattern::Pinfire);
    commit_card(&mut session, &controls);
    assert!(
        met(pinfire, &session.design),
        "Pinfire chosen through the card completes Choose Pinfire"
    );
    assert!(
        !met(range, &session.design),
        "Pinfire leaves the color range at the material's default"
    );

    controls = controls_for(session.design.render_effects.structure.as_ref());
    controls.low_nm += 20.0;
    commit_card(&mut session, &controls);
    assert!(
        met(range, &session.design),
        "raising Low End by 20 completes Move the color range"
    );
    assert!(
        !met(again, &session.design),
        "the new range keeps the default seed"
    );

    controls = controls_for(session.design.render_effects.structure.as_ref());
    reseed(&mut controls);
    commit_card(&mut session, &controls);
    assert!(
        met(again, &session.design),
        "Reseed completes Draw the patches again"
    );
    let edited = session.design.render_effects.structure;

    pick(&mut session, "Precious Opal (Black)");
    assert!(
        met(black, &session.design),
        "picking Precious Opal (Black) completes Try a black opal"
    );
    assert!(
        session.design.render_effects.structure.is_some(),
        "the switch stays on when moving from the white to the black opal"
    );
    assert_eq!(
        session.design.render_effects.structure, edited,
        "the cut's own play-of-color edits are kept"
    );
}
