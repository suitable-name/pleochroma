use super::*;
use crate::compare_view::{
    session::{
        CompareOrigin, CompareSession, CompareSide, KEEP_WAITS, MAX_SETTLE_POLLS, Renderer,
        TracedProgress,
        clamp_split_fraction, default_pose, figures_note_text, fitted_pose, orbit, pair_refusal,
        reduced_spp_note, resolve_metrics_material, sized_for_design, status_text,
        traced_may_start, traced_spp_for, traced_waits_for_layout, zoom,
    },
    strip::SessionMetrics,
};
use crate::compare_view::session::{
    SolveFailure, comparison_failed_text, picture_stopped_text, picture_unavailable_text,
};
use pleochroma_cut_core::MaterialSelection;
use pleochroma_solid::preview::{DEFAULT_MESH_BOUNDING_RADIUS, StoneGeometryBuf};
use std::f32::consts::FRAC_PI_2;

/// Samples per pixel for a traced comparison: the desktop's fixed traced quality.
const FULL_SPP: u32 = 48;

#[test]
fn the_figures_note_names_only_the_active_features() {
    assert_eq!(figures_note_text(false, false, false), None);
    assert_eq!(
        figures_note_text(true, false, false).as_deref(),
        Some("Figures ignore Inclusions.")
    );
    assert_eq!(
        figures_note_text(false, true, true).as_deref(),
        Some("Figures ignore Surface Finish and Play-of-Color.")
    );
    assert_eq!(
        figures_note_text(true, true, true).as_deref(),
        Some("Figures ignore Inclusions, Surface Finish and Play-of-Color.")
    );
}

#[test]
fn a_custom_materials_own_physics_is_in_the_compare_note() {
    use pleochroma::optics::{
        inclusions::{CrystalDir, CrystalFrame, Family, FamilyKind, bragg::StructureSpec},
        materials::GemMaterial,
    };
    use pleochroma_cut_core::{ConstraintTier, Design, PreformSpec, ScheduleMeta};

    let labradorite = GemMaterial::built_in()
        .iter()
        .find(|material| material.name == "Labradorite")
        .expect("Labradorite is built in");
    let structure = StructureSpec::default_for("Labradorite")
        .and_then(|spec| spec.resolve(labradorite))
        .expect("Labradorite has a structure");
    let families = [Family {
        kind: FamilyKind::Needle,
        dir: CrystalDir::AlongC,
        sigma: 0.2,
        p: 2,
        lobe: 0.05,
        rho: 0.0,
    }];
    let set = CrystalFrame::new(glam::Vec3::Y, None).resolve(&families);
    let custom = GemMaterial::new_custom("My Silky Stone", 1.77, 0.018, -0.008, [0.0; 3])
        .with_inclusions(set)
        .with_structure(structure);

    let mut design = Design::new(
        PreformSpec::block(2.0, 1.0, 4.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    );
    design.material.name = Some(custom.name.clone());
    let solved = design.solve().expect("every tier is pinned");
    let custom = [custom];
    let side = CompareSide::from_solved(
        &design,
        &solved,
        "Custom".to_owned(),
        crate::compare_view::session::resolve_side_material(&design, &custom),
    )
    .expect("one mast per tier");
    assert_eq!(side.figures_ignored, [true, false, true]);

    let unsolved = CompareSide::unsolved(
        &design,
        "Custom".to_owned(),
        "no solve".to_owned(),
        crate::compare_view::session::resolve_side_material(&design, &custom),
    );
    assert_eq!(unsolved.figures_ignored, [true, false, true]);
}

#[test]
fn the_failure_texts_name_the_switch_and_the_next_step() {
    let renderers = [Renderer::Solid, Renderer::Traced, Renderer::Ray];
    assert_eq!(
        renderers.map(Renderer::label),
        ["Solid", "Path-Traced", "Ray-Traced"]
    );
    assert_eq!(
        picture_stopped_text(Renderer::Traced),
        "The Path-Traced picture stopped after an internal error. Change the view to try again."
    );
    assert_eq!(
        picture_unavailable_text(Renderer::Ray, "no light."),
        "The Ray-Traced picture is unavailable: no light."
    );
    let origins = [
        (CompareOrigin::Retarget, "Change a setting to try again."),
        (CompareOrigin::Optimize, "Open the comparison again to retry."),
        (CompareOrigin::Snapshot, "Open the comparison again to retry."),
        (CompareOrigin::Variants, "Open the comparison again to retry."),
    ];
    let failures = [
        (SolveFailure::Stopped, "The comparison stopped after an internal error."),
        (SolveFailure::NotStarted, "The comparison could not be started."),
    ];
    for (origin, next) in origins {
        for (what, lost) in failures {
            let text = comparison_failed_text(what, origin);
            assert_eq!(text, format!("{lost} {next}"));
            for word in ["window", "preview", "traced view"] {
                assert!(!text.contains(word), "{text}");
            }
        }
    }
}

#[test]
fn a_pairs_refusals_name_their_side() {
    assert_eq!(pair_refusal([None, None]), None);
    assert_eq!(
        pair_refusal([None, Some("no".to_owned())]).as_deref(),
        Some("After: no")
    );
    assert_eq!(
        pair_refusal([Some("a".to_owned()), Some("b".to_owned())]).as_deref(),
        Some("Before: a; After: b")
    );
}

#[test]
fn a_session_of_two_solving_designs_keeps_labels_and_can_keep() {
    let session = CompareSession::build(
        input(round_brilliant(), "Current design"),
        input(round_brilliant_steeper_crown(), "Optimize candidate"),
        CompareOrigin::Optimize,
        START_POSE,
    );
    let (before, after) = pair(&session);
    assert_eq!(before.label, "Current design");
    assert_eq!(after.label, "Optimize candidate");
    assert!(before.is_solved() && after.is_solved());
    assert!(!before.stone.planes.is_empty() && !after.stone.planes.is_empty());
    assert_eq!(
        before.preform_planes,
        round_brilliant().preform.planes().len()
    );
    assert!(before.material.is_ok() && after.material.is_ok());
    assert!(session.can_keep());
    assert_eq!(
        status_text(Some(&session), Renderer::Solid, TracedProgress::Done, 48),
        "Solid View"
    );
}

#[test]
fn a_snapshot_session_never_offers_keep() {
    let session = CompareSession::build(
        input(round_brilliant(), "Snapshot"),
        input(round_brilliant(), "Current design"),
        CompareOrigin::Snapshot,
        START_POSE,
    );
    let (before, after) = pair(&session);
    assert!(before.is_solved() && after.is_solved());
    assert!(!session.can_keep());
    assert!(!CompareOrigin::Snapshot.offers_keep());
    assert!(CompareOrigin::Retarget.offers_keep());
}

#[test]
fn a_variants_session_never_offers_keep() {
    let session = CompareSession::build(
        input(round_brilliant(), "Variant \"Steeper\""),
        input(round_brilliant_steeper_crown(), "Current design"),
        CompareOrigin::Variants,
        START_POSE,
    );
    let (before, after) = pair(&session);
    assert_eq!(before.label, "Variant \"Steeper\"");
    assert_eq!(after.label, "Current design");
    assert!(before.is_solved() && after.is_solved());
    assert!(!session.can_keep());
    assert!(!CompareOrigin::Variants.offers_keep());
    assert!(CompareOrigin::Optimize.offers_keep());
}

#[test]
fn a_side_that_does_not_solve_blocks_keep_and_says_so() {
    let session = CompareSession::build(
        input(round_brilliant(), "Current design"),
        input(unsolvable_design(), "Retarget to Ruby (Shift)"),
        CompareOrigin::Retarget,
        START_POSE,
    );
    let (before, after) = pair(&session);
    assert!(before.is_solved());
    assert!(!after.is_solved());
    assert_eq!(after.stone, StoneGeometryBuf::default());
    assert!(!session.can_keep());
    let status = status_text(Some(&session), Renderer::Solid, TracedProgress::Done, 48);
    assert!(status.contains("After does not solve"), "{status}");
    assert!(!status.contains("Before does not solve"), "{status}");
}

#[test]
fn an_absent_side_is_neither_measured_nor_counted() {
    let side = || {
        Some(CompareSide::build(input(
            round_brilliant(),
            "side",
        )))
    };
    let waiting = TracedProgress::Rendering { side: 1 };
    let rows = [
        (side(), side(), true, "2"),
        (side(), None, false, "1"),
        (None, side(), false, "1"),
        (None, None, false, ""),
    ];
    for (before, after, keeps, count) in rows {
        let radius = before
            .iter()
            .chain(&after)
            .find_map(|side| side.bounding_radius)
            .unwrap_or(DEFAULT_MESH_BOUNDING_RADIUS);
        let session = CompareSession::assemble(before, after, CompareOrigin::Optimize, START_POSE);
        assert_eq!(session.can_keep(), keeps, "{count}");
        assert!((session.radius - radius).abs() < f64::EPSILON, "{count}");
        let text = |renderer, traced| status_text(Some(&session), renderer, traced, 48);
        let expected = |words: String| if count.is_empty() { String::new() } else { words };
        assert_eq!(
            text(Renderer::Solid, TracedProgress::Done),
            expected("Solid View".to_owned())
        );
        assert_eq!(
            text(Renderer::Traced, waiting),
            expected(format!("Tracing... 1 of {count}"))
        );
        assert_eq!(
            text(Renderer::Ray, waiting),
            expected(format!("Ray-Traced: tracing... 1 of {count}"))
        );
        assert_eq!(
            text(Renderer::Traced, TracedProgress::Done),
            expected("Traced (48 spp)".to_owned())
        );
    }

    let broken = CompareSession::assemble(
        None,
        Some(CompareSide::build(input(unsolvable_design(), "after"))),
        CompareOrigin::Optimize,
        START_POSE,
    );
    let status = status_text(Some(&broken), Renderer::Solid, TracedProgress::Done, 48);
    assert!(status.contains("After does not solve: "), "{status}");
    assert!(!status.contains("Before"), "{status}");
}

/// What stands on one side of a comparison.
#[derive(Clone, Copy)]
enum Stone {
    Good,
    Broken,
    Missing,
}

/// One sentence per cause, in a fixed order, and `can_keep` follows it.
#[test]
fn a_comparison_says_why_nothing_can_be_applied() {
    use CompareOrigin::{Optimize, Retarget, Snapshot, Variants};
    const SHOWS_ONLY: &str = "This comparison only shows two stones.";
    const PICK: &str = "Pick a candidate first.";
    const MISSING: &str =
        "The design it is compared with is missing, so the change cannot be judged.";
    const AFTER_BROKEN: &str = "The changed design does not solve, so there is nothing to apply.";
    const BEFORE_BROKEN: &str =
        "The design it is compared with does not solve, so the change cannot be judged.";
    let side = |stone| match stone {
        Stone::Good => Some(CompareSide::build(input(round_brilliant(), "good"))),
        Stone::Broken => Some(CompareSide::build(input(unsolvable_design(), "broken"))),
        Stone::Missing => None,
    };
    let rows = [
        (Optimize, Stone::Good, Stone::Good, None),
        (Snapshot, Stone::Good, Stone::Good, Some(SHOWS_ONLY)),
        (Variants, Stone::Good, Stone::Good, Some(SHOWS_ONLY)),
        (Snapshot, Stone::Good, Stone::Missing, Some(SHOWS_ONLY)),
        (Retarget, Stone::Good, Stone::Missing, Some(PICK)),
        (Retarget, Stone::Missing, Stone::Missing, Some(PICK)),
        (Retarget, Stone::Broken, Stone::Missing, Some(PICK)),
        (Retarget, Stone::Missing, Stone::Good, Some(MISSING)),
        (Retarget, Stone::Missing, Stone::Broken, Some(MISSING)),
        (Retarget, Stone::Good, Stone::Broken, Some(AFTER_BROKEN)),
        (Retarget, Stone::Broken, Stone::Broken, Some(AFTER_BROKEN)),
        (Optimize, Stone::Broken, Stone::Good, Some(BEFORE_BROKEN)),
    ];
    for (row, (origin, before, after, problem)) in rows.into_iter().enumerate() {
        let session = CompareSession::assemble(side(before), side(after), origin, START_POSE);
        assert_eq!(session.keep_problem(), problem, "row {row}");
        assert_eq!(session.can_keep(), row == 0, "row {row}");
    }
    assert_eq!(KEEP_WAITS, "Available when both stones are solved.");
}

#[test]
fn status_reports_solving_and_traced_progress() {
    assert_eq!(
        status_text::<CompareSide>(None, Renderer::Traced, TracedProgress::Waiting, 48),
        "Solving both sides..."
    );
    let session = CompareSession::build(
        input(round_brilliant(), "a"),
        input(round_brilliant(), "b"),
        CompareOrigin::Retarget,
        START_POSE,
    );
    let rendering = TracedProgress::Rendering { side: 2 };
    assert_eq!(
        status_text(Some(&session), Renderer::Traced, rendering, 48),
        "Tracing... 2 of 2"
    );
    assert_eq!(
        status_text(Some(&session), Renderer::Traced, TracedProgress::Done, 48),
        "Traced (48 spp)"
    );
}

#[test]
fn an_unresolvable_material_is_refused_not_substituted() {
    let mut design = round_brilliant();
    design.material = MaterialSelection {
        name: Some("Unobtainium".to_string()),
        ..MaterialSelection::default()
    };
    assert!(resolve_side_material(&design, &[]).is_err());
    assert!(resolve_side_material(&round_brilliant(), &[]).is_ok());
}

#[test]
fn orbit_turns_both_axes_and_clamps_pitch_at_the_poles() {
    let turned = orbit(START_POSE, 10.0, 10.0);
    assert!((turned.yaw - (START_POSE.yaw - 0.08)).abs() < 1e-6);
    assert!((turned.pitch - (START_POSE.pitch + 0.08)).abs() < 1e-6);
    assert!((turned.distance - START_POSE.distance).abs() < f32::EPSILON);
    assert!((orbit(START_POSE, 0.0, 10_000.0).pitch - FRAC_PI_2).abs() < f32::EPSILON);
    assert!((orbit(START_POSE, 0.0, -10_000.0).pitch + FRAC_PI_2).abs() < f32::EPSILON);
}

#[test]
fn zoom_clamps_distance_to_the_sessions_own_bounds() {
    let radius = 1.5;
    let (min, max) = orbit_distance_bounds(radius);
    assert!((zoom(START_POSE, 1.0e6, radius).distance - min).abs() < f32::EPSILON);
    assert!((zoom(START_POSE, -1.0e6, radius).distance - max).abs() < f32::EPSILON);
    let small = zoom(START_POSE, 100.0, radius);
    assert!((small.distance - (START_POSE.distance - 0.2)).abs() < 1e-5);
    assert!((small.yaw - START_POSE.yaw).abs() < f32::EPSILON);
}

#[test]
fn the_reset_pose_is_the_front_view_inside_the_zoom_bounds() {
    let radius = 1.5;
    let (min, max) = orbit_distance_bounds(radius);
    let pose = default_pose(radius);
    assert!(pose.yaw.abs() < f32::EPSILON && pose.pitch.abs() < f32::EPSILON);
    assert!(pose.distance >= min && pose.distance <= max);
}

#[test]
fn split_fraction_clamps_and_nan_falls_back_to_the_centre() {
    assert!((clamp_split_fraction(-0.3)).abs() < f32::EPSILON);
    assert!((clamp_split_fraction(1.7) - 1.0).abs() < f32::EPSILON);
    assert!((clamp_split_fraction(0.25) - 0.25).abs() < f32::EPSILON);
    assert!((clamp_split_fraction(f32::NAN) - 0.5).abs() < f32::EPSILON);
}

#[test]
fn a_stale_frame_is_dropped_and_solid_never_paints_over_traced() {
    let mut book = FrameBook::default();
    let first = book.bump();
    let second = book.bump();
    let third = book.bump();
    assert_ne!(first, second);
    // An orbit drag moved on while a solid pair was rendering: the pair still lands,
    // because it is newer than anything on screen, so the picture follows the drag...
    assert!(book.accept(FrameKind::Solid, second, Renderer::Solid));
    assert!(book.overlay_fits(second));
    // ...but a pair older than the one shown never does, nor does its layer.
    assert!(!book.accept(FrameKind::Solid, first, Renderer::Solid));
    assert!(!book.overlay_fits(first));
    // A traced frame issued for an older view is dropped.
    assert!(!book.accept(FrameKind::Traced, second, Renderer::Traced));
    // A traced frame is dropped once the cutter switched back to Solid.
    assert!(!book.accept(FrameKind::Traced, third, Renderer::Solid));
    // The current solid pair lands, then the traced pair replaces it...
    assert!(book.accept(FrameKind::Solid, third, Renderer::Traced));
    assert!(book.accept(FrameKind::Traced, third, Renderer::Traced));
    // ...and a late solid pair for the same view no longer paints over it, though its
    // difference layer still describes the view on screen.
    assert!(!book.accept(FrameKind::Solid, third, Renderer::Traced));
    assert!(book.overlay_fits(third));
    assert!(!book.overlay_fits(second));
    // A new view starts clean.
    let fourth = book.bump();
    assert_eq!(book.generation(), fourth);
    assert!(book.accept(FrameKind::Solid, fourth, Renderer::Traced));
}

/// The freeze this guards against: during a drag every pointer move starts a new view
/// before the previous pair is rendered, so every pair arrives one view late.
///
/// Each one must still land, or the picture stands still until the button is released.
#[test]
fn a_drag_that_outruns_the_solid_worker_still_moves_the_picture() {
    let mut book = FrameBook::default();
    let mut issued = book.bump();
    for _ in 0..5 {
        let next = book.bump();
        assert!(book.accept(FrameKind::Solid, issued, Renderer::Solid));
        assert!(book.overlay_fits(issued));
        issued = next;
    }
    // The release: the last pair is current and lands too.
    assert!(book.accept(FrameKind::Solid, issued, Renderer::Solid));
    assert_eq!(issued, book.generation());
}

#[test]
fn the_session_radius_is_the_larger_of_the_two_and_symmetric() {
    let ab = CompareSession::build(
        input(round_brilliant(), "a"),
        input(round_brilliant_steeper_crown(), "b"),
        CompareOrigin::Retarget,
        START_POSE,
    );
    let ba = CompareSession::build(
        input(round_brilliant_steeper_crown(), "b"),
        input(round_brilliant(), "a"),
        CompareOrigin::Retarget,
        START_POSE,
    );
    let (before, after) = pair(&ab);
    let (r_before, r_after) = (
        before.bounding_radius.expect("closes"),
        after.bounding_radius.expect("closes"),
    );
    assert!((ab.radius - r_before.max(r_after)).abs() < f64::EPSILON);
    assert!((ab.radius - ba.radius).abs() < f64::EPSILON);
    // A side that does not close falls back to the other's radius.
    let one = CompareSession::build(
        input(round_brilliant(), "a"),
        input(unsolvable_design(), "b"),
        CompareOrigin::Retarget,
        START_POSE,
    );
    assert!((one.radius - r_before).abs() < f64::EPSILON);
}

#[test]
fn the_start_pose_fits_the_larger_radius_and_keeps_a_wider_view() {
    let radius = 3.0;
    let (min, max) = orbit_distance_bounds(radius);
    let fit = fit_distance_for_radius(radius);
    let near = fitted_pose(START_POSE, radius);
    assert!(
        near.distance >= fit.clamp(min, max) - 1e-4,
        "pulled out to fit"
    );
    assert!((near.yaw - START_POSE.yaw).abs() < f32::EPSILON);
    let far = CameraPose {
        distance: fit * 1.3,
        ..START_POSE
    };
    assert!((fitted_pose(far, radius).distance - far.distance).abs() < 1e-4);
    let huge = CameraPose {
        distance: 1.0e6,
        pitch: 9.0,
        ..START_POSE
    };
    let clamped = fitted_pose(huge, radius);
    assert!((clamped.distance - max).abs() < 1e-3);
    assert!((clamped.pitch - FRAC_PI_2).abs() < f32::EPSILON);
    let larger = fitted_pose(START_POSE, 5.0).distance;
    assert!(
        larger > near.distance,
        "a wider stone fits from further out"
    );
}

#[test]
fn traced_never_starts_while_the_button_is_held() {
    assert!(!traced_may_start(true));
    assert!(traced_may_start(false));
}

#[test]
fn a_layout_switch_makes_the_trace_wait_for_the_new_slot_size_but_only_briefly() {
    // No switch pending: trace right away.
    assert!(!traced_waits_for_layout(false, 0));
    // A switch whose size push has not arrived: wait, up to the cap.
    assert!(traced_waits_for_layout(true, 0));
    assert!(traced_waits_for_layout(true, MAX_SETTLE_POLLS - 1));
    // A layout that kept its size never pushes one: trace anyway after the cap.
    assert!(!traced_waits_for_layout(true, MAX_SETTLE_POLLS));
}

#[test]
fn the_selected_renderer_index_maps_to_the_renderer_that_renders() {
    // Both layout directions re-read this index, so Path traced stays traced.
    assert_eq!(Renderer::from_index(1), Renderer::Traced);
    assert_eq!(Renderer::from_index(0), Renderer::Solid);
    assert_eq!(Renderer::from_index(2), Renderer::Ray);
    assert_eq!(Renderer::from_index(-1), Renderer::Solid);
    assert_eq!(Renderer::from_index(3), Renderer::Solid);
}

/// The picture and the figures of a side share one material decision.
///
/// A design that names nothing is rated as the built-in its schedule index matches; one
/// that matches nothing is refused for both, with no figures measured in a substituted
/// material.
#[test]
fn a_side_with_no_usable_material_is_refused_for_the_picture_and_the_figures() {
    let named = round_brilliant();
    assert_eq!(
        resolve_side_material(&named, &[])
            .expect("Diamond resolves")
            .name(),
        "Diamond"
    );
    // Between two built-ins: refused, and the side carries the editor's sentence.
    let mut nameless = round_brilliant();
    nameless.material = MaterialSelection::none();
    nameless.meta.refractive_index = 2.05;
    let reason = resolve_side_material(&nameless, &[]).expect_err("no species matches 2.05");
    let session = CompareSession::build(
        input(nameless.clone(), "Nameless"),
        input(round_brilliant(), "Named"),
        CompareOrigin::Optimize,
        START_POSE,
    );
    assert_eq!(pair(&session).0.material.as_ref().err(), Some(&reason));
    assert_eq!(SessionMetrics::measure(&session).strip(10).note, reason);
    // Near sapphire: rated as the sapphire the index matches, not as Diamond.
    nameless.meta.refractive_index = 1.76;
    let guessed = resolve_side_material(&nameless, &[]).expect("the index matches Sapphire");
    assert_eq!(guessed.name(), "Sapphire");
}

/// A compare side traces and measures the material the render builds for the design's girdle
/// width (`material_for_stone_oriented`).
///
/// An unsized design gets only the face-up calibration scale.
#[test]
fn a_compare_side_traces_and_measures_the_sized_material() {
    let mut design = round_brilliant();
    design.girdle_diameter_mm = Some(10.87);
    let session = CompareSession::build(
        input(design.clone(), "Sized"),
        input(round_brilliant(), "Unsized"),
        CompareOrigin::Optimize,
        START_POSE,
    );
    let (side, unsized_side) = pair(&session);
    let bare = resolve_side_material(&design, &[]).expect("Diamond resolves");
    let sized = sized_for_design(&bare, &design, &side.stone.planes);
    assert_eq!(
        side.material.as_ref().expect("Diamond resolves"),
        &sized,
        "the traced material is the rated one the figures are measured in"
    );
    assert_eq!(
        resolve_metrics_material(&design, &side.stone.planes, &[]).expect("Diamond resolves"),
        sized,
        "the figures measure the same sized material"
    );
    let face_up = pleochroma::render_setup::MODEL_UNIT_FACE_UP_PATH;
    assert!((sized.absorption_path_scale - 10.87 / 7.0 / face_up).abs() < 1e-6);
    // No girdle width: only the face-up calibration scale (the 7 mm look).
    let unsized_expected = pleochroma::optics::materials::GemMaterial::diamond()
        .with_absorption_path_scale(1.0 / face_up);
    assert_eq!(
        unsized_side.material.as_ref().expect("Diamond resolves"),
        &unsized_expected
    );
}

#[test]
fn only_a_slow_concave_side_gets_fewer_samples() {
    // A planar side always traces at full quality, however slow.
    assert_eq!(traced_spp_for(FULL_SPP, false, Some(30.0)), FULL_SPP);
    // A concave side does until it has been measured slow.
    assert_eq!(traced_spp_for(FULL_SPP, true, None), FULL_SPP);
    assert_eq!(
        traced_spp_for(
            FULL_SPP,
            true,
            Some(crate::compare_view::session::SLOW_TRACED_SIDE_SECS)
        ),
        FULL_SPP,
        "exactly at the limit is not over it"
    );
    assert_eq!(
        traced_spp_for(
            FULL_SPP,
            true,
            Some(crate::compare_view::session::SLOW_TRACED_SIDE_SECS + 0.1)
        ),
        FULL_SPP / 2
    );
    assert_eq!(
        traced_spp_for(1, true, Some(99.0)),
        1,
        "never below one sample"
    );
}

#[test]
fn the_status_names_a_reduced_side_and_is_silent_at_full_quality() {
    assert_eq!(reduced_spp_note([FULL_SPP, FULL_SPP], FULL_SPP), None);
    let note = reduced_spp_note([FULL_SPP, FULL_SPP / 2], FULL_SPP).expect("reduced");
    assert!(note.contains("After") && !note.contains("Before"), "{note}");
    assert!(note.contains(&format!("{} spp", FULL_SPP / 2)), "{note}");
}
