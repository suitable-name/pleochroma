//! The carat weight of a run comes from the specific gravity the run is handed, whatever the
//! design's own material is called, so it weighs in every result.
//!
//! The expected weights are `volume in mm3 * specific gravity / 200`.

use super::{
    deep::{deep_config, deep_options},
    diamond,
    golden::floating_pentalume,
};
use crate::{
    design::{ConstraintTier, Design},
    explore::{
        base::BaseAnalysis,
        score::LocalScorer,
        search::{ExploreRun, explore_design_with, explore_further_run, run_cache_key},
        types::{ExploreConfig, ExploreHooks, ExploreResult},
    },
    material::MaterialSelection,
    preform::PreformSpec,
};
use pleochroma::{geometry::meet_solver::MeetConstraint, optics::materials::GemMaterial};
use std::sync::OnceLock;

/// A material no built-in table knows.
const CUSTOM: &str = "Test Garnet";

fn named(name: &str) -> MaterialSelection {
    MaterialSelection {
        name: Some(name.to_string()),
        ..MaterialSelection::none()
    }
}

/// A block `2 x 2` wide, capped by a table at 0.5 over a floor at -1: 6 units cubed and 2 units
/// wide, so at a girdle width of 8 mm (4 mm a unit) it holds `6 * 64 = 384` mm3.
fn capped_box(material: &str) -> Design {
    let mut design = Design::fresh(PreformSpec::block(1.0, 1.0, 2.0), 96, 4, 1.62);
    design.tiers.push(ConstraintTier {
        angle_deg: 0.0,
        name: "T".to_string(),
        indices: Vec::new(),
        constraint: MeetConstraint::ScaleReference(0.5),
        imported_meet: None,
        original_notes: None,
        detached: Vec::new(),
    });
    design.girdle_diameter_mm = Some(8.0);
    design.material = named(material);
    design
}

fn close(actual: Option<f64>, expected: f64) -> bool {
    actual.is_some_and(|weight| (weight - expected).abs() <= 1e-9 * expected)
}

/// The weight `design` has at a specific gravity of 5, from its own volume.
fn weight_at_five(design: &Design) -> f64 {
    let solved = design.solve().expect("a path's design solves");
    let volume = design
        .yield_report(&solved)
        .finished_volume_mm3
        .expect("a sized closed stone has a volume");
    volume * 5.0 / 200.0
}

/// Fails while the base analysis takes the gravity from the built-in table of the design's
/// material (the custom stone weighs nothing).
#[test]
fn the_base_of_a_custom_stone_weighs_its_volume_times_its_gravity() {
    let analyse = |material: &str, gravity: Option<f64>| {
        BaseAnalysis::build(&capped_box(material), &diamond(), gravity)
            .expect("the capped box solves and closes")
    };
    let custom = analyse(CUSTOM, Some(5.0));
    // 384 mm3 * 5.0 / 200.
    assert!(close(custom.shape.carat_weight, 9.6), "{:?}", custom.shape);
    assert!(close(custom.yield_report.carat_weight, 9.6));
    assert_eq!(custom.yield_report.specific_gravity_used, Some(5.0));
    // No gravity, no weight. The handed gravity counts, not the table figure of the design's
    // own material: a stone rated as another material weighs as that one.
    assert_eq!(analyse(CUSTOM, None).shape.carat_weight, None);
    assert_eq!(analyse("Diamond", None).shape.carat_weight, None);
    assert!(close(analyse("Diamond", Some(5.0)).shape.carat_weight, 9.6));
}

/// The floating Pentalume, 10 mm wide, in [`CUSTOM`].
fn custom_pentalume() -> Design {
    let mut design = floating_pentalume();
    design.girdle_diameter_mm = Some(10.0);
    design.material = named(CUSTOM);
    design
}

fn sapphire() -> GemMaterial {
    GemMaterial::by_name("Sapphire").expect("sapphire is built in")
}

/// The run of three steps of [`custom_pentalume`] at a gravity of 5.
fn weighed_run() -> &'static ExploreResult {
    static RESULT: OnceLock<ExploreResult> = OnceLock::new();
    RESULT.get_or_init(|| {
        explore_design_with(
            &custom_pentalume(),
            &sapphire(),
            Some(5.0),
            &deep_config(1),
            &deep_options(),
            &[],
            &ExploreHooks::none(),
        )
    })
}

/// Fails while the search scores candidates, first-step or later, without the run's
/// specific gravity (no path and no step has a weight).
#[test]
fn the_base_every_path_and_every_step_of_a_run_are_weighed() {
    let result = weighed_run();
    assert!(
        close(
            result.base.figures.shape.carat_weight,
            weight_at_five(&custom_pentalume())
        ),
        "{:?}",
        result.base.figures.shape
    );
    assert!(!result.paths.is_empty(), "the culet facets gain");
    for path in &result.paths {
        assert!(close(
            path.figures.shape.carat_weight,
            weight_at_five(&path.design)
        ));
        for step in &path.steps {
            let Some(figures) = &step.figures else {
                continue;
            };
            assert!(close(
                figures.shape.carat_weight,
                weight_at_five(&step.design)
            ));
        }
    }
}

/// An earlier result whose only path is the run's own start, stored without a weight, as a run
/// that did not know the gravity left it.
fn unweighed_start() -> ExploreResult {
    let mut earlier = weighed_run().clone();
    let mut path = earlier
        .paths
        .first()
        .cloned()
        .expect("the run found a path");
    path.design = custom_pentalume();
    path.figures = earlier.base.figures.clone();
    path.figures.shape.carat_weight = None;
    earlier.paths = vec![path];
    earlier
}

fn one_step() -> ExploreConfig {
    let mut config = deep_config(1);
    config.budget.steps = 1;
    config
}

fn further_at(gravity: Option<f64>) -> ExploreResult {
    let earlier = unweighed_start();
    let config = one_step();
    let options = deep_options();
    explore_further_run(
        &earlier,
        earlier.paths[0].id,
        &sapphire(),
        &ExploreRun {
            config: &config,
            options: &options,
            extra: &[],
            hooks: &ExploreHooks::none(),
            scorer: &LocalScorer,
            specific_gravity: gravity,
        },
    )
    .expect("the path is in the earlier result")
}

/// Fails while Explore Further keeps the stored weight of its starting path or weighs its
/// paths without the run's gravity. The gravity changes the weights and nothing else.
#[test]
fn an_explore_further_level_is_weighed_and_the_gravity_changes_nothing_else() {
    let mut weighed = further_at(Some(5.0));
    let unweighed = further_at(None);
    assert!(close(
        weighed.base.figures.shape.carat_weight,
        weight_at_five(&custom_pentalume())
    ));
    assert!(!weighed.paths.is_empty(), "the culet facets gain");
    assert_eq!(unweighed.base.figures.shape.carat_weight, None);
    for path in &unweighed.paths {
        assert_eq!(path.figures.shape.carat_weight, None);
        assert_eq!(path.gated.shape.carat_weight, None);
    }

    weighed.base.figures.shape.carat_weight = None;
    for path in &mut weighed.paths {
        assert!(close(
            path.figures.shape.carat_weight,
            weight_at_five(&path.design)
        ));
        path.figures.shape.carat_weight = None;
        // The gate facts hold the shape of the same stone, so they are weighed too.
        assert!(close(
            path.gated.shape.carat_weight,
            weight_at_five(&path.design)
        ));
        path.gated.shape.carat_weight = None;
        path.base_figures.shape.carat_weight = None;
        for figures in path
            .steps
            .iter_mut()
            .filter_map(|step| step.figures.as_mut())
        {
            figures.shape.carat_weight = None;
        }
    }
    assert_eq!(weighed, unweighed);
}

/// Fails while the key of the run cache ignores the specific gravity, which would show a
/// stored result with the old weight.
#[test]
fn the_cache_key_follows_the_specific_gravity() {
    let design = capped_box(CUSTOM);
    let config = deep_config(1);
    let options = deep_options();
    let key = |gravity: Option<f64>| run_cache_key(&design, &diamond(), gravity, &config, &options);
    assert_eq!(key(Some(5.0)), key(Some(5.0)));
    assert_ne!(key(Some(5.0)), key(Some(4.0)));
    assert_ne!(key(Some(5.0)), key(None));
}
