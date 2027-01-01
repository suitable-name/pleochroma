use super::math::tests::stone;
use super::*;
use crate::{
    bridge::render_thread::Holds,
    gui::solid_preview::preview_state::NullSink,
    settings::{SettingsFile, model::AppSettings},
};
use crate::TypedDrafts;
use pleochroma_cut_ui_units::{Calls, on_ui_thread, pump};

/// Reset ends what is typed in the three pose boxes; writing one pose ends none of them.
#[test]
fn a_pose_reset_drops_the_typed_pose_angles() {
    on_ui_thread(|| {
        let folder = tempfile::tempdir().expect("a folder");
        let ui = MainWindow::new().expect("the window is built");
        let render_ctx = Arc::new(Mutex::new(RenderContext::default()));
        let store = Arc::new(SettingsPersister::spawn(
            folder.path().join("settings.toml"),
            SettingsFile::default(),
        ));
        let preview_state = SolidPreviewState::new(Arc::new(NullSink));
        let discarded = Calls::<String>::default();
        let sink = discarded.sink();
        ui.global::<TypedDrafts>()
            .on_discard(move |id| sink(id.to_string()));
        setup_reset(&ui, &render_ctx, &store, &preview_state);

        ui.global::<SettingsModel>().invoke_stone_pose_reset();
        assert_eq!(discarded.take(), ["stone-tilt", "stone-turn", "stone-spin"]);
        assert_eq!(RenderContext::lock(&render_ctx).stone_pose, StonePose::IDENTITY);

        push_stone_pose_to_controls(&ui, StonePose::IDENTITY, false);
        assert_eq!(discarded.take(), [] as [String; 0]);
    });
}

#[test]
fn resetting_the_tab_stands_the_stone_as_designed_in_context_and_settings() {
    let posed = StonePose {
        tilt_deg: 75.0,
        turn_deg: 30.0,
        spin_deg: 10.0,
    };
    let mut ctx = RenderContext {
        stone_pose: posed,
        ..RenderContext::default()
    };
    let mut settings = AppSettings {
        stone_pose: posed.to_array(),
        ..AppSettings::default()
    };
    stand_as_designed(&mut ctx);
    settings.reset_lighting_tab();
    assert!(ctx.stone_pose.is_identity());
    assert_eq!(settings.stone_pose, [0.0, 0.0, 0.0]);
}

/// A product shot goes to the render context and to the settings alike: the pose, the camera
/// and the pan the stone is placed by.
#[test]
fn a_product_shot_is_written_to_the_context_and_the_settings() {
    let shot = product_shot(&stone(), 0.6, 25.0, 1.0).expect("a stone with corners");
    let mut ctx = RenderContext::default();
    write_product_shot(&mut ctx, &shot);
    assert_eq!(ctx.stone_pose, shot.pose);
    assert_eq!(ctx.yaw.to_bits(), shot.yaw.to_bits());
    assert_eq!(ctx.pitch.to_bits(), shot.pitch.to_bits());
    assert_eq!(ctx.camera_roll.to_bits(), 0);
    assert_eq!(ctx.distance.to_bits(), shot.distance.to_bits());
    assert_eq!(ctx.camera_pan, shot.pan);
    assert!(ctx.dirty);

    let mut app = AppSettings::default();
    store_product_shot(&mut app, &shot);
    assert_eq!(app.stone_pose, shot.pose.to_array());
    assert_eq!(app.camera_yaw.to_bits(), shot.yaw.to_bits());
    assert_eq!(app.camera_pitch.to_bits(), shot.pitch.to_bits());
    assert_eq!(app.camera_distance.to_bits(), shot.distance.to_bits());
    assert_eq!(app.camera_pan, shot.pan);
}

/// A window with the pose sliders, the pose drag and the camera drag wired.
fn gestures() -> (MainWindow, Arc<Mutex<RenderContext>>, tempfile::TempDir) {
    let folder = tempfile::tempdir().expect("a folder");
    let ui = MainWindow::new().expect("the window is built");
    let ctx = Arc::new(Mutex::new(RenderContext::default()));
    let store = Arc::new(SettingsPersister::spawn(
        folder.path().join("settings.toml"),
        SettingsFile::default(),
    ));
    let preview = SolidPreviewState::new(Arc::new(NullSink));
    setup_pose_changed(&ui, &ctx, &store, &preview);
    setup_pose_drag(&ui, &ctx, &store, &preview);
    super::super::camera_lighting::setup_camera_drag_callbacks(&ui, &ctx);
    (ui, ctx, folder)
}

#[test]
fn the_time_limit_of_a_slider_does_not_release_a_drag() {
    on_ui_thread(|| {
        let (ui, ctx, _folder) = gestures();
        let settings = ui.global::<SettingsModel>();
        let viewport = ui.global::<ViewportModel>();
        let holds = || ctx.lock().expect("the context").holds;
        let slide = |live| settings.invoke_stone_pose_changed(10.0, 0.0, 0.0, live);

        slide(true);
        viewport.invoke_camera_drag_begin();
        pump(399);
        assert!(holds().pose.slider_held && holds().camera_drag_held);
        pump(1);
        assert!(!holds().pose.slider_held);
        assert!(holds().camera_drag_held && holds().view_held());
        assert!(!holds().pose_held());
        viewport.invoke_camera_drag_end();
        assert_eq!(holds(), Holds::default());

        slide(true);
        viewport.invoke_stone_pose_drag_begin();
        pump(400);
        assert!(holds().pose.drag_held && holds().pose_held());
        viewport.invoke_stone_pose_drag_end();
        slide(true);
        slide(false);
        assert_eq!(holds(), Holds::default());
        slide(false);
        assert_eq!(holds(), Holds::default());
    });
}

#[test]
fn the_end_of_one_gesture_leaves_the_others_held() {
    on_ui_thread(|| {
        let (ui, ctx, _folder) = gestures();
        let viewport = ui.global::<ViewportModel>();
        viewport.set_render_samples_target(64);
        viewport.set_render_progress_visible(false);

        viewport.invoke_camera_drag_begin();
        viewport.invoke_stone_pose_drag_begin();
        viewport.invoke_stone_pose_drag_end();
        let holds = ctx.lock().expect("the context").holds;
        assert!(holds.camera_drag_held && !holds.pose.drag_held);
        assert!(!viewport.get_render_progress_visible());

        viewport.invoke_camera_drag_end();
        assert_eq!(ctx.lock().expect("the context").holds, Holds::default());
        assert!(viewport.get_render_progress_visible());
    });
}

#[test]
fn the_last_stone_is_the_one_that_is_framed() {
    let question = Question::default();
    let asked = question.ask();
    let mut ctx = RenderContext::default();
    let stone = MeasuredStone {
        planes: Arc::clone(&ctx.active_planes),
        tools: Arc::clone(&ctx.active_tools),
    };
    assert_eq!(corners_landing(&asked, &stone, &ctx), CornersLanding::Show);

    ctx.active_planes = Arc::new(ctx.active_planes.as_ref().clone());
    assert_eq!(
        corners_landing(&asked, &stone, &ctx),
        CornersLanding::StoneChanged
    );

    ctx.active_planes = Arc::clone(&stone.planes);
    ctx.active_tools = Arc::new(Vec::new());
    assert_eq!(
        corners_landing(&asked, &stone, &ctx),
        CornersLanding::StoneChanged
    );

    let _newer = question.ask();
    assert_eq!(
        corners_landing(&asked, &stone, &ctx),
        CornersLanding::Unwanted
    );

    ctx.active_tools = Arc::clone(&stone.tools);
    assert_eq!(
        corners_landing(&Asked::always(), &stone, &ctx),
        CornersLanding::Show
    );
}

/// What the button's corners do when they arrive over a stone posed as `posed`.
fn land_shot(corners: Result<Vec<Vec3>, Lost>, posed: StonePose) {
    let folder = tempfile::tempdir().expect("a folder");
    let ui = MainWindow::new().expect("the window is built");
    crate::gui::messages::install(&ui);
    let ctx = Arc::new(Mutex::new(RenderContext {
        yaw: 0.6,
        tray_reflection: 0.0,
        stone_pose: posed,
        ..Default::default()
    }));
    let store = SettingsPersister::spawn(
        folder.path().join("settings.toml"),
        SettingsFile::default(),
    );
    let preview = SolidPreviewState::new(Arc::new(NullSink));
    let before = {
        let ctx = ctx.lock().expect("the context");
        (ctx.yaw, ctx.pitch, ctx.stone_pose)
    };
    let stored = store.snapshot().settings.stone_pose;
    let shot = corners.as_ref().is_ok_and(|corners| !corners.is_empty()) && posed.is_identity();
    let expected = match &corners {
        _ if !posed.is_identity() => "",
        Ok(corners) if corners.is_empty() => "Product Shot needs a solved stone.",
        Ok(_) => product_shot_toast(0.0, true),
        Err(_) => {
            "Product Shot could not measure the stone: the work stopped because of an internal \
             error."
        }
    };
    let kind = match &corners {
        Err(_) => "error",
        Ok(_) => "info",
    };

    show_product_shot(
        &ui,
        &ctx,
        &store,
        &preview,
        true,
        StonePose::IDENTITY,
        corners,
    );

    let ctx = ctx.lock().expect("the context");
    assert_eq!(ui.get_toast_message(), expected);
    if !expected.is_empty() {
        assert_eq!(ui.get_toast_type(), kind);
    }
    if shot {
        assert_eq!(ctx.yaw.to_bits(), 0.6_f32.to_bits());
        assert!((ctx.pitch - 15.0_f32.to_radians()).abs() < 1e-6);
        assert!(ctx.stone_pose.tilt_deg > 60.0 && ctx.stone_pose.tilt_deg < 90.0);
        assert_eq!(
            store.snapshot().settings.stone_pose,
            ctx.stone_pose.to_array()
        );
        assert_eq!(
            ui.global::<SettingsModel>().get_stone_tilt_deg().to_bits(),
            ctx.stone_pose.tilt_deg.to_bits()
        );
    } else {
        assert_eq!((ctx.yaw, ctx.pitch, ctx.stone_pose), before);
        assert_eq!(store.snapshot().settings.stone_pose, stored);
    }
}

#[test]
fn a_product_shot_lands_with_the_measured_corners() {
    on_ui_thread(|| land_shot(Ok(stone()), StonePose::IDENTITY));
    on_ui_thread(|| land_shot(Ok(Vec::new()), StonePose::IDENTITY));
    on_ui_thread(|| land_shot(Err(Lost::Panicked), StonePose::IDENTITY));
    on_ui_thread(|| land_shot(Ok(stone()), StonePose::from_array([10.0, 0.0, 0.0])));
}
