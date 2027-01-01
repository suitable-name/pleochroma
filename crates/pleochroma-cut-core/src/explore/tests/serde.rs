//! The JSON form of the explore data: a sensed design, a finished run, the request and the
//! options. The browser's binary transport is tested in `pleochroma-web-core`.

use crate::{
    design::{Design, SnapMove},
    explore::{
        EXPLORE_MODEL_VERSION,
        score::LocalScorer,
        search::{ExploreRun, explore_design_run},
        sense::sense_design,
        types::{
            Cost, ExploreBudget, ExploreConfig, ExploreHooks, ExploreOptions, ExploreResult,
            GateFailureKind, GuardedFigure, MoveFamily, NotTried, PathId, RefineScope, ScoredOn,
            SenseResult, Switch, Switches, WeaknessKind, WeaknessValue,
        },
    },
    manufacturability::ManufacturabilityWarning,
    templates::TEMPLATES,
};
use pleochroma::{
    geometry::meet_solver::Block,
    observation::{ObservationReason, ObservationStatus},
    optics::{materials::GemMaterial, raytracer::LightingPreset},
};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::json;
use std::collections::BTreeSet;

/// The specific gravity of quartz, so the stone has a carat weight.
const QUARTZ_GRAVITY: f64 = 2.65;

/// The Rich Teaching Design (template 5) in Quartz, 8 mm wide. Its pavilion mains sit below
/// Quartz's critical angle, so a run has weaknesses to address and better paths to find.
fn rich_design() -> Design {
    let spec = &TEMPLATES[4];
    let mut design = Design::fresh_from_spec(spec.fresh_spec(spec.default_material_selection()));
    design.tiers = spec.tiers();
    design.ensure_tier_ids();
    design.girdle_diameter_mm = Some(8.0);
    assert_eq!(design.tiers[0].name, "Pavilion Main");
    design
}

fn quartz() -> GemMaterial {
    GemMaterial::by_name("Quartz").expect("Quartz resolves")
}

/// `value` written to JSON text and read back as a fresh value.
fn through_json<T: Serialize + DeserializeOwned>(value: &T) -> T {
    let text = serde_json::to_string(value).expect("writes JSON");
    serde_json::from_str(&text).expect("reads its own JSON")
}

/// Every design of `back` kept the tier ids, which `Design`'s equality leaves out.
fn assert_same_tier_ids(back: &ExploreResult, result: &ExploreResult) {
    assert_eq!(back.paths.len(), result.paths.len());
    for (read, written) in back.paths.iter().zip(&result.paths) {
        assert!(read.design.tier_ids_eq(&written.design));
        assert_eq!(read.steps.len(), written.steps.len());
        for (read, written) in read.steps.iter().zip(&written.steps) {
            assert!(read.design.tier_ids_eq(&written.design));
        }
    }
}

/// `result` with a value in every field a plain run may leave empty or at its default.
fn with_every_field_set(result: &ExploreResult) -> ExploreResult {
    let mut full = result.clone();
    full.stopped_early = true;
    full.scored_on = ScoredOn::Worker("sentinel-server".to_string());
    full.observations.base = ObservationStatus::Estimated(ObservationReason::PartialCoverage);
    full.observations.finalist_batches[0]
        .statuses
        .push(ObservationStatus::Cancelled(
            ObservationReason::CallerStopped,
        ));
    full.base.floating = vec![2];
    full.weaknesses[0].values.push((WeaknessValue::Limit, 1.25));
    let tried = &mut full.tried.families[0];
    tried.not_tried = Some(NotTried::OverBudget);
    tried.gate_failures.insert(GateFailureKind::OffGear, 3);
    tried.too_sensitive = 4;
    tried.worse = 5;
    tried.same_as_earlier = 6;
    tried.shown = 7;

    let path = &mut full.paths[0];
    path.parent = Some(PathId(41));
    path.costs = vec![Cost {
        figure: GuardedFigure::OtherWeakness(WeaknessKind::WeakFire),
        worsening: 1.5,
        cost: 0.25,
    }];
    path.params.angle_offset_deg = Some(0.75);
    path.params.amount = Some(1.125);
    path.params.teeth = Some(-2);
    path.params.corner_tiers = vec![0, 1];
    path.params.count_change = Some(-8);
    path.params.extra.push(("sentinel_amount", 2.5));
    path.chain.push(path.params.clone());
    path.gated.floating = vec![1];
    path.gated.table_set_by_size = true;
    path.gated.outline_changed = true;
    path.gated.snapped = vec![SnapMove {
        tier: 1,
        old_mast: 0.5,
        new_mast: 0.625,
        meets: vec![0],
    }];
    path.steps[0].full_figures = true;
    path.steps[0].figures = Some(path.figures.clone());
    full
}

/// Fails when a populated field of a run is skipped on write or defaulted on read, at any
/// depth (paths, steps, moves, figures, gate facts, tried families, observations), or when a
/// design comes back changed.
#[test]
fn a_populated_run_comes_back_from_json_field_for_field() {
    let design = rich_design();
    let config = ExploreConfig::quick(7);
    let options = ExploreOptions::default();
    let result = explore_design_run(
        &design,
        &quartz(),
        &ExploreRun {
            config: &config,
            options: &options,
            extra: &[],
            hooks: &ExploreHooks::none(),
            scorer: &LocalScorer,
            specific_gravity: Some(QUARTZ_GRAVITY),
        },
    );
    assert_eq!(result.model_version, EXPLORE_MODEL_VERSION);
    assert_eq!(result.tilt_rating_range_deg, 30);
    assert_eq!(result.scored_on, ScoredOn::ThisComputer);
    assert_eq!(result.base.tier_count, design.tiers.len());
    assert!(result.base.figures.shape.carat_weight.is_some());
    assert_ne!(result.weaknesses.len(), 0, "the shallow pavilion is weak");
    assert_ne!(
        result.paths.len(),
        0,
        "a steeper pavilion is a path\nbase: {:?}\nweaknesses: {:?}\ntried: {:?}",
        result.base.figures,
        result.weaknesses,
        result.tried.families
    );
    // The stone's fault is its pavilion under the critical angle: a path cuts it steeper and so
    // loses less of the face looking straight down.
    assert!(
        result.paths.iter().any(|path| {
            path.design.tiers[0].angle_deg.abs() > design.tiers[0].angle_deg.abs()
                && path.figures.table_up.extinction_pct
                    < result.base.figures.table_up.extinction_pct
        }),
        "no path steepens the pavilion: {:?}",
        result.paths
    );
    assert_ne!(result.paths[0].steps.len(), 0);
    assert_ne!(result.paths[0].chain.len(), 0);
    assert_eq!(result.tried.families.len(), MoveFamily::ALL.len());
    assert_ne!(result.observations.finalist_batches.len(), 0);

    let back = through_json(&result);
    assert_eq!(back, result);
    assert_same_tier_ids(&back, &result);

    let full = with_every_field_set(&result);
    let back = through_json(&full);
    assert_eq!(back, full);
    assert_same_tier_ids(&back, &full);
}

/// Fails when a sensed input or a weakness is skipped on write or defaulted on read.
#[test]
fn a_sensed_design_comes_back_from_json_field_for_field() {
    let design = rich_design();
    let sensed = sense_design(&design, &quartz(), Some(QUARTZ_GRAVITY), 30, None, &|| {
        false
    })
    .expect("the rich design senses");
    assert_eq!(sensed.inputs.material.name, "Quartz");
    assert_eq!(sensed.inputs.figures.tilt_rating_range_deg, 30);
    assert!(sensed.inputs.figures.shape.carat_weight.is_some());
    assert!(sensed.inputs.reference_fire_index.is_some());
    assert!(sensed.inputs.girdle_level.is_some());
    assert_ne!(sensed.weaknesses.len(), 0);
    assert_eq!(through_json::<SenseResult>(&sensed), sensed);

    // Quartz is colorless and the design has no warning to carry: set both.
    let mut full = sensed;
    full.inputs.region_lightness = Some([11.5, 12.5, 13.5]);
    full.inputs
        .warnings
        .push(ManufacturabilityWarning::ConcaveSliver { facet: 3 });
    assert_eq!(through_json(&full), full);
}

/// Fails when a field of the run request is renamed, skipped on write or defaulted on
/// read; every value differs from the default.
#[test]
fn a_request_has_exactly_these_json_values() {
    let config = ExploreConfig {
        // Past 2^53, where a reader that goes through `f64` loses the last bit.
        seed: 9_007_199_254_740_993,
        budget: ExploreBudget {
            families: 11,
            seeds_per_family: 12,
            keep_per_family: 13,
            probe_per_family: 14,
            probe_evaluations: 15,
            refine_evaluations: 16,
            refine_scope: RefineScope::Stone,
            steps: 4,
            carry: [9, 7, 5, 3],
            later_seeds_per_family: 17,
            later_probe_per_design: 18,
            later_keep_per_design: 19,
            gate_checks: 20,
            screening_units: 21,
            refinement_units: 22,
            refinement_solves: 23,
            final_scoring_units: 24,
            total_units: 25,
            total_units_wide: 26,
        },
        max_paths: 3,
        tilt_rating_range_deg: 90,
        max_lanes: Some(5),
        lighting: LightingPreset::DaylightSun,
    };
    assert_eq!(
        serde_json::to_value(config).expect("writes JSON"),
        json!({
            "seed": 9_007_199_254_740_993_u64,
            "budget": {
                "families": 11,
                "seeds_per_family": 12,
                "keep_per_family": 13,
                "probe_per_family": 14,
                "probe_evaluations": 15,
                "refine_evaluations": 16,
                "refine_scope": "Stone",
                "steps": 4,
                "carry": [9, 7, 5, 3],
                "later_seeds_per_family": 17,
                "later_probe_per_design": 18,
                "later_keep_per_design": 19,
                "gate_checks": 20,
                "screening_units": 21,
                "refinement_units": 22,
                "refinement_solves": 23,
                "final_scoring_units": 24,
                "total_units": 25,
                "total_units_wide": 26,
            },
            "max_paths": 3,
            "tilt_rating_range_deg": 90,
            "max_lanes": 5,
            "lighting": "DaylightSun",
        })
    );
    assert_eq!(through_json(&config), config);
    let default = ExploreConfig::default();
    assert_eq!(through_json(&default), default);
}

/// Fails when a switch, the block or the family list is skipped on write or defaulted on
/// read. The default options are the control.
#[test]
fn run_options_have_exactly_these_json_values() {
    let options = ExploreOptions {
        switches: Switches::ALL_ON
            .with(Switch::AddFacets, false)
            .with(Switch::KeepOutline, false),
        block: Some(Block::Crown),
        families: Some(BTreeSet::from([MoveFamily::Table, MoveFamily::Culet])),
    };
    // Five switch bits without the first and the fourth: 31 - 1 - 8.
    assert_eq!(
        serde_json::to_value(&options).expect("writes JSON"),
        json!({"switches": 22, "block": "Crown", "families": ["Culet", "Table"]})
    );
    assert_eq!(through_json(&options), options);

    let default = ExploreOptions::default();
    assert_eq!(
        serde_json::to_value(&default).expect("writes JSON"),
        json!({"switches": 31, "block": null, "families": null})
    );
    assert_eq!(through_json(&default), default);
}
