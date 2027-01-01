//! Tests of the relation lessons' goals: the linked ladder and the tier relations are judged
//! from the design alone.
//!
//! No event and no UI fact completes their steps.

use super::{
    super::{UiFacts, goal_is_met},
    web_step,
};
use pleochroma_editor::{
    EditorSession,
    guide::{GuideCatalog, WebLibrary, lesson_start_spec, tier_position},
    session::LadderForm,
};

/// The session lesson card `card` starts from, built the way the page builds it.
fn lesson_session(card: i32) -> EditorSession {
    EditorSession::from_template(lesson_start_spec(card), card)
}

/// The row of the tier called `name`.
fn row(session: &EditorSession, name: &str) -> usize {
    tier_position(&session.design, name)
        .unwrap_or_else(|| panic!("the design has no tier called {name:?}"))
}

/// The linked ladder and relation steps are met from the design alone.
///
/// "Generate a linked ladder" waits for the ladder and its relations, and "Free a rung"
/// waits for Step3's relation to be cleared after Step1 moved.
///
/// "Make Pavilion Main follow Crown Main" waits for the relation save, and "Stop following"
/// waits for the relation to be cleared after Crown Main moved.
#[test]
fn the_relation_lessons_goals_read_the_design() {
    let catalogue = GuideCatalog::new();
    let facts = UiFacts::default();
    let linked = catalogue
        .web_guide("tiers-linked-series", WebLibrary::Available)
        .expect("the Keep Linked lesson is offered on the web");
    let generate = &linked.steps[0];
    assert_eq!(generate.title, "Generate a linked ladder");
    let mut session = lesson_session(4);
    assert!(
        !goal_is_met(generate, Some(&session.design), &facts, &[]),
        "the starting design does not meet the linked ladder step"
    );
    session
        .generate_ladder(&LadderForm {
            name_prefix: "Step",
            start_angle: "30",
            angle_step: "4",
            count: "3",
            indices: "0:12:96",
            anchor: "",
            linked: true,
        })
        .expect("the linked ladder generates");
    assert!(
        goal_is_met(generate, Some(&session.design), &facts, &[]),
        "the linked ladder meets its step"
    );
    let first = row(&session, "Step1");
    session
        .set_tier_angle_from_text(first, "32")
        .expect("the first rung takes the typed angle");
    let free = web_step("tiers-linked-series", "Free a rung");
    assert!(
        !goal_is_met(&free, Some(&session.design), &facts, &[]),
        "Step3 still follows Step1"
    );
    let step3 = row(&session, "Step3");
    session
        .clear_tier_relation(step3)
        .expect("the relation clears");
    assert!(
        goal_is_met(&free, Some(&session.design), &facts, &[]),
        "Step3 keeps 40.00 and is free while Step2 still follows Step1"
    );

    let relations = catalogue
        .web_guide("tiers-relations", WebLibrary::Available)
        .expect("the Tier Relations lesson is offered on the web");
    let save = &relations.steps[1];
    assert_eq!(save.title, "Make Pavilion Main follow Crown Main");
    let mut session = lesson_session(5);
    assert!(
        !goal_is_met(save, Some(&session.design), &facts, &[]),
        "the starting design does not meet the relation step"
    );
    let pavilion = row(&session, "Pavilion Main");
    session
        .set_tier_relation(pavilion, "=[Crown Main]+6.5")
        .expect("the relation is accepted");
    assert!(
        goal_is_met(save, Some(&session.design), &facts, &[]),
        "Pavilion Main at 41.00 following Crown Main meets the step"
    );
    let crown = row(&session, "Crown Main");
    session
        .set_tier_angle_from_text(crown, "36")
        .expect("the driver takes the typed angle");
    let stop = web_step("tiers-relations", "Stop following");
    assert!(
        !goal_is_met(&stop, Some(&session.design), &facts, &[]),
        "Pavilion Main still follows Crown Main"
    );
    session
        .clear_tier_relation(pavilion)
        .expect("the relation clears");
    assert!(
        goal_is_met(&stop, Some(&session.design), &facts, &[]),
        "Pavilion Main keeps 42.50 and follows nothing"
    );
}
