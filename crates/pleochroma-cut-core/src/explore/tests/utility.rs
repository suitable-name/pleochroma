//! Tests of the path utility and its guards, on hand-made figures: nothing here traces.
//!
//! Every guard that the utility owns has a test that trips it: the guarded figures
//! (2), the second grid (3), the viewer's reflection together with the face (6) and facet inflation
//! (8). The rest of the guards are in the tests of the search, the selection and the scoring.

use crate::{
    design::CutMeets,
    explore::{
        types::{
            Cost, GuardedFigure, MaterialFacts, PathFigures, SenseInputs, ShapeFigures,
            TableUpFigures, WeaknessKind,
        },
        utility::{
            FACET_COUNT_SCALE, OTHER_WEAKNESS_FREE_BAND, TABLE_UP_BRILLIANCE_FREE_BAND,
            TABLE_UP_BRILLIANCE_SCALE, cost_of, free_band, guarded_worsenings,
            new_facets_too_small, path_utility, scale, target_gain,
        },
    },
    yield_metrics::YieldReport,
};
use pleochroma::color::metrics::{
    AsetAreaShares, PatternFigures, RegionFigures, TiltMeans, TiltWindow,
};

/// A region that is lively on every figure: nothing about it fires.
fn healthy_region() -> RegionFigures {
    RegionFigures {
        lit_pct: 80.0,
        observer_pct: 5.0,
        dark_pct: 15.0,
        zone_pct: [40.0, 40.0, 20.0],
        zone_evenness: 0.9,
        static_pct: 20.0,
        flip_pct: 30.0,
        grain_pct: 2.0,
        edge_pct: 12.0,
        direction_spread_deg: 5.0,
        virtual_facets: 40,
        overhead_contrast: 10.0,
    }
}

/// A dark pocket of 40 % and one of 25 % are both of full severity; the smaller one is still a
/// gain: (37/12 - 22/12) / (37/12) = 15/37. Fails when the gain is read from the limited severity.
#[test]
fn an_improvement_past_full_severity_is_a_gain() {
    let mut base = healthy_inputs();
    base.figures.dark_pocket_pct = 40.0;
    let mut better = base.clone();
    better.figures.dark_pocket_pct = 25.0;
    let gain = target_gain(WeaknessKind::DarkPocket, &base, &better);
    assert!((gain - 15.0 / 37.0).abs() < 1e-5, "{gain}");
    // A loss past full severity is no larger than the rise in severity.
    let loss = target_gain(WeaknessKind::DarkPocket, &better, &base);
    assert!(loss.abs() < 1e-6, "{loss}");
}

/// Pattern figures of a healthy stone.
pub(super) fn healthy_pattern() -> PatternFigures {
    PatternFigures {
        center: healthy_region(),
        mid: healthy_region(),
        rim: healthy_region(),
        face: healthy_region(),
    }
}

/// The inputs of a healthy stone: no detector fires, 8 tiers and 57 facets, half the preform kept.
pub(super) fn healthy_inputs() -> SenseInputs {
    SenseInputs {
        figures: PathFigures {
            table_up: TableUpFigures {
                brilliance_pct: 85.0,
                fire_index: 1.0,
                scintillation_pct: 60.0,
                windowing_pct: 5.0,
                extinction_pct: 5.0,
                doubling_arcmin: 0.0,
                aset: Some(AsetAreaShares {
                    red_pct: 40.0,
                    green_pct: 30.0,
                    blue_pct: 15.0,
                    leak_pct: 5.0,
                    lost_pct: 5.0,
                    contrast: 20.0,
                }),
                fire_and_scintillation_measured: true,
                measured: true,
            },
            pattern: healthy_pattern(),
            pattern_second_grid: healthy_pattern(),
            dark_pocket_pct: 0.0,
            small_tilt_windowing_pct: Some([5.0, 6.0, 8.0, 10.0]),
            tilt: TiltWindow {
                max_tilt_deg: 30,
                axes: Vec::new(),
            },
            tilt_means: TiltMeans {
                brilliance: 80.0,
                windowing: 8.0,
                extinction: 8.0,
            },
            tilt_rating_range_deg: 30,
            shape: ShapeFigures {
                volumetric_yield: Some(0.5),
                carat_weight: None,
                depth_pct: Some(60.0),
                table_width_pct: Some(55.0),
                crown_height_pct: Some(15.0),
                pavilion_depth_pct: Some(43.0),
                girdle_thickness_pct: None,
                facet_count: 57,
                tier_count: 8,
                smallest_facet_area_w2: Some(0.01),
                smallest_facet_mm: None,
            },
        },
        warnings: Vec::new(),
        cut_meets: CutMeets {
            tiers: Vec::new(),
            size: 1.0,
            place: Vec::new(),
        },
        girdle_level: None,
        yield_report: YieldReport {
            volumetric_yield: Some(0.5),
            mm_per_unit: None,
            finished_volume_mm3: None,
            specific_gravity_used: None,
            carat_weight: None,
            preform_fit: None,
        },
        material: MaterialFacts {
            name: "Test".to_string(),
            refractive_index: 1.77,
            critical_angle_deg: 34.4,
            anisotropic: false,
            absorbs: false,
        },
        reference_fire_index: Some(1.0),
        region_lightness: None,
    }
}

/// `inputs` with the center's viewer's reflection set on both grids.
pub(super) fn with_center_observer(mut inputs: SenseInputs, percent: f32) -> SenseInputs {
    inputs.figures.pattern.center.observer_pct = percent;
    inputs.figures.pattern_second_grid.center.observer_pct = percent;
    inputs
}

/// `inputs` with the center's static area set on both grids.
fn with_center_static(mut inputs: SenseInputs, percent: f32) -> SenseInputs {
    inputs.figures.pattern.center.static_pct = percent;
    inputs.figures.pattern_second_grid.center.static_pct = percent;
    inputs
}

/// The cost of `figure` among `costs`.
fn cost_for(costs: &[Cost], figure: GuardedFigure) -> Option<&Cost> {
    costs.iter().find(|cost| cost.figure == figure)
}

/// Whether two numbers are the same to a thousandth.
fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-3
}

#[test]
fn an_unchanged_candidate_has_no_gain_and_no_cost() {
    let base = healthy_inputs();
    let result = path_utility(&base, &base.clone(), WeaknessKind::ViewerReflection, &[]);
    assert!(close(result.utility, 0.0));
    assert!(close(result.gain, 0.0));
    assert_eq!(result.costs, [] as [Cost; 0]);
    // Four figures, the yield, the facet count.
    assert_eq!(result.guards.len(), 6);
}

#[test]
fn the_gain_is_the_drop_in_the_severity_of_the_target() {
    let base = with_center_observer(healthy_inputs(), 30.0);
    let better = with_center_observer(healthy_inputs(), 5.0);
    let result = path_utility(&base, &better, WeaknessKind::ViewerReflection, &[]);
    // S1 reads 30 points over a limit of 20 on a scale of 30: one third.
    assert!(close(result.gain, 1.0 / 3.0), "gain {}", result.gain);
    assert!(close(result.utility, result.gain));
    assert_eq!(result.costs, [] as [Cost; 0]);
    let worse = path_utility(&better, &base, WeaknessKind::ViewerReflection, &[]);
    assert!(
        worse.gain < 0.0,
        "a target that got worse is a negative gain"
    );
}

#[test]
fn guard_2_a_loss_past_the_free_band_costs_and_one_inside_it_is_listed_free() {
    let base = healthy_inputs();
    let mut dimmer = base.clone();
    dimmer.figures.table_up.brilliance_pct -= 4.0;
    let result = path_utility(&base, &dimmer, WeaknessKind::ViewerReflection, &[]);
    let cost = cost_for(&result.costs, GuardedFigure::TableUpBrilliance).expect("a listed cost");
    assert!(close(cost.worsening, 4.0));
    let expected = (4.0 - TABLE_UP_BRILLIANCE_FREE_BAND) / TABLE_UP_BRILLIANCE_SCALE;
    assert!(close(cost.cost, expected), "cost {}", cost.cost);
    assert!(close(result.utility, -expected));

    let mut slightly = base.clone();
    slightly.figures.table_up.brilliance_pct -= 0.5;
    let result = path_utility(&base, &slightly, WeaknessKind::ViewerReflection, &[]);
    let listed = cost_for(&result.costs, GuardedFigure::TableUpBrilliance).expect("listed");
    assert!(
        close(listed.cost, 0.0),
        "inside the free band it costs nothing"
    );
    assert!(close(result.utility, 0.0));
}

/// The table-up and rated-tilt guards measure no worsening against placeholder figures.
#[test]
fn guard_2_placeholder_figures_are_not_a_worsening() {
    let base = healthy_inputs();
    let mut windier = base.clone();
    windier.figures.table_up.windowing_pct += 5.0;
    windier.figures.tilt_means.windowing += 6.5;
    windier.figures.tilt_means.brilliance -= 6.0;
    let measured = guarded_worsenings(&base, &windier, &[]);
    assert!(measured.iter().any(|(_, worse)| *worse > 5.0), "control");

    windier.figures.table_up.measured = false;
    let guards = guarded_worsenings(&base, &windier, &[]);
    for figure in [
        GuardedFigure::TableUpBrilliance,
        GuardedFigure::TableUpWindowing,
        GuardedFigure::RatedTiltBrilliance,
        GuardedFigure::RatedTiltWindowing,
    ] {
        let worse = guards
            .iter()
            .find(|(guarded, _)| *guarded == figure)
            .map(|(_, worse)| *worse)
            .expect("listed");
        assert!(worse.abs() < f32::EPSILON, "{figure:?}");
    }
}

#[test]
fn guard_2_every_guarded_figure_has_its_own_band_and_scale() {
    let base = healthy_inputs();
    let mut windier = base.clone();
    windier.figures.table_up.windowing_pct += 5.0;
    windier.figures.tilt_means.windowing += 6.5;
    windier.figures.tilt_means.brilliance -= 6.0;
    let result = path_utility(&base, &windier, WeaknessKind::ViewerReflection, &[]);
    for (figure, worsening) in [
        (GuardedFigure::TableUpWindowing, 5.0),
        (GuardedFigure::RatedTiltWindowing, 6.5),
        (GuardedFigure::RatedTiltBrilliance, 6.0),
    ] {
        let cost = cost_for(&result.costs, figure).expect("listed");
        assert!(close(cost.worsening, worsening));
        assert!(close(
            cost.cost,
            (worsening - free_band(figure)) / scale(figure)
        ));
    }
    let mut leaner = base.clone();
    leaner.figures.shape.volumetric_yield = Some(0.45);
    let result = path_utility(&base, &leaner, WeaknessKind::ViewerReflection, &[]);
    let cost = cost_for(&result.costs, GuardedFigure::Yield).expect("a yield cost");
    assert!(
        close(cost.worsening, 10.0),
        "a tenth of the yield, relative"
    );
    assert!(close(cost.cost, 0.8));
}

#[test]
fn the_cost_of_a_worsening_is_what_is_past_the_band_over_the_scale() {
    let figure = GuardedFigure::TableUpBrilliance;
    assert!(close(cost_of(figure, 0.0), 0.0));
    assert!(close(cost_of(figure, free_band(figure)), 0.0));
    assert!(close(
        cost_of(figure, free_band(figure) + scale(figure)),
        1.0
    ));
    assert!(
        close(cost_of(figure, -3.0), 0.0),
        "an improvement costs nothing"
    );
    let other = GuardedFigure::OtherWeakness(WeaknessKind::Static);
    assert!(close(free_band(other), OTHER_WEAKNESS_FREE_BAND));
}

#[test]
fn guard_3_a_gain_on_one_grid_only_is_no_gain() {
    let base = with_center_observer(healthy_inputs(), 30.0);
    let mut better = with_center_observer(healthy_inputs(), 5.0);
    // The first grid shows the gain; the shifted grid still shows the reflection.
    better.figures.pattern_second_grid.center.observer_pct = 30.0;
    let gain = target_gain(WeaknessKind::ViewerReflection, &base, &better);
    assert!(close(gain, 0.0), "gain {gain}");
    let result = path_utility(&base, &better, WeaknessKind::ViewerReflection, &[]);
    assert!(result.utility <= 0.0 + 1e-3);
}

#[test]
fn guard_3_a_loss_on_either_grid_counts_against_the_other_weaknesses() {
    let base = with_center_static(healthy_inputs(), 65.0);
    let mut worse = base.clone();
    // Only the shifted grid shows the static center getting worse.
    worse.figures.pattern_second_grid.center.static_pct = 90.0;
    let guards = guarded_worsenings(&base, &worse, &[WeaknessKind::Static]);
    let (_, worsening) = guards
        .iter()
        .find(|(figure, _)| *figure == GuardedFigure::OtherWeakness(WeaknessKind::Static))
        .expect("the static center is guarded");
    assert!(*worsening > 0.5, "worsening {worsening}");
}

#[test]
fn guard_2_a_path_that_wrecks_another_fired_weakness_has_a_negative_utility() {
    let mut base = with_center_observer(healthy_inputs(), 30.0);
    base = with_center_static(base, 65.0);
    let mut moved = with_center_observer(healthy_inputs(), 5.0);
    moved = with_center_static(moved, 95.0);
    let result = path_utility(
        &base,
        &moved,
        WeaknessKind::ViewerReflection,
        &[WeaknessKind::Static],
    );
    assert!(result.gain > 0.3);
    let cost = cost_for(
        &result.costs,
        GuardedFigure::OtherWeakness(WeaknessKind::Static),
    )
    .expect("the static center is listed");
    assert!(cost.cost > 1.0, "cost {}", cost.cost);
    assert!(result.utility < 0.0, "utility {}", result.utility);
}

#[test]
fn guard_6_moving_the_reflection_to_the_rim_is_no_gain() {
    // The center loses its reflection but the rim gains it.
    let base = with_center_observer(healthy_inputs(), 30.0);
    let honest = with_center_observer(healthy_inputs(), 5.0);
    let mut moved = with_center_observer(healthy_inputs(), 5.0);
    moved.figures.pattern.rim.observer_pct = 35.0;
    moved.figures.pattern_second_grid.rim.observer_pct = 35.0;
    let kept = target_gain(WeaknessKind::ViewerReflection, &base, &honest);
    let gain = target_gain(WeaknessKind::ViewerReflection, &base, &moved);
    assert!(close(kept, 1.0 / 3.0), "an honest gain stands, {kept}");
    assert!(
        gain < 0.0,
        "a reflection moved to the rim is no gain, {gain}"
    );
    // A rise inside the free band costs nothing.
    let mut nudged = honest;
    nudged.figures.pattern.rim.observer_pct = 6.0;
    nudged.figures.pattern_second_grid.rim.observer_pct = 6.0;
    let nudged_gain = target_gain(WeaknessKind::ViewerReflection, &base, &nudged);
    assert!(close(nudged_gain, kept), "{nudged_gain}");
}

#[test]
fn guard_8_more_facets_cost_and_a_tiny_new_facet_is_refused() {
    let base = healthy_inputs();
    let mut busier = base.clone();
    busier.figures.shape.facet_count += 20;
    let result = path_utility(&base, &busier, WeaknessKind::ViewerReflection, &[]);
    let cost = cost_for(&result.costs, GuardedFigure::FacetCount).expect("a facet cost");
    assert!(close(cost.worsening, 20.0));
    assert!(close(cost.cost, 20.0 / FACET_COUNT_SCALE));

    let mut tiny = base.figures.shape;
    tiny.tier_count += 1;
    tiny.smallest_facet_area_w2 = Some(1.0e-5);
    assert!(new_facets_too_small(base.figures.shape.tier_count, &tiny));
    tiny.smallest_facet_area_w2 = Some(0.01);
    assert!(!new_facets_too_small(base.figures.shape.tier_count, &tiny));
    let mut same_tiers = base.figures.shape;
    same_tiers.smallest_facet_area_w2 = Some(1.0e-5);
    assert!(
        !new_facets_too_small(base.figures.shape.tier_count, &same_tiers),
        "a candidate without new tiers is held to the gate only"
    );
}
