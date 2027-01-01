//! Tests for the shared surface finish data: the Tier tab section, the Show Surface Finish
//! marks and the Faceting Machine figure.

mod facet_refusal;
mod finish_rule;
mod lap_bounds;

use super::{
    machine::{CENTRE, CUSTOM_PRESET, PRESETS, TICK_HALF, scratch_ticks},
    *,
};
use crate::{
    EditorSession, guide::lesson_start_spec, manipulate::ScreenSize,
    test_support::tier_with_indices,
};
use glam::Vec3;
use pleochroma::{
    geometry::meet_solver::MeetConstraint,
    optics::raytracer::{
        Camera, DEFAULT_FOV_DEG,
        surface::{FacetSurface, FacetingMachine, PolishPreset, SweepRange},
    },
};
use pleochroma_cut_core::{ConstraintTier, Edit, SurfaceFinish, SurfaceGrade, TierSurface};

/// A session on the startup design with one tier carrying `indices`.
fn session_with_one_tier(indices: &[f64]) -> EditorSession {
    let mut session = EditorSession::fresh();
    session.design.tiers.push(tier_with_indices(
        "P1",
        -40.0,
        indices,
        MeetConstraint::MeetExisting,
    ));
    session
}

#[test]
fn the_menu_lists_every_grade_in_order() {
    let labels = grade_labels();
    assert_eq!(labels.len(), 8);
    assert_eq!(labels[0], "Ideal");
    assert_eq!(labels[5], "Ground (Fine)");
    assert_eq!(labels[6], "Ground (Coarse)");
    assert_eq!(labels[7], "Custom");
    for (position, grade) in SurfaceGrade::ALL.into_iter().enumerate() {
        let index = i32::try_from(position).expect("a small index");
        assert_eq!(grade_at(index), Some(grade));
        assert_eq!(grade_index(grade), index);
    }
    assert_eq!(grade_at(-1), None);
    assert_eq!(grade_at(8), None);
}

#[test]
fn facet_option_names_start_with_follow_tier_then_every_grade() {
    let names = facet_option_names();
    assert_eq!(names.len(), 9);
    assert_eq!(names[0], FOLLOW_TIER);
    assert_eq!(names[0], "Follow Tier");
    assert_eq!(names[8], "Custom");
    assert_eq!(&names[1..], grade_labels().as_slice());
}

#[test]
fn surface_edit_is_none_for_the_stored_surface_and_some_for_a_new_one() {
    let mut session = EditorSession::from_template(lesson_start_spec(5), 5);
    let commercial = tier_with_finish(None, SurfaceFinish::of_grade(SurfaceGrade::Commercial));
    assert!(surface_edit(&session.design, 0, None).is_none());
    let edit = surface_edit(&session.design, 0, commercial.clone()).expect("a new finish");
    assert!(matches!(edit, Edit::SetTierSurface { index: 0, .. }));
    session.apply(edit).expect("the surface applies");
    assert!(surface_edit(&session.design, 0, commercial.clone()).is_none());
    let out_of_range = session.design.tiers.len();
    assert!(surface_edit(&session.design, out_of_range, commercial).is_none());
}

#[test]
fn a_surface_edit_through_the_session_is_one_undo_step() {
    let mut session = EditorSession::from_template(lesson_start_spec(5), 5);
    let surface = tier_with_finish(None, SurfaceFinish::of_grade(SurfaceGrade::Mirror));
    let edit = surface_edit(&session.design, 0, surface).expect("a new finish");
    session.apply(edit).expect("the surface applies");
    assert!(session.design.tier_surface(0).is_some());
    assert!(
        session.undo().expect("undo").is_some(),
        "one step undoes it"
    );
    assert!(session.design.tier_surface(0).is_none());
    assert!(session.redo().expect("redo").is_some());
    assert_eq!(
        session.design.tier_surface(0).map(|s| s.finish.grade),
        Some(SurfaceGrade::Mirror)
    );
}

#[test]
fn the_section_of_an_empty_design_is_quiet() {
    let empty = EditorSession::fresh().design;
    assert_eq!(empty.tiers, [] as [ConstraintTier; 0]);
    for tier in [None, Some(0)] {
        let section = surface_section(&empty, tier, 3);
        assert_eq!(section.grade, 0);
        assert!(!section.is_custom && !section.directional);
        assert_eq!(section.facet_labels, [] as [String; 0]);
        assert_eq!(section.facet_pick, 0);
        assert_eq!(section.facet_option, 0);
        assert_eq!(section.summary, "");
    }
}

#[test]
fn stored_facet_position_maps_a_row_back_to_the_stored_index() {
    let mut design = EditorSession::fresh().design;
    design.tiers.push(tier_with_indices(
        "C1",
        40.0,
        &[12.1, 24.0],
        MeetConstraint::MeetExisting,
    ));
    let tooth = stored_facet_position(&design, 0, 12.1_f32).expect("the stored tooth");
    assert_eq!(tooth.to_bits(), 12.1_f64.to_bits());
    assert_eq!(stored_facet_position(&design, 0, 24.0_f32), Some(24.0));
    assert_eq!(stored_facet_position(&design, 0, f32::INFINITY), None);
    assert_eq!(stored_facet_position(&design, 0, 13.0_f32), None);
    assert_eq!(stored_facet_position(&design, 1, 24.0_f32), None);
}

/// A position a whole turn ahead of or behind the stored one names
/// it; an exact value still wins over its wheel twin.
#[test]
fn stored_facet_position_wraps_around_the_wheel() {
    let mut design = EditorSession::fresh().design;
    design.tiers.push(tier_with_indices(
        "C1",
        40.0,
        &[0.0, 24.0],
        MeetConstraint::MeetExisting,
    ));
    let gear = f32::from(u16::try_from(design.meta.gear_teeth_abs()).expect("a small wheel"));
    assert_eq!(stored_facet_position(&design, 0, gear), Some(0.0));
    assert_eq!(stored_facet_position(&design, 0, 24.0 - gear), Some(24.0));
    assert_eq!(stored_facet_position(&design, 0, gear + 1.0), None);
}

#[test]
fn surface_facets_need_a_surface_aligned_masts_and_a_centroid() {
    let mut session = EditorSession::from_template(lesson_start_spec(1), 1);
    let bare = session.design.solve().expect("the template solves");
    assert!(
        surface_facets(&session.design, &bare, &[]).is_none(),
        "no surface finish"
    );
    let surface = tier_with_finish(None, SurfaceFinish::of_grade(SurfaceGrade::Commercial));
    let edit = surface_edit(&session.design, 0, surface).expect("a new finish");
    session.apply(edit).expect("the surface applies");
    let design = &session.design;
    let solved = design.solve().expect("the template solves");
    let words = design.facet_surfaces_from_solved(&solved);
    assert_ne!(words, [] as [FacetSurface; 0]);
    let centroids: Vec<Option<Vec3>> = vec![Some(Vec3::ZERO); words.len()];
    let facets = surface_facets(design, &solved, &centroids).expect("the facets");
    assert_eq!(facets.len(), words.len());
    assert!(facets.iter().any(|&(_, _, word)| !word.is_ideal()));
    assert!(
        surface_facets(design, &solved[1..], &centroids).is_none(),
        "misaligned masts"
    );
    let no_centroids: Vec<Option<Vec3>> = vec![None; words.len()];
    assert!(
        surface_facets(design, &solved, &no_centroids).is_none(),
        "no centroid"
    );
}

#[test]
fn finishes_kept_by_facet_id_meet_the_frames_centroids() {
    let finishes = [
        (Vec3::Z, polished(PolishPreset::Fine)),
        (Vec3::X, FacetSurface::IDEAL),
    ];
    let facets = facets_in_frame(&finishes, &[None, Some(Vec3::Y)]).expect("one facet");
    assert_eq!(facets.len(), 1);
    assert_eq!((facets[0].0, facets[0].1), (Vec3::Y, Vec3::X));
    assert!(facets_in_frame(&finishes, &[None, None]).is_none());
}

#[test]
fn a_new_grade_keeps_the_scratch_choices_it_can_use() {
    let old = SurfaceFinish {
        lap_deg: Some(30.0),
        no_sweep: true,
        ..SurfaceFinish::of_grade(SurfaceGrade::Commercial)
    };
    let fine = finish_with_grade(&old, SurfaceGrade::Fine);
    assert_eq!(fine.grade, SurfaceGrade::Fine);
    assert_eq!(fine.lap_deg, Some(30.0));
    assert!(fine.no_sweep);
    // A ground finish is round: the scratch choices are dropped.
    let ground = finish_with_grade(&old, SurfaceGrade::GroundFine);
    assert_eq!(ground.lap_deg, None);
    assert!(!ground.no_sweep);
    // And the ideal finish states nothing.
    assert!(finish_with_grade(&old, SurfaceGrade::Ideal).is_ideal());
}

#[test]
fn custom_picked_again_keeps_its_values_and_picked_fresh_starts_at_the_defaults() {
    let custom = SurfaceFinish {
        rq_nm: 12.0,
        aniso: 2.5,
        ..SurfaceFinish::of_grade(SurfaceGrade::Custom)
    };
    let again = finish_with_grade(&custom, SurfaceGrade::Custom);
    assert!((again.rq_nm - 12.0).abs() < 1e-9 && (again.aniso - 2.5).abs() < 1e-9);
    let fresh = finish_with_grade(
        &SurfaceFinish::of_grade(SurfaceGrade::Fine),
        SurfaceGrade::Custom,
    );
    assert!((fresh.rq_nm - 6.0).abs() < 1e-9 && (fresh.aniso - 1.0).abs() < 1e-9);
    // A frosted roughness never turns a fresh Custom finish into a ground one.
    let frosted = SurfaceFinish {
        ground_alpha: Some(0.4),
        ..SurfaceFinish::of_grade(SurfaceGrade::Fine)
    };
    assert_eq!(
        finish_with_grade(&frosted, SurfaceGrade::Custom).ground_alpha,
        None
    );
}

#[test]
fn the_controls_set_the_custom_values_the_angle_and_no_sweep() {
    let controls = SurfaceControls {
        rq_nm: 20.0,
        aniso: 3.0,
        use_angle: true,
        angle_deg: 45.0,
        no_sweep: true,
    };
    let custom = finish_from_controls(&SurfaceFinish::of_grade(SurfaceGrade::Custom), &controls);
    assert!((custom.rq_nm - 20.0).abs() < 1e-6);
    assert!((custom.aniso - 3.0).abs() < 1e-6);
    assert_eq!(custom.lap_deg, Some(45.0));
    assert!(custom.no_sweep);
    // A preset ignores Rq and anisotropy, and a cleared Custom Angle clears the angle.
    let preset = finish_from_controls(
        &SurfaceFinish::of_grade(SurfaceGrade::Fine),
        &SurfaceControls {
            use_angle: false,
            ..controls
        },
    );
    assert_eq!(preset.rq_nm.to_bits(), 0.0_f64.to_bits());
    assert_eq!(preset.lap_deg, None);
    assert!(preset.no_sweep);
    // An ideal tier has no scratches to point.
    assert!(finish_from_controls(&SurfaceFinish::IDEAL, &controls).is_ideal());
}

#[test]
fn a_tier_finish_keeps_the_facets_that_differ_and_an_ideal_tier_with_none_is_a_clear() {
    let tier = TierSurface::of_tier(SurfaceFinish::of_grade(SurfaceGrade::Fine))
        .with_facet(
            24.0,
            Some(SurfaceFinish::of_grade(SurfaceGrade::Prepolish)),
            96.0,
        )
        .expect("a surface");
    let moved = tier_with_finish(
        Some(&tier),
        SurfaceFinish::of_grade(SurfaceGrade::Commercial),
    )
    .expect("a surface");
    assert_eq!(moved.finish.grade, SurfaceGrade::Commercial);
    assert_eq!(moved.facets, tier.facets);
    assert_eq!(tier_with_finish(None, SurfaceFinish::IDEAL), None);
}

#[test]
fn a_facet_override_is_set_read_and_cleared() {
    let tier = TierSurface::of_tier(SurfaceFinish::of_grade(SurfaceGrade::Fine));
    assert_eq!(facet_option_of(Some(&tier), 24.0, 96.0), 0);
    // Option 1 + the menu position of Prepolish (4).
    let set = tier_with_facet_option(Some(&tier), 24.0, 5, 96.0)
        .expect("valid option")
        .expect("a surface");
    assert_eq!(facet_option_of(Some(&set), 24.0, 96.0), 5);
    assert_eq!(
        set.finish_at_on_gear(24.0, 96.0).grade,
        SurfaceGrade::Prepolish
    );
    assert_eq!(facet_option_of(Some(&set), 48.0, 96.0), 0);
    // Follow Tier clears it, and an ideal tier with nothing left is a clear.
    let cleared = tier_with_facet_option(Some(&set), 24.0, 0, 96.0)
        .expect("valid option")
        .expect("the tier stays");
    assert_eq!(cleared.facets.len(), 0);
    let none = tier_with_facet_option(None, 24.0, 0, 96.0);
    assert_eq!(none, Ok(None));
    // An entry out of range is no edit.
    for invalid in [i32::MIN, -1, 99, i32::MAX] {
        assert_eq!(
            tier_with_facet_option(Some(&set), 24.0, invalid, 96.0),
            Err(InvalidFacetFinish)
        );
        assert_eq!(facet_option_of(Some(&set), 24.0, 96.0), 5);
    }
    // An entry stored at the gear is the facet at 0; "Follow Tier" at 0 clears it.
    let at_gear = tier_with_facet_option(Some(&tier), 96.0, 5, 96.0)
        .expect("valid option")
        .expect("a surface");
    let freed = tier_with_facet_option(Some(&at_gear), 0.0, 0, 96.0)
        .expect("valid option")
        .expect("the tier stays");
    assert_eq!(freed.facets.len(), 0);
}

/// A position a hair off a whole tooth is labelled by the tooth under the wheel rule (no
/// negative zero, no private linear tolerance), and a position at the gear is the same facet
/// as `0` in the override read and gets the same label `0`. A linear compare without wrapping
/// answers differently there: it sees `96` and `0` as two facets (labels `96` and `0`, and no
/// override found at `0`), and `96 - 9e-7` as none of them.
#[test]
fn facet_labels_and_overrides_follow_the_wheel_rule() {
    assert_eq!(position_label(-4e-7, 96.0), "0");
    assert_eq!(position_label(24.0 + 4e-7, 96.0), "24");
    assert_eq!(position_label(12.5, 96.0), "12.5");
    // The wheel rule and a linear compare disagree at the gear: it is the tooth 0.
    assert_eq!(position_label(96.0, 96.0), position_label(0.0, 96.0));
    assert_eq!(position_label(96.0, 96.0), "0");
    assert_eq!(position_label(96.0 - 9e-7, 96.0), "0");
    assert_eq!(position_label(96.0 - 4e-7, 96.0), "0");
    let tier = TierSurface::of_tier(SurfaceFinish::of_grade(SurfaceGrade::Fine));
    let set = tier_with_facet_option(Some(&tier), 96.0, 5, 96.0)
        .expect("valid option")
        .expect("a surface");
    // The facet stored at the gear answers at 0 and at 4e-7 beside 0: one facet.
    assert_eq!(facet_option_of(Some(&set), 0.0, 96.0), 5);
    assert_eq!(facet_option_of(Some(&set), 4e-7, 96.0), 5);
    // At the gear and a float error beside it (under the 1e-6 of the shared rule) it is the
    // same facet as `0`; a linear compare would find no entry at either.
    assert_eq!(facet_option_of(Some(&set), 96.0, 96.0), 5);
    assert_eq!(facet_option_of(Some(&set), 96.0 - 9e-7, 96.0), 5);
    assert_eq!(facet_option_of(Some(&set), 1.0, 96.0), 0);
}

/// Positions where the wheel rule and a linear compare (`|a - b| < 1e-6`, no wrap) disagree: a
/// facet stored at 0 answers at `96 - 4e-7` (distance 96 - 4e-7 linearly, 4e-7 around the
/// wheel), a facet stored at the gear answers at `4e-7` and at 0, and the override list shows
/// both as one entry. Each assertion below fails under the linear compare, which sees 96.0 and
/// 0.0 as 96 apart. (The label itself rounds to a tooth first, so only its negative-zero and
/// gear-end cases are pinned above.)
#[test]
fn wrapped_positions_are_one_facet_under_the_wheel_rule() {
    let tier = TierSurface::of_tier(SurfaceFinish::of_grade(SurfaceGrade::Fine));
    let at_zero = tier_with_facet_option(Some(&tier), 0.0, 5, 96.0)
        .expect("valid option")
        .expect("a surface");
    assert_eq!(facet_option_of(Some(&at_zero), 96.0 - 4e-7, 96.0), 5);
    assert_eq!(facet_option_of(Some(&at_zero), 96.0, 96.0), 5);
    let at_gear = tier_with_facet_option(Some(&tier), 96.0, 5, 96.0)
        .expect("valid option")
        .expect("a surface");
    assert_eq!(facet_option_of(Some(&at_gear), 0.0, 96.0), 5);
    assert_eq!(facet_option_of(Some(&at_gear), 4e-7, 96.0), 5);
    assert_eq!(facet_option_of(Some(&at_gear), -4e-7, 96.0), 5);
    // Clearing at the wrapped spelling frees the one facet.
    let freed = tier_with_facet_option(Some(&at_zero), 96.0 - 4e-7, 0, 96.0)
        .expect("valid option")
        .expect("the tier stays");
    assert_eq!(freed.facets.len(), 0);
}

#[test]
fn the_inspector_state_describes_the_loaded_tier() {
    let mut session = session_with_one_tier(&[0.0, 24.0, 12.5]);
    let none = surface_section(&session.design, Some(0), 0);
    assert_eq!(none.grade, 0);
    assert!(!none.is_custom && !none.directional);
    assert_eq!(none.summary, "");
    assert_eq!(none.facet_labels, ["0", "24", "12.5"]);
    assert_eq!(none.facet_option, 0);

    let surface = TierSurface::of_tier(SurfaceFinish {
        lap_deg: Some(30.0),
        ..SurfaceFinish::of_grade(SurfaceGrade::Commercial)
    })
    .with_facet(
        24.0,
        Some(SurfaceFinish::of_grade(SurfaceGrade::GroundFine)),
        96.0,
    );
    session
        .apply(Edit::SetTierSurface { index: 0, surface })
        .expect("the surface applies");
    let shown = surface_section(&session.design, Some(0), 1);
    assert_eq!(shown.grade, 3);
    assert!(shown.directional && !shown.is_custom);
    assert!(shown.controls.use_angle);
    assert!((shown.controls.angle_deg - 30.0).abs() < 1e-6);
    assert_eq!(shown.summary, "Commercial, 1 facet differs");
    assert_eq!(shown.facet_pick, 1);
    // Option 1 + the menu position of Ground (Fine) (5).
    assert_eq!(shown.facet_option, 6);
    // The facet pick is kept inside the tier's facets, and no tier is a quiet default.
    assert_eq!(surface_section(&session.design, Some(0), 9).facet_pick, 2);
    let nothing = surface_section(&session.design, None, 3);
    assert_eq!(nothing.facet_pick, 0);
    assert_eq!(nothing.facet_labels.len(), 0);
}

fn polished(preset: PolishPreset) -> FacetSurface {
    FacetSurface::from_preset(preset, 0.3)
}

/// A facet pointing at +Z, a unit above the origin.
fn facing_z(word: FacetSurface) -> (Vec3, Vec3, FacetSurface) {
    (Vec3::new(0.0, 0.0, 1.0), Vec3::Z, word)
}

#[test]
fn placed_marks_project_inside_the_frame_for_the_default_pose() {
    let camera =
        Camera::new(0.0, 0.5, 5.0, DEFAULT_FOV_DEG).expect("a fixed pose is a valid camera");
    let size = ScreenSize::new(800.0, 600.0);
    let marks = [
        SurfaceMark {
            centre: Vec3::ZERO,
            tick: None,
            tint: [1, 2, 3],
        },
        SurfaceMark {
            centre: Vec3::new(0.0, 0.0, 100.0),
            tick: None,
            tint: [4, 5, 6],
        },
    ];
    let placed = place_marks(&marks, &camera, size);
    assert_eq!(placed.len(), 1, "the mark behind the camera is dropped");
    let centre = placed[0].centre;
    assert!((centre.0 - 400.0).abs() < 1.0, "{centre:?}");
    assert!((centre.1 - 300.0).abs() < 1.0, "{centre:?}");
    assert_eq!(placed[0].from, centre);
    assert_eq!(placed[0].to, centre);
    assert_eq!(placed[0].tint, [1, 2, 3]);
}

/// The Render tab places the Show Surface Finish marks with the shared orbit camera (roll 0,
/// pan 0), while the Solid tab uses the frame's `CameraPose`: both put the same model point
/// on the same pixel.
#[test]
fn the_solid_and_render_cameras_place_a_mark_alike() {
    let pose = pleochroma_solid::preview::CameraPose {
        roll: 0.0,
        yaw: 0.6,
        pitch: -0.35,
        distance: 5.0,
        pan: [0.0, 0.0],
    };
    let solid = crate::manipulate::target::camera_for_pose(pose).expect("the solid camera");
    let render = Camera::new(pose.yaw, pose.pitch, pose.distance, DEFAULT_FOV_DEG)
        .expect("the render camera");
    let mark = SurfaceMark {
        centre: Vec3::new(0.25, -0.15, 0.1),
        tick: Some((Vec3::new(0.15, -0.15, 0.1), Vec3::new(0.35, -0.15, 0.1))),
        tint: [64, 201, 176],
    };
    let size = ScreenSize::new(800.0, 600.0);
    let from_solid = place_marks(&[mark], &solid, size);
    let from_render = place_marks(&[mark], &render, size);
    assert_eq!(from_solid.len(), 1);
    assert_eq!(from_solid, from_render);
}

#[test]
fn only_facets_facing_the_camera_with_a_finish_get_a_mark() {
    let machine = FacetingMachine::DEFAULT;
    let facets = [
        facing_z(polished(PolishPreset::Commercial)),
        facing_z(FacetSurface::IDEAL),
        (
            Vec3::new(0.0, 0.0, -1.0),
            -Vec3::Z,
            polished(PolishPreset::Fine),
        ),
    ];
    let found = surface_marks(&facets, &machine, Vec3::new(0.0, 0.0, 10.0), 0.1);
    assert_eq!(found.len(), 1, "the ideal and the back facet have none");
    assert_eq!(found[0].centre, Vec3::Z);
}

#[test]
fn a_polish_with_scratches_gets_a_tick_along_the_machines_direction_in_the_facet_plane() {
    // The plain machine: scratches parallel to the girdle, `normal x Y` for a slanted facet.
    let normal = Vec3::new(0.0, 0.6, 0.8).normalize();
    let facets = [(
        Vec3::new(0.0, 0.0, 1.0),
        normal,
        polished(PolishPreset::Commercial),
    )];
    let found = surface_marks(
        &facets,
        &FacetingMachine::DEFAULT,
        Vec3::new(0.0, 5.0, 10.0),
        0.1,
    );
    let (a, b) = found[0].tick.expect("Commercial has scratches");
    let along = (b - a).normalize();
    assert!(along.dot(normal).abs() < 1e-5, "the tick lies in the facet");
    let girdle = normal.cross(Vec3::Y).normalize();
    assert!(along.dot(girdle).abs() > 0.999, "{along:?} vs {girdle:?}");
    assert!(((b - a).length() - 0.2).abs() < 1e-5);
    assert!(((a + b) * 0.5 - found[0].centre).length() < 1e-6);
}

#[test]
fn the_machine_and_the_custom_angle_turn_the_tick() {
    let normal = Vec3::Z;
    let eye = Vec3::new(0.0, 0.0, 10.0);
    let machine = FacetingMachine {
        arm_offset_deg: 90.0,
        ..FacetingMachine::DEFAULT
    };
    let word = polished(PolishPreset::Prepolish);
    let tick_of = |word, machine: &FacetingMachine| {
        let found = surface_marks(&[(Vec3::Z, normal, word)], machine, eye, 0.1);
        let (a, b) = found[0].tick.expect("a tick");
        (b - a).normalize()
    };
    let plain = tick_of(word, &FacetingMachine::DEFAULT);
    let turned = tick_of(word, &machine);
    assert!(
        plain.dot(turned).abs() < 1e-3,
        "a quarter turn: {plain:?} {turned:?}"
    );
    // A Custom Angle ignores the machine.
    let fixed = tick_of(word.with_custom_angle(90.0), &FacetingMachine::DEFAULT);
    assert!(fixed.dot(turned).abs() > 0.99, "{fixed:?} {turned:?}");
}

#[test]
fn a_mirror_and_a_ground_facet_get_a_dot_but_no_tick() {
    let facets = [
        facing_z(polished(PolishPreset::Mirror)),
        facing_z(FacetSurface::ground(0.3, 1.0)),
    ];
    let found = surface_marks(
        &facets,
        &FacetingMachine::DEFAULT,
        Vec3::new(0.0, 0.0, 10.0),
        0.1,
    );
    assert_eq!(found.len(), 2);
    assert!(found.iter().all(|mark| mark.tick.is_none()));
}

#[test]
fn the_tint_runs_from_teal_to_amber_and_the_ground_finishes_are_warm() {
    let teal = surface_tint(polished(PolishPreset::Mirror));
    let amber = surface_tint(polished(PolishPreset::Prepolish));
    assert_ne!(teal, amber);
    assert_ne!(
        surface_tint(polished(PolishPreset::Fine)),
        surface_tint(polished(PolishPreset::Commercial))
    );
    assert_ne!(
        surface_tint(FacetSurface::ground(0.3, 1.0)),
        surface_tint(FacetSurface::ground(0.5, 1.0))
    );
    assert_ne!(surface_tint(FacetSurface::ground(0.3, 1.0)), amber);
}

/// The five values of the default machine build that machine bit for bit, and a side machine
/// keeps the values it is given.
#[test]
fn machine_from_values_matches_the_default_and_a_side_machine_bit_for_bit() {
    let default = FacetingMachine::DEFAULT;
    let rebuilt = machine_from_values(
        default.arm_offset_deg,
        default.lap_radius_mm,
        default.mast_distance_mm,
        default.sweep.inner_mm,
        default.sweep.outer_mm,
    );
    assert_eq!(
        rebuilt.arm_offset_deg.to_bits(),
        default.arm_offset_deg.to_bits()
    );
    assert_eq!(
        rebuilt.lap_radius_mm.to_bits(),
        default.lap_radius_mm.to_bits()
    );
    assert_eq!(
        rebuilt.mast_distance_mm.to_bits(),
        default.mast_distance_mm.to_bits()
    );
    assert_eq!(
        rebuilt.sweep.inner_mm.to_bits(),
        default.sweep.inner_mm.to_bits()
    );
    assert_eq!(
        rebuilt.sweep.outer_mm.to_bits(),
        default.sweep.outer_mm.to_bits()
    );
    let side = machine_from_values(12.0, 100.0, 30.0, 40.0, 80.0);
    assert_eq!(side.arm_offset_deg.to_bits(), 12.0f32.to_bits());
    assert_eq!(side.lap_radius_mm.to_bits(), 100.0f32.to_bits());
    assert_eq!(side.mast_distance_mm.to_bits(), 30.0f32.to_bits());
    assert_eq!(side.sweep.inner_mm.to_bits(), 40.0f32.to_bits());
    assert_eq!(side.sweep.outer_mm.to_bits(), 80.0f32.to_bits());
}

#[test]
fn a_bad_value_falls_back_to_the_default_for_that_part() {
    let machine = machine_from_values(f32::NAN, -3.0, f32::INFINITY, 90.0, 10.0);
    assert_eq!(machine.arm_offset_deg.to_bits(), 0.0f32.to_bits());
    assert_eq!(
        machine.lap_radius_mm.to_bits(),
        FacetingMachine::DEFAULT.lap_radius_mm.to_bits()
    );
    assert_eq!(machine.mast_distance_mm.to_bits(), 0.0f32.to_bits());
    assert!(machine.sweep.inner_mm <= machine.sweep.outer_mm);
}

fn side_machine() -> FacetingMachine {
    FacetingMachine {
        mast_distance_mm: 30.0,
        ..FacetingMachine::DEFAULT
    }
}

#[test]
fn a_centred_arm_draws_level_scratch_ticks_in_a_vertical_line() {
    let ticks = scratch_ticks(&FacetingMachine::DEFAULT);
    assert_eq!(ticks.len(), 3);
    for ((x0, y0), (x1, y1)) in &ticks {
        assert!((y0 - y1).abs() < 1e-3, "level: {y0} {y1}");
        assert!((x0.midpoint(*x1) - CENTRE).abs() < 1e-3, "on the arm");
        let width = x1 - x0;
        let tick_length = 2.0 * TICK_HALF;
        assert!((width - tick_length).abs() < 1e-3);
    }
}

#[test]
fn a_mast_to_the_side_fans_the_ticks_out_and_an_offset_turns_them_all() {
    let ticks = scratch_ticks(&side_machine());
    let slope = |((x0, y0), (x1, y1)): &((f32, f32), (f32, f32))| (y1 - y0).atan2(x1 - x0);
    // The tangent turns with the radius: the inner tick leans more than the outer one.
    assert!(slope(&ticks[0]).abs() > slope(&ticks[2]).abs());
    // The offset turns every tick by the same angle (a clockwise turn is positive on screen).
    let turned = scratch_ticks(&FacetingMachine {
        arm_offset_deg: 30.0,
        ..side_machine()
    });
    for (plain, with_offset) in ticks.iter().zip(&turned) {
        let difference = (slope(with_offset) - slope(plain)).to_degrees();
        assert!((difference - 30.0).abs() < 0.01, "{difference}");
    }
}

#[test]
fn the_drawing_has_a_lap_a_band_with_a_hole_an_arm_and_three_ticks() {
    let drawing = machine_figure(&FacetingMachine::DEFAULT);
    assert!(drawing.lap.starts_with("M 10.00 100"));
    // Two circles: the outer and the inner edge of the band.
    assert_eq!(drawing.band.matches('M').count(), 2);
    assert!(drawing.arm.starts_with("M 100.00 190.00 L 100.00"));
    assert_eq!(drawing.scratches.matches('M').count(), 3);
    // A sweep from the lap centre fills the disc.
    let filled = machine_figure(&FacetingMachine {
        sweep: SweepRange {
            inner_mm: 0.0,
            outer_mm: 80.0,
        },
        ..FacetingMachine::DEFAULT
    });
    assert_eq!(filled.band.matches('M').count(), 1);
}

#[test]
fn the_angle_sentence_says_one_angle_or_the_fan() {
    let one = machine_angles_text(&FacetingMachine::DEFAULT);
    assert!(one.contains("run 0 degrees"), "{one}");
    let fan = machine_angles_text(&side_machine());
    assert!(fan.contains("fan out from"), "{fan}");
    assert!(!fan.contains("-0"), "{fan}");
}

#[test]
fn the_picker_follows_the_radii_and_a_named_sweep_sets_them() {
    assert_eq!(sweep_preset_index(&FacetingMachine::DEFAULT), 1, "Typical");
    for (index, preset) in PRESETS.iter().enumerate() {
        let machine = FacetingMachine {
            lap_radius_mm: 150.0,
            sweep: preset.range(150.0),
            ..FacetingMachine::DEFAULT
        };
        let expected = i32::try_from(index).expect("a small index");
        assert_eq!(sweep_preset_index(&machine), expected);
        assert_eq!(
            sweep_range_of_preset(expected, 150.0),
            Some(preset.range(150.0))
        );
    }
    let custom = FacetingMachine {
        sweep: SweepRange {
            inner_mm: 12.0,
            outer_mm: 90.0,
        },
        ..FacetingMachine::DEFAULT
    };
    assert_eq!(sweep_preset_index(&custom), CUSTOM_PRESET);
    assert_eq!(sweep_range_of_preset(CUSTOM_PRESET, 100.0), None);
    assert_eq!(sweep_range_of_preset(-1, 100.0), None);
}

#[test]
fn the_setting_round_trips_through_the_model_numbers_and_back_to_a_machine() {
    let machine = machine_from_values(12.5, 120.0, 35.0, 50.0, 100.0);
    assert_eq!(machine.arm_offset_deg, 12.5);
    assert_eq!(machine.lap_radius_mm, 120.0);
    assert_eq!(machine.mast_distance_mm, 35.0);
    assert_eq!(
        machine.sweep,
        SweepRange {
            inner_mm: 50.0,
            outer_mm: 100.0,
        }
    );
}

/// The inspector section follows a grade chosen by its menu index: the grade combo's path
/// (`grade_at`, `finish_with_grade`, `tier_with_finish`, `surface_edit`, `apply`) leaves the
/// tier at that grade and the section reads it back.
#[test]
fn the_section_follows_a_grade_chosen_by_index() {
    let mut session = EditorSession::from_template(lesson_start_spec(5), 5);
    let crown_main = session
        .design
        .tiers
        .iter()
        .position(|tier| tier.name == "Crown Main")
        .expect("template 5 has a Crown Main tier");
    let grade = grade_at(3).expect("menu index 3 is a grade");
    let finish = finish_with_grade(&SurfaceFinish::IDEAL, grade);
    let surface = tier_with_finish(None, finish);
    let edit = surface_edit(&session.design, crown_main, surface).expect("a new finish");
    session.apply(edit).expect("the surface applies");
    let section = surface_section(&session.design, Some(crown_main), 0);
    assert_eq!(section.grade, 3);
    assert_eq!(section.summary, "Commercial");
}
