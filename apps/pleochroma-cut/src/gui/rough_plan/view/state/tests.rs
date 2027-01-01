//! Tests of the view state: placements, the kept scenes, late and failed builds and what makes
//! the view interactive.

use super::*;
use crate::gui::rough_plan::view::scene::SceneKind;
use pleochroma_cut_core::rough_plan::saved::fixtures::{plain_block, sample_layout};

/// Starts the build of `result` with its own picture.
fn begin(view: &mut ViewState, result: usize) -> u64 {
    view.begin_build(result, Picture::marked(result))
}

fn chosen(view: &mut ViewState, result: usize) -> SelectStep {
    view.select(result, &Picture::marked(result))
}

fn fit_scene() -> Arc<Scene> {
    Arc::new(Scene::new(SceneKind::Fit(Box::default())))
}

/// The view state keeps what the scene thread found, for one list only, and a later answer
/// replaces an earlier one.
#[test]
fn placements_belong_to_the_shown_list() {
    let mut view = ViewState::default();
    let list = view.plan.epoch;
    let ticket = begin(&mut view, 0);
    assert!(view.finish_build(ticket, fit_scene(), None));
    let here = DesignPlacement::IDENTITY;
    let first = || BTreeMap::from([(1, Some(here)), (2, None)]);

    assert!(view.take_placements(list, first()));
    assert_eq!(view.known_placement(1), KnownPlacement::At(here));
    assert_eq!(view.known_placement(2), KnownPlacement::Unreadable);
    assert_eq!(view.known_placement(3), KnownPlacement::Reading);

    assert!(!view.take_placements(list, first()), "nothing new");

    assert!(view.take_placements(list, BTreeMap::from([(2, Some(here))])));
    assert_eq!(view.known_placement(2), KnownPlacement::At(here));

    view.results_replaced(0);
    assert!(view.kept_scenes.is_empty() && view.fit_result.is_none());
    assert_eq!(view.known_placement(1), KnownPlacement::Reading);
    assert_eq!(view.plan.epoch, list + 1);

    assert!(!view.take_placements(list, BTreeMap::from([(7, Some(here))])));
    assert_eq!(view.known_placement(7), KnownPlacement::Reading);
}

/// After a failed build every design of the layout counts as unreadable, unless it is known.
#[test]
fn a_scene_that_cannot_be_built_leaves_no_row_waiting() {
    let layout = sample_layout();
    let mut view = ViewState::default();
    let here = DesignPlacement::IDENTITY;
    view.take_placements(view.plan.epoch, BTreeMap::from([(1, Some(here))]));
    assert!(view.give_up_placements(&layout));
    assert_eq!(view.known_placement(1), KnownPlacement::At(here));
    assert_eq!(view.known_placement(2), KnownPlacement::Unreadable);
    assert!(!view.give_up_placements(&layout));

    let empty = RoughLayout {
        stones: Vec::new(),
        ..sample_layout()
    };
    assert!(!ViewState::default().give_up_placements(&empty));
}

#[test]
fn a_result_is_built_once_then_kept_and_reselected_without_a_build() {
    let mut view = ViewState::default();
    assert_eq!(chosen(&mut view, 0), SelectStep::Build);
    let ticket = begin(&mut view, 0);
    assert!(view.building && view.fit_result == Some(0));
    assert_eq!(chosen(&mut view, 0), SelectStep::Idle, "already being built");

    let scene = fit_scene();
    assert!(view.finish_build(ticket, Arc::clone(&scene), None));
    assert!(!view.building);
    assert_eq!(chosen(&mut view, 0), SelectStep::Redraw);

    // Another result, then back to the first: its scene is still there.
    let second = begin(&mut view, 1);
    assert!(view.finish_build(second, fit_scene(), None));
    let late = begin(&mut view, 1);
    assert_eq!(chosen(&mut view, 0), SelectStep::ShowKept);
    assert!(
        !view.finish_build(late, fit_scene(), None),
        "the build under way is retired"
    );
    assert!(Arc::ptr_eq(view.scene.as_ref().expect("a scene"), &scene));
    assert_eq!(view.fit_result, Some(0));
    assert!(!view.building);
}

#[test]
fn showing_the_model_retires_the_build_under_way() {
    let mut view = ViewState::default();
    let ticket = begin(&mut view, 2);
    let model = fit_scene();
    view.model_scene = Some(ModelPicture {
        model: plain_block(),
        scene: Arc::clone(&model),
    });
    let shown = view.show_model().expect("the model scene");
    assert!(Arc::ptr_eq(&shown, &model));
    assert!(!view.building && view.fit_result.is_none());
    assert!(
        !view.finish_build(ticket, fit_scene(), None),
        "the late scene is dropped"
    );
    assert!(view.scene.is_none());
}

#[test]
fn a_failed_build_can_be_tried_again_and_its_late_answer_is_dropped() {
    let mut view = ViewState::default();
    let ticket = begin(&mut view, 3);
    view.fail_build();
    assert!(!view.building && view.fit_result.is_none());
    assert!(!view.finish_build(ticket, fit_scene(), None));
    assert_eq!(chosen(&mut view, 3), SelectStep::Build);
}

#[test]
fn new_results_forget_the_scenes_built_for_the_old_ones() {
    let mut view = ViewState::default();
    let ticket = begin(&mut view, 0);
    assert!(view.finish_build(ticket, fit_scene(), None));
    let epoch = view.plan.epoch;
    view.results_replaced(0);
    assert!(view.kept_scenes.is_empty() && view.fit_result.is_none());
    assert_eq!(view.plan.epoch, epoch + 1);
    assert_eq!(chosen(&mut view, 0), SelectStep::Build);
}

#[test]
fn the_stones_of_the_scene_on_screen_cannot_be_picked_while_another_is_built() {
    let mut view = ViewState::default();
    assert!(view.fit_pickable());
    begin(&mut view, 1);
    assert!(!view.fit_pickable());
    let ticket = view.build_ticket;
    view.finish_build(ticket, fit_scene(), None);
    assert!(view.fit_pickable());
}

#[test]
fn a_drag_the_wheel_or_a_resize_make_the_view_interactive() {
    assert!(!ViewState::default().interactive());
    for cause in 0..3 {
        let mut view = ViewState::default();
        match cause {
            0 => view.motion.dragging = true,
            1 => view.motion.wheeling = true,
            _ => view.motion.resizing = true,
        }
        assert!(view.interactive(), "cause {cause}");
    }
}
