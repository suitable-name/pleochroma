//! The kept scenes of the layouts: what they were drawn from and the lines they bring.

use super::*;
use crate::gui::rough_plan::view::scene::SceneKind;
use glam::DVec3;
use pleochroma_cut_core::rough_plan::RoughBase;

fn fit_scene() -> Arc<Scene> {
    Arc::new(Scene::new(SceneKind::Fit(Box::default())))
}

/// Starts the build of `result` with its own picture.
fn begin(view: &mut ViewState, result: usize) -> u64 {
    view.begin_build(result, Picture::marked(result))
}

fn lines(count: usize) -> Arc<StoneAxes> {
    Arc::new(StoneAxes {
        lines: vec![[DVec3::ZERO, DVec3::X]; count],
        base: RoughBase::Block {
            x_mm: 1.0,
            y_mm: 1.0,
            z_mm: 1.0,
        },
    })
}

fn line_count(view: &ViewState) -> Option<usize> {
    view.scene_axes.as_ref().map(|axes| axes.lines.len())
}

#[test]
fn at_most_four_built_scenes_are_kept_and_the_oldest_goes_first() {
    let mut view = ViewState::default();
    for result in 0..6 {
        let ticket = begin(&mut view, result);
        assert!(view.finish_build(ticket, fit_scene(), None));
    }
    let kept: Vec<usize> = view.kept_scenes.iter().map(|held| held.result).collect();
    assert_eq!(kept, vec![2, 3, 4, 5]);
    // Building a kept result again moves it to the newest place.
    let ticket = begin(&mut view, 2);
    assert!(view.finish_build(ticket, fit_scene(), None));
    let kept: Vec<usize> = view.kept_scenes.iter().map(|held| held.result).collect();
    assert_eq!(kept, vec![3, 4, 5, 2]);
}

#[test]
fn a_scene_of_another_picture_is_built_again() {
    let (p, q, r) = (Picture::marked(0), Picture::marked(7), Picture::marked(1));
    let mut view = ViewState::default();
    assert_eq!(view.select(0, &p), SelectStep::Build);
    let ticket = view.begin_build(0, p.clone());
    assert_eq!(view.select(0, &p), SelectStep::Idle);
    assert_eq!(view.select(0, &q), SelectStep::Build);
    assert!(view.finish_build(ticket, fit_scene(), None));
    assert_eq!(view.select(0, &p), SelectStep::Redraw);
    let ticket = view.begin_build(1, r);
    assert!(view.finish_build(ticket, fit_scene(), None));
    assert_eq!(view.select(0, &p), SelectStep::ShowKept);
    assert_eq!(view.select(0, &q), SelectStep::Build);
    let ticket = view.begin_turn_build(0, p.clone());
    assert!(view.finish_build(ticket, fit_scene(), None));
    assert_eq!(view.select(0, &p), SelectStep::Redraw);
}

#[test]
fn a_kept_scene_comes_back_with_its_own_lines() {
    let mut view = ViewState::default();
    let ticket = begin(&mut view, 0);
    assert!(view.finish_build(ticket, fit_scene(), Some(lines(1))));
    let ticket = begin(&mut view, 1);
    assert!(view.finish_build(ticket, fit_scene(), Some(lines(2))));
    assert_eq!(line_count(&view), Some(2));
    begin(&mut view, 2);
    assert_eq!(line_count(&view), Some(2), "the picture before stays");
    assert_eq!(view.select(0, &Picture::marked(0)), SelectStep::ShowKept);
    assert_eq!(line_count(&view), Some(1));
    view.put_on_screen(Some(fit_scene()), None);
    assert_eq!(line_count(&view), None);
    view.put_on_screen(None, None);
    assert!(view.scene.is_none() && view.scene_axes.is_none());
    let ticket = begin(&mut view, 3);
    assert!(view.finish_build(ticket, fit_scene(), None));
    assert_eq!(line_count(&view), None);
}
