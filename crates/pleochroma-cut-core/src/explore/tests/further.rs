//! Tests of "Explore Further": a run from a path of an earlier result.

use super::{
    assert_adds_up, brilliant, brilliant_base, diamond,
    search::{quick, quick_config, quick_options, sensing_only},
};
use crate::explore::{
    EXPLORE_MODEL_VERSION,
    gate::check_with,
    score::LocalScorer,
    search::{ExploreRun, explore_further_run},
    types::{
        ExploreConfig, ExploreHooks, ExploreOptions, ExploreResult, GateRules, MoveFamily,
        MoveParams, Path, PathId, PathStep,
    },
};
use pleochroma::observation::{ObservationReason, ObservationStatus};

/// A path of an earlier run: the brilliant itself, with the figures of the run's base.
fn stored_path(earlier: &ExploreResult) -> Path {
    let gated = check_with(
        &brilliant_base(),
        &brilliant(),
        MoveFamily::Pavilion,
        GateRules::default(),
    )
    .expect("a design passes the gate against itself");
    let mut params = MoveParams::new(MoveFamily::Pavilion);
    params.ordinal = 3;
    Path {
        id: PathId(7),
        parent: None,
        family: MoveFamily::Pavilion,
        params: params.clone(),
        chain: vec![params.clone()],
        steps: vec![PathStep {
            family: MoveFamily::Pavilion,
            params,
            design: brilliant(),
            utility: 0.1,
            full_figures: true,
            figures: Some(earlier.base.figures.clone()),
        }],
        design: brilliant(),
        addresses: crate::explore::types::WeaknessKind::ViewerReflection,
        figures: earlier.base.figures.clone(),
        base_figures: earlier.base.figures.clone(),
        gated,
        utility: 0.1,
        costs: Vec::new(),
    }
}

/// Explore Further from `from` in diamond, weighing nothing, on this computer.
fn further(
    earlier: &ExploreResult,
    from: PathId,
    config: &ExploreConfig,
    options: &ExploreOptions,
) -> Option<ExploreResult> {
    explore_further_run(
        earlier,
        from,
        &diamond(),
        &ExploreRun {
            config,
            options,
            extra: &[],
            hooks: &ExploreHooks::none(),
            scorer: &LocalScorer,
            specific_gravity: None,
        },
    )
}

#[test]
fn explore_further_needs_a_path_of_the_earlier_result() {
    let missing = further(quick(), PathId(999), &quick_config(1), &sensing_only());
    assert!(missing.is_none());
}

#[test]
fn explore_further_rejects_an_earlier_model_with_a_matching_path() {
    let mut earlier = quick().clone();
    let path = stored_path(&earlier);
    let id = path.id;
    earlier.paths = vec![path];
    let run = |held: &ExploreResult| further(held, id, &quick_config(1), &sensing_only());
    assert_eq!(
        run(&earlier).expect("a current path can be extended").model_version,
        EXPLORE_MODEL_VERSION
    );
    earlier.model_version = 3;
    assert!(run(&earlier).is_none());
    earlier.model_version = EXPLORE_MODEL_VERSION + 1;
    assert!(run(&earlier).is_none());
}

#[test]
fn explore_further_takes_its_weaknesses_from_the_stored_figures() {
    let mut earlier = quick().clone();
    let path = stored_path(&earlier);
    earlier.paths = vec![path.clone()];
    let result = further(&earlier, path.id, &quick_config(1), &sensing_only())
        .expect("the path is in the earlier result");
    assert_eq!(
        result.base.figures, path.figures,
        "stage 1 traces nothing the path already holds"
    );
    assert_eq!(result.weaknesses, quick().weaknesses);
    assert_eq!(result.tilt_rating_range_deg, 30);
    assert_adds_up(&result);

    // A wider range traces the missing profile entries; the rest of the figures stand.
    let wide_config = quick_config(1).with_tilt_rating_range(90);
    let wide = further(&earlier, path.id, &wide_config, &sensing_only())
        .expect("the path is in the earlier result");
    assert_eq!(wide.base.figures.tilt.max_tilt_deg, 90);
    assert_eq!(wide.base.figures.tilt_rating_range_deg, 90);
    assert_eq!(wide.base.figures.pattern, path.figures.pattern);
    assert_eq!(wide.base.figures.table_up, path.figures.table_up);
}

#[test]
fn explore_further_rejects_an_incomplete_stored_tilt_without_reporting_cancellation() {
    let mut earlier = quick().clone();
    let mut path = stored_path(&earlier);
    let id = path.id;
    path.figures.tilt.axes[0].measured = false;
    earlier.paths = vec![path];
    let result =
        further(&earlier, id, &quick_config(1), &sensing_only()).expect("the stored path exists");
    assert_eq!(
        result.observations.base,
        ObservationStatus::Estimated(ObservationReason::PartialCoverage,)
    );
    assert_eq!(result.observations.finalist_batches.len(), 0);
    assert_eq!(result.paths.len(), 0);
    assert!(!result.stopped_early);
}

#[test]
fn explore_further_runs_keep_the_chain_of_their_parent() {
    let mut earlier = quick().clone();
    let path = stored_path(&earlier);
    earlier.paths = vec![path.clone()];
    let result = further(&earlier, path.id, &quick_config(1), &quick_options())
        .expect("the path is in the earlier result");
    assert_adds_up(&result);
    for next in &result.paths {
        assert_eq!(next.parent, Some(path.id));
        assert_eq!(next.chain.len(), path.chain.len() + 1);
        assert_eq!(next.chain[..path.chain.len()], path.chain[..]);
        assert_eq!(next.chain.last(), Some(&next.params));
    }
}
