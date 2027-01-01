//! Tests of the planner's 3D view core: drawing on the calling thread, picking with the
//! reset camera, the half-size drag rule, the camera steps and the click rules.

use super::{
    camera::{
        ClickAction, ClickAdds, ClickContext, DOUBLE_CLICK_INTERVAL_MS, Picked, ToolClick,
        ViewKey, ViewMode, aspect_of, click_action, double_click_resets, drag_scale, key_pose,
        preset_pose,
    },
    picking::{BoxTarget, PICK_RADIUS_PX, pick_box},
    renderer::{BACKGROUND, RenderOptions, RenderRequest, ViewRenderer, camera_for, reset_pose},
    scene::{ModelScene, SCENE_RADIUS, Scene, SceneKind},
};
use crate::rough_planner::cut_faces::corner_names;
use pleochroma_cut_core::rough_plan::{RoughBase, RoughModel, readout::centred_mesh};
use pleochroma_solid::{
    preview::{
        CameraPose,
        camera::{FreeBand, OrbitDrag, StandardView, standard_view, zoom_step},
    },
    raster::project_point,
};
use std::sync::Arc;

/// A rough block `side` millimetres on every edge.
fn block(side: f64) -> RoughModel {
    RoughModel::new(
        RoughBase::Block {
            x_mm: side,
            y_mm: side,
            z_mm: side,
        },
        Vec::new(),
    )
}

#[test]
fn a_block_draws_into_rgba_on_the_calling_thread() {
    let model = block(20.0);
    let centred = centred_mesh(&model).expect("a valid block");
    let scene = Arc::new(Scene::new(SceneKind::Model(Box::new(ModelScene::new(
        &centred, &model,
    )))));
    let request = RenderRequest {
        generation: 1,
        scene,
        pose: reset_pose(160.0 / 120.0),
        size: (160, 120),
        area: (160.0, 120.0),
        options: RenderOptions::default(),
    };
    let frame = ViewRenderer::default().render(&request);
    assert_eq!(frame.rgba.len(), 160 * 120 * 4);
    assert_eq!((frame.width, frame.height), (160, 120));
    let corner = 0;
    assert_eq!(
        &frame.rgba[corner..corner + 3],
        &BACKGROUND[..3],
        "the corner is the background"
    );
    let centre = ((60 * 160) + 80) * 4;
    assert_ne!(
        &frame.rgba[centre..centre + 3],
        &BACKGROUND[..3],
        "the block is drawn in the middle of the frame"
    );
}

#[test]
fn picking_a_block_corner_names_the_corner() {
    let model = block(20.0);
    let centred = centred_mesh(&model).expect("a valid block");
    let scene = ModelScene::new(&centred, &model);
    let view = (160_u32, 120_u32);
    let camera = camera_for(reset_pose(160.0 / 120.0)).expect("the reset pose makes a camera");
    // The corner nearest the camera is in view; the pointer over its pixel picks it.
    let point_of = |index: usize| BoxTarget::Corner(index).points(scene.half_extents)[0];
    let corner = (0..8)
        .min_by(|&a, &b| {
            camera
                .origin
                .distance(point_of(a))
                .total_cmp(&camera.origin.distance(point_of(b)))
        })
        .expect("eight corners");
    let at = project_point(&camera, point_of(corner), view.0, view.1)
        .expect("the nearest corner is in front of the camera");
    let picked = pick_box(
        &camera,
        view,
        scene.half_extents,
        &scene.cut_planes,
        (at.0, at.1),
        PICK_RADIUS_PX,
    )
    .expect("the corner under the pointer is picked");
    assert_eq!(picked, BoxTarget::Corner(corner));
    assert_eq!(
        picked.hint(),
        format!("Click to cut corner {}", corner_names()[corner])
    );
}

#[test]
fn the_picture_halves_while_dragging() {
    assert_eq!(drag_scale(true), 0.5);
    assert_eq!(drag_scale(false), 1.0);
}

#[test]
fn the_arrow_keys_orbit_twenty_pixels_and_plus_minus_zoom_sixty() {
    let start = reset_pose(1.5);
    let turned = |dx: f32, dy: f32| OrbitDrag::begin(start).step(start, dx, dy);
    assert_eq!(key_pose(start, ViewKey::Left, 1.5), turned(-20.0, 0.0));
    assert_eq!(key_pose(start, ViewKey::Right, 1.5), turned(20.0, 0.0));
    assert_eq!(key_pose(start, ViewKey::Up, 1.5), turned(0.0, -20.0));
    assert_eq!(key_pose(start, ViewKey::Down, 1.5), turned(0.0, 20.0));
    assert_ne!(key_pose(start, ViewKey::Right, 1.5), start);
    let zoom = |delta: f32| CameraPose {
        distance: zoom_step(start.distance, delta, SCENE_RADIUS, FreeBand::FULL),
        ..start
    };
    let closer = key_pose(start, ViewKey::ZoomIn, 1.5);
    let farther = key_pose(start, ViewKey::ZoomOut, 1.5);
    assert_eq!(closer, zoom(60.0));
    assert_eq!(farther, zoom(-60.0));
    assert!(closer.distance < start.distance && farther.distance > start.distance);
    assert_eq!(key_pose(start, ViewKey::Home, 0.75), reset_pose(0.75));
}

#[test]
fn the_view_buttons_give_the_front_top_side_and_reset_poses() {
    let start = CameraPose {
        yaw: 1.0,
        pitch: 0.3,
        distance: 5.0,
        roll: 0.2,
        pan: [0.1, 0.2],
    };
    let standard =
        |view: StandardView| standard_view(view, start, SCENE_RADIUS, FreeBand::FULL).pose;
    assert_eq!(preset_pose(0, start, 1.5), standard(StandardView::Front));
    assert_eq!(preset_pose(1, start, 1.5), standard(StandardView::Top));
    assert_eq!(preset_pose(2, start, 1.5), standard(StandardView::Right));
    assert_eq!(preset_pose(0, start, 1.5).distance, start.distance);
    assert_eq!(preset_pose(3, start, 0.75), reset_pose(0.75));
    // The reset pose frames the image's aspect: a tall image backs off.
    assert!(preset_pose(3, start, 0.5).distance > preset_pose(3, start, 1.5).distance);
    assert_eq!(aspect_of((8.0, 4.0)), 2.0);
    assert_eq!(aspect_of((10.0, 0.0)), 1.5);
}

#[test]
fn a_double_click_resets_only_on_empty_space() {
    assert!(double_click_resets(Picked::Nothing));
    for picked in [
        Picked::Box(BoxTarget::Edge(0)),
        Picked::Box(BoxTarget::Corner(1)),
        Picked::Facet(4),
        Picked::Cut(2),
        Picked::Stone(0),
        Picked::Surface,
    ] {
        assert!(!double_click_resets(picked), "{picked:?}");
    }
    // A face without an action is not empty space, and a click on it does nothing.
    let running = ClickContext {
        editable: false,
        ..context(Picked::Surface)
    };
    let outlined = ClickContext {
        mode: ViewMode::Result,
        group_selected: true,
        ..context(Picked::Surface)
    };
    for clicked in [context(Picked::Surface), running, outlined] {
        assert_eq!(click_action(&clicked), ClickAction::Nothing, "{clicked:?}");
    }
    assert_eq!(Picked::picked_facet(Some(2)), Picked::Cut(2));
    assert_eq!(Picked::picked_facet(None), Picked::Surface);
}

#[test]
fn the_second_click_of_a_tools_gesture_belongs_to_the_tool() {
    let mut last = ToolClick::default();
    assert!(!last.is_continued_by((100.0, 100.0), 1000.0), "nothing noted");
    last.note((100.0, 100.0), 1000.0);
    for (at, now_ms, continued) in [
        ((100.0, 100.0), 1000.0, true),
        ((103.0, 100.0), 1200.0, true),
        ((100.0, 100.0), 1499.0, true),
        // The interval itself is over.
        ((100.0, 100.0), 1500.0, false),
        ((109.9, 100.0), 1200.0, true),
        // The distance itself is too far.
        ((110.0, 100.0), 1200.0, false),
        ((120.0, 100.0), 1200.0, false),
        // A clock that went back counts as no time.
        ((100.0, 100.0), 900.0, true),
    ] {
        assert_eq!(
            last.is_continued_by(at, now_ms),
            continued,
            "{at:?} at {now_ms} ms"
        );
    }
}

fn context(picked: Picked) -> ClickContext {
    ClickContext {
        picked,
        editable: true,
        building: false,
        mode: ViewMode::Model,
        group_selected: false,
    }
}

#[test]
fn a_click_on_the_box_asks_for_its_cut_unless_the_planner_runs() {
    let edge = BoxTarget::Edge(3);
    assert_eq!(
        click_action(&context(Picked::Box(edge))),
        ClickAction::AddBoxCut(edge)
    );
    assert_eq!(
        click_action(&context(Picked::Facet(4))),
        ClickAction::AddFaceCut(4)
    );
    for picked in [Picked::Box(edge), Picked::Facet(4)] {
        let running = ClickContext {
            editable: false,
            ..context(picked)
        };
        assert_eq!(click_action(&running), ClickAction::Nothing, "{picked:?}");
    }
}

#[test]
fn selecting_clicks_work_while_a_plan_runs() {
    let busy = ClickContext {
        editable: false,
        ..context(Picked::Cut(2))
    };
    assert_eq!(click_action(&busy), ClickAction::SelectCut(2));
    let busy_stone = ClickContext {
        picked: Picked::Stone(7),
        ..busy
    };
    assert_eq!(click_action(&busy_stone), ClickAction::SelectStone(7));
}

#[test]
fn nothing_is_clicked_while_a_result_is_being_built() {
    for picked in [
        Picked::Box(BoxTarget::Corner(1)),
        Picked::Facet(2),
        Picked::Cut(0),
        Picked::Stone(3),
        Picked::Nothing,
    ] {
        let building = ClickContext {
            building: true,
            mode: ViewMode::Result,
            group_selected: true,
            ..context(picked)
        };
        assert_eq!(click_action(&building), ClickAction::Nothing, "{picked:?}");
    }
}

#[test]
fn a_click_on_nothing_clears_the_outline_only_in_a_result_with_one() {
    let mut nothing = context(Picked::Nothing);
    assert_eq!(click_action(&nothing), ClickAction::Nothing);
    nothing.mode = ViewMode::Result;
    assert_eq!(click_action(&nothing), ClickAction::Nothing);
    nothing.group_selected = true;
    assert_eq!(click_action(&nothing), ClickAction::ClearGroup);
    nothing.mode = ViewMode::Model;
    assert_eq!(click_action(&nothing), ClickAction::Nothing);
}

/// Two click positions `apart` pixels from each other on a horizontal line.
fn spot(apart: f32) -> (f32, f32) {
    (100.0 + apart, 50.0)
}

#[test]
fn a_click_followed_by_a_double_click_inside_the_interval_adds_its_cut_once() {
    let mut adds = ClickAdds::<u32>::default();
    let start = 0.0;
    // The window toolkit reports click, click, double-click for a double-click.
    assert_eq!(adds.settle(spot(0.0), start, 7), None);
    adds.click(1, spot(0.0), start, 7);
    let second = start + 120.0;
    assert_eq!(
        adds.settle(spot(2.0), second, 7),
        None,
        "the second half of the gesture adds nothing by itself"
    );
    adds.click(1, spot(2.0), second, 7);
    // The double-click takes the waiting click and adds it at once.
    assert_eq!(adds.due(7, true), Some(1));
    assert!(!adds.is_pending());
    assert_eq!(adds.due(7, true), None, "the timer finds nothing to add");
}

#[test]
fn a_click_left_alone_past_the_interval_adds_one_cut() {
    let mut adds = ClickAdds::<u32>::default();
    adds.click(5, spot(0.0), 0.0, 3);
    assert!(adds.is_pending());
    assert_eq!(adds.due(3, true), Some(5));
    assert_eq!(adds.due(3, true), None, "it is added once");
}

#[test]
fn two_clicks_600_ms_apart_on_different_targets_add_two_cuts() {
    let mut adds = ClickAdds::<u32>::default();
    adds.click(1, spot(0.0), 0.0, 0);
    // The first click's timer fires in between and the cut raises the revision.
    assert_eq!(adds.due(0, true), Some(1));
    let later = 600.0;
    assert_eq!(adds.settle(spot(200.0), later, 1), None);
    adds.click(2, spot(200.0), later, 1);
    assert_eq!(adds.due(1, true), Some(2));
}

#[test]
fn a_second_click_elsewhere_settles_the_first_at_once() {
    let mut adds = ClickAdds::<u32>::default();
    adds.click(1, spot(0.0), 0.0, 4);
    // 50 ms later but 200 px away: not a double-click, so the first cut is due now.
    let soon = 50.0;
    assert_eq!(adds.settle(spot(200.0), soon, 4), Some(1));
    adds.click(2, spot(200.0), soon, 5);
    assert_eq!(adds.due(5, true), Some(2));
    // Past the interval on the same spot is a new gesture as well.
    adds.click(3, spot(0.0), 0.0, 5);
    let late = DOUBLE_CLICK_INTERVAL_MS + 1.0;
    assert_eq!(adds.settle(spot(0.0), late, 5), Some(3));
}

#[test]
fn a_click_is_dropped_when_the_model_changed_or_editing_stopped() {
    let mut adds = ClickAdds::<u32>::default();
    adds.click(1, spot(0.0), 0.0, 2);
    assert_eq!(adds.due(3, true), None, "the model changed in between");
    adds.click(1, spot(0.0), 0.0, 2);
    assert_eq!(adds.due(2, false), None, "a plan started running");
    assert!(!adds.is_pending());
    adds.click(1, spot(0.0), 0.0, 2);
    assert_eq!(
        adds.settle(spot(300.0), 0.0, 9),
        None,
        "a settled click of an older model is not added"
    );
}
