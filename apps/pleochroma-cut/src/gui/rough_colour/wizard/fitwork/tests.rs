//! Tests of the window-free work of the Fit step.

use super::*;
use crate::gui::rough_colour::wizard::test_fixtures::{cube, image, one_view_rig};

fn fitted(converged: bool, leave_one_view_out_rms: Option<f64>) -> FittedZoneShape {
    FittedZoneShape {
        shape: ZoneShape::HalfSpace {
            normal: DVec3::Z,
            offset: 0.0,
        },
        rms_mm: 0.0812,
        per_point_residual: Vec::new(),
        leave_one_view_out_rms,
        converged,
    }
}

/// A zone fit that stopped at the iteration cap is shown as such in its quality line (the
/// line the wizard shows next to the zone), and a converged one is not.
#[test]
fn a_fit_that_hit_the_iteration_cap_says_it_did_not_converge() {
    let capped = quality(&fitted(false, Some(0.1234)));
    assert!(capped.contains("not converge"), "{capped}");
    assert!(
        capped.starts_with("rms 0.08 mm, leave-one-view-out 0.12 mm"),
        "{capped}"
    );
    let converged = quality(&fitted(true, Some(0.1234)));
    assert_eq!(converged, "rms 0.08 mm, leave-one-view-out 0.12 mm");
    assert!(!quality(&fitted(true, None)).contains("converge"));
}

/// A one-view setup on the shared cube with the shared one-view rig and a real fallback
/// calibration. Enough to reach the first cancel check of every worker.
fn setup() -> FitSetup {
    use super::super::work::{BacklightChoice, CameraChoice, build_calibration};
    use pleochroma::color::led::LedKind;
    use pleochroma_cut_core::rough_plan::locate::Rigid;
    let calibration = build_calibration(
        &CameraChoice::Fallback,
        &BacklightChoice::Led(LedKind::B3),
        [1.0; 3],
        None,
    )
    .expect("the fallback calibration needs no file");
    FitSetup {
        data: Arc::new(SceneData::new(cube(), one_view_rig(), Rigid::IDENTITY)),
        views: vec![Arc::new(PreparedView::from_cache(0, "front", image(4, 3)))],
        calibration,
        surface: SurfaceChoice::Polished,
        windows: Vec::new(),
        panel_setback_mm: 30.0,
        panel_size_mm: 80.0,
        cache_dir: None,
        host_id: None,
        planned_mm: 10.0,
        c_axis: None,
    }
}

#[test]
fn a_fit_of_one_view_is_refused() {
    let mut one = setup();
    Arc::make_mut(&mut one.views[0]).white_frame = Some(
        WhiteFrame::from_levels([4, 3], 1.0, 4, 3, vec![[1.0; 3]; 12]).expect("a flat white frame"),
    );
    assert_eq!(
        build(&one).err().as_deref(),
        Some("Fit needs at least two prepared views.")
    );
    let second = one.views[0].clone();
    one.views.push(second);
    assert_eq!(build(&one).err(), None);
}

#[test]
fn each_surface_pill_is_the_choice_it_names() {
    for index in 0..3 {
        assert_eq!(SurfaceChoice::from_index(index).index(), index);
    }
    for outside in [-1, 7] {
        assert_eq!(SurfaceChoice::from_index(outside), SurfaceChoice::Polished);
    }
}

/// The settings captured at fit start carry the calibration's coverage
/// notes into the report's setup lines; a calibration of complete spectra carries none.
#[test]
fn the_fit_settings_capture_the_calibrations_coverage_notes() {
    use super::super::{context::PlannerContext, flow::setup_lines, state::State};
    let note = "Filter short: its spectrum covers only 450 to 650 nm; outside that range the end values were assumed, which the calibration cannot test.";
    let mut state = State::new();
    state.context = Some(PlannerContext {
        mesh_id: 1,
        mesh: cube(),
        rough_name: "Rough".to_owned(),
        plan_id: None,
        host_material: String::new(),
        axis: None,
    });
    let mut partial = setup();
    partial.calibration.coverage_notes = vec![note.to_owned()];
    let lines = setup_lines(
        &state
            .capture_fit_settings(&partial)
            .expect("a planner context"),
    );
    assert!(lines.iter().any(|line| line == note), "{lines:?}");

    let complete = setup_lines(
        &state
            .capture_fit_settings(&setup())
            .expect("a planner context"),
    );
    assert!(
        complete
            .iter()
            .all(|line| !line.contains("its spectrum covers only")),
        "{complete:?}"
    );
}

/// A raised cancel flag stops each worker at its first check, before
/// any of its work. For the two cheap workers the same call with the flag down fails later with
/// its own message, which shows the check is what stopped the raised one.
#[test]
fn a_raised_cancel_flag_stops_every_worker_before_its_work() {
    let setup = setup();
    let raised = AtomicBool::new(true);
    let down = AtomicBool::new(false);
    let cancelled = Err("Cancelled.".to_owned());
    let fit = super::super::compare::fixtures::sample_fit();

    assert_eq!(suggest(&setup, &fit, &raised).map(|_| ()), cancelled);
    assert_ne!(suggest(&setup, &fit, &down).map(|_| ()), cancelled);

    let marks = [ViewPolyline {
        view: 0,
        pixels: vec![[1.0, 1.0]],
    }];
    assert_eq!(
        zone_from_marks(&setup, ShapeKind::HalfSpace, 3, &marks, &[], &raised).map(|_| ()),
        cancelled
    );
    assert_ne!(
        zone_from_marks(&setup, ShapeKind::HalfSpace, 3, &marks, &[], &down).map(|_| ()),
        cancelled
    );

    let geometry = ZonedAbsorption::new(
        super::super::zone_rows::placeholder_zone(super::super::zone_rows::default_shape(
            ShapeKind::HalfSpace,
            DVec3::ZERO,
            1.0,
        ))
        .absorption,
    );
    assert_eq!(
        run_fit(&setup, &geometry, &raised, &mut |_| {}).map(|_| ()),
        cancelled
    );

    let options = super::super::zone_rows::refine_options(1);
    let locks = ZoneLocks::new();
    assert_eq!(
        run_refine(&setup, &geometry, &locks, &options, &raised, &mut |_| {}).map(|_| ()),
        cancelled
    );
}
