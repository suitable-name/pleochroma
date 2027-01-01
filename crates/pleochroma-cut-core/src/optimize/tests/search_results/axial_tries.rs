//! What the axial line search that opens every coordinate sweep costs.

use super::*;
use crate::optimize::search::sweep::seam;

/// The design, the request and the configuration of one run; `flat_yield` says that no state
/// of this design can score better than it.
struct Tries {
    design: Design,
    options: OptimizeOptions,
    config: OptimizeConfig,
    flat_yield: bool,
}

/// The stand-in in a rough so large that the yield figure cannot tell two stones apart: the
/// stretches are accepted and improve nothing, so the search stands still.
fn stand_in() -> Tries {
    let mut design = imported();
    design.preform = PreformSpec::block(500.0, 1.0, 1000.0);
    let options = anchored_options(&design);
    Tries {
        design,
        options,
        config: short_steps(small_config(30)),
        flat_yield: true,
    }
}

/// A test-only counter of `evaluate_in_context` per axial stretch, with the design
/// each stretch stood on, shows that all four stretches are scored from the design the
/// search stands on and each spends exactly one evaluation: the first progress report of the
/// coordinate stage counts 4.
#[test]
fn each_axial_stretch_of_a_sweep_spends_one_evaluation() {
    let library = imported_rbc().map(|design| Tries {
        options: bounded_anchored_options(&design, 1),
        design,
        config: small_config(30),
        flat_yield: false,
    });
    on_each(stand_in(), library, check_axial_tries);
}

fn check_axial_tries(case: &Tries) {
    let _ = seam::take_axial();
    let cancel = AtomicBool::new(false);
    let reports = std::sync::Mutex::new(Vec::new());
    let on_progress = |evaluations: usize, stage: SearchStage| {
        if stage == SearchStage::Coordinate {
            reports.lock().unwrap().push(evaluations);
            if evaluations >= 2 {
                cancel.store(true, Ordering::Relaxed);
            }
        }
    };
    let hooks = SearchHooks {
        cancel: Some(&cancel),
        on_progress: Some(&on_progress),
        on_start: None,
    };
    let result = optimize_design_with(
        &case.design,
        &GemMaterial::diamond(),
        &case.config,
        &case.options,
        &hooks,
    )
    .expect("the imported design must solve");
    assert!(result.outcome.cancelled, "the run says it was cancelled");
    assert_eq!(*reports.lock().unwrap(), vec![4]);
    assert_eq!(result.outcome.evaluations, 4);
    if case.flat_yield {
        assert_eq!(
            result.outcome.before_score.to_bits(),
            100.0_f32.to_bits(),
            "no try can improve on the start"
        );
    }

    // The mechanism: each stretch made exactly one `evaluate_in_context` call, all of them
    // scored from the very same design.
    let tries = seam::take_axial();
    let multiples: Vec<f64> = tries.iter().map(|t| t.0).collect();
    assert_eq!(multiples, vec![1.0, -1.0, 2.0, -2.0]);
    assert!(
        tries.iter().all(|t| t.2 == 1),
        "calls per stretch: {tries:?}"
    );
    assert!(
        tries.iter().all(|t| t.1 == tries[0].1),
        "all stand on the same design"
    );
}
