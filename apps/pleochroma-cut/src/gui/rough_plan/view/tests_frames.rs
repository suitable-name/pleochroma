//! Tests of the frame hand-over: the picture on screen, its pick buffer and its camera change
//! together, and a worker's failure only reaches its own request.

use super::{
    ViewState,
    interaction::{Picked, pick_at},
    pictures::Picture,
    picking::BoxTarget,
    scene::{ModelScene, Scene, SceneKind},
    state::{ModelPicture, ModelStep},
    test_planner::frame_of,
};
use pleochroma::geometry::stone_metrics::SolidMesh;
use pleochroma_cut_core::rough_plan::{RoughBase, RoughModel};
use pleochroma_editor::rough_planner::view::renderer::camera_for;
use pleochroma_solid::{preview::CameraPose, raster::project_point};
use std::sync::Arc;

const VIEW: (f32, f32) = (800.0, 600.0);

fn pose(yaw: f32) -> CameraPose {
    CameraPose {
        roll: 0.0,
        pan: [0.0, 0.0],
        yaw,
        pitch: 0.45,
        distance: 3.0,
    }
}

pub(super) fn model_scene() -> Arc<Scene> {
    Arc::new(Scene::new(SceneKind::Model(Box::new(ModelScene {
        mesh: SolidMesh::default(),
        inclusions: SolidMesh::default(),
        base_facets: 6,
        cut_count: 0,
        half_extents: [0.6, 0.5, 0.4],
        block: true,
        cut_planes: Vec::new(),
    }))))
}

/// A block rough of width `x_mm`.
fn block(x_mm: f64) -> RoughModel {
    RoughModel::new(
        RoughBase::Block {
            x_mm,
            y_mm: 8.0,
            z_mm: 6.0,
        },
        Vec::new(),
    )
}

/// A view whose kept model scene is that of `model`.
fn view_with_model(model: RoughModel) -> ViewState {
    ViewState {
        model_scene: Some(ModelPicture {
            model,
            scene: model_scene(),
        }),
        ..ViewState::default()
    }
}

#[test]
fn a_scene_is_reused_only_for_the_model_it_was_built_for() {
    let (a, b) = (block(10.0), block(11.0));
    let mut view = ViewState::default();
    let first = view.begin_model_build(&a).expect("a build");
    assert!(view.finish_model_build(first, model_scene()));
    let ticket = view.begin_model_build(&b).expect("a build");
    assert!(view.model_scene_of(&a).is_some());
    assert!(view.model_scene_of(&b).is_none());
    assert!(view.fail_model_build(ticket));
    assert!(view.model_scene_of(&a).is_none() && view.model_scene_of(&b).is_none());
    let again = view.begin_model_build(&b).expect("a build");
    assert!(again > ticket);
}

#[test]
fn a_refresh_during_a_build_does_not_start_it_twice() {
    let (b, c) = (block(11.0), block(12.0));
    let mut view = ViewState::default();
    let first = view.begin_model_build(&b).expect("a build");
    assert_eq!(view.begin_model_build(&b), None);
    let second = view.begin_model_build(&c).expect("a build");
    assert!(!view.finish_model_build(first, model_scene()));
    assert!(view.finish_model_build(second, model_scene()));
    assert!(view.model_scene_of(&c).is_some() && !view.model_building());
    view.drop_model_scene();
    assert!(view.model_scene_of(&b).is_none() && view.model_scene_of(&c).is_none());
}

#[test]
fn the_view_shows_builds_or_leaves_the_rough_alone() {
    let (a, b) = (block(10.0), block(11.0));
    let view = view_with_model(a.clone());
    let rows = [
        (&a, true, false, ModelStep::ShowKept),
        (&a, true, true, ModelStep::Stay),
        (&a, false, false, ModelStep::Build),
        (&b, true, false, ModelStep::Build),
        (&b, true, true, ModelStep::Build),
        (&b, false, false, ModelStep::Build),
    ];
    for (row, (model, has_mesh, selected, step)) in rows.into_iter().enumerate() {
        assert_eq!(view.model_step(model, has_mesh, selected), step, "row {row}");
    }
}

/// The rough is undone to the kept model while the build of the edited one runs: its answer
/// must not replace the scene.
#[test]
fn a_build_of_another_model_is_retired_when_the_kept_one_is_the_rough_again() {
    let (a, b) = (block(10.0), block(11.0));
    let mut view = view_with_model(a.clone());
    let ticket = view.begin_model_build(&b).expect("a build");
    view.retire_other_model_build(&b);
    assert!(view.model_building(), "the build of this model goes on");
    view.retire_other_model_build(&a);
    assert!(!view.model_building());
    assert!(!view.finish_model_build(ticket, model_scene()));
    assert!(view.model_scene_of(&a).is_some());
}

/// The frame on screen is replaced as a whole and only by a newer one.
#[test]
fn an_older_frame_never_replaces_the_pick_and_camera_of_the_picture_on_screen() {
    let scene = model_scene();
    let mut view = ViewState::default();
    assert!(view.accept_frame(5, frame_of(&scene, pose(0.3), VIEW, 4)));
    assert!(
        !view.accept_frame(4, frame_of(&scene, pose(0.9), VIEW, 4)),
        "older"
    );
    assert!(
        !view.accept_frame(5, frame_of(&scene, pose(0.9), VIEW, 4)),
        "the same"
    );
    assert_eq!(view.display_pose(), pose(0.3));
    assert_eq!(view.applied, 5);
    assert!(view.accept_frame(6, frame_of(&scene, pose(0.9), VIEW, 4)));
    assert_eq!(view.display_pose(), pose(0.9));
}

/// Before any frame the newest camera stands in; after one, the
/// camera of the picture, however far the pointer-driven camera has moved on.
#[test]
fn the_pointer_points_at_the_camera_of_the_picture_not_the_newest_camera() {
    let scene = model_scene();
    let shown = pose(0.3);
    let mut view = ViewState {
        view_size: VIEW,
        pose: shown,
        scene: Some(Arc::clone(&scene)),
        ..ViewState::default()
    };
    assert_eq!(view.display_pose(), shown);
    assert!(view.accept_frame(1, frame_of(&scene, shown, VIEW, 4)));
    // The camera moved on; its frame is still being drawn.
    view.pose = pose(1.4);
    let camera = camera_for(shown).expect("a camera");
    let ends = BoxTarget::Edge(0).points([0.6, 0.5, 0.4]);
    let a = project_point(&camera, ends[0], 800, 600).expect("in front");
    let b = project_point(&camera, ends[1], 800, 600).expect("in front");
    let cursor = (a.0.midpoint(b.0), a.1.midpoint(b.1) + 4.0);
    assert_eq!(
        pick_at(&view, cursor, false),
        Picked::Box(BoxTarget::Edge(0)),
        "the edge of the picture on screen is picked"
    );
}

/// A pick buffer belongs to the area its frame was drawn for; after the
/// area changed (and before the next frame) nothing is under the pointer.
#[test]
fn a_pick_buffer_is_not_read_after_the_image_area_changed() {
    let scene = model_scene();
    let mut view = ViewState {
        view_size: VIEW,
        scene: Some(Arc::clone(&scene)),
        ..ViewState::default()
    };
    assert!(view.accept_frame(1, frame_of(&scene, pose(0.3), VIEW, 4)));
    assert_eq!(pick_at(&view, (400.0, 300.0), true), Picked::Facet(3));
    view.view_size = (600.0, 600.0);
    assert_eq!(pick_at(&view, (300.0, 300.0), true), Picked::Nothing);
    // A frame of another scene has nothing under the pointer either.
    view.view_size = VIEW;
    view.scene = Some(model_scene());
    assert_eq!(pick_at(&view, (400.0, 300.0), true), Picked::Nothing);
}

/// A failure of an older build changes nothing.
#[test]
fn a_failed_older_build_does_not_fail_the_newer_one() {
    let mut view = ViewState::default();
    let old = view.begin_build(0, Picture::marked(0));
    let new = view.begin_build(1, Picture::marked(1));
    assert!(!view.fail_build_of(old));
    assert!(
        view.building && view.fit_result == Some(1),
        "the newer build waits on"
    );
    assert!(view.fail_build_of(new));
    assert!(!view.building && view.fit_result.is_none());
}

/// The model scene is built off the event loop; only the newest build
/// is taken, the previous scene stays until then, and a failure of an older build is ignored.
#[test]
fn only_the_newest_model_scene_build_is_taken_and_the_old_scene_stays_meanwhile() {
    let (a, b, c) = (block(10.0), block(11.0), block(12.0));
    let mut view = view_with_model(a.clone());
    let before = view.model_scene_of(&a).expect("scene");
    let old = view.begin_model_build(&b).expect("a build");
    let new = view.begin_model_build(&c).expect("a build");
    assert!(view.model_building());
    assert!(Arc::ptr_eq(
        &view.model_scene_of(&a).expect("scene"),
        &before
    ));
    assert!(
        !view.finish_model_build(old, model_scene()),
        "older answer dropped"
    );
    assert!(!view.fail_model_build(old), "older failure ignored");
    assert!(view.model_building());
    let fresh = model_scene();
    assert!(view.finish_model_build(new, Arc::clone(&fresh)));
    assert!(!view.model_building());
    assert!(Arc::ptr_eq(
        &view.model_scene_of(&c).expect("scene"),
        &fresh
    ));
    let last = view.begin_model_build(&a).expect("a build");
    assert!(view.fail_model_build(last));
    assert!(view.model_scene_of(&c).is_none(), "no picture after a failure");
    view.begin_model_build(&a);
    view.drop_model_scene();
    assert!(view.model_scene.is_none() && !view.model_building());
}

/// A frame failure matters only while that frame is the newest asked.
#[test]
fn a_failed_older_frame_is_not_the_newest() {
    let view = ViewState {
        generation: 7,
        ..ViewState::default()
    };
    assert!(view.is_newest_frame(7));
    assert!(!view.is_newest_frame(6));
}
