//! Where the desktop draws the Crystal Axis handle, against positions worked out by hand, and
//! when a frame, a change of the controls and a drag refresh what.

use super::*;
use crate::{
    GuideAllow, GuideStepData, SettingsModel,
    gui::editor::manipulate::{
        meet_pick,
        tests::stage::{Stage, brilliant_to_pick},
    },
};
use pleochroma_cut_ui_units::{Calls, on_ui_thread};
use pleochroma_editor::manipulate::{HandleKind, crystal_axis::AxisLines, text};
use pleochroma_solid::{
    diagram2d::{DiagramLayout, PanelKind, PanelLayout},
    preview::CameraPose,
};
use slint::{Model as _, VecModel};
use std::{cell::Cell, rc::Rc, sync::Arc};

mod other_design;

/// A 400 by 300 frame of a stone of bounding radius 1, seen head on from distance 5 (yaw,
/// pitch, roll and pan zero), so the axis reaches 0.6 from the centre.
fn frame(diagram: Option<DiagramLayout>) -> FrameGeometry {
    FrameGeometry {
        corner_points: Arc::default(),
        corner_facets: Arc::default(),
        facet_centroids: Arc::default(),
        bounding_radius: 1.0,
        camera: CameraPose {
            yaw: 0.0,
            pitch: 0.0,
            roll: 0.0,
            distance: 5.0,
            pan: [0.0, 0.0],
        },
        size: (400, 300),
        diagram: diagram.map(Arc::new),
        visible_tiers: None,
    }
}

/// The lines the overlay places for a Tanzanite's axis at `tilt` and `azimuth` degrees.
fn drawn(
    geometry: &FrameGeometry,
    margin: (f32, f32),
    scale: f32,
    (tilt, azimuth): (f64, f64),
) -> AxisLines {
    let material = GemMaterial::by_name("Tanzanite").expect("a built-in material");
    let effects = StoneRenderEffects {
        c_axis_override_enabled: true,
        c_axis_tilt_deg: tilt,
        c_axis_azimuth_deg: azimuth,
        ..StoneRenderEffects::default()
    };
    let axes = effective_axes(&effects, &material).expect("an axis");
    let (view, length) = placed_view(geometry, margin).expect("a view");
    axis_lines(&view, length, &axes, &[], scale).expect("the axis is placed")
}

fn near(at: (f32, f32), expected: (f32, f32)) -> bool {
    (at.0 - expected.0).abs() < 0.01 && (at.1 - expected.1).abs() < 0.01
}

/// The rows of `model` as `(x0, y0, x1, y1)`.
fn ends(model: &ModelRc<SilkLine>) -> Vec<(f32, f32, f32, f32)> {
    model
        .iter()
        .map(|row| (row.x0, row.y0, row.x1, row.y1))
        .collect()
}

fn placed_line(at: f32) -> PlacedLine {
    PlacedLine {
        from: (at, at + 1.0),
        to: (at + 2.0, at + 3.0),
        tip: (at + 2.0, at + 3.0),
    }
}

#[test]
fn the_shown_lines_are_updated_in_place() {
    let (a, b, c) = (placed_line(1.0), placed_line(10.0), placed_line(20.0));
    let model = ModelRc::new(VecModel::from(vec![silk_line(&a)]));
    show_lines(&model, &[b, c], |_| panic!("a new model"));
    assert_eq!(
        ends(&model),
        [(10.0, 11.0, 12.0, 13.0), (20.0, 21.0, 22.0, 23.0)]
    );
    show_lines(&model, &[c], |_| panic!("a new model"));
    assert_eq!(ends(&model), [(20.0, 21.0, 22.0, 23.0)]);
    show_lines(&model, &[], |_| panic!("a new model"));
    assert_eq!(model.row_count(), 0);
    let mut set = None;
    show_lines(&ModelRc::default(), &[a], |rows| set = Some(rows));
    let set = set.expect("a model is set");
    assert_eq!(ends(&set), [(1.0, 2.0, 3.0, 4.0)]);
}

/// A stage of `material` with the Crystal Axis shown and a frame landed.
fn axis_stage(material: &str) -> Stage {
    let stage = Stage::new(material);
    stage.ui.global::<CrystalAxisModel>().set_show_axis(true);
    stage.replan();
    stage.land();
    on_frame(&stage.ui, &stage.ctx);
    stage
}

fn set_material(stage: &Stage, name: &str) {
    stage
        .ctx
        .render_ctx
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .material_name = name.to_owned();
}

fn turn_camera(stage: &Stage) {
    stage
        .ctx
        .render_ctx
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .yaw = 0.9;
}

#[test]
fn a_camera_frame_leaves_the_stone_tab_alone() {
    on_ui_thread(|| {
        let stage = axis_stage("Tanzanite");
        let model = stage.ui.global::<CrystalAxisModel>();
        model.set_note("marker".into());
        for _ in 0..3 {
            on_frame(&stage.ui, &stage.ctx);
        }
        assert_eq!(model.get_note().as_str(), "marker");
        // The axis of Tanzanite stands upright: turning about it leaves the tip where it is,
        // tipping the camera moves it.
        let tip = model.get_axis_tip_y();
        stage
            .ctx
            .render_ctx
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .pitch = 0.9;
        stage.replan();
        stage.land();
        assert_eq!(model.get_note().as_str(), "marker");
        assert!((model.get_axis_tip_y() - tip).abs() > 0.01, "{tip}");
        set_material(&stage, "Sapphire");
        on_frame(&stage.ui, &stage.ctx);
        assert_ne!(model.get_note().as_str(), "marker");
        model.set_note("marker".into());
        refresh(&stage.ui, &stage.ctx);
        assert_ne!(model.get_note().as_str(), "marker");
    });
}

/// Asserts that the editor's overlay draws nothing.
fn assert_hidden(ui: &MainWindow) {
    let model = ui.global::<CrystalAxisModel>();
    assert!(!model.get_overlay_visible());
    assert!(!model.get_second_visible());
    assert_eq!(model.get_third_lines().row_count(), 0);
    assert_eq!(model.get_optic_lines().row_count(), 0);
    let silk = ui.global::<RenderEffectsModel>().get_silk_lines();
    assert_eq!(silk.row_count(), 0);
}

#[test]
fn the_axis_lines_hide_without_a_toggle_a_material_or_a_frame() {
    on_ui_thread(|| {
        let stage = axis_stage("Tanzanite");
        let ui = &stage.ui;
        let model = ui.global::<CrystalAxisModel>();
        let frame = |stage: &Stage| on_frame(&stage.ui, &stage.ctx);
        let both = || model.get_overlay_visible() && model.get_live_overlay_visible();
        assert!(both());

        model.set_show_axis(false);
        frame(&stage);
        assert_hidden(ui);
        assert!(!model.get_live_overlay_visible());

        model.set_show_axis(true);
        let geometry = stage
            .ctx
            .geometry
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        frame(&stage);
        assert_hidden(ui);

        *stage
            .ctx
            .geometry
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = geometry;
        set_material(&stage, "Diamond");
        frame(&stage);
        assert_hidden(ui);
        assert!(!model.get_live_overlay_visible());

        set_material(&stage, "Tanzanite");
        let preview = ui.global::<crate::SolidPreviewModel>();
        preview.set_viewport_width(0.0);
        frame(&stage);
        assert!(!model.get_live_overlay_visible());
        preview.set_viewport_width(640.0);

        let planes = std::mem::take(
            &mut stage
                .ctx
                .render_ctx
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .active_planes,
        );
        frame(&stage);
        assert!(!model.get_live_overlay_visible());

        stage
            .ctx
            .render_ctx
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .active_planes = planes;
        frame(&stage);
        assert!(both());
    });
}

#[test]
fn the_read_only_axis_is_never_blank_between_two_frames() {
    on_ui_thread(|| {
        let stage = axis_stage("Tanzanite");
        let model = stage.ui.global::<CrystalAxisModel>();
        let rows = model.get_live_optic_lines();
        let before = ends(&rows);
        assert_ne!(before, [] as [(f32, f32, f32, f32); 0]);
        turn_camera(&stage);
        on_frame(&stage.ui, &stage.ctx);
        assert!(model.get_live_optic_lines() == rows, "the same list");
        assert_ne!(ends(&rows), before);
    });
}

/// The axis tip and the two angles of the controls.
fn tip_and_angles(ui: &MainWindow) -> ((f32, f32), (f32, f32)) {
    let model = ui.global::<CrystalAxisModel>();
    let settings = ui.global::<SettingsModel>();
    (
        (model.get_axis_tip_x(), model.get_axis_tip_y()),
        (
            settings.get_c_axis_tilt_deg(),
            settings.get_c_axis_azimuth_deg(),
        ),
    )
}

#[test]
fn one_pointer_move_refreshes_the_axis_once() {
    on_ui_thread(|| {
        let stage = axis_stage("Tanzanite");
        let (ui, ctx) = (&stage.ui, &stage.ctx);
        let count = Rc::new(Cell::new(0_u32));
        let seen = Rc::clone(&count);
        ui.global::<CrystalAxisModel>()
            .on_overlay_changed(move || seen.set(seen.get() + 1));
        let (tip, start) = tip_and_angles(ui);

        drag_begin(ui, ctx, 0, tip.0, tip.1);
        drag_move(ui, ctx, tip.0 + 30.0, tip.1 + 20.0);
        let (moved_tip, moved) = tip_and_angles(ui);
        assert_ne!(moved, start);
        assert_eq!(moved_tip, tip);
        assert_eq!(count.get(), 0);

        drag_cancel(ui, ctx);
        let (cancelled_tip, cancelled) = tip_and_angles(ui);
        assert_eq!(cancelled, start);
        assert_eq!(cancelled_tip, tip);
        assert_eq!(count.get(), 0);

        refresh(ui, ctx);
        let (placed_tip, _) = tip_and_angles(ui);
        assert!((placed_tip.0 - tip.0).abs() < 0.01 && (placed_tip.1 - tip.1).abs() < 0.01);
    });
}

/// What a locked control says while a guide runs.
const LOCKED: &str = "Locked while the guide runs \u{2014} close the guide to use this.";

#[test]
fn a_lesson_that_locks_the_settings_locks_the_axis_handle() {
    on_ui_thread(|| {
        let stage = axis_stage("Tanzanite");
        let (ui, ctx) = (&stage.ui, &stage.ctx);
        let guide = ui.global::<GuideModel>();
        let viewport = ui.global::<ViewportModel>();
        let axis = ui.global::<CrystalAxisModel>();
        let hints = ui.global::<ManipulateModel>();
        // A guide without steps locks every group; view owner 2 is a picture of another
        // design.
        for (open, view_owner, refused) in [
            (false, 1, false),
            (true, 1, true),
            (false, 2, true),
            (true, 2, true),
        ] {
            let case = format!("guide open {open}, view owner {view_owner}");
            guide.set_open(open);
            viewport.set_view_owner(view_owner);
            hints.set_hint_text("".into());
            let (tip, angles) = tip_and_angles(ui);
            let turn = axis.get_second_deg();
            assert_eq!(
                locked_hint(ui),
                refused.then(|| SharedString::from(LOCKED)),
                "{case}"
            );

            drag_begin(ui, ctx, 0, tip.0, tip.1);
            drag_move(ui, ctx, tip.0 + 30.0, tip.1 + 20.0);
            assert_eq!(axis.get_dragging(), !refused, "{case}");
            assert_eq!(drag_is_held(), !refused, "{case}");
            if refused {
                assert_eq!(hints.get_hint_text().as_str(), LOCKED, "{case}");
                assert_eq!(tip_and_angles(ui).1, angles, "{case}");
                assert!((axis.get_second_deg() - turn).abs() < f32::EPSILON, "{case}");
            } else {
                drag_cancel(ui, ctx);
            }
        }

        // Nothing is locked: an unknown handle and a material without an axis grant nothing.
        guide.set_open(false);
        viewport.set_view_owner(1);
        let (tip, _) = tip_and_angles(ui);
        drag_begin(ui, ctx, 7, tip.0, tip.1);
        assert!(!axis.get_dragging() && !drag_is_held(), "unknown handle");
        set_material(&stage, "Diamond");
        drag_begin(ui, ctx, 0, tip.0, tip.1);
        assert!(!axis.get_dragging() && !drag_is_held(), "no axis");
    });
}

#[test]
fn hovering_a_locked_handle_says_so() {
    on_ui_thread(|| {
        let stage = axis_stage("Tanzanite");
        let ui = &stage.ui;
        let guide = ui.global::<GuideModel>();
        let axis = ui.global::<CrystalAxisModel>();
        let hints = ui.global::<ManipulateModel>();
        let tip = (axis.get_axis_tip_x(), axis.get_axis_tip_y());
        let second = (axis.get_second_tip_x(), axis.get_second_tip_y());
        let away = (0.0, 0.0);
        for (open, at, hovered, hint) in [
            (false, tip, 0, AXIS_HANDLE_HINT),
            (false, away, -1, ""),
            (true, tip, 0, LOCKED),
            (true, away, -1, ""),
            (false, second, 1, SECOND_HANDLE_HINT),
            (false, away, -1, ""),
            (true, second, 1, LOCKED),
        ] {
            guide.set_open(open);
            hover(ui, &stage.ctx, at.0, at.1);
            assert_eq!(axis.get_hovered(), hovered, "guide open {open} at {at:?}");
            assert_eq!(
                hints.get_hint_text().as_str(),
                hint,
                "guide open {open} at {at:?}"
            );
        }
        axis.set_dragging(true);
        hover(ui, &stage.ctx, away.0, away.1);
        assert_eq!(axis.get_hovered(), 1);
        assert_eq!(hints.get_hint_text().as_str(), LOCKED);

        // The handle that is lit already leaves the hint alone.
        axis.set_dragging(false);
        hints.set_hint_text("marker".into());
        hover(ui, &stage.ctx, second.0, second.1);
        assert_eq!(axis.get_hovered(), 1);
        assert_eq!(hints.get_hint_text().as_str(), "marker");
    });
}

/// A stage with the axis handle drawn at (100, 100).
fn handle_stage() -> Stage {
    let stage = Stage::of(brilliant_to_pick(), "Diamond");
    draw_handle(&stage);
    stage
}

fn draw_handle(stage: &Stage) {
    let axis = stage.ui.global::<CrystalAxisModel>();
    axis.set_overlay_visible(true);
    axis.set_axis_tip_x(100.0);
    axis.set_axis_tip_y(100.0);
}

/// Puts the pointer on the handle and checks its hint.
fn onto_the_handle(stage: &Stage) {
    hover(&stage.ui, &stage.ctx, 100.0, 100.0);
    assert_eq!(stage.ui.global::<CrystalAxisModel>().get_hovered(), 0);
    let hint = stage.ui.global::<ManipulateModel>().get_hint_text();
    assert_eq!(hint.as_str(), AXIS_HANDLE_HINT);
}

/// Takes the pointer off the handle and answers the hint.
fn off_the_handle(stage: &Stage) -> String {
    hover(&stage.ui, &stage.ctx, 300.0, 300.0);
    assert_eq!(stage.ui.global::<CrystalAxisModel>().get_hovered(), -1);
    stage
        .ui
        .global::<ManipulateModel>()
        .get_hint_text()
        .to_string()
}

#[test]
fn leaving_the_axis_handle_gives_the_hint_back() {
    on_ui_thread(|| {
        let slice_hint = text::slice_mode_hint(true, text::InputStyle::Pointer);

        let stage = handle_stage();
        let model = stage.ui.global::<ManipulateModel>();
        model.set_slice_mode(true);
        model.set_slice_symmetric(true);
        onto_the_handle(&stage);
        assert_eq!(off_the_handle(&stage), slice_hint);
        model.set_hint_text("kept".into());
        assert_eq!(off_the_handle(&stage), "kept", "no change of the handle");
        drop(stage);

        let stage = handle_stage();
        onto_the_handle(&stage);
        assert_eq!(off_the_handle(&stage), "", "nothing is on");
        drop(stage);

        let stage = handle_stage();
        stage.select(6);
        stage.land();
        let model = stage.ui.global::<ManipulateModel>();
        model.set_pick_mode(true);
        meet_pick::toggled(&stage.ui, &stage.ctx);
        let armed = model.get_hint_text().to_string();
        assert_ne!(armed, "");
        draw_handle(&stage);
        onto_the_handle(&stage);
        assert_eq!(off_the_handle(&stage), armed);
        drop(stage);

        let stage = handle_stage();
        onto_the_handle(&stage);
        SESSION.with_mut(|session| session.hovered = Some(HandleKind::Angle));
        stage
            .ui
            .global::<ManipulateModel>()
            .set_hint_text("angle".into());
        assert_eq!(off_the_handle(&stage), "angle");
    });
}

#[test]
fn the_second_handle_and_a_running_drag_keep_their_hint() {
    on_ui_thread(|| {
        let stage = handle_stage();
        let axis = stage.ui.global::<CrystalAxisModel>();
        let model = stage.ui.global::<ManipulateModel>();
        axis.set_second_visible(true);
        axis.set_second_tip_x(200.0);
        axis.set_second_tip_y(100.0);
        hover(&stage.ui, &stage.ctx, 200.0, 100.0);
        assert_eq!(axis.get_hovered(), 1);
        assert_eq!(model.get_hint_text().as_str(), SECOND_HANDLE_HINT);
        axis.set_dragging(true);
        hover(&stage.ui, &stage.ctx, 300.0, 300.0);
        assert_eq!(axis.get_hovered(), 1);
        assert_eq!(model.get_hint_text().as_str(), SECOND_HANDLE_HINT);
    });
}

#[test]
fn the_end_of_an_axis_drag_gives_the_hint_back() {
    on_ui_thread(|| {
        let stage = handle_stage();
        let (ui, ctx) = (&stage.ui, &stage.ctx);
        let axis = ui.global::<CrystalAxisModel>();
        let model = ui.global::<ManipulateModel>();
        model.set_slice_mode(true);
        model.set_slice_symmetric(true);
        let slice_hint = text::slice_mode_hint(true, text::InputStyle::Pointer);
        let end: [fn(&MainWindow, &Shared); 2] = [drag_end, drag_cancel];
        for finish_drag in end {
            hold_drag_for_test();
            axis.set_dragging(true);
            axis.set_hovered(0);
            model.set_hint_text(AXIS_HANDLE_HINT.into());
            finish_drag(ui, ctx);
            assert!(!axis.get_dragging());
            assert_eq!(axis.get_hovered(), -1);
            assert_eq!(model.get_hint_text().as_str(), slice_hint);
            assert!(!drag_is_held());
        }
        model.set_hint_text("kept".into());
        drag_end(ui, ctx);
        assert_eq!(model.get_hint_text().as_str(), "kept", "no drag");
    });
}

/// Opens a guide whose step leaves the design settings usable and records its events.
fn record_lesson_events(ui: &MainWindow) -> Calls<SharedString> {
    let guide = ui.global::<GuideModel>();
    guide.set_steps(ModelRc::new(VecModel::from(vec![GuideStepData {
        allow: GuideAllow {
            design_settings: true,
            ..Default::default()
        },
        ..Default::default()
    }])));
    guide.set_open(true);
    let calls = Calls::default();
    guide.on_event(calls.sink());
    calls
}

#[test]
fn only_a_kept_turn_of_the_axis_is_reported_to_a_lesson() {
    on_ui_thread(|| {
        let stage = axis_stage("Tanzanite");
        let (ui, ctx) = (&stage.ui, &stage.ctx);
        let events = record_lesson_events(ui);
        let press = || {
            refresh(ui, ctx);
            let (tip, _) = tip_and_angles(ui);
            drag_begin(ui, ctx, 0, tip.0, tip.1);
            tip
        };
        let names = || {
            events
                .take()
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
        };

        press();
        drag_end(ui, ctx);
        assert_eq!(names(), [] as [String; 0]);
        assert!(ui.global::<SettingsModel>().get_c_axis_override_enabled());

        let tip = press();
        drag_move(ui, ctx, tip.0 + 12.0, tip.1 + 6.0);
        drag_move(ui, ctx, tip.0, tip.1);
        drag_end(ui, ctx);
        assert_eq!(names(), [] as [String; 0]);

        let tip = press();
        drag_move(ui, ctx, tip.0 + 30.0, tip.1 + 20.0);
        drag_end(ui, ctx);
        assert_eq!(names(), [CRYSTAL_AXIS_DRAGGED]);

        let tip = press();
        drag_move(ui, ctx, tip.0 + 30.0, tip.1 + 20.0);
        drag_cancel(ui, ctx);
        assert_eq!(names(), [CRYSTAL_AXIS_DRAG_CANCELLED]);

        drag_end(ui, ctx);
        assert_eq!(names(), [] as [String; 0]);
    });
}

#[test]
fn a_stone_without_a_material_was_not_turned() {
    on_ui_thread(|| {
        let stage = axis_stage("Tanzanite");
        let (ui, ctx) = (&stage.ui, &stage.ctx);
        let drag = AxisDrag {
            handle: AxisHandle::Axis,
            start: StoneRenderEffects::default(),
            near: true,
            gesture_now: Duration::ZERO,
        };
        let settings = ui.global::<SettingsModel>();
        settings.set_c_axis_override_enabled(true);
        settings.set_c_axis_tilt_deg(30.0);
        settings.set_c_axis_azimuth_deg(40.0);
        assert!(stone_was_turned(ui, ctx, &drag));
        ui.global::<CrystalAxisModel>().set_show_axis(false);
        assert!(stone_was_turned(ui, ctx, &drag));
        set_material(&stage, "No Such Gem");
        assert!(!stone_was_turned(ui, ctx, &drag));
    });
}

/// Camera view. The axis at tilt 60, azimuth 90 is
/// `(0, 0.5, 0.866)`; its tip `(0, 0.3, 0.5196)` is `5 - 0.5196 = 4.4804` from the eye. A
/// 42 degree field of view over 300 rows has a focal length of
/// `150 / tan(21 deg) = 390.763` pixels, so the tip lands at
/// `(200, 150 - 0.3 / 4.4804 * 390.763) = (200, 123.835)` and the lower end, 5.5196 away, at
/// `(200, 171.239)`. A 40 by 25 pixel margin at two frame pixels per logical unit moves them
/// to `(120, 74.418)` and `(120, 98.119)`. Fails when the margin is left out (`x` 100) or
/// the depth sign is reversed (the tip at `y` 128.76 before the margin).
#[test]
fn the_tip_in_a_letterboxed_camera_view_is_where_the_projection_puts_it() {
    let centred = drawn(&frame(None), (0.0, 0.0), 1.0, (60.0, 90.0)).axis;
    assert!(near(centred.tip, (200.0, 123.835)), "{:?}", centred.tip);
    assert!(near(centred.from, (200.0, 171.239)), "{:?}", centred.from);

    let boxed = drawn(&frame(None), (40.0, 25.0), 2.0, (60.0, 90.0)).axis;
    assert!(near(boxed.tip, (120.0, 74.418)), "{:?}", boxed.tip);
    assert!(near(boxed.from, (120.0, 98.119)), "{:?}", boxed.from);
}

/// The far branch and a panned camera. At azimuth 270 the upper
/// end leans away: its tip `(0, 0.3, -0.5196)` is `5.5196` from the eye and lands at
/// `(200, 128.761)`, the lower end at `(200, 176.165)`. A camera pan of `(0.2, -0.1)` puts the
/// orbit centre 30 pixels right and 15 below the middle (half-heights of 150), and a point at
/// depth `d` moves by that times `5 / d`: the near tip of azimuth 90 to `(233.479, 140.575)`,
/// its lower end to `(227.176, 184.827)`. Fails when the adapter drops the pan or draws both
/// branches at the near tip.
#[test]
fn the_far_branch_and_a_panned_camera_are_where_the_projection_puts_them() {
    let far = drawn(&frame(None), (0.0, 0.0), 1.0, (60.0, 270.0)).axis;
    assert!(near(far.tip, (200.0, 128.761)), "{:?}", far.tip);
    assert!(near(far.from, (200.0, 176.165)), "{:?}", far.from);

    let mut panned = frame(None);
    panned.camera.pan = [0.2, -0.1];
    let line = drawn(&panned, (0.0, 0.0), 1.0, (60.0, 90.0)).axis;
    assert!(near(line.tip, (233.479, 140.575)), "{:?}", line.tip);
    assert!(near(line.from, (227.176, 184.827)), "{:?}", line.from);
}

/// The Diagram's profile panel (centre `(120, 80)`, 50 pixels per unit): tilt 60,
/// azimuth 60 has its tip at `(0.2598, 0.3)` in the plane, so at `(132.990, 65)`, and with the
/// margin and scale above at `(86.495, 45)`. Fails when the margin is left out or `y` is not
/// turned upwards.
#[test]
fn the_tip_on_the_diagram_profile_is_where_the_panel_puts_it() {
    let layout = DiagramLayout {
        panels: vec![PanelLayout {
            kind: PanelKind::Profile,
            center_x: 120.0,
            center_y: 80.0,
            scale: 50.0,
            wheel_radius_px: 0.0,
            clip: (0, 0, 399, 299),
            caption: (0, 0, 0, 0),
        }],
        ..DiagramLayout::default()
    };
    let geometry = frame(Some(layout));
    let plain = drawn(&geometry, (0.0, 0.0), 1.0, (60.0, 60.0)).axis;
    assert!(near(plain.tip, (132.990, 65.0)), "{:?}", plain.tip);
    let boxed = drawn(&geometry, (40.0, 25.0), 2.0, (60.0, 60.0)).axis;
    assert!(near(boxed.tip, (86.495, 45.0)), "{:?}", boxed.tip);
}
