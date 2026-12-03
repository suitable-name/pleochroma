//! Tests of the sensing: the twelve detectors on hand-made figures, the severity rules, the pattern
//! goals, and the one measurement on the standard round brilliant.
//!
//! The detector tests build a `SenseInputs` of a healthy stone (nothing fires) and change the one
//! figure under test, so they trace nothing. The last tests trace the brilliant once each.

use super::{brilliant, diamond};
use crate::{
    design::{CutMeet, CutMeets},
    explore::{
        sense::{
            DARK_POCKET_MIN_POSES, FIRED_SEVERITY_FLOOR, MeasuredFigures, ROCK_STACK_POSES,
            S1_CENTER_OBSERVER_MIN_PCT, S3_CENTER_MIN_PCT, S3_FACE_MIN_PCT, SensedStone,
            dark_pocket_min_poses_for, detect, goal_severity, measure_stone, path_figures,
            reference_fire_index, sense_design, weakness_severity, weakness_severity_second_grid,
        },
        types::{
            MaterialFacts, PathFigures, Region, SenseInputs, ShapeFigures, TableUpFigures,
            Weakness, WeaknessKind, WeaknessValue,
        },
    },
    optimize::PatternGoal,
    yield_metrics::YieldReport,
};
use pleochroma::color::metrics::{
    AsetAreaShares, CellState, PatternCell, PatternFigures, PatternPose, PatternStack,
    RegionFigures, TiltMeans, TiltWindow, tilt_window_means,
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

/// Pattern figures of a healthy stone: every region is [`healthy_region`].
fn healthy_pattern() -> PatternFigures {
    PatternFigures {
        center: healthy_region(),
        mid: healthy_region(),
        rim: healthy_region(),
        face: healthy_region(),
    }
}

/// The inputs of a healthy stone: no detector fires.
fn healthy_inputs() -> SenseInputs {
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

/// The weakness of `kind` in `inputs`, when it fires.
fn found(inputs: &SenseInputs, kind: WeaknessKind) -> Option<Weakness> {
    detect(inputs)
        .into_iter()
        .find(|weakness| weakness.kind == kind)
}

/// The number a weakness carries for `value`.
fn value_of(weakness: &Weakness, value: WeaknessValue) -> Option<f32> {
    weakness
        .values
        .iter()
        .find(|(name, _)| *name == value)
        .map(|(_, number)| *number)
}

/// Whether `kind` fires on `inputs`.
fn fires(inputs: &SenseInputs, kind: WeaknessKind) -> bool {
    found(inputs, kind).is_some()
}

#[test]
fn a_healthy_stone_fires_nothing() {
    let inputs = healthy_inputs();
    assert_eq!(detect(&inputs), [] as [Weakness; 0]);
    for kind in WeaknessKind::ALL {
        assert_eq!(
            weakness_severity(kind, &inputs).to_bits(),
            0.0_f32.to_bits()
        );
    }
}

#[test]
fn s1_needs_the_center_to_stand_out_from_the_face() {
    let mut inputs = healthy_inputs();
    inputs.figures.pattern.center.observer_pct = 27.0;
    inputs.figures.pattern.face.observer_pct = 9.0;
    let weakness = found(&inputs, WeaknessKind::ViewerReflection).expect("27 against 9 fires");
    assert_eq!(weakness.region, Region::Center);
    assert_eq!(
        value_of(&weakness, WeaknessValue::CenterObserverPct),
        Some(27.0)
    );
    assert_eq!(
        value_of(&weakness, WeaknessValue::FaceObserverPct),
        Some(9.0)
    );
    // The same share all over the face is not a weak center.
    inputs.figures.pattern.face.observer_pct = 25.0;
    assert!(!fires(&inputs, WeaknessKind::ViewerReflection));
    // Below the floor does not fire, whatever the face has.
    inputs.figures.pattern.center.observer_pct = S1_CENTER_OBSERVER_MIN_PCT - 1.0;
    inputs.figures.pattern.face.observer_pct = 1.0;
    assert!(!fires(&inputs, WeaknessKind::ViewerReflection));
}

#[test]
fn s1_does_not_count_a_reflection_moved_to_the_rim_as_a_gain() {
    let mut before = healthy_inputs();
    before.figures.pattern.center.observer_pct = 27.0;
    before.figures.pattern.face.observer_pct = 9.0;
    // The center share falls, but the face share rises with it.
    let mut after = before.clone();
    after.figures.pattern.center.observer_pct = 22.0;
    after.figures.pattern.face.observer_pct = 11.0;
    let severity = |inputs: &SenseInputs| weakness_severity(WeaknessKind::ViewerReflection, inputs);
    assert!(severity(&after) < severity(&before));
    after.figures.pattern.face.observer_pct = 12.0;
    assert!(
        !fires(&after, WeaknessKind::ViewerReflection),
        "22 is under twice 12"
    );
    assert_eq!(severity(&after).to_bits(), 0.0_f32.to_bits());
}

#[test]
fn s2_fires_on_a_thin_light_mix_or_a_single_zone_without_dark() {
    let mut inputs = healthy_inputs();
    inputs.figures.pattern.center.zone_evenness = 0.2;
    let weakness = found(&inputs, WeaknessKind::OneNoteCenter).expect("a thin mix fires");
    assert_eq!(weakness.region, Region::Center);
    assert_eq!(
        value_of(&weakness, WeaknessValue::CenterZoneEvenness),
        Some(0.2)
    );

    let mut single = healthy_inputs();
    single.figures.pattern.center.zone_pct = [80.0, 10.0, 10.0];
    single.figures.pattern.center.dark_pct = 1.0;
    let weakness = found(&single, WeaknessKind::OneNoteCenter).expect("one zone, no dark fires");
    assert_eq!(
        value_of(&weakness, WeaknessValue::LargestZonePct),
        Some(80.0)
    );
    // With a dark share the single zone alone is not enough.
    single.figures.pattern.center.dark_pct = 10.0;
    assert!(!fires(&single, WeaknessKind::OneNoteCenter));
}

#[test]
fn s3_names_the_center_before_the_face() {
    let mut inputs = healthy_inputs();
    inputs.figures.pattern.center.static_pct = S3_CENTER_MIN_PCT;
    let weakness = found(&inputs, WeaknessKind::Static).expect("the center clause fires");
    assert_eq!(weakness.region, Region::Center);

    let mut face = healthy_inputs();
    face.figures.pattern.face.static_pct = S3_FACE_MIN_PCT;
    let weakness = found(&face, WeaknessKind::Static).expect("the face clause fires");
    assert_eq!(weakness.region, Region::Face);
    assert_eq!(
        value_of(&weakness, WeaknessValue::FaceStaticPct),
        Some(S3_FACE_MIN_PCT)
    );

    face.figures.pattern.face.static_pct = S3_FACE_MIN_PCT - 0.5;
    assert!(!fires(&face, WeaknessKind::Static));
}

#[test]
fn s4_fires_on_a_coarse_ratio_or_few_virtual_facets() {
    let mut few = healthy_inputs();
    few.figures.pattern.center.virtual_facets = 5;
    let weakness = found(&few, WeaknessKind::CoarseCenter).expect("five facets fire");
    assert_eq!(
        value_of(&weakness, WeaknessValue::CenterVirtualFacets),
        Some(5.0)
    );

    let mut coarse = healthy_inputs();
    coarse.figures.pattern.center.grain_pct = 10.0;
    coarse.figures.pattern.mid.grain_pct = 2.0;
    let weakness = found(&coarse, WeaknessKind::CoarseCenter).expect("a ratio of five fires");
    assert_eq!(
        value_of(&weakness, WeaknessValue::CenterGrainPct),
        Some(10.0)
    );
    assert_eq!(value_of(&weakness, WeaknessValue::MidGrainPct), Some(2.0));

    // No mid region to compare with: the ratio clause does not fire.
    coarse.figures.pattern.mid = RegionFigures::default();
    assert!(!fires(&coarse, WeaknessKind::CoarseCenter));
}

#[test]
fn s5_judges_five_ten_and_fifteen_degrees_while_table_up_is_closed() {
    let mut inputs = healthy_inputs();
    inputs.figures.small_tilt_windowing_pct = Some([5.0, 18.0, 12.0, 30.0]);
    let weakness = found(&inputs, WeaknessKind::SmallTiltWindow).expect("18 at 10 degrees fires");
    assert_eq!(value_of(&weakness, WeaknessValue::TiltDegrees), Some(10.0));
    assert_eq!(
        value_of(&weakness, WeaknessValue::SmallTiltWindowingPct),
        Some(18.0)
    );

    // The 20 degree reading is reported, not judged.
    inputs.figures.small_tilt_windowing_pct = Some([5.0, 6.0, 8.0, 40.0]);
    assert!(!fires(&inputs, WeaknessKind::SmallTiltWindow));

    // A window that is already open at table-up is the table-up Check's business.
    inputs.figures.small_tilt_windowing_pct = Some([5.0, 18.0, 12.0, 30.0]);
    inputs.figures.table_up.windowing_pct = 20.0;
    assert!(!fires(&inputs, WeaknessKind::SmallTiltWindow));

    // Without the four readings nothing fires.
    inputs.figures.table_up.windowing_pct = 5.0;
    inputs.figures.small_tilt_windowing_pct = None;
    assert!(!fires(&inputs, WeaknessKind::SmallTiltWindow));
}

#[test]
fn s6_reads_the_stored_dark_pocket() {
    let mut inputs = healthy_inputs();
    inputs.figures.dark_pocket_pct = 5.0;
    let weakness = found(&inputs, WeaknessKind::DarkPocket).expect("5 percent fires");
    assert_eq!(value_of(&weakness, WeaknessValue::DarkPocketPct), Some(5.0));
    inputs.figures.dark_pocket_pct = 2.9;
    assert!(!fires(&inputs, WeaknessKind::DarkPocket));
}

#[test]
fn s7_names_the_region_with_the_least_contrast() {
    let mut inputs = healthy_inputs();
    inputs.figures.table_up.aset = Some(AsetAreaShares {
        contrast: 3.0,
        ..inputs
            .figures
            .table_up
            .aset
            .expect("the healthy stone has zones")
    });
    inputs.figures.pattern.mid.overhead_contrast = 1.0;
    let weakness = found(&inputs, WeaknessKind::LowContrast).expect("3 is under the floor");
    assert_eq!(weakness.region, Region::Mid);
    assert_eq!(value_of(&weakness, WeaknessValue::FaceContrast), Some(3.0));
    assert_eq!(
        value_of(&weakness, WeaknessValue::RegionContrast),
        Some(1.0)
    );
    // Zones that were not traced give no reading.
    inputs.figures.table_up.aset = None;
    assert!(!fires(&inputs, WeaknessKind::LowContrast));
}

#[test]
fn s8_compares_the_fire_with_the_reference_stone() {
    let mut inputs = healthy_inputs();
    inputs.figures.table_up.fire_index = 0.4;
    let weakness = found(&inputs, WeaknessKind::WeakFire).expect("0.4 against 1.0 fires");
    assert_eq!(value_of(&weakness, WeaknessValue::FireIndex), Some(0.4));
    assert!(value_of(&weakness, WeaknessValue::FireFloor).is_some_and(|floor| floor > 0.4));
    // A core pass has a neutral fire: nothing to judge.
    inputs.figures.table_up.fire_and_scintillation_measured = false;
    assert!(!fires(&inputs, WeaknessKind::WeakFire));
    // Without a reference nothing is judged either.
    inputs.figures.table_up.fire_and_scintillation_measured = true;
    inputs.reference_fire_index = None;
    assert!(!fires(&inputs, WeaknessKind::WeakFire));
}

#[test]
fn s9_needs_both_sparkle_figures_in_the_lowest_band() {
    let mut inputs = healthy_inputs();
    inputs.figures.pattern.face.edge_pct = 2.0;
    inputs.figures.pattern.face.flip_pct = 4.0;
    let weakness = found(&inputs, WeaknessKind::WeakSparkle).expect("both low fires");
    assert_eq!(weakness.region, Region::Face);
    assert_eq!(value_of(&weakness, WeaknessValue::FaceEdgePct), Some(2.0));
    assert_eq!(value_of(&weakness, WeaknessValue::FaceFlipPct), Some(4.0));
    inputs.figures.pattern.face.flip_pct = 30.0;
    assert!(!fires(&inputs, WeaknessKind::WeakSparkle));
}

#[test]
fn s10_fires_on_a_low_yield_or_an_odd_depth() {
    let mut low = healthy_inputs();
    low.figures.shape.volumetric_yield = Some(0.2);
    let weakness = found(&low, WeaknessKind::YieldOrDepth).expect("20 percent fires");
    assert!(
        value_of(&weakness, WeaknessValue::YieldPct)
            .is_some_and(|share| (share - 20.0).abs() < 1e-3)
    );
    assert!(value_of(&weakness, WeaknessValue::DepthPct).is_some());

    let mut deep = healthy_inputs();
    deep.figures.shape.depth_pct = Some(95.0);
    assert!(fires(&deep, WeaknessKind::YieldOrDepth));
    deep.figures.shape.depth_pct = Some(30.0);
    assert!(fires(&deep, WeaknessKind::YieldOrDepth));

    // Without a yield and without a depth there is nothing to judge.
    let mut none = healthy_inputs();
    none.figures.shape.volumetric_yield = None;
    none.yield_report.volumetric_yield = None;
    none.figures.shape.depth_pct = None;
    assert!(!fires(&none, WeaknessKind::YieldOrDepth));
}

#[test]
fn s11_counts_floating_tiers_small_facets_and_facet_count() {
    let mut inputs = healthy_inputs();
    inputs.cut_meets.tiers = vec![CutMeet::Floats {
        miss: 0.1,
        nearest: Vec::new(),
    }];
    let weakness = found(&inputs, WeaknessKind::Cuttability).expect("a floating tier fires");
    assert_eq!(value_of(&weakness, WeaknessValue::Measured), Some(1.0));
    assert!(weakness.severity >= 0.25 - 1e-6);

    let mut small = healthy_inputs();
    small.figures.shape.smallest_facet_area_w2 = Some(1e-4);
    assert!(fires(&small, WeaknessKind::Cuttability));

    let mut many = healthy_inputs();
    many.figures.shape.facet_count = 400;
    let weakness = found(&many, WeaknessKind::Cuttability).expect("400 facets fire");
    assert_eq!(value_of(&weakness, WeaknessValue::FacetCount), Some(400.0));

    // Two issues are worse than one.
    inputs.figures.shape.facet_count = 400;
    let both = weakness_severity(WeaknessKind::Cuttability, &inputs);
    assert!(both > weakness_severity(WeaknessKind::Cuttability, &many));
}

#[test]
fn s12_needs_an_absorbing_stone_and_a_traced_lightness() {
    let mut inputs = healthy_inputs();
    inputs.material.absorbs = true;
    inputs.region_lightness = Some([30.0, 40.0, 60.0]);
    let weakness = found(&inputs, WeaknessKind::DarkCenter).expect("a rim 30 lighter fires");
    assert_eq!(weakness.region, Region::Center);
    assert_eq!(
        value_of(&weakness, WeaknessValue::CenterLightness),
        Some(30.0)
    );
    assert_eq!(value_of(&weakness, WeaknessValue::RimLightness), Some(60.0));
    inputs.material.absorbs = false;
    assert!(!fires(&inputs, WeaknessKind::DarkCenter));
    inputs.material.absorbs = true;
    inputs.region_lightness = None;
    assert!(!fires(&inputs, WeaknessKind::DarkCenter));
    inputs.region_lightness = Some([55.0, 56.0, 60.0]);
    assert!(
        !fires(&inputs, WeaknessKind::DarkCenter),
        "a step of 5 is within the band"
    );
}

#[test]
fn the_list_is_most_severe_first_with_ties_in_detector_order() {
    let mut inputs = healthy_inputs();
    inputs.figures.dark_pocket_pct = 20.0;
    inputs.figures.pattern.center.observer_pct = 27.0;
    inputs.figures.pattern.face.observer_pct = 9.0;
    inputs.figures.pattern.center.zone_evenness = 0.1;
    inputs.figures.shape.facet_count = 400;
    let list = detect(&inputs);
    assert!(list.len() >= 4);
    for pair in list.windows(2) {
        let (first, second) = (&pair[0], &pair[1]);
        assert!(first.severity >= second.severity);
        if first.severity.to_bits() == second.severity.to_bits() {
            assert!(
                first.kind < second.kind,
                "ties keep the order of the detectors"
            );
        }
    }
    // The same inputs give the same list.
    assert_eq!(list, detect(&inputs));
}

#[test]
fn a_fired_weakness_never_reads_below_the_floor_and_never_above_one() {
    let mut inputs = healthy_inputs();
    inputs.figures.dark_pocket_pct = 3.0;
    let barely = weakness_severity(WeaknessKind::DarkPocket, &inputs);
    assert!(barely >= FIRED_SEVERITY_FLOOR);
    inputs.figures.dark_pocket_pct = 100.0;
    let worst = weakness_severity(WeaknessKind::DarkPocket, &inputs);
    assert_eq!(worst.to_bits(), 1.0_f32.to_bits());
    for weakness in detect(&inputs) {
        assert!((FIRED_SEVERITY_FLOOR..=1.0).contains(&weakness.severity));
    }
}

#[test]
fn the_second_grid_is_read_on_its_own() {
    let mut inputs = healthy_inputs();
    inputs.figures.pattern.center.zone_evenness = 0.1;
    assert!(weakness_severity(WeaknessKind::OneNoteCenter, &inputs) > 0.0);
    assert_eq!(
        weakness_severity_second_grid(WeaknessKind::OneNoteCenter, &inputs).to_bits(),
        0.0_f32.to_bits()
    );
    // A detector that reads no pattern figure reads the same on both grids.
    inputs.figures.dark_pocket_pct = 8.0;
    assert_eq!(
        weakness_severity(WeaknessKind::DarkPocket, &inputs).to_bits(),
        weakness_severity_second_grid(WeaknessKind::DarkPocket, &inputs).to_bits()
    );
}

/// A stack of `grid` x `grid` cells, all on the stone, with the states `poses` give per pose.
fn stack_of(grid: u16, poses: &[CellState]) -> PatternStack {
    let cells = usize::from(grid) * usize::from(grid);
    let cell = |state| PatternCell {
        state,
        zone: [0.0; 3],
        exit: [0.0; 3],
        path: 0,
    };
    PatternStack {
        grid,
        region: vec![1; cells],
        poses: poses
            .iter()
            .map(|&state| PatternPose {
                cells: vec![cell(state); cells],
            })
            .collect(),
    }
}

#[test]
fn the_dark_pocket_rule_scales_to_the_stack() {
    assert_eq!(DARK_POCKET_MIN_POSES, 10);
    assert_eq!(ROCK_STACK_POSES, 13);
    assert_eq!(dark_pocket_min_poses_for(13), 10);
    assert_eq!(dark_pocket_min_poses_for(5), 4);
    assert_eq!(dark_pocket_min_poses_for(1), 1);
    assert_eq!(dark_pocket_min_poses_for(0), 1);
}

#[test]
fn the_pocket_goal_counts_poses_of_the_stack_it_is_given() {
    let figures = healthy_pattern();
    let dark = |count: usize| {
        let mut states = vec![CellState::Unlit; count];
        states.resize(5, CellState::Lit);
        stack_of(2, &states)
    };
    // Dark in four of five poses is the screening stack's reading of "10 of 13".
    let four = goal_severity(PatternGoal::DarkPocket, &dark(4), &figures, None);
    assert!(
        four.to_bits() == 1.0_f32.to_bits(),
        "the whole face is dark: {four}"
    );
    // Three of five is not.
    let three = goal_severity(PatternGoal::DarkPocket, &dark(3), &figures, None);
    assert_eq!(three.to_bits(), 0.0_f32.to_bits());
}

#[test]
fn the_goals_read_the_detectors_of_their_name() {
    let mut inputs = healthy_inputs();
    inputs.figures.pattern.center.observer_pct = 27.0;
    inputs.figures.pattern.face.observer_pct = 9.0;
    inputs.figures.pattern.face.edge_pct = 2.0;
    inputs.figures.pattern.face.flip_pct = 4.0;
    let stack = stack_of(2, &[CellState::Lit; 5]);
    let figures = inputs.figures.pattern;
    let goal = |goal| goal_severity(goal, &stack, &figures, None);

    let observer = weakness_severity(WeaknessKind::ViewerReflection, &inputs);
    let sparkle = weakness_severity(WeaknessKind::WeakSparkle, &inputs);
    assert!(observer > 0.0 && sparkle > 0.0);
    assert_eq!(
        goal(PatternGoal::CenterObserver).to_bits(),
        observer.to_bits()
    );
    assert_eq!(goal(PatternGoal::FaceSparkle).to_bits(), sparkle.to_bits());
    assert_eq!(
        goal(PatternGoal::CenterEvenness).to_bits(),
        0.0_f32.to_bits()
    );
    assert_eq!(goal(PatternGoal::CenterStatic).to_bits(), 0.0_f32.to_bits());
    // Lively is the mean of S1, S2, S3 and S9.
    let lively = goal(PatternGoal::Lively);
    assert!(
        (lively - (observer + sparkle) / 4.0).abs() < 1e-6,
        "lively {lively}"
    );
    // Without the small-tilt readings that goal is 0.
    assert_eq!(
        goal(PatternGoal::SmallTiltWindow).to_bits(),
        0.0_f32.to_bits()
    );
}

#[test]
fn the_small_tilt_goal_reads_the_traced_windowing() {
    let figures = healthy_pattern();
    let stack = stack_of(2, &[CellState::Lit; 5]);
    let closed = goal_severity(
        PatternGoal::SmallTiltWindow,
        &stack,
        &figures,
        Some([5.0, 6.0, 8.0, 10.0]),
    );
    assert_eq!(closed.to_bits(), 0.0_f32.to_bits());
    let open = goal_severity(
        PatternGoal::SmallTiltWindow,
        &stack,
        &figures,
        Some([5.0, 25.0, 12.0, 30.0]),
    );
    assert!(open > FIRED_SEVERITY_FLOOR && open <= 1.0, "open {open}");
}

// ---------------------------------------------------------------------------------------------
// The measurement, traced once on the standard round brilliant
// ---------------------------------------------------------------------------------------------

/// The brilliant solved and ready to measure.
fn brilliant_stone() -> SensedStone {
    let design = brilliant();
    let solved = design.solve().expect("the pinned brilliant solves");
    let planes = design.planes_from_solved(&solved);
    SensedStone::of(&design, &solved, &planes)
}

#[test]
fn measuring_a_stone_gives_every_figure_and_is_repeatable() {
    let stone = brilliant_stone();
    let material = diamond();
    let measure = || measure_stone(stone.finished(), &material, 30, None, &|| false);
    let measured: MeasuredFigures = measure().expect("not cancelled");
    assert_eq!(measured.tilt.max_tilt_deg, 30);
    assert_eq!(measured.tilt.axes.len(), 4);
    assert!(measured.table_up.brilliance_pct > 0.0);
    assert!(
        measured.table_up.fire_and_scintillation_measured,
        "a full pass"
    );
    assert!(measured.pattern.face.lit_pct > 0.0);
    assert!(measured.pattern_second_grid.face.lit_pct > 0.0);
    assert!((0.0..=100.0).contains(&measured.dark_pocket_pct));
    assert_eq!(measure().expect("not cancelled"), measured);
}

#[test]
fn a_cancelled_measurement_gives_nothing() {
    let stone = brilliant_stone();
    assert!(measure_stone(stone.finished(), &diamond(), 30, None, &|| true).is_none());
}

#[test]
fn path_figures_add_the_derived_figures_and_keep_the_rest() {
    let stone = brilliant_stone();
    let material = diamond();
    let measured =
        measure_stone(stone.finished(), &material, 30, None, &|| false).expect("not cancelled");
    let shape = healthy_inputs().figures.shape;
    let figures = path_figures(measured.clone(), shape);
    assert_eq!(figures.table_up, measured.table_up);
    assert_eq!(figures.pattern, measured.pattern);
    assert_eq!(figures.pattern_second_grid, measured.pattern_second_grid);
    assert_eq!(
        figures.dark_pocket_pct.to_bits(),
        measured.dark_pocket_pct.to_bits()
    );
    assert_eq!(figures.tilt_rating_range_deg, 30);
    assert_eq!(figures.tilt_means, tilt_window_means(&measured.tilt));
    assert!(
        figures.small_tilt_windowing_pct.is_some(),
        "a 30 degree window holds 5 to 20"
    );
    assert_eq!(figures.shape, shape);
    assert_eq!(figures.tilt, measured.tilt);
}

#[test]
fn sensing_the_brilliant_is_the_measurement_plus_the_detectors() {
    let design = brilliant();
    let material = diamond();
    let sensed =
        sense_design(&design, &material, 30, None, &|| false).expect("the brilliant senses");
    assert_eq!(sensed.weaknesses, detect(&sensed.inputs));
    assert_eq!(sensed.inputs.figures.tilt_rating_range_deg, 30);
    assert_eq!(sensed.inputs.material.name, material.name);
    assert!(
        sensed.inputs.region_lightness.is_none(),
        "diamond does not absorb"
    );
    // The brilliant is its own reference stone, so its fire is never weak.
    assert_eq!(
        sensed.inputs.reference_fire_index,
        Some(sensed.inputs.figures.table_up.fire_index)
    );
    assert_eq!(
        sensed.inputs.reference_fire_index,
        reference_fire_index(&material)
    );
    assert!(
        !sensed
            .weaknesses
            .iter()
            .any(|weakness| weakness.kind == WeaknessKind::WeakFire)
    );
    // The rock stack and the full pass are the same ones `measure_stone` gives.
    let stone = brilliant_stone();
    let measured =
        measure_stone(stone.finished(), &material, 30, None, &|| false).expect("not cancelled");
    assert_eq!(sensed.inputs.figures.pattern, measured.pattern);
    assert_eq!(sensed.inputs.figures.table_up, measured.table_up);
    assert_eq!(sensed.inputs.figures.tilt, measured.tilt);
}

#[test]
fn a_cancelled_sensing_gives_nothing() {
    assert!(sense_design(&brilliant(), &diamond(), 30, None, &|| true).is_none());
}

#[test]
fn an_absorbing_stone_is_measured_with_its_region_lightness() {
    let material = diamond().with_body_color(
        pleochroma::optics::materials::body_color::BODY_COLOR_PRESETS[1].absorption_rgb,
    );
    let stone = brilliant_stone();
    let measured =
        measure_stone(stone.finished(), &material, 30, None, &|| false).expect("not cancelled");
    let [center, mid, rim] = measured
        .region_lightness
        .expect("an absorbing stone is traced");
    assert!(
        [center, mid, rim]
            .iter()
            .all(|value| (0.0..=100.5).contains(value))
    );
    assert!(center <= rim + 1.0, "center {center}, rim {rim}");
    // The sensing carries the same numbers into the detectors' inputs.
    let sensed = sense_design(&brilliant(), &material, 30, None, &|| false).expect("senses");
    assert_eq!(sensed.inputs.region_lightness, measured.region_lightness);
}

#[test]
fn a_colorless_stone_has_no_region_lightness() {
    let stone = brilliant_stone();
    let measured =
        measure_stone(stone.finished(), &diamond(), 30, None, &|| false).expect("not cancelled");
    assert!(measured.region_lightness.is_none());
}
