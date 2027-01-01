//! Tests of the Gauss-Newton refinement of the zone parameters.

use super::*;

// ---------------------------------------------------------------------------------------------
// Refinement loop (analytic residual)
// ---------------------------------------------------------------------------------------------

/// A residual vector `tanh(g_k (parameter - truth))` for the offset of zone 1 (and the two
/// offsets of a slab in zone 1 when present). It ignores the base the loop hands it.
fn analytic(
    truths: &[(ZoneParameter, f64)],
) -> impl FnMut(&ZonedAbsorption, Option<&Evaluation>) -> Result<Evaluation, RefineError> {
    let truths = truths.to_vec();
    move |zoned: &ZonedAbsorption, _base: Option<&Evaluation>| {
        let mut residuals = Vec::new();
        for (parameter, truth) in &truths {
            let value = parameter_value(&zoned.zones[0].shape, *parameter).expect("a parameter");
            for k in 0..40 {
                let g = 0.05f64.mul_add(f64::from(k), 0.5);
                residuals.push((g * (value - truth)).tanh());
            }
        }
        let valid = vec![true; residuals.len()];
        Ok(Evaluation {
            residuals,
            valid,
            fit: None,
            starts: None,
        })
    }
}

#[test]
fn the_refinement_moves_a_boundary_offset_onto_the_truth() {
    let start = bicolour(0.0);
    let mut evaluate = analytic(&[(ZoneParameter::Offset, 0.3)]);
    let mut reports = 0;
    let result = refine_with(
        &start,
        &ZoneLocks::new(),
        &RefineOptions {
            step_mm: 0.1,
            ..RefineOptions::default()
        },
        &AtomicBool::new(false),
        &mut |_| reports += 1,
        &mut evaluate,
    )
    .expect("the refinement runs");
    let offset = offset_of(&result.zoned, 1);
    assert!((offset - 0.3).abs() < 0.02, "offset {offset}");
    assert!(result.chi2_after < 1e-3 * result.chi2_before);
    assert!(result.iterations >= 1 && result.iterations <= 3);
    assert_eq!(result.moves.len(), 1);
    assert_eq!(result.moves[0].before, 0.0);
    assert_eq!(reports, result.evaluations);
    assert_eq!(offset_of(&start, 1), 0.0, "the input is untouched");
}

#[test]
fn the_refinement_moves_both_planes_of_a_slab_and_respects_locks() {
    let mut start = ZonedAbsorption::new(band(0.05));
    start.zones.push(Zone {
        shape: ZoneShape::Slab {
            normal: DVec3::X,
            offset_min: -0.8,
            offset_max: 2.3,
        },
        absorption: band(0.2),
    });
    let truths = [
        (ZoneParameter::OffsetMin, -1.0),
        (ZoneParameter::OffsetMax, 2.0),
    ];
    let mut evaluate = analytic(&truths);
    let result = refine_with(
        &start,
        &ZoneLocks::new(),
        &RefineOptions {
            step_mm: 0.1,
            ..RefineOptions::default()
        },
        &AtomicBool::new(false),
        &mut |_| {},
        &mut evaluate,
    )
    .expect("the refinement runs");
    let get = |p| parameter_value(&result.zoned.zones[0].shape, p).expect("a parameter");
    assert!((get(ZoneParameter::OffsetMin) + 1.0).abs() < 0.03);
    assert!((get(ZoneParameter::OffsetMax) - 2.0).abs() < 0.03);

    // With the upper plane locked only the lower one moves.
    let (_, locks) = apply_with_locks(
        &start,
        &ZoneLocks::new(),
        &ZoneEdit::Lock {
            zone: 1,
            parameter: ZoneParameter::OffsetMax,
        },
    )
    .expect("a lock");
    let mut evaluate = analytic(&truths);
    let result = refine_with(
        &start,
        &locks,
        &RefineOptions {
            step_mm: 0.1,
            ..RefineOptions::default()
        },
        &AtomicBool::new(false),
        &mut |_| {},
        &mut evaluate,
    )
    .expect("the refinement runs");
    let get = |p| parameter_value(&result.zoned.zones[0].shape, p).expect("a parameter");
    assert!((get(ZoneParameter::OffsetMin) + 1.0).abs() < 0.03);
    assert_eq!(get(ZoneParameter::OffsetMax), 2.3, "the locked plane stays");
}

#[test]
fn the_refinement_reports_nothing_to_do_and_honours_cancel() {
    let start = bicolour(0.0);
    let (_, locks) = apply_with_locks(
        &start,
        &ZoneLocks::new(),
        &ZoneEdit::Lock {
            zone: 1,
            parameter: ZoneParameter::Offset,
        },
    )
    .expect("a lock");
    let mut evaluate = analytic(&[(ZoneParameter::Offset, 0.3)]);
    assert!(matches!(
        refine_with(
            &start,
            &locks,
            &RefineOptions::default(),
            &AtomicBool::new(false),
            &mut |_| {},
            &mut evaluate
        ),
        Err(RefineError::NoFreeParameters)
    ));
    assert!(matches!(
        refine_with(
            &start,
            &ZoneLocks::new(),
            &RefineOptions::default(),
            &AtomicBool::new(true),
            &mut |_| {},
            &mut evaluate
        ),
        Err(RefineError::Cancelled)
    ));
    assert!(matches!(
        refine_with(
            &start,
            &ZoneLocks::new(),
            &RefineOptions {
                step_mm: 0.0,
                ..RefineOptions::default()
            },
            &AtomicBool::new(false),
            &mut |_| {},
            &mut evaluate
        ),
        Err(RefineError::BadOptions)
    ));
}

/// A step that is zero evaluates no trial geometry (only the start and the one
/// Jacobian column, 2 evaluations instead of 5), and an evaluation with fewer validity flags than
/// residuals is an error, not a panic.
#[test]
fn a_start_at_the_optimum_tries_no_step_and_a_ragged_evaluation_is_refused() {
    // The residual is zero at the truth: the step is zero and no trial geometry is evaluated,
    // only the start and the one Jacobian column.
    let start = bicolour(0.3);
    let mut evaluate = analytic(&[(ZoneParameter::Offset, 0.3)]);
    let result = refine_with(
        &start,
        &ZoneLocks::new(),
        &RefineOptions::default(),
        &AtomicBool::new(false),
        &mut |_| {},
        &mut evaluate,
    )
    .expect("the refinement runs");
    assert_eq!(result.evaluations, 2);
    assert_eq!(result.iterations, 0);
    assert_eq!(result.zoned, start);
    assert!(result.detached_zones.is_empty(), "no zone is detached");

    // An evaluation with fewer validity flags than residuals is an error, not a panic.
    let mut ragged = |_: &ZonedAbsorption, _: Option<&Evaluation>| {
        Ok(Evaluation {
            residuals: vec![0.1; 6],
            valid: vec![true; 3],
            fit: None,
            starts: None,
        })
    };
    assert!(matches!(
        refine_with(
            &start,
            &ZoneLocks::new(),
            &RefineOptions::default(),
            &AtomicBool::new(false),
            &mut |_| {},
            &mut ragged
        ),
        Err(RefineError::Fit(_))
    ));
}

/// A zone whose boundary no longer meets the mesh surface (a half space moved off the
/// stone) is listed in `detached_zones`, so the result flags a move the validity check alone lets
/// through.
#[test]
fn a_zone_that_has_left_the_mesh_is_reported() {
    let mesh = box_mesh(DVec3::splat(5.0)).expect("a cube");
    assert!(
        detached_zones(&bicolour(0.0), &mesh).is_empty(),
        "no zone is detached"
    );
    assert_eq!(detached_zones(&bicolour(50.0), &mesh), [1]);
    let mut both = bicolour(0.0);
    both.zones.push(half_space(-50.0));
    assert_eq!(detached_zones(&both, &mesh), [2]);
}

/// The refinement loop and the surface traces give the same bits run to run.
#[test]
fn the_refinement_and_the_surface_traces_are_identical_run_to_run() {
    // Both are single-threaded and use ordered maps. The `Debug` text of a float prints the
    // digits that read back to the same bits and tells `-0.0` from `0.0`, so equal texts are
    // equal bits.
    let refine = || {
        let mut evaluate = analytic(&[(ZoneParameter::Offset, 0.3)]);
        let result = refine_with(
            &bicolour(0.0),
            &ZoneLocks::new(),
            &RefineOptions::default(),
            &AtomicBool::new(false),
            &mut |_| {},
            &mut evaluate,
        )
        .expect("the refinement runs");
        format!("{result:?}")
    };
    assert_eq!(refine(), refine(), "the refinement differs from run to run");
    let mesh = box_mesh(DVec3::splat(5.0)).expect("a cube");
    let traces = || {
        format!(
            "{:?}",
            surface_traces(&bicolour(0.0), &mesh, &OverlayOptions::default())
        )
    };
    assert_eq!(
        traces(),
        traces(),
        "the surface traces differ from run to run"
    );
}

/// The refinement's docs say why every evaluation traces the rig again (the zones never
/// steer a ray, but rebuilding records needs every sample's legs, hundreds of times the records'
/// memory, for a trace that is 0.1 % of an evaluation), so trace-once is not re-proposed.
#[test]
fn the_refinement_docs_say_why_every_evaluation_traces_again() {
    const SOURCE: &str = include_str!("../refine.rs");
    for phrase in [
        "Every evaluation traces the rig again, on purpose.",
        "The zones never steer a ray",
        "The trace is 0.1 % of an evaluation",
    ] {
        assert!(SOURCE.contains(phrase), "refine.rs docs lack: {phrase}");
    }
}
