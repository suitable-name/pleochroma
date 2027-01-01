//! Tests of the warm starts of `fit_records_with`.
//!
//! Every test uses the small fixture (a cube seen from two views on a 10 x 10 working grid, one
//! smooth zone, 64 samples per pixel) with the quick configuration and without the
//! cross-validation and the metamer search, so a fit takes well under a second and a test runs a
//! few fits at most.

use std::sync::atomic::AtomicBool;

use super::*;
use crate::rough_plan::colour_fit::solve::{
    ColourFit, FitStarts, fit_records_with, fit_records_without_spread,
};

/// The configuration of these tests: the quick one without the leave-one-view-out refits.
fn warm_config() -> FitConfig {
    FitConfig {
        lovo: false,
        ..quick_config()
    }
}

/// The fit of the fixture without the metamer search, from `starts`, with the progress reports.
fn fit_from(
    fixture: &Small,
    config: &FitConfig,
    starts: Option<&FitStarts>,
    reports: &mut Vec<(FitStage, f32)>,
) -> (ColourFit, FitStarts) {
    fit_records_with(
        &fixture.records,
        &fixture.photos,
        config,
        &AtomicBool::new(false),
        &mut |p| reports.push((p.stage, p.fraction)),
        false,
        starts,
    )
    .expect("the fit runs")
}

/// The `Debug` text of a fit: it prints the digits that read back to the same bits, so equal
/// texts are equal bits.
fn bits(fit: &ColourFit) -> String {
    format!("{fit:?}")
}

#[test]
fn no_start_gives_the_fit_of_the_public_function_bit_for_bit() {
    let fixture = small_fixture(0.15);
    let config = warm_config();
    let (internal, solved) = fit_from(&fixture, &config, None, &mut Vec::new());
    let public = fit_records_without_spread(
        &fixture.records,
        &fixture.photos,
        &config,
        &AtomicBool::new(false),
        &mut |_| {},
    )
    .expect("the fit runs");
    assert_eq!(bits(&internal), bits(&public), "the same fit");
    assert_eq!(solved.entries.len(), 1, "one model without a host");
    assert_eq!(solved.entries[0].0, ModelKind::SmoothBasis);
    assert!(!solved.trusted, "the solutions are not marked as trusted");
}

#[test]
fn a_start_of_the_wrong_length_or_kind_is_ignored() {
    let fixture = small_fixture(0.15);
    let config = warm_config();
    let (reference, solved) = fit_from(&fixture, &config, None, &mut Vec::new());
    let (kind, x) = solved.entries[0].clone();
    let mut short = x.clone();
    short.pop();
    let mut long = x.clone();
    long.push(0.0);
    let wrong_kind = FitStarts {
        entries: vec![(ModelKind::Chromophore, x)],
        trusted: false,
    };
    for starts in [
        FitStarts {
            entries: vec![(kind, short)],
            trusted: false,
        },
        FitStarts {
            entries: vec![(kind, long)],
            trusted: false,
        },
        wrong_kind,
    ] {
        let (fit, _) = fit_from(&fixture, &config, Some(&starts), &mut Vec::new());
        assert_eq!(bits(&fit), bits(&reference), "the start is ignored");
    }
}

/// A fit started from the converged solution of the base geometry (the refinement's inner
/// fit) takes fewer iterations than the cold multi-start and reaches the same objective.
#[test]
fn a_converged_warm_start_is_used_and_is_much_cheaper() {
    let fixture = small_fixture(0.15);
    let config = warm_config();
    let (cold, solved) = fit_from(&fixture, &config, None, &mut Vec::new());
    let (warm, _) = fit_from(&fixture, &config, Some(&solved), &mut Vec::new());
    let (cold_fit, warm_fit) = (cold.chosen_fit(), warm.chosen_fit());
    assert!(warm_fit.converged, "the warm fit converged");
    assert!(
        warm_fit.iterations < cold_fit.iterations,
        "warm {} iterations, cold {}",
        warm_fit.iterations,
        cold_fit.iterations
    );
    assert!(
        warm_fit.cost <= 1e-6f64.mul_add(cold_fit.cost.abs().max(1.0), cold_fit.cost),
        "warm objective {} above the cold one {}",
        warm_fit.cost,
        cold_fit.cost
    );
}

#[test]
fn a_warm_start_that_did_not_converge_never_gives_a_worse_fit() {
    let fixture = small_fixture(0.15);
    // One iteration per stage: no run converges, the warm one from a bad start least of all.
    let config = FitConfig {
        max_iterations: 1,
        ..warm_config()
    };
    let (cold, solved) = fit_from(&fixture, &config, None, &mut Vec::new());
    let bad = FitStarts {
        entries: vec![(solved.entries[0].0, vec![0.0; solved.entries[0].1.len()])],
        trusted: false,
    };
    let mut reports = Vec::new();
    let (warm, _) = fit_from(&fixture, &config, Some(&bad), &mut reports);
    assert!(
        warm.chosen_fit().cost <= cold.chosen_fit().cost,
        "the kept fit {} is worse than the cold one {}",
        warm.chosen_fit().cost,
        cold.chosen_fit().cost
    );
    let fitting: Vec<f32> = reports
        .iter()
        .filter(|(stage, _)| *stage == FitStage::Fitting)
        .map(|&(_, fraction)| fraction)
        .collect();
    assert!(!fitting.is_empty(), "the fit reports its progress");
    assert!(
        fitting.windows(2).all(|pair| pair[0] <= pair[1]),
        "the progress went backwards: {fitting:?}"
    );
}

/// The final fit of `fit_colour` starts from the solution of the roughness search instead
/// of repeating the whole multi-start. A warm final fit is one start (`seed_costs` has one entry)
/// or, when it did not converge, a counted fallback to the cold check; the cold final fit (the
/// cold start, switched on through the test seam) runs every seed.
#[test]
fn the_final_fit_starts_from_the_roughness_search_solution() {
    use super::super::{FitInputs, RoughnessSearch, fit_colour, seam};
    use crate::rough_plan::colour_fit::{
        forward::SurfaceMap,
        test_timing::{RigScene, smooth_truth, synthetic_photos},
    };
    let scene = RigScene::new(24, 32, 0);
    let records = scene.trace(&SurfaceMap::frosted(0.3), None);
    let photos = synthetic_photos(&records, &*smooth_truth(1));
    let config = FitConfig {
        preferred_model: Some(ModelKind::SmoothBasis),
        roughness: Some(RoughnessSearch {
            evaluations: 2,
            ..RoughnessSearch::default()
        }),
        ..warm_config()
    };
    let surfaces = SurfaceMap::polished();
    let frosted: &(dyn Fn(f32) -> SurfaceMap + Sync) = &SurfaceMap::frosted;
    let inputs = FitInputs {
        forward: scene.input(&surfaces, None),
        observed: &photos,
        config: &config,
        surfaces_for_roughness: Some(frosted),
    };
    let run = |cold: bool| {
        seam::set_cold_final_fit(cold);
        let _ = seam::take_counters();
        let fit = fit_colour(&inputs, &AtomicBool::new(false), &mut |_| {}).expect("the fit runs");
        seam::set_cold_final_fit(false);
        (fit, seam::take_counters())
    };
    let (warm, warm_counters) = run(false);
    let (cold, cold_counters) = run(true);
    assert!(
        warm.chosen_fit().seed_costs.len() == 1 || warm_counters.fallbacks >= 1,
        "the final fit did not start from the search's solution"
    );
    assert_eq!(
        cold_counters.fallbacks, 0,
        "a cold final fit has no warm attempt"
    );
    assert_eq!(cold.chosen_fit().seed_costs.len(), config.seeds);
}

#[test]
fn a_trusted_start_is_taken_as_it_is_even_when_it_did_not_converge() {
    let fixture = small_fixture(0.15);
    let config = FitConfig {
        max_iterations: 1,
        ..warm_config()
    };
    let (_, solved) = fit_from(&fixture, &config, None, &mut Vec::new());
    let trusted = FitStarts {
        entries: vec![(solved.entries[0].0, vec![0.0; solved.entries[0].1.len()])],
        trusted: true,
    };
    let (fit, _) = fit_from(&fixture, &config, Some(&trusted), &mut Vec::new());
    let chosen = fit.chosen_fit();
    // A warm fit has one entry in `seed_costs`; the multi-start of a cold fit has one per seed.
    assert_eq!(chosen.seed_costs.len(), 1, "the warm fit was kept");
    assert!(!chosen.converged, "one iteration does not converge");
}
