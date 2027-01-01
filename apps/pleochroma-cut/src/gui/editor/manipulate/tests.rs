//! Tests of the manipulation module's arithmetic and decisions: the pick-frame/logical
//! conversions, the "hide when misaligned" predicates and the views that offer handles. The
//! drag's own rules are tested in `pleochroma-editor`. Which facet carries the handles is
//! tested in `pleochroma-editor`.

use super::{
    Target, diagram,
    handles::{
        self, Hidden, LogicalHandles, drawn_handles, hit_kind, ids_aligned, layout_to_logical,
        masts_aligned, sample_layout, view_offers_handles,
    },
    meet_pick, on_frame_landed,
};
use crate::{
    EditorModel, MainWindow, ManipulateModel, PreferencesModel, SolidPreviewModel, ViewportModel,
};
use crate::gui::{
    editor::callbacks::{
        contain_pick_transform, letterbox_margin, logical_to_pick_pixels, pick_pixels_to_logical,
    },
    render::camera_lighting::contained_request_size,
};
use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_cut_ui_units::on_ui_thread;
use pleochroma_editor::manipulate::{
    DrawnFrame, FacetFrame, HandleKind, HandleLayout, ScreenPoint,
};
use pleochroma_solid::{facet_map::FacetMap, preview::numbering_of_map};
use slint::ComponentHandle as _;
use stage::{Stage, brilliant_to_pick};

/// Asserts two pixel pairs agree to well under a hundredth of a pixel.
fn assert_close(actual: (f32, f32), expected: (f32, f32)) {
    assert!(
        (actual.0 - expected.0).abs() < 1e-3 && (actual.1 - expected.1).abs() < 1e-3,
        "{actual:?} != {expected:?}"
    );
}

/// A handle layout with the anchor at `(100, 100)` and the tips a fixed distance away.
fn layout() -> HandleLayout {
    let mut layout = sample_layout();
    layout.anchor = ScreenPoint::new(100.0, 100.0);
    layout.angle_tip = ScreenPoint::new(100.0, 40.0);
    layout.depth_tip = ScreenPoint::new(160.0, 100.0);
    layout.index_tip = ScreenPoint::new(40.0, 100.0);
    layout.angle_dir = (0.0, -1.0);
    layout.depth_dir = (1.0, 0.0);
    layout.index_dir = (-1.0, 0.0);
    layout.pixels_per_degree = 2.0;
    layout.pixels_per_mast_unit = 100.0;
    layout.pixels_per_tooth = 10.0;
    layout
}

// --- pick frame <-> logical -------------------------------------------------------

#[test]
fn pick_to_logical_round_trips_the_pointer_mapping_at_2x() {
    // Solid mode at 2x: no letterbox bars, so the margin is (0, 0).
    let margin = (0.0, 0.0);
    for logical in [(0.0, 0.0), (400.0, 300.0), (123.5, 77.25)] {
        let pick = logical_to_pick_pixels(logical, 2.0, margin);
        assert_close(pick, (logical.0 * 2.0, logical.1 * 2.0));
        assert_close(pick_pixels_to_logical(pick, 2.0, margin), logical);
    }
}

#[test]
fn pick_to_logical_round_trips_in_a_letterboxed_half_mode() {
    // An 800x600 logical viewport at 2x is 1600x1200 physical; a square 1000x1000
    // trace fitted into it is 1200x1200 with 200px bars left and right.
    let viewport_physical = (1600, 1200);
    for view_mode in [1u8, 2u8, 4u8, 5u8] {
        let contained = contained_request_size(view_mode, viewport_physical, (1000, 1000));
        assert_eq!(contained, (1200, 1200));
        let margin = letterbox_margin(viewport_physical, contained);
        assert_close(margin, (200.0, 0.0));

        // The pick-frame origin sits at logical x = 100 (200 physical px in).
        assert_close(
            pick_pixels_to_logical((0.0, 0.0), 2.0, margin),
            (100.0, 0.0),
        );
        // A logical click at (150, 50) is pick pixel (100, 100), and back.
        let pick = logical_to_pick_pixels((150.0, 50.0), 2.0, margin);
        assert_close(pick, (100.0, 100.0));
        assert_close(pick_pixels_to_logical(pick, 2.0, margin), (150.0, 50.0));
    }
}

#[test]
fn solid_mode_has_no_letterbox_margin() {
    let viewport_physical = (1600, 1200);
    let contained = contained_request_size(0, viewport_physical, (1000, 1000));
    assert_eq!(contained, viewport_physical);
    assert_close(letterbox_margin(viewport_physical, contained), (0.0, 0.0));
}

#[test]
fn layout_to_logical_converts_every_point_with_the_inverse_mapping() {
    let logical = layout_to_logical(&layout(), 2.0, (200.0, 0.0));
    let expected = LogicalHandles {
        anchor: (150.0, 50.0),
        angle_tip: (150.0, 20.0),
        depth_tip: (180.0, 50.0),
        index_tip: (120.0, 50.0),
    };
    assert_close(logical.anchor, expected.anchor);
    assert_close(logical.angle_tip, expected.angle_tip);
    assert_close(logical.depth_tip, expected.depth_tip);
    assert_close(logical.index_tip, expected.index_tip);
}

/// After a resize the frame on screen was drawn at an older size than the viewport: a 200 x 100
/// frame shown `contain`ed in a 600 x 200 viewport is 400 x 200 logical, 100 in from the left.
/// The handles use that frame's own scale and margin (`pick_scale`, `pick_margin`), so a frame
/// pixel lands at the logical position it is drawn at. The window's `scale_factor` (2 here) is
/// not the frame's scale, and pairing it with the frame's margin put every handle in the wrong
/// place.
#[test]
fn handles_land_where_the_frame_is_drawn_after_a_resize() {
    let (scale, margin) = contain_pick_transform((600.0, 200.0), (200, 100)).expect("a fit");
    assert_close((scale, 0.0), (0.5, 0.0));
    assert_close(margin, (50.0, 0.0));

    // The frame pixel (100, 100) is the bottom middle of the frame: at logical x = 100 + 200,
    // y = 200 on screen.
    let logical = layout_to_logical(&layout(), scale, margin);
    assert_close(logical.anchor, (300.0, 200.0));
    assert_close(logical.angle_tip, (300.0, 80.0));
    assert_close(logical.depth_tip, (420.0, 200.0));
    assert_close(logical.index_tip, (180.0, 200.0));

    // The old pairing, the window's scale with the frame's margin, is somewhere else.
    let old = layout_to_logical(&layout(), 2.0, margin);
    assert!(
        (old.anchor.0 - logical.anchor.0).abs() > 1.0,
        "{:?}",
        old.anchor
    );
}

// --- hide when misaligned ---------------------------------------------------------

#[test]
fn handles_hide_when_the_solved_masts_do_not_describe_the_design() {
    assert!(masts_aligned(12, 12));
    assert!(!masts_aligned(13, 12), "a tier was just added");
    assert!(!masts_aligned(11, 12), "a tier was just removed");
    assert!(!masts_aligned(3, 0), "nothing solved yet");
}

#[test]
fn handles_hide_when_the_frame_is_numbered_another_way_or_held_over() {
    use crate::gui::solid_preview::facet_selection;

    let map = FacetMap::default();
    let drawn = DrawnFrame {
        numbering: numbering_of_map(&map),
        held_over: false,
    };
    assert!(ids_aligned(&map, drawn, 0));
    assert!(
        !ids_aligned(&map, drawn, 1),
        "the geometry holds more facets than the map"
    );
    let renumbered = DrawnFrame {
        numbering: drawn.numbering ^ 1,
        ..drawn
    };
    assert!(
        !ids_aligned(&map, renumbered, 0),
        "another stone's numbering (a Cut slider frame, a frame behind the design)"
    );
    let held_over = DrawnFrame {
        held_over: true,
        ..drawn
    };
    assert!(
        !ids_aligned(&map, held_over, 0),
        "a held-over stone is not the design"
    );

    // A preview that numbers its facets like the design still gets no handles.
    facet_selection::note_drawn_numbering(drawn.numbering);
    facet_selection::note_drawn_held_over(false);
    facet_selection::note_drawn_preview(true);
    let preview = handles::drawn_frame().expect("a frame is on screen");
    assert!(!ids_aligned(&map, preview, 0), "the stone is another design");
    facet_selection::note_drawn_preview(false);
    let design = handles::drawn_frame().expect("a frame is on screen");
    assert!(ids_aligned(&map, design, 0));
}

// --- hit-testing ------------------------------------------------------------------

#[test]
fn hit_kind_finds_the_tip_under_the_pointer() {
    let layout = layout();
    let near = |p: ScreenPoint| hit_kind(&layout, false, p, 12.0);
    assert_eq!(near(ScreenPoint::new(102.0, 44.0)), Some(HandleKind::Angle));
    assert_eq!(
        near(ScreenPoint::new(155.0, 103.0)),
        Some(HandleKind::Depth)
    );
    assert_eq!(near(ScreenPoint::new(45.0, 96.0)), Some(HandleKind::Index));
    assert_eq!(
        near(ScreenPoint::new(100.0, 100.0)),
        None,
        "the anchor grabs nothing"
    );
}

#[test]
fn a_tier_without_index_positions_has_no_index_handle_to_grab() {
    let layout = layout();
    let on_index_tip = ScreenPoint::new(40.0, 100.0);
    assert_eq!(
        hit_kind(&layout, false, on_index_tip, 12.0),
        Some(HandleKind::Index)
    );
    assert_eq!(hit_kind(&layout, true, on_index_tip, 12.0), None);
    // The other two handles are unaffected.
    assert_eq!(
        hit_kind(&layout, true, ScreenPoint::new(100.0, 40.0), 12.0),
        Some(HandleKind::Angle)
    );
}

/// A facet seen head on draws no depth handle and a press on its tip grabs nothing; the
/// other two stay, and a depth drag under way keeps the handle. Fails when the drawn set
/// ignores whether a handle can be dragged.
#[test]
fn a_handle_that_cannot_be_dragged_is_not_drawn() {
    let mut head_on = layout();
    head_on.depth_tip = ScreenPoint::new(101.0, 100.0);
    let target = Target {
        tier: 0,
        frame: FacetFrame::from_tier(
            &pleochroma_cut_core::ConstraintTier {
                angle_deg: 34.5,
                name: "C1".to_owned(),
                indices: vec![24.0],
                constraint: MeetConstraint::ScaleReference(0.5),
                imported_meet: None,
                original_notes: None,
                detached: Vec::new(),
            },
            24.0,
            96,
            glam::Vec3::new(0.5, 0.4, 0.0),
        ),
        layout: head_on,
        label: "C1".to_owned(),
        provisional: false,
        facet: None,
        diagram: None,
    };
    let drawn = drawn_handles(&target, true, None);
    assert!(drawn.angle && drawn.index && !drawn.depth, "{drawn:?}");
    assert_eq!(hit_kind(&head_on, false, head_on.depth_tip, 12.0), None);
    assert!(drawn_handles(&target, true, Some(HandleKind::Depth)).depth);
}

// --- views that offer handles -----------------------------------------------------

#[test]
fn the_picture_draws_facets_in_the_solid_views_and_the_diagram() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let solid = ui.global::<SolidPreviewModel>();
        let viewport = ui.global::<ViewportModel>();
        for (mode, draws) in [
            (0, true),
            (1, false),
            (2, true),
            (3, true),
            (4, false),
            (5, true),
        ] {
            solid.set_view_mode(mode);
            assert_eq!(solid.get_shows_facets(), draws, "mode {mode}");
            // The editor's own design.
            viewport.set_view_owner(1);
            assert!(!viewport.get_view_only());
            assert_eq!(view_offers_handles(&ui), draws, "mode {mode}");
            // A library design.
            viewport.set_view_owner(2);
            assert!(viewport.get_view_only());
            assert!(!view_offers_handles(&ui), "mode {mode}");
        }
    });
}

#[test]
fn no_handles_and_no_hint_where_no_facets_are_drawn() {
    on_ui_thread(|| {
        let stage = Stage::new("Diamond");
        stage
            .ui
            .global::<PreferencesModel>()
            .set_large_handles(true);
        stage.select(2);
        stage.land();
        let model = stage.ui.global::<ManipulateModel>();
        let land_redraw = || {
            let generation = stage.ctx.state.borrow().current_generation();
            on_frame_landed(&stage.ui, generation, false);
        };
        let hint = || model.get_hint_text().to_string();
        assert!(model.get_handles_visible());
        assert!(hint().starts_with("Crown Main selected."), "{}", hint());
        let tip = (model.get_angle_tip_x(), model.get_angle_tip_y());
        assert_eq!(model.invoke_handle_hit_test(tip.0, tip.1), 0);

        stage.ui.global::<SolidPreviewModel>().set_view_mode(1);
        stage
            .ui
            .global::<EditorModel>()
            .set_selected_tier_index(3);
        land_redraw();
        assert!(!model.get_handles_visible());
        assert_eq!(model.invoke_handle_hit_test(tip.0, tip.1), -1);
        assert_eq!(hint(), "");

        stage.ui.global::<SolidPreviewModel>().set_view_mode(0);
        land_redraw();
        assert!(model.get_handles_visible());
        assert!(hint().starts_with("Upper Girdle selected."), "{}", hint());

        stage.ui.global::<ViewportModel>().set_view_owner(2);
        land_redraw();
        assert!(!model.get_handles_visible());
        assert_eq!(hint(), "");
    });
}

// --- why there are no handles -----------------------------------------------------

/// The reason the placement gives, checked against what a refresh then shows.
fn refused(stage: &Stage, row: &str) -> Hidden {
    let why = handles::place(&stage.ui, &stage.ctx).expect_err(row);
    handles::refresh_handles(&stage.ui, &stage.ctx);
    let model = stage.ui.global::<ManipulateModel>();
    assert!(!model.get_handles_visible(), "{row}");
    why
}

/// Pick mode is the first thing asked, also in a view without facets.
fn pick_mode_hides_the_handles_first() {
    let stage = Stage::of(brilliant_to_pick(), "Diamond");
    stage.select(6);
    stage.land();
    stage.ui.global::<ManipulateModel>().set_pick_mode(true);
    meet_pick::toggled(&stage.ui, &stage.ctx);
    assert_eq!(refused(&stage, "pick mode"), Hidden::PickMode);
    stage.ui.global::<SolidPreviewModel>().set_view_mode(1);
    assert_eq!(refused(&stage, "pick mode, traced"), Hidden::PickMode);
}

/// The rows that need another view or another frame; leaves the stage as it found it.
fn views_and_frames_that_hide_the_handles(stage: &Stage) {
    let preview = stage.ui.global::<SolidPreviewModel>();
    preview.set_view_mode(1);
    assert_eq!(refused(stage, "traced view"), Hidden::NoFacetsInView);
    preview.set_view_mode(0);

    let held = stage.ctx.geometry.lock().expect("not poisoned").take();
    assert_eq!(refused(stage, "no geometry"), Hidden::NoFrame);
    *stage.ctx.geometry.lock().expect("not poisoned") = held;

    preview.set_view_mode(3);
    assert_eq!(
        refused(stage, "3D frame in the Diagram"),
        Hidden::FrameOfOtherView
    );
    stage.replan();
    stage.land();
    preview.set_view_mode(0);
    assert_eq!(
        refused(stage, "Diagram frame in 3D"),
        Hidden::FrameOfOtherView
    );
    stage.replan();
    stage.land();
    assert!(handles::place(&stage.ui, &stage.ctx).is_ok());
}

#[test]
fn the_placement_says_why_there_are_no_handles() {
    on_ui_thread(|| {
        pick_mode_hides_the_handles_first();

        let stage = Stage::new("Diamond");
        stage.select(2);
        stage.land();
        assert!(handles::place(&stage.ui, &stage.ctx).is_ok());
        views_and_frames_that_hide_the_handles(&stage);

        let model = stage.ui.global::<ManipulateModel>();
        let editor = stage.ui.global::<EditorModel>();
        model.set_slice_mode(true);
        assert_eq!(refused(&stage, "no slice"), Hidden::SliceWithoutFacet);
        model.set_slice_mode(false);

        editor.set_selected_tier_index(-1);
        assert_eq!(refused(&stage, "no tier"), Hidden::NothingSelected);
        editor.set_selected_tier_index(2);

        let borrowed = stage.ctx.state.borrow_mut();
        assert_eq!(refused(&stage, "state in use"), Hidden::EditorBusy);
        drop(borrowed);

        let solved = stage.ctx.solid_last_solved.lock().expect("not poisoned").take();
        assert_eq!(refused(&stage, "no masts"), Hidden::MastsOfOtherDesign);
        *stage.ctx.solid_last_solved.lock().expect("not poisoned") = solved;

        editor.set_selected_tier_index(7);
        assert_eq!(refused(&stage, "the culet"), Hidden::NoFacetToHold);
        editor.set_selected_tier_index(2);

        crate::gui::solid_preview::facet_selection::note_drawn_held_over(true);
        assert_eq!(refused(&stage, "held over"), Hidden::NoFacetToHold);
        crate::gui::solid_preview::facet_selection::note_drawn_held_over(false);

        handles::refresh_handles(&stage.ui, &stage.ctx);
        assert!(model.get_handles_visible());
    });
}

/// The Diagram frame on screen, or the 3D one before it.
fn frame_of(stage: &Stage) -> crate::gui::solid_preview::preview_state::FrameGeometry {
    let held = stage.ctx.geometry.lock().expect("not poisoned").clone();
    held.expect("a frame has landed")
}

#[test]
fn the_diagram_names_its_own_reasons() {
    on_ui_thread(|| {
        {
            let stage = Stage::new("Diamond");
            stage.select(2);
            stage.land();
            let three_d = frame_of(&stage);
            stage.ui.global::<SolidPreviewModel>().set_view_mode(3);
            stage.replan();
            stage.land();
            let drawn = frame_of(&stage);
            let place = |frame| diagram::place(&stage.ui, &stage.ctx, frame);
            assert!(place(&drawn).is_ok());
            assert_eq!(place(&three_d).err(), Some(Hidden::FrameOfOtherView));
            stage
                .ui
                .global::<EditorModel>()
                .set_selected_tier_index(-1);
            assert_eq!(place(&drawn).err(), Some(Hidden::NothingSelected));
        }

        let stage = Stage::new("Diamond");
        let model = stage.ui.global::<ManipulateModel>();
        model.set_slice_mode(true);
        model.invoke_slice_begin(160.0, 150.0);
        model.invoke_slice_end(480.0, 170.0);
        assert!(model.get_provisional_active());
        stage.ui.global::<SolidPreviewModel>().set_view_mode(3);
        stage.replan();
        stage.land();
        let frame = frame_of(&stage);
        assert_eq!(
            diagram::place(&stage.ui, &stage.ctx, &frame).err(),
            Some(Hidden::SliceInDiagram)
        );
    });
}

mod gesture;
mod picture;
mod release;
pub(super) mod stage;
