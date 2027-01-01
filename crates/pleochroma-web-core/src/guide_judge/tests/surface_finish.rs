//! Tests of the surface finish lessons' goals on the web: they read the design alone, and the
//! Render tab counts as Path-Traced as its QUALITY pill says.

use super::super::{UiFacts, goal_is_met};
use pleochroma_cut_core::{SurfaceFinish, SurfaceGrade, TierSurface};
use pleochroma_editor::{
    EditorSession,
    guide::{
        Guide, GuideCatalog, GuideStep, WebLibrary, lesson_start_spec, tier_position,
        viewing_events::STONE_HAZE_CHANGED,
    },
    surface_finish::surface_edit,
};

/// The step of `guide` titled `title`.
fn step_titled<'a>(guide: &'a Guide, title: &str) -> &'a GuideStep {
    guide
        .steps
        .iter()
        .find(|step| step.title == title)
        .unwrap_or_else(|| panic!("the lesson has the step {title:?}"))
}

/// The web guide `id`.
fn web(id: &str) -> Guide {
    GuideCatalog::new()
        .web_guide(id, WebLibrary::Unavailable)
        .unwrap_or_else(|| panic!("{id} is offered on the web"))
}

/// The template the lessons start from, with its `Crown Main` and `Pavilion Main` tiers.
fn session() -> (EditorSession, usize, usize) {
    let session = EditorSession::from_template(lesson_start_spec(5), 5);
    let crown = tier_position(&session.design, "Crown Main").expect("the template has Crown Main");
    let pavilion =
        tier_position(&session.design, "Pavilion Main").expect("the template has Pavilion Main");
    (session, crown, pavilion)
}

/// Commercial on Crown Main meets "Polish the crown", Prepolish meets "Make it rougher", Ideal
/// meets "Back to a perfect polish", and a Custom Angle on Pavilion Main meets "Fix one
/// direction". Every grade goes through `surface_edit`, the edit the Tier tab's Surface Finish
/// list commits.
#[test]
fn the_polish_goals_follow_the_design() {
    let polish = web("materials-polish-quality");
    let scratch = web("materials-scratch-direction");
    let facts = UiFacts::default();
    let (mut session, crown, pavilion) = session();
    let commercial = step_titled(&polish, "Polish the crown");
    let rougher = step_titled(&polish, "Make it rougher");
    let ideal = step_titled(&polish, "Back to a perfect polish");
    let angle = step_titled(&scratch, "Fix one direction");
    let finish = |grade| TierSurface::of_tier(SurfaceFinish::of_grade(grade));
    assert!(
        !goal_is_met(commercial, Some(&session.design), &facts, &[]),
        "the template states no Commercial polish"
    );
    assert!(
        !goal_is_met(angle, Some(&session.design), &facts, &[]),
        "the template has no Custom Angle"
    );
    let edit = surface_edit(
        &session.design,
        crown,
        Some(finish(SurfaceGrade::Commercial)),
    )
    .expect("Commercial on Crown Main is an edit");
    session.apply(edit).expect("the grade applies");
    assert!(
        goal_is_met(commercial, Some(&session.design), &facts, &[]),
        "Commercial on Crown Main meets the polish step"
    );
    assert!(
        !goal_is_met(rougher, Some(&session.design), &facts, &[]),
        "Commercial is not Prepolish"
    );
    let edit = surface_edit(
        &session.design,
        crown,
        Some(finish(SurfaceGrade::Prepolish)),
    )
    .expect("Prepolish on Crown Main is an edit");
    session.apply(edit).expect("the grade applies");
    assert!(
        goal_is_met(rougher, Some(&session.design), &facts, &[]),
        "Prepolish on Crown Main meets the rougher step"
    );
    assert!(
        !goal_is_met(commercial, Some(&session.design), &facts, &[]),
        "Prepolish is not Commercial"
    );
    let edit = surface_edit(&session.design, crown, None).expect("Ideal is an edit from Prepolish");
    session.apply(edit).expect("Ideal applies");
    assert!(
        goal_is_met(ideal, Some(&session.design), &facts, &[]),
        "Ideal on Crown Main meets the perfect polish step"
    );
    let fixed = TierSurface::of_tier(SurfaceFinish {
        lap_deg: Some(10.0),
        ..SurfaceFinish::of_grade(SurfaceGrade::Prepolish)
    });
    let edit = surface_edit(&session.design, pavilion, Some(fixed))
        .expect("a Custom Angle on Pavilion Main is an edit");
    session.apply(edit).expect("the angle applies");
    assert!(
        goal_is_met(angle, Some(&session.design), &facts, &[]),
        "a Custom Angle meets the direction step"
    );
}

/// The shared Path-Traced step is met by the browser's Render tab showing Path-Traced, and the
/// haze step waits for the event the browser raises from the Stone tab's Inclusion Haze slider.
#[test]
fn the_polish_lesson_accepts_the_render_tab_and_the_stone_haze_event() {
    let polish = web("materials-polish-quality");
    let facts = UiFacts::default();
    let (session, _, _) = session();
    let traced = step_titled(&polish, "Look at it in Path-Traced");
    assert!(
        goal_is_met(traced, Some(&session.design), &facts, &[]),
        "the Render tab shows Path-Traced in the default facts"
    );
    let haze = step_titled(&polish, "Add haze inside");
    assert!(!goal_is_met(haze, Some(&session.design), &facts, &[]));
    assert!(goal_is_met(
        haze,
        Some(&session.design),
        &facts,
        &[STONE_HAZE_CHANGED.to_owned()]
    ));
}
