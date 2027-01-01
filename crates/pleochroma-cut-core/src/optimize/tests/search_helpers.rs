//! Tests for [`super::super::search`]'s `seeded_permutation`, for
//! [`super::super::SearchStage`]'s code round-trip, for
//! [`super::super::inclusive_max_evaluations`] and for the provenance's scoring identity.

use super::super::{
    OptimizeConfig, OptimizeOptions, SearchStage, ShapeTarget, effective_starts,
    inclusive_max_evaluations, inclusive_max_evaluations_for,
    options::{PatternGoal, PatternTerm},
    provenance::{scoring_identity, scoring_identity_in_model},
    search,
};
use pleochroma::{color::metrics::PatternRequest, optics::materials::GemMaterial};

// --- seeded_permutation ---

#[test]
fn seeded_permutation_is_a_real_permutation() {
    let mut sorted = search::seeded_permutation(10, 12345);
    sorted.sort_unstable();
    assert_eq!(sorted, (0..10).collect::<Vec<_>>());
}

#[test]
fn seeded_permutation_is_deterministic_for_the_same_seed() {
    assert_eq!(
        search::seeded_permutation(20, 42),
        search::seeded_permutation(20, 42)
    );
}

#[test]
fn seeded_permutation_differs_across_seeds_almost_always() {
    assert_ne!(
        search::seeded_permutation(20, 1),
        search::seeded_permutation(20, 2)
    );
}

// --- SearchStage::to_code / from_code ---

#[test]
fn search_stage_code_round_trips_every_variant() {
    for stage in [
        SearchStage::BaselineFull,
        SearchStage::Coordinate,
        SearchStage::Polish,
        SearchStage::FinalFull,
        SearchStage::Screening,
        SearchStage::Rows,
    ] {
        assert_eq!(SearchStage::from_code(stage.to_code()), stage);
    }
}

#[test]
fn search_stage_from_code_defaults_an_unknown_value_to_coordinate() {
    assert_eq!(SearchStage::from_code(255), SearchStage::Coordinate);
}

// --- inclusive_max_evaluations ---

#[test]
fn inclusive_max_evaluations_adds_the_polish_stage_s_default_cap() {
    let config = OptimizeConfig {
        max_evaluations: 200,
        polish_start_step_deg: Some(0.5),
        polish_max_evaluations: None,
        ..OptimizeConfig::default()
    };
    // `run_polish_stage`'s own default: `3 * free_tier_count + 20`.
    assert_eq!(inclusive_max_evaluations(&config, 10), 200 + 3 * 10 + 20);
}

#[test]
fn inclusive_max_evaluations_excludes_polish_when_disabled() {
    let config = OptimizeConfig {
        max_evaluations: 200,
        polish_start_step_deg: None,
        ..OptimizeConfig::default()
    };
    assert_eq!(inclusive_max_evaluations(&config, 10), 200);
}

#[test]
fn inclusive_max_evaluations_honors_an_explicit_polish_cap() {
    let config = OptimizeConfig {
        max_evaluations: 200,
        polish_start_step_deg: Some(0.5),
        polish_max_evaluations: Some(50),
        ..OptimizeConfig::default()
    };
    assert_eq!(inclusive_max_evaluations(&config, 10), 250);
}

#[test]
fn inclusive_max_evaluations_adds_screening_and_one_polish_per_polished_start() {
    let config = OptimizeConfig {
        max_evaluations: 800,
        polish_start_step_deg: Some(0.5),
        polish_max_evaluations: Some(50),
        starts: 8,
        ..OptimizeConfig::default()
    };
    // 10 free tiers afford 800 / 80 = 10 starts, so all 8 run: 4 * 7 = 28 screening draws.
    assert_eq!(inclusive_max_evaluations(&config, 10), 800 + 28 + 50);
    assert_eq!(
        inclusive_max_evaluations_for(&config, 3, 10),
        800 + 28 + 3 * 50
    );
    // Never more polish budgets than starts.
    assert_eq!(
        inclusive_max_evaluations_for(&config, 20, 10),
        800 + 28 + 8 * 50
    );
}

#[test]
fn inclusive_max_evaluations_ignores_starts_the_budget_cannot_afford() {
    let config = OptimizeConfig {
        max_evaluations: 70,
        polish_start_step_deg: Some(0.5),
        polish_max_evaluations: Some(50),
        starts: 8,
        ..OptimizeConfig::default()
    };
    // 10 free tiers need 80 evaluations per start, so only one start fits the budget.
    assert_eq!(effective_starts(&config, 10), 1);
    assert_eq!(inclusive_max_evaluations_for(&config, 3, 10), 70 + 50);
}

// --- the provenance's scoring identity ---

fn shape_options(weight: f32) -> OptimizeOptions {
    OptimizeOptions {
        shape_target: Some(ShapeTarget {
            table_percent: Some(55.0),
            crown_to_pavilion: Some(0.4),
            weight,
        }),
        ..OptimizeOptions::default()
    }
}

/// Two runs that are the same search read the same: how many lanes ran them and how many
/// starts were asked for (the result reports what ran) are not part of what scored, and a
/// shape target that cannot change a score is no target.
#[test]
fn the_scoring_identity_ignores_execution_knobs_and_an_inactive_shape_target() {
    let material = GemMaterial::diamond();
    let options = OptimizeOptions::default();
    let base = OptimizeConfig::default();
    let identity = scoring_identity(&material, &base, &options);
    for (starts, max_lanes) in [(0, 0), (1, 5), (4, 2), (8, 1)] {
        let config = OptimizeConfig {
            starts,
            max_lanes,
            ..base
        };
        assert_eq!(scoring_identity(&material, &config, &options), identity);
    }
    for weight in [0.0, -1.0, f32::NAN] {
        assert_eq!(
            scoring_identity(&material, &base, &shape_options(weight)),
            identity,
            "a shape target of weight {weight} adds nothing to a score"
        );
    }
}

/// Two identities that differ only in the figure model differ, without a pattern term and
/// with one, and the model is named before the term. Fails when only a pattern run is stamped, or
/// the model is left out.
#[test]
fn the_identity_changes_with_the_figure_model() {
    let material = GemMaterial::diamond();
    let config = OptimizeConfig::default();
    let patterned = OptimizeOptions {
        pattern_term: Some(PatternTerm {
            goal: PatternGoal::CenterObserver,
            weight: 10.0,
            request: PatternRequest::screening(),
        }),
        ..OptimizeOptions::default()
    };
    for options in [OptimizeOptions::default(), patterned.clone()] {
        let [one, two] =
            [1, 2].map(|model| scoring_identity_in_model(model, &material, &config, &options));
        assert_ne!(one, two);
        assert!(
            one.contains("|model:1") && two.contains("|model:2"),
            "{two}"
        );
        assert_eq!(one.replace("|model:1", "|model:2"), two);
    }
    let identity = scoring_identity_in_model(2, &material, &config, &patterned);
    let model = identity.find("|model:2").expect("the model is named");
    let term = identity.find("|pattern:").expect("the term is named");
    assert!(model < term, "{identity}");
}

/// What does change a score or the search is still told apart.
#[test]
fn the_scoring_identity_still_tells_real_differences_apart() {
    let material = GemMaterial::diamond();
    let options = OptimizeOptions::default();
    let base = OptimizeConfig::default();
    let identity = scoring_identity(&material, &base, &options);
    let other_seed = OptimizeConfig { seed: 1, ..base };
    let other_budget = OptimizeConfig {
        max_evaluations: base.max_evaluations + 1,
        ..base
    };
    assert_ne!(scoring_identity(&material, &other_seed, &options), identity);
    assert_ne!(
        scoring_identity(&material, &other_budget, &options),
        identity
    );
    assert_ne!(
        scoring_identity(&material, &base, &shape_options(1.0)),
        identity
    );
    assert_ne!(
        scoring_identity(&material, &base, &shape_options(2.0)),
        scoring_identity(&material, &base, &shape_options(1.0))
    );
    let anchored = OptimizeOptions {
        vary_anchored: true,
        ..options
    };
    assert_ne!(scoring_identity(&material, &base, &anchored), identity);
}
