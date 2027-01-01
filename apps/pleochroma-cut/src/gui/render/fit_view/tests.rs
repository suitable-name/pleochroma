use super::{
    DEFAULT_POSE, FreeBand, Framing, PlanarRadiusCache, PlanesOwner, RenderContext,
    StoneGeometryBuf, band_shift, fit_radius, is_unframed_stand_in, is_unzoomed,
    note_auto_framed, picture_for_mode, planar_bounding_radius, ratio, read_frame_radius, reframe,
    shown_picture,
};
use pleochroma_solid::preview::camera::fit_distance_for_view;
use std::{
    cell::Cell,
    sync::{Arc, Mutex},
};

/// A wanted shift of zero is a target like any other, so a stone offset by one-sided overlays
/// is moved back when they go; only a band too small to frame into (or a picture with no size)
/// is "leave it alone".
#[test]
fn a_band_that_wants_the_stone_centred_is_a_target_and_a_tiny_band_is_not() {
    assert_eq!(
        band_shift(FreeBand::new(1000.0, 600.0, 0.0, 0.0)),
        Some(0.0)
    );
    assert_eq!(
        band_shift(FreeBand::new(1000.0, 600.0, 60.0, 60.0)),
        Some(0.0)
    );
    let offset = band_shift(FreeBand::new(1000.0, 600.0, 120.0, 0.0)).expect("a usable band");
    assert!((offset - 0.2).abs() < 1e-6, "{offset}");
    assert_eq!(band_shift(FreeBand::new(1000.0, 600.0, 300.0, 100.0)), None);
    assert_eq!(band_shift(FreeBand::new(0.0, 600.0, 0.0, 0.0)), None);
    assert_eq!(band_shift(FreeBand::new(f32::NAN, 600.0, 0.0, 0.0)), None);
}

#[test]
fn the_same_plane_set_is_measured_once() {
    let planes = Arc::new(vec![1_u8]);
    let mut cache = PlanarRadiusCache::default();
    let calls = Cell::new(0);
    let measure = |cache: &mut PlanarRadiusCache<Vec<u8>>, planes: &Arc<Vec<u8>>| {
        cache.get_or_measure(planes, || {
            calls.set(calls.get() + 1);
            Some(1.5)
        })
    };
    assert_eq!(measure(&mut cache, &planes), Some(1.5));
    assert_eq!(measure(&mut cache, &planes), Some(1.5));
    assert_eq!(calls.get(), 1);
}

#[test]
fn a_new_plane_set_is_measured_again_even_when_equal() {
    let first = Arc::new(vec![1_u8]);
    let second = Arc::new(vec![1_u8]);
    let mut cache = PlanarRadiusCache::default();
    assert_eq!(cache.get_or_measure(&first, || Some(1.0)), Some(1.0));
    assert_eq!(cache.get_or_measure(&second, || Some(2.0)), Some(2.0));
    // The cache now describes the second set.
    assert_eq!(
        cache.get_or_measure(&second, || panic!("cached")),
        Some(2.0)
    );
}

#[test]
fn a_plane_set_that_closes_nothing_is_cached_too() {
    let planes = Arc::new(Vec::<u8>::new());
    let mut cache = PlanarRadiusCache::default();
    assert_eq!(cache.get_or_measure(&planes, || None), None);
    assert_eq!(cache.get_or_measure(&planes, || panic!("cached")), None);
}

#[test]
fn the_traced_picture_fits_the_stone_the_tracer_holds() {
    // A stale, smaller frame radius (the worker drew another stone last) loses ...
    assert!((fit_radius(Some(1.4), 0.8, true) - 1.4).abs() < 1e-12);
    // ... and so does a stale, larger one.
    assert!((fit_radius(Some(1.4), 2.0, true) - 1.4).abs() < 1e-12);
}

#[test]
fn the_solid_picture_keeps_the_larger_drawn_stone() {
    // The Cut slider's partly cut stone is bigger than the finished one.
    assert!((fit_radius(Some(1.4), 2.0, false) - 2.0).abs() < 1e-12);
    assert!((fit_radius(Some(1.4), 0.8, false) - 1.4).abs() < 1e-12);
}

#[test]
fn planes_that_close_nothing_fall_back_to_the_drawn_frame() {
    assert!((fit_radius(None, 0.9, true) - 0.9).abs() < 1e-12);
    assert!((fit_radius(None, 0.9, false) - 0.9).abs() < 1e-12);
}

/// A zoom or a Fit after a thread panicked while it held the frame radius still reads the
/// radius and can store a new one, as the other readers of that lock do.
///
/// Fails when the read unwraps the lock: a poisoned one panics.
#[test]
fn a_poisoned_bounding_radius_lock_still_gives_the_radius() {
    let radius = Arc::new(Mutex::new(2.5_f64));
    let held = Arc::clone(&radius);
    let joined = std::thread::spawn(move || {
        let _guard = held.lock().expect("the lock is free");
        panic!("poison the bounding radius lock");
    })
    .join();
    assert!(joined.is_err());
    assert!(radius.is_poisoned());
    assert!((read_frame_radius(&radius, None, false) - 2.5).abs() < 1e-12);
    assert!((read_frame_radius(&radius, Some(1.4), true) - 1.4).abs() < 1e-12);
    assert!((read_frame_radius(&radius, None, false) - 1.4).abs() < 1e-12);
}

#[test]
fn only_the_stand_in_at_the_default_distance_is_framed() {
    let default = DEFAULT_POSE.distance;
    assert!(is_unframed_stand_in(PlanesOwner::Builtin, default));
    // A zoom the cutter chose, or any stone but the stand-in, is left alone.
    assert!(!is_unframed_stand_in(PlanesOwner::Builtin, default + 0.5));
    assert!(!is_unframed_stand_in(
        PlanesOwner::Editor { generation: 1 },
        default
    ));
}

#[test]
fn the_stand_in_fits_further_out_than_the_default_pose() {
    let planes = pleochroma::geometry::cuts::StandardGemCuts::standard_round_brilliant();
    let radius = planar_bounding_radius(&StoneGeometryBuf {
        planes,
        ..StoneGeometryBuf::default()
    })
    .expect("the built-in round brilliant closes");
    assert!(fit_distance_for_view(radius, 1.0) > DEFAULT_POSE.distance);
}

#[test]
fn only_a_camera_the_app_placed_counts_as_unzoomed() {
    use pleochroma_solid::preview::camera::RESET_POSE;
    assert!(
        is_unzoomed(RESET_POSE.distance),
        "the default pose, which Reset Camera restores"
    );
    assert!(
        !is_unzoomed(DEFAULT_POSE.distance + 0.7),
        "a wheel zoom or a Fit is the cutter's"
    );
    note_auto_framed(3.9);
    assert!(is_unzoomed(3.9), "where the last load framed the stone");
    assert!(!is_unzoomed(3.2));
    assert!(is_unzoomed(DEFAULT_POSE.distance));
}

#[test]
fn a_letterboxed_image_counts_the_covers_that_reach_into_it() {
    // The solid raster fills the viewport.
    assert_eq!(
        shown_picture((1000.0, 600.0), (120.0, 30.0), None),
        FreeBand::new(1000.0, 600.0, 120.0, 30.0)
    );
    // A 2:1 image in a 1000 x 600 viewport is 1000 x 500 with 50 px bars above and below.
    let FreeBand {
        width,
        height,
        top,
        bottom,
    } = shown_picture((1000.0, 600.0), (120.0, 30.0), Some(2.0));
    assert!((width - 1000.0).abs() < 1e-3 && (height - 500.0).abs() < 1e-3);
    assert!((top - 70.0).abs() < 1e-3 && bottom.abs() < 1e-3);
    // A viewport not laid out yet leaves the image's own aspect.
    assert_eq!(
        shown_picture((0.0, 0.0), (120.0, 30.0), Some(1.5)),
        FreeBand::new(1.5, 1.0, 0.0, 0.0)
    );
}

/// Every framing takes the band of the letterboxed traced image in a traced mode and the
/// whole viewport in Solid.
#[test]
fn a_traced_mode_frames_the_letterboxed_image_and_the_solid_mode_the_viewport() {
    use crate::gui::view_modes::EditViewMode;
    let (view, covers) = ((1000.0, 600.0), (0.0, 0.0));
    let render = (2000, 1000);
    let traced = picture_for_mode(EditViewMode::PathTraced, render, view, covers);
    assert!(
        (traced.width - 1000.0).abs() < 1e-3 && (traced.height - 500.0).abs() < 1e-3,
        "a 2:1 image in a 1000 x 600 viewport is 1000 x 500: {traced:?}"
    );
    let ray = picture_for_mode(EditViewMode::RayTraced, render, view, covers);
    assert_eq!(ray, traced, "both traced modes letterbox alike");
    let whole = FreeBand::new(1000.0, 600.0, 0.0, 0.0);
    for mode in [EditViewMode::PathTraced, EditViewMode::RayTraced] {
        assert_ne!(picture_for_mode(mode, render, view, covers), whole);
    }
    assert!(
        !EditViewMode::Solid.is_traced(),
        "the solid mode fills the viewport"
    );
    assert_eq!(
        picture_for_mode(EditViewMode::Solid, render, view, covers),
        whole
    );
}

/// The radius measured apart gives the framing `auto_frame_distance` gives, and a zoom
/// keeps the camera for both.
#[test]
fn a_radius_and_a_framing_say_what_the_whole_did() {
    use super::{auto_frame_distance, framing_of, stone_radius};
    use crate::MainWindow;
    use pleochroma_cut_core::{ConstraintTier, Design, PreformSpec, ScheduleMeta};

    pleochroma_cut_ui_units::on_ui_thread(|| {
        let design = Design::new(
            PreformSpec::block(2.0, 1.0, 2.0),
            ScheduleMeta::standard_round_brilliant(),
            ConstraintTier::standard_round_brilliant(),
        );
        let solved = design.solve().expect("it solves");
        let planes = pleochroma_editor::solve_policy::design_to_gpu_planes_from_solved(
            &design, &solved,
        );
        let radius = stone_radius(&planes).expect("the stone closes");
        let whole = planar_bounding_radius(&StoneGeometryBuf {
            planes: planes.clone(),
            ..StoneGeometryBuf::default()
        })
        .expect("the stone closes");
        assert!((radius - whole).abs() < 1e-12);
        assert_eq!(stone_radius(&[]), None);

        let ui = MainWindow::new().expect("the window is built");
        let render_ctx = Arc::new(Mutex::new(RenderContext::default()));
        let framed = framing_of(&ui, &render_ctx, radius);
        assert!(framed.is_some());
        assert_eq!(
            framed.map(|f| (f.distance, f.shift)),
            auto_frame_distance(&ui, &render_ctx, &planes).map(|f| (f.distance, f.shift))
        );
        render_ctx.lock().expect("locks").distance = 9.0;
        assert!(framing_of(&ui, &render_ctx, radius).is_none());
        assert!(auto_frame_distance(&ui, &render_ctx, &planes).is_none());
    });
}

#[test]
fn an_unsized_picture_counts_as_square() {
    assert!((ratio(0.0, 400.0) - 1.0).abs() < 1e-6);
    assert!((ratio(800.0, 400.0) - 2.0).abs() < 1e-6);
}

/// The framing of the stone of a default context in `band`.
fn stand_in_framing(band: FreeBand) -> Framing {
    let radius = planar_bounding_radius(&StoneGeometryBuf {
        planes: RenderContext::default().active_planes.as_ref().clone(),
        ..StoneGeometryBuf::default()
    })
    .expect("it closes");
    Framing::of(radius, band)
}

/// What a test sets of the context a framing works on; everything else is the default.
fn picture(owner: PlanesOwner, distance: f32, frame_shift: f32) -> Mutex<RenderContext> {
    Mutex::new(RenderContext {
        planes_owner: owner,
        distance,
        frame_shift,
        dirty: false,
        ..RenderContext::default()
    })
}

/// The camera of a context after a framing.
struct Camera {
    distance: f32,
    shift: f32,
    dirty: bool,
}

fn camera(ctx: &Mutex<RenderContext>) -> Camera {
    let live = RenderContext::lock(ctx);
    let camera = Camera {
        distance: live.distance,
        shift: live.frame_shift,
        dirty: live.dirty,
    };
    drop(live);
    camera
}

fn assert_camera(seen: &Camera, distance: f32, shift: f32, dirty: bool) {
    assert_eq!(seen.distance.to_bits(), distance.to_bits(), "distance");
    assert_eq!(seen.shift.to_bits(), shift.to_bits(), "shift {}", seen.shift);
    assert_eq!(seen.dirty, dirty, "dirty");
}

#[test]
fn the_camera_of_a_job_view_is_never_framed_by_the_app() {
    let band = FreeBand::new(1000.0, 600.0, 200.0, 0.0);
    let want = stand_in_framing(band);
    let start = want.distance + 2.0;
    let calls = Cell::new(0);
    let framed_once = |ctx: &Mutex<RenderContext>| {
        note_auto_framed(start);
        calls.set(0);
        reframe(ctx, |_| {
            calls.set(calls.get() + 1);
            band
        });
    };

    let job = picture(PlanesOwner::Job { job_id: 7 }, start, 0.0);
    framed_once(&job);
    assert_camera(&camera(&job), start, 0.0, false);
    assert_eq!(calls.get(), 0, "no band is asked for a job's picture");
    assert!(is_unzoomed(start), "the mark stays");

    let editor = picture(PlanesOwner::Editor { generation: 1 }, start, 0.0);
    framed_once(&editor);
    assert_camera(&camera(&editor), want.distance, want.shift, true);
    assert_eq!(calls.get(), 1);
    assert!(is_unzoomed(want.distance));
}

#[test]
fn a_shift_in_a_job_view_is_not_followed() {
    let usable = FreeBand::new(1000.0, 600.0, 200.0, 0.0);
    let small = FreeBand::new(1000.0, 600.0, 300.0, 290.0);
    let job = PlanesOwner::Job { job_id: 7 };
    let editor = PlanesOwner::Editor { generation: 1 };
    note_auto_framed(3.9);
    let framed = |owner: PlanesOwner, shift: f32, band: FreeBand| {
        let ctx = picture(owner, 5.0, shift);
        reframe(&ctx, |_| band);
        camera(&ctx)
    };

    assert_camera(&framed(job, 0.1, usable), 5.0, 0.1, false);
    let followed = framed(editor, 0.1, usable);
    assert_eq!(followed.distance.to_bits(), 5.0_f32.to_bits());
    assert!((followed.shift - 1.0 / 3.0).abs() < 1e-6, "{}", followed.shift);
    assert!(followed.dirty);
    assert_camera(&framed(editor, 0.0, usable), 5.0, 0.0, false);
    assert_camera(&framed(editor, 0.1, small), 5.0, 0.1, false);
}

#[test]
fn a_framing_that_is_right_already_changes_nothing() {
    let band = FreeBand::new(1000.0, 600.0, 200.0, 0.0);
    let want = stand_in_framing(band);
    let start = want.distance + 2.0;
    let editor = PlanesOwner::Editor { generation: 1 };

    let right = picture(editor, start, 0.0);
    note_auto_framed(start);
    reframe(&right, |_| band);
    RenderContext::lock(&right).dirty = false;
    reframe(&right, |_| band);
    assert_camera(&camera(&right), want.distance, want.shift, false);

    let open = picture(editor, start, 0.0);
    RenderContext::lock(&open).active_planes = Arc::new(Vec::new());
    RenderContext::lock(&open).dirty = false;
    note_auto_framed(start);
    reframe(&open, |_| band);
    assert_camera(&camera(&open), start, 0.0, false);

    let moved = picture(editor, start, 0.0);
    note_auto_framed(start);
    reframe(&moved, |_| {
        RenderContext::lock(&moved).distance = start + 3.0;
        band
    });
    let after = camera(&moved);
    assert_eq!(after.distance.to_bits(), (start + 3.0).to_bits());
    assert_eq!(after.shift.to_bits(), 0.0_f32.to_bits());
    assert!(is_unzoomed(start), "the mark stays where it was");
}
