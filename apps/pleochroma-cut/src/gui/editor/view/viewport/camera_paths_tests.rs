//! Both Edit-tab paths that draw the Solid view (the camera
//! redraw of a landed solve and the replan submission) draw a posed stone with the camera
//! turned by the inverse pose, not with the world camera.
//!
//! Each test drives the real code of its path: the redraw hands its request to a real
//! [`SolidPreviewState`] whose sink records the camera the frame was drawn at, and the replan
//! reads its inputs through the function the submission itself calls.

use super::replan::replan_render_inputs;
use crate::{
    bridge::render_thread::{PlanesOwner, RenderContext},
    gui::{
        editor::auto_solve,
        render::pose_camera::{inverse_pose_camera, world_camera},
        solid_preview::preview_state::{CameraPose, PreviewFrame, PreviewSink, SolidPreviewState},
    },
};
use glam::Vec3;
use pleochroma::render_setup::StonePose;
use pleochroma_solid::preview::{StoneGeometryBuf, test_pins::pin_design};
use std::{
    sync::{Arc, Mutex, PoisonError, mpsc},
    time::Duration,
};

/// A sink that reports the camera each frame was drawn at.
struct CameraSink(Mutex<mpsc::Sender<Option<CameraPose>>>);

impl PreviewSink for CameraSink {
    fn apply(&self, frame: PreviewFrame) {
        let camera = frame.geometry.as_ref().map(|geometry| geometry.camera);
        // A closed receiver means the test is over.
        let _closed = self
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .send(camera);
    }
}

/// A render context with a turned stone and a camera away from the origin of every axis, so the
/// inverse-pose camera differs from the world camera.
fn posed_context() -> RenderContext {
    RenderContext {
        yaw: 0.6,
        pitch: 0.35,
        camera_roll: 0.0,
        distance: 2.4,
        camera_pan: [0.2, -0.15],
        stone_pose: StonePose {
            tilt_deg: 30.0,
            turn_deg: 200.0,
            spin_deg: 65.0,
        },
        width: 16,
        height: 16,
        ..RenderContext::default()
    }
}

/// The camera a posed stone is drawn with, written out from the pieces rather than through
/// `solid_camera`: the world camera with the framing shift in its pan, turned by the inverse of
/// the clamped pose.
fn turned_camera(ctx: &RenderContext) -> CameraPose {
    inverse_pose_camera(
        ctx.effective_stone_pose(),
        CameraPose {
            pan: ctx.view_pan(),
            ..world_camera(ctx)
        },
    )
}

fn box_stone() -> StoneGeometryBuf {
    StoneGeometryBuf::from_halfspaces(&[
        (Vec3::X, 1.0),
        (Vec3::NEG_X, 1.0),
        (Vec3::Y, 0.6),
        (Vec3::NEG_Y, 0.6),
        (Vec3::Z, 1.0),
        (Vec3::NEG_Z, 1.0),
    ])
}

/// The redraw of a landed solve of a posed stone is drawn with the world camera turned by the
/// inverse pose.
///
/// Fails when the redraw passes the world camera (the Solid layer then lies beside the traced
/// picture of a posed stone), or any camera but the turned one.
#[test]
fn the_edit_tab_camera_redraw_draws_a_posed_stone_with_the_turned_camera() {
    let (sender, receiver) = mpsc::channel();
    let state = SolidPreviewState::new(Arc::new(CameraSink(Mutex::new(sender))));
    let ctx = RenderContext {
        active_planes: Arc::new(box_stone().planes),
        planes_owner: PlanesOwner::Editor { generation: 1 },
        ..posed_context()
    };
    assert_ne!(
        turned_camera(&ctx),
        world_camera(&ctx),
        "the pose turns the camera"
    );
    state.request_redraw(auto_solve::landed_redraw(&ctx, &pin_design(), (16, 16), 0));
    let drawn = receiver
        .recv_timeout(Duration::from_secs(5))
        .expect("the redraw reaches the sink")
        .expect("a closed stone has geometry");
    assert_eq!(drawn, turned_camera(&ctx));
}

/// The replan submission of a posed stone reads the turned camera, the context's size and the
/// design's refractive index.
///
/// Fails when the replan inputs carry the world camera.
#[test]
fn the_edit_tab_replan_is_drawn_with_the_turned_camera() {
    let ctx = posed_context();
    let expected = turned_camera(&ctx);
    assert_ne!(expected, world_camera(&ctx), "the pose turns the camera");
    let design = pin_design();
    let render_ctx = Arc::new(Mutex::new(ctx));
    let (camera, size, n_d, takes_picture, _) = replan_render_inputs(&render_ctx, &design);
    assert_eq!(camera, expected);
    assert_eq!(size, (16, 16));
    assert!(takes_picture);
    assert!((n_d - design.effective_refractive_index()).abs() < 1e-12);
}
