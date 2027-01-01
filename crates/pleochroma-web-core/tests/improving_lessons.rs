//! The goals of the Angle Sweep, Sweep Two Tiers, Tune by Hand and Explore Paths lessons on the
//! web: the sweep's new angle on the Pavilion Main completes the sweep step, and Undo puts the
//! tier back and completes the undo step; a two-tier sweep run and a pair used complete the Two
//! Tiers step, and Undo puts both mains back; each Tune nudge step waits for its nudge event and
//! its tier's moved angle, each accept step waits for the accept event, and the first step opens
//! the Optimize tab on its Tune view from the Search view; each event step of Explore Paths waits
//! for its own paths event and no other, and its two reading steps are manual.

use pleochroma_editor::{
    EditorSession,
    guide::{
        Goal, GuideCatalog, GuideStep, InspectorTab, OptimizeView, Perform, StartingState,
        WebLibrary, lesson_start_spec, solving_events, stage_for, tier_position,
    },
    session::InlineAngle,
    sweep::{apply_sweep_angle, apply_sweep_angles},
};
use pleochroma_web_core::{
    guide_judge::{UiFacts, goal_is_met},
    guide_perform::{Atom, Command, plan},
};

/// The sweep lesson's step "Run a sweep and use an angle" waits for the Pavilion Main's angle
/// to move, and "Undo it" waits for it to come back; the desktop's Undo recipe plans on the web.
#[test]
fn the_sweep_lesson_goals_on_the_web() {
    let catalogue = GuideCatalog::new();
    let guide = catalogue
        .web_guide("optimizing-sweep", WebLibrary::Unavailable)
        .expect("the Angle Sweep lesson is offered on the web");
    assert_eq!(guide.steps.len(), 4);
    let StartingState::Template(card) = guide.starting_state else {
        panic!("the sweep lesson starts from a template");
    };
    let template_index = i32::try_from(card).expect("a gallery card index");
    let mut session =
        EditorSession::try_from_template(lesson_start_spec(template_index), template_index)
            .expect("the lesson's template starts a session");
    let facts = UiFacts::default();
    let pavilion_main = tier_position(&session.design, "Pavilion Main")
        .expect("the Rich template has a Pavilion Main tier");

    let sweep_step = &guide.steps[1];
    assert_eq!(sweep_step.title, "Run a sweep and use an angle");
    assert!(
        !goal_is_met(sweep_step, Some(&session.design), &facts, &[]),
        "the pavilion main is still at its template angle"
    );
    apply_sweep_angle(&mut session, pavilion_main, -42.0).expect("the sweep angle applies");
    assert!(
        goal_is_met(sweep_step, Some(&session.design), &facts, &[]),
        "the pavilion main at the swept angle completes the sweep step"
    );

    let undo_step = &guide.steps[2];
    assert_eq!(undo_step.title, "Undo it");
    assert_eq!(
        undo_step.perform,
        Some(Perform::undo()),
        "the undo step carries the desktop's Undo recipe"
    );
    assert_eq!(
        plan(&Perform::undo()),
        Ok(vec![Atom::Command(Command::Undo)]),
        "the Undo recipe plans as the Undo command on the web"
    );
    assert!(
        !goal_is_met(undo_step, Some(&session.design), &facts, &[]),
        "the pavilion main is still at the swept angle before Undo"
    );
    session
        .undo()
        .expect("undo works")
        .expect("the sweep angle is one undo step");
    assert!(
        goal_is_met(undo_step, Some(&session.design), &facts, &[]),
        "after Undo the pavilion main is back at its template angle"
    );
}

/// The Two Tiers lesson's "Run a two-tier sweep and use a pair" waits for both the finished
/// sweep and the used pair; "Undo it" waits for the template's own crown and pavilion, which a
/// used pair moves and one Undo puts back.
#[test]
fn the_two_tier_lesson_goals_on_the_web() {
    let catalogue = GuideCatalog::new();
    let guide = catalogue
        .web_guide("optimizing-sweep-two-tiers", WebLibrary::Unavailable)
        .expect("the Two Tiers lesson is offered on the web");
    assert_eq!(guide.steps.len(), 4);
    let StartingState::Template(card) = guide.starting_state else {
        panic!("the Two Tiers lesson starts from a template");
    };
    let template_index = i32::try_from(card).expect("a gallery card index");
    let mut session =
        EditorSession::try_from_template(lesson_start_spec(template_index), template_index)
            .expect("the lesson's template starts a session");
    let facts = UiFacts::default();
    let no_events: &[String] = &[];

    let sweep_step = &guide.steps[1];
    assert_eq!(sweep_step.title, "Run a two-tier sweep and use a pair");
    assert!(
        !goal_is_met(sweep_step, Some(&session.design), &facts, no_events),
        "the sweep step waits for a sweep and a pair used"
    );
    assert!(
        !goal_is_met(
            sweep_step,
            Some(&session.design),
            &facts,
            &[solving_events::TWO_TIER_SWEEP_RUN.to_owned()],
        ),
        "a finished sweep alone does not complete the step"
    );
    assert!(
        goal_is_met(
            sweep_step,
            Some(&session.design),
            &facts,
            &[
                solving_events::TWO_TIER_SWEEP_RUN.to_owned(),
                solving_events::TWO_TIER_APPLIED.to_owned(),
            ],
        ),
        "a finished sweep and a used pair complete the step"
    );

    let undo_step = &guide.steps[2];
    assert_eq!(undo_step.title, "Undo it");
    assert!(
        goal_is_met(undo_step, Some(&session.design), &facts, no_events),
        "the template starts with its own crown and pavilion"
    );
    let crown = tier_position(&session.design, "Crown Main")
        .expect("the Rich template has a Crown Main tier");
    let pavilion = tier_position(&session.design, "Pavilion Main")
        .expect("the Rich template has a Pavilion Main tier");
    let applied = apply_sweep_angles(&mut session, (crown, 35.0), (pavilion, -41.0))
        .expect("the pair applies");
    assert!(applied.is_some(), "the pair changes both mains");
    assert!(
        !goal_is_met(undo_step, Some(&session.design), &facts, no_events),
        "the crown main at its swept angle is not the template's own"
    );
    session
        .undo()
        .expect("undo works")
        .expect("the pair is one undo step");
    assert!(
        goal_is_met(undo_step, Some(&session.design), &facts, no_events),
        "after Undo both mains are back at their template angles"
    );
}

/// The Explore Paths lesson's event steps 1, 2, 3 and 5 wait for their own event only: the
/// sensing, the run, the preview and the apply; any other paths event leaves them unmet. Steps 0
/// and 4 are reading steps.
#[test]
fn the_paths_lesson_goals_on_the_web() {
    let catalogue = GuideCatalog::new();
    let guide = catalogue
        .web_guide("optimizing-explore-paths", WebLibrary::Unavailable)
        .expect("the Explore Paths lesson is offered on the web");
    assert_eq!(guide.steps.len(), 6);
    let facts = UiFacts::default();
    for at in [0, 4] {
        assert!(
            matches!(guide.steps[at].goal, Goal::Manual),
            "step {at} is a reading step: {:?}",
            guide.steps[at].goal
        );
        assert!(
            !goal_is_met(&guide.steps[at], None, &facts, &[]),
            "the reading step {at} is never met from state"
        );
    }
    let paths_events = [
        solving_events::PATHS_SENSED,
        solving_events::PATHS_FINISHED,
        solving_events::PATHS_PREVIEWED,
        solving_events::PATHS_APPLIED,
    ];
    let waits = [
        (1, solving_events::PATHS_SENSED),
        (2, solving_events::PATHS_FINISHED),
        (3, solving_events::PATHS_PREVIEWED),
        (5, solving_events::PATHS_APPLIED),
    ];
    for (at, event) in waits {
        let step = &guide.steps[at];
        assert!(
            !goal_is_met(step, None, &facts, &[]),
            "step {at} waits for {event}"
        );
        assert!(
            goal_is_met(step, None, &facts, &[event.to_owned()]),
            "step {at} is met by {event}"
        );
        for other in paths_events.iter().filter(|other| **other != event) {
            assert!(
                !goal_is_met(step, None, &facts, &[(*other).to_owned()]),
                "step {at} is not met by {other}"
            );
        }
        assert!(
            !goal_is_met(step, None, &facts, &["solve_requested".to_owned()]),
            "step {at} is not met by an unrelated event"
        );
    }
}

/// The Tune by Hand lesson on the web: the Optimize tab on its Tune view completes the first
/// step, each nudge step waits for the Tune nudge event and its tier's moved angle, and each
/// accept step waits for the Tune accept event. The first step's stage starts on Search.
#[test]
fn the_tune_lesson_goals_on_the_web() {
    let catalogue = GuideCatalog::new();
    let guide = catalogue
        .web_guide("optimizing-tune-by-hand", WebLibrary::Unavailable)
        .expect("the Tune by Hand lesson is offered on the web");
    assert_eq!(guide.steps.len(), 6);
    let StartingState::Template(card) = guide.starting_state else {
        panic!("the Tune by Hand lesson starts from a template");
    };
    let template_index = i32::try_from(card).expect("a gallery card index");
    let mut session =
        EditorSession::try_from_template(lesson_start_spec(template_index), template_index)
            .expect("the lesson's template starts a session");
    let no_events: &[String] = &[];

    let open = &guide.steps[0];
    assert_eq!(open.title, "Open the Tune view");
    assert_eq!(
        open.perform,
        Some(
            Perform::InspectorTab(InspectorTab::Optimize)
                .then(Perform::OptimizeView(OptimizeView::Tune))
        ),
        "Do It For Me opens the Optimize tab and picks the Tune view"
    );
    let recipe = open.perform.as_ref().expect("the open step has a recipe");
    assert_eq!(
        plan(recipe),
        Ok(vec![
            Atom::InspectorTab(2),
            Atom::OptimizeView(OptimizeView::Tune),
        ]),
        "the desktop recipe plans on the web"
    );
    let search = UiFacts {
        inspector_tab: 2,
        optimize_view: 0,
        ..UiFacts::default()
    };
    assert!(
        !goal_is_met(open, Some(&session.design), &search, no_events),
        "the Optimize tab on Search does not complete the step"
    );
    let tune = UiFacts {
        inspector_tab: 2,
        optimize_view: 1,
        ..UiFacts::default()
    };
    assert!(
        goal_is_met(open, Some(&session.design), &tune, no_events),
        "the Optimize tab on Tune completes the step"
    );
    assert_eq!(
        stage_for(&guide, 0).optimize_view,
        Some(OptimizeView::Search),
        "the step's stage starts the Optimize tab on Search"
    );

    check_tune_nudge(&guide.steps[1], &mut session, "Pavilion Main", "40.1");
    check_tune_accept(&guide.steps[2], &session.design);
    check_tune_nudge(&guide.steps[3], &mut session, "Crown Main", "34.6");
    check_tune_accept(&guide.steps[4], &session.design);
}

/// A Tune nudge step waits for the nudge event and its own tier moved off the template angle:
/// neither the event alone nor the moved tier alone completes it, and the event after
/// `EditorSession::set_tier_angle_from_text` sets the tier completes it.
fn check_tune_nudge(step: &GuideStep, session: &mut EditorSession, tier: &str, angle: &str) {
    let facts = UiFacts::default();
    let nudged = [solving_events::TUNE_NUDGED.to_owned()];
    let no_events: &[String] = &[];
    assert!(
        !goal_is_met(step, Some(&session.design), &facts, no_events),
        "{}: the tier is still at its template angle",
        step.title
    );
    assert!(
        !goal_is_met(step, Some(&session.design), &facts, &nudged),
        "{}: the nudge event alone does not complete the step",
        step.title
    );
    let position = tier_position(&session.design, tier)
        .unwrap_or_else(|| panic!("the Rich template has a {tier} tier"));
    let applied = session
        .set_tier_angle_from_text(position, angle)
        .unwrap_or_else(|error| panic!("{tier} at {angle} is accepted as text: {error}"));
    assert!(
        matches!(applied, InlineAngle::Applied(_)),
        "{tier} moves to {angle}"
    );
    assert!(
        !goal_is_met(step, Some(&session.design), &facts, no_events),
        "{}: the moved {tier} without the nudge event does not complete the step",
        step.title
    );
    assert!(
        goal_is_met(step, Some(&session.design), &facts, &nudged),
        "{}: the nudge event after {tier} moved completes the step",
        step.title
    );
}

/// A Tune accept step waits for the Tune accept event: met with it and unmet without it.
fn check_tune_accept(step: &GuideStep, design: &pleochroma_cut_core::Design) {
    let facts = UiFacts::default();
    assert!(
        !goal_is_met(step, Some(design), &facts, &[]),
        "{}: the accept step waits for the accept event",
        step.title
    );
    assert!(
        goal_is_met(
            step,
            Some(design),
            &facts,
            &[solving_events::TUNE_ACCEPTED.to_owned()],
        ),
        "{}: the accept event completes the step",
        step.title
    );
}
