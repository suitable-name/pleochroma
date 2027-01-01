//! The Keep Trials lesson's stage on the web: the steps that outline the card's Keep as Trial
//! open the Solid tab, where the figures card stands, and a step with another outline keeps
//! the stage of its own control.

use super::{
    super::{RENDER_TAB, SOLID_TAB, Stage, StageView, ViewWish, moves, wanted, wanted_of},
    shown,
};
use pleochroma_editor::guide::GuideCatalog;

#[test]
fn the_keep_as_trial_step_wants_the_solid_view() {
    let catalogue = GuideCatalog::new();
    let guide = catalogue
        .get("solving-trials")
        .expect("the Keep Trials lesson is in the catalogue");
    let outlined: Vec<usize> = guide
        .steps
        .iter()
        .enumerate()
        .filter(|(_, step)| step.highlight_target == "keep_trial_button")
        .map(|(index, _)| index)
        .collect();
    assert!(!outlined.is_empty(), "the lesson outlines Keep as Trial");
    for &index in &outlined {
        let want = wanted(guide, index);
        assert_eq!(
            want.view,
            ViewWish::Solid,
            "step {:?}",
            guide.steps[index].title
        );
        assert_eq!(want.view.target(), Some(SOLID_TAB));
        assert_eq!(moves(&want, &shown(RENDER_TAB, 0)).0, Some(SOLID_TAB));
    }
    // The outline decides: outlined on Keep as Trial, any stage's view wants Solid.
    let tiers = Stage {
        view: StageView::Tiers,
        ..Stage::default()
    };
    assert_eq!(
        wanted_of(&tiers, &guide.steps[outlined[0]]).view,
        ViewWish::Solid
    );
    // A step of the same lesson outlined elsewhere keeps its own stage.
    let crown = guide
        .steps
        .iter()
        .position(|step| step.title == "Change the crown")
        .expect("the Keep Trials lesson has the crown step");
    assert_eq!(wanted(guide, crown).view, ViewWish::Edit);
}
