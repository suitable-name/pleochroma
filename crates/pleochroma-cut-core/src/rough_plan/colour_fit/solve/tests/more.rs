//! More tests of the inverse solver: cancellation inside a pixel pass, the bounds of a run, the
//! notes of the catalogue resolver, the shared gathering of task results and the priors that
//! cannot be built.
//!
//! Everything here uses the two-view fixture of the parent module (100 pixels per view), so each
//! test runs in well under a second.

use std::sync::atomic::AtomicBool;

use pleochroma::optics::chromophore::{ResolveError, ResolveWarning};

use super::{BANDS, Small, quick_config, run, small_fixture};
use crate::rough_plan::colour_fit::{
    forward::{SpectralModel, for_each_pixel_jacobian, for_each_pixel_jacobian_in_view},
    solve::{
        FitConfig, FitError, SmoothBasisModel,
        lm::{LmSettings, bounds, run_lm},
        models::{ChromophoreModel, FitModel, PriorContext},
        par::collect_ok,
        problem::Problem,
        resolver_notes::resolution_notes,
        seam::take_pass_counts,
    },
};

/// The prior context of the default configuration, all priors on.
fn context<'a>(config: &'a FitConfig, ones: &'a [f64]) -> PriorContext<'a> {
    PriorContext {
        config,
        l1_weights: ones,
        pin_common_gain: false,
        model_priors: true,
    }
}

/// A raised flag stops every pass before its first chunk starts, so the pass reports the
/// cancellation instead of a partial sum. The pass is cut into chunks of 7 pixels (about 30 of
/// them), and none may run.
#[test]
fn a_raised_cancel_flag_stops_a_pixel_pass() {
    let Small {
        records,
        model,
        truth,
        photos,
    } = small_fixture(0.0);
    let config = quick_config();
    let problem = Problem::new(&records, &photos, &config).expect("the problem builds");
    let mut x = truth;
    x.extend_from_slice(&[0.0, 0.0]);
    let active = [true; 2];
    let raised = AtomicBool::new(true);
    let pass = problem.data_pass_chunked(&model, &x, &active, 2, 7, &raised);
    assert_eq!(pass.err(), Some(FitError::Cancelled));
    let ones = vec![1.0; model.n_params()];
    let ctx = context(&config, &ones);
    let normal = problem.normal(&model, &x, &active, &ctx, 2, &raised);
    assert_eq!(normal.err(), Some(FitError::Cancelled));
    let cost = problem.cost(&model, &x, &active, &ctx, 2, &raised);
    assert_eq!(cost.err(), Some(FitError::Cancelled));
}

/// The serial sweeps (`data_chi2`, `constraint_value`, `view_stats`, `whitened_all`,
/// `residual_maps`) read the cancel flag per pixel, so a raised flag ends each with `Cancelled`
/// instead of running a whole pass; with the flag down they give an answer.
#[test]
fn a_raised_cancel_flag_stops_every_serial_sweep() {
    let Small {
        records,
        model,
        truth,
        photos,
    } = small_fixture(0.0);
    let config = quick_config();
    let problem = Problem::new(&records, &photos, &config).expect("the problem builds");
    let np = model.n_params();
    let mut x = truth;
    x.extend_from_slice(&[0.0, 0.0]);
    let raised = AtomicBool::new(true);
    let down = AtomicBool::new(false);
    assert!(problem.data_chi2(&model, &x, &down).is_ok());
    assert!(problem.view_stats(&model, &x[..np], 0, &down).is_ok());
    assert!(problem.whitened_all(&model, &x, &down).is_ok());
    assert!(problem.residual_maps(&model, &x, &down).is_ok());
    assert_eq!(
        problem.data_chi2(&model, &x, &raised).err(),
        Some(FitError::Cancelled)
    );
    assert_eq!(
        problem.constraint_value(&model, &x, &raised).err(),
        Some(FitError::Cancelled)
    );
    assert_eq!(
        problem.view_stats(&model, &x[..np], 0, &raised).err(),
        Some(FitError::Cancelled)
    );
    assert_eq!(
        problem.whitened_all(&model, &x, &raised).err(),
        Some(FitError::Cancelled)
    );
    assert_eq!(
        problem.residual_maps(&model, &x, &raised).err(),
        Some(FitError::Cancelled)
    );
}

/// A try of the LM loop evaluates the cost alone and only an accepted try builds the
/// normal equations: the run makes a cost pass for every iteration at least, and at most one
/// normal pass per iteration plus the first (the old loop built the normal equations for every
/// try and made no cost-only pass).
#[test]
fn an_lm_run_builds_the_normal_equations_only_for_accepted_tries() {
    let Small {
        records,
        model,
        photos,
        ..
    } = small_fixture(0.0);
    let config = quick_config();
    let problem = Problem::new(&records, &photos, &config).expect("the problem builds");
    let mut start = model.seed(0);
    start.extend_from_slice(&[0.0, 0.0]);
    let ones = vec![1.0; model.n_params()];
    let ctx = context(&config, &ones);
    let _ = take_pass_counts();
    let out = run_lm(
        &problem,
        &model,
        &start,
        &[true; 2],
        &ctx,
        &LmSettings::new(30, 1e-9),
        &AtomicBool::new(false),
    )
    .expect("the run");
    let (normals, costs, _) = take_pass_counts();
    assert!(out.iterations > 0);
    assert!(costs >= out.iterations, "{costs} cost passes");
    assert!(
        normals <= out.iterations + 1,
        "{normals} normal passes for {} iterations",
        out.iterations
    );
}

/// `view_stats` evaluates the pixels of its own view only, not every view's.
#[test]
fn view_stats_evaluates_only_the_pixels_of_its_own_view() {
    let Small {
        records,
        model,
        truth,
        photos,
    } = small_fixture(0.0);
    let config = quick_config();
    let problem = Problem::new(&records, &photos, &config).expect("the problem builds");
    let never = AtomicBool::new(false);
    let mut own = 0_usize;
    for_each_pixel_jacobian_in_view(
        &records,
        &truth,
        model.as_spectral(),
        1,
        &never,
        &mut |_| {
            own += 1;
        },
    )
    .expect("the sweep of one view");
    let mut all = 0_usize;
    for_each_pixel_jacobian(&records, &truth, model.as_spectral(), &never, &mut |_| {
        all += 1;
    })
    .expect("the sweep of every view");
    assert!(own > 0 && own < all, "{own} of {all} pixels");
    let _ = take_pass_counts();
    problem
        .view_stats(&model, &truth, 1, &never)
        .expect("the statistics");
    let (_, _, visited) = take_pass_counts();
    assert_eq!(visited, own, "only the pixels of view 1 are evaluated");
}

/// A start outside the bounds, or not finite, is clamped (a non-finite entry goes to the middle
/// of its range) before anything is evaluated, and a run that has not started moving returns that
/// point.
#[test]
fn a_start_outside_the_bounds_is_clamped_before_the_run() {
    let Small {
        records,
        model,
        photos,
        ..
    } = small_fixture(0.0);
    let config = quick_config();
    let problem = Problem::new(&records, &photos, &config).expect("the problem builds");
    let np = model.n_params();
    let (lo, hi) = bounds(&model, problem.view_count());
    let mut start = vec![0.0; np + 2];
    start[0] = f64::NAN;
    start[1] = 1.0e9;
    start[2] = -1.0e9;
    start[np] = 1.0e9;
    start[np + 1] = -1.0e9;
    let ones = vec![1.0; np];
    let ctx = context(&config, &ones);
    let out = run_lm(
        &problem,
        &model,
        &start,
        &[true; 2],
        &ctx,
        &LmSettings::new(0, 1e-9),
        &AtomicBool::new(false),
    )
    .expect("the run");
    assert_eq!(out.iterations, 0, "no iteration was allowed");
    assert_eq!(out.x[0].to_bits(), f64::midpoint(lo[0], hi[0]).to_bits());
    assert_eq!(out.x[1].to_bits(), hi[1].to_bits());
    assert_eq!(out.x[2].to_bits(), lo[2].to_bits());
    assert_eq!(out.x[np].to_bits(), hi[np].to_bits());
    assert_eq!(out.x[np + 1].to_bits(), lo[np + 1].to_bits());
}

/// Whatever the steps do, the point of a run stays inside the bounds (the candidate of every
/// try is clamped).
#[test]
fn a_run_never_leaves_the_bounds() {
    let Small {
        records,
        model,
        photos,
        ..
    } = small_fixture(0.0);
    let config = quick_config();
    let problem = Problem::new(&records, &photos, &config).expect("the problem builds");
    let np = model.n_params();
    let (lo, hi) = bounds(&model, problem.view_count());
    // Every band and gain starts on a bound.
    let mut start: Vec<f64> = (0..np + 2)
        .map(|i| if i % 2 == 0 { lo[i] } else { hi[i] })
        .collect();
    start[np] = hi[np];
    let ones = vec![1.0; np];
    let ctx = context(&config, &ones);
    let out = run_lm(
        &problem,
        &model,
        &start,
        &[true; 2],
        &ctx,
        &LmSettings::new(3, 1e-9),
        &AtomicBool::new(false),
    )
    .expect("the run");
    for (i, value) in out.x.iter().enumerate() {
        assert!(
            *value >= lo[i] && *value <= hi[i],
            "parameter {i} is {value}, outside {} to {}",
            lo[i],
            hi[i]
        );
    }
}

/// Resolver warnings are not dropped. Only the entries that say the recipe was not applied
/// as given make a note; the band budget and
/// the relations do not, and a failed resolution says the stone counts as clear.
///
/// This is the "empty stone" branch of `ChromophoreModel::resolve_zone`: a failed
/// resolution is a clear stone inside the fit loop (it runs thousands of times), and it is not
/// silent: `resolver_notes` names it once at the fitted parameters and `fitter.rs` carries it
/// as a `ResolverNote` warning on the fit.
#[test]
fn resolver_notes_name_what_was_not_applied() {
    let outcome: Result<Vec<ResolveWarning>, ResolveError> = Ok(vec![
        ResolveWarning::TreatmentSkipped {
            id: "anneal".to_owned(),
            reason: "required element Fe is absent".to_owned(),
        },
        ResolveWarning::UnknownEntry {
            id: "Zz".to_owned(),
        },
        ResolveWarning::BandsDropped {
            mode: "o_ray".to_owned(),
            count: 2,
            delta_e: 0.1,
        },
        ResolveWarning::Relation {
            id: "Fe".to_owned(),
            relation: "requires",
            other: "Ti".to_owned(),
        },
        ResolveWarning::AmountClamped {
            id: "Fe".to_owned(),
            requested: 2.0,
            used: 1.0,
        },
    ]);
    let notes = resolution_notes(&outcome);
    assert_eq!(notes.len(), 2, "{notes:?}");
    assert!(
        notes[0].contains("anneal") && notes[0].contains("Fe is absent"),
        "{}",
        notes[0]
    );
    assert!(notes[1].contains("Zz"), "{}", notes[1]);

    let failed: Result<Vec<ResolveWarning>, ResolveError> =
        Err(ResolveError::NonFinite("Fe".to_owned()));
    let notes = resolution_notes(&failed);
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert!(notes[0].contains("clear"), "{}", notes[0]);

    let clean: Result<Vec<ResolveWarning>, ResolveError> = Ok(Vec::new());
    assert!(
        resolution_notes(&clean).is_empty(),
        "a resolution without warnings has no note"
    );
}

/// A tourmaline recipe without treatments is applied as given: nothing is skipped.
#[test]
fn a_recipe_without_treatments_is_applied_as_given() {
    let model = ChromophoreModel::new("tourmaline", &[], 2).expect("tourmaline is in the catalog");
    let notes = model.resolver_notes(&model.seed(0));
    assert!(notes.is_empty(), "unexpected notes: {notes:?}");
}

/// A treatment the resolver skips is not dropped silently. The corundum beryllium
/// diffusion requires Be, and Be is a Fermi-only element of corundum, so the fixed-split fit does
/// not fit it: the recipe lacks it, the resolver skips the treatment, `resolver_notes` names it,
/// and the finished fit carries it as a `ResolverNote` warning. (The shipped zircon anneal needs
/// U, which is fitted, so it is never skipped in a fit.) No branch can skip the test.
#[test]
fn a_skipped_treatment_is_reported_as_a_note_and_as_a_fit_warning() {
    use crate::rough_plan::colour_fit::solve::output::WarningKind;
    let treatments = ["beryllium_diffusion".to_owned()];
    let model =
        ChromophoreModel::new("corundum", &treatments, 1).expect("corundum has the treatment");
    assert!(
        !model.elements().iter().any(|e| e == "Be"),
        "Be is Fermi-only, so the fit does not fit it: {:?}",
        model.elements()
    );
    let notes = model.resolver_notes(&model.seed(0));
    assert!(
        notes.iter().any(|n| n.contains("beryllium_diffusion")),
        "{notes:?}"
    );
    let Small {
        records, photos, ..
    } = small_fixture(0.0);
    let config = FitConfig {
        host_id: Some("corundum".to_owned()),
        treatments: treatments.to_vec(),
        lovo: false,
        ..quick_config()
    };
    let fit = run(&records, &photos, &config);
    assert!(
        fit.warnings.iter().any(|w| {
            w.kind == WarningKind::ResolverNote && w.message.contains("beryllium_diffusion")
        }),
        "{:?}",
        fit.warnings
    );
}

/// The gathering of task results: the first failure in task order, a cancellation for a task that
/// was not started, the values in order otherwise.
#[test]
fn gathered_task_results_keep_task_order_and_the_first_failure() {
    let failing: Vec<Option<Result<u8, FitError>>> =
        vec![Some(Ok(1)), Some(Err(FitError::NoData)), None];
    assert_eq!(collect_ok(failing), Err(FitError::NoData));
    let cut: Vec<Option<Result<u8, FitError>>> = vec![Some(Ok(1)), None];
    assert_eq!(collect_ok(cut), Err(FitError::Cancelled));
    let fine: Vec<Option<Result<u8, FitError>>> = vec![Some(Ok(1)), Some(Ok(2))];
    assert_eq!(collect_ok(fine), Ok(vec![1, 2]));
}

/// A configuration that skipped `validate` and cannot build the smoothness prior fails when the
/// prior rows are asked for, instead of running without the prior.
///
/// This is the settled "dropped prior" branch of `prior_rows`: it returns
/// `Err(FitError::Numerical)` and adds no row; it no longer falls back silently.
#[test]
fn prior_rows_fail_when_the_smoothness_prior_cannot_be_built() {
    let config = FitConfig {
        smoothness_length_nm: 1.0e9,
        ..FitConfig::default()
    };
    let model = SmoothBasisModel::new(1);
    let ones = vec![1.0; BANDS];
    let ctx = context(&config, &ones);
    let mut rows = Vec::new();
    let result = model.prior_rows(&model.seed(0), &ctx, &mut rows);
    assert!(
        matches!(result, Err(FitError::Numerical(_))),
        "the prior rows must fail"
    );
    assert!(rows.is_empty(), "no row is added when the prior fails");
}
