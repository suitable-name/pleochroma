//! The builds of a turn by hand: which scenes are taken, kept and told.

use super::*;
use crate::gui::rough_plan::view::scene::SceneKind;

fn fit_scene() -> Arc<Scene> {
    Arc::new(Scene::new(SceneKind::Fit(Box::default())))
}

/// Builds layout `result` and takes its scene.
fn built(view: &mut ViewState, result: usize) -> Arc<Scene> {
    let ticket = begin(view, result);
    let scene = fit_scene();
    assert!(view.finish_build(ticket, Arc::clone(&scene), None));
    scene
}

/// Starts the build of `result` with its own picture.
fn begin(view: &mut ViewState, result: usize) -> u64 {
    view.begin_build(result, Picture::marked(result))
}

/// Starts a turn build of `result` with its own picture.
fn turn(view: &mut ViewState, result: usize) -> u64 {
    view.begin_turn_build(result, Picture::marked(result))
}

/// Whether the scene on screen is `scene`.
fn shows(view: &ViewState, scene: &Arc<Scene>) -> bool {
    view.scene
        .as_ref()
        .is_some_and(|held| Arc::ptr_eq(held, scene))
}

#[test]
fn a_turn_shows_every_scene_that_is_newer_than_the_one_on_screen() {
    let mut view = ViewState::default();
    built(&mut view, 0);
    let a = turn(&mut view, 0);
    let b = turn(&mut view, 0);
    let c = turn(&mut view, 0);
    let (s1, s2, s3, s4) = (fit_scene(), fit_scene(), fit_scene(), fit_scene());
    assert!(view.finish_build(a, Arc::clone(&s1), None));
    assert!(shows(&view, &s1) && view.building && !view.busy());
    assert!(view.finish_build(c, Arc::clone(&s3), None));
    assert!(shows(&view, &s3) && !view.building);
    assert_eq!(view.build_kind, BuildKind::Layout);
    assert!(!view.finish_build(b, s2, None));
    assert!(shows(&view, &s3));
    assert!(!view.finish_build(c, s4, None));
    assert!(shows(&view, &s3));
}

/// Something that happens after a turn was asked for, and whether a build still runs then.
struct LaterEvent {
    what: &'static str,
    change: fn(&mut ViewState),
    building: bool,
}

#[test]
fn a_scene_of_an_earlier_layout_is_never_taken() {
    let rows = [
        LaterEvent {
            what: "a new build",
            change: |view| {
                begin(view, 2);
            },
            building: true,
        },
        LaterEvent {
            what: "the rough",
            change: |view| {
                view.show_model();
            },
            building: false,
        },
        LaterEvent {
            what: "a kept scene",
            change: |view| assert_eq!(view.select(0, &Picture::marked(0)), SelectStep::ShowKept),
            building: false,
        },
        LaterEvent {
            what: "a new list",
            change: |view| view.results_replaced(0),
            building: false,
        },
        LaterEvent {
            what: "a failure",
            change: ViewState::fail_build,
            building: false,
        },
        LaterEvent {
            what: "a turn of another layout",
            change: |view| {
                turn(view, 0);
            },
            building: true,
        },
    ];
    for LaterEvent {
        what,
        change,
        building,
    } in rows
    {
        let mut view = ViewState::default();
        built(&mut view, 0);
        built(&mut view, 1);
        let late = turn(&mut view, 1);
        change(&mut view);
        assert!(!view.finish_build(late, fit_scene(), None), "{what}");
        assert_eq!(view.building, building, "{what}");
    }
}

#[test]
fn a_turn_build_starts_anew_after_a_build_that_is_no_turn() {
    let mut view = ViewState::default();
    let x = begin(&mut view, 0);
    turn(&mut view, 0);
    assert!(!view.finish_build(x, fit_scene(), None));
    assert!(!view.busy());

    let mut view = ViewState::default();
    built(&mut view, 0);
    let y = turn(&mut view, 0);
    turn(&mut view, 0);
    assert!(view.finish_build(y, fit_scene(), None));
}

#[test]
fn the_rebuilds_of_a_turn_are_not_kept_and_not_told() {
    let mut view = ViewState::default();
    let ticket = begin(&mut view, 0);
    assert!(view.busy());
    assert!(view.finish_build(ticket, fit_scene(), None));
    let a = turn(&mut view, 0);
    turn(&mut view, 0);
    let c = turn(&mut view, 0);
    assert!(view.finish_build(a, fit_scene(), None));
    let last = fit_scene();
    assert!(view.finish_build(c, Arc::clone(&last), None));
    assert!(!view.busy());
    assert_eq!(view.kept_scenes.len(), 1);
    assert_eq!(view.kept_scenes[0].result, 0);
    assert!(Arc::ptr_eq(&view.kept_scenes[0].scene, &last));

    begin(&mut view, 0);
    turn(&mut view, 0);
    assert!(!view.busy());
}

#[test]
fn the_newest_turn_build_that_fails_ends_the_wait() {
    let mut view = ViewState::default();
    built(&mut view, 0);
    let y = turn(&mut view, 0);
    let z = turn(&mut view, 0);
    assert!(!view.fail_build_of(y));
    assert!(view.building);
    assert!(view.fail_build_of(z));
    assert!(!view.building && view.fit_result.is_none());
    let w = turn(&mut view, 0);
    assert!(!view.finish_build(z, fit_scene(), None));
    assert!(view.finish_build(w, fit_scene(), None));
}
