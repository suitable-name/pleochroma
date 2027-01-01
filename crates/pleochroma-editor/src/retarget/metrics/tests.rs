use super::*;

fn column(w: f32, b: f32, e: f32) -> MetricColumn {
    MetricColumn {
        windowing_pct: w,
        brilliance_pct: b,
        extinction_pct: e,
        extinct_by_head_pct: None,
    }
}

#[test]
fn cells_run_row_by_row_in_column_order() {
    let metrics = RetargetMetrics {
        current_in_current: Some(column(1.0, 2.0, 3.0)),
        current_in_target: None,
        retargeted_in_target: Some(column(4.0, 5.0, 6.0)),
    };
    assert_eq!(
        metrics.cells(),
        vec![
            "1.0 %", "n/a", "4.0 %", // windowing
            "2.0 %", "n/a", "5.0 %", // brilliance
            "3.0 %", "n/a", "6.0 %", // extinction
        ]
    );
    assert!(metrics.any());
    assert!(!RetargetMetrics::default().any());
}

#[test]
fn the_standard_brilliant_measures_in_range_in_two_materials() {
    use pleochroma_cut_core::{ConstraintTier, Design, PreformSpec, ScheduleMeta};

    let design = Design::new(
        PreformSpec::block(2.0, 1.0, 4.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    );
    let solved = design.solve().expect("every tier is pinned");
    let planes = design.planes_from_solved(&solved);
    for gem in [GemMaterial::diamond(), GemMaterial::sapphire()] {
        let column = measure_column(&planes, &gem).expect("a closed brilliant");
        assert_eq!(column, reference::canonical_column(&design, &gem));
        assert_ne!(
            column,
            reference::column_under(
                &design,
                &gem,
                pleochroma::optics::LightingPreset::RingLights,
            )
        );
        for value in [
            column.windowing_pct,
            column.brilliance_pct,
            column.extinction_pct,
        ] {
            assert!((0.0..=100.0).contains(&value), "{}: {value}", gem.name);
        }
    }
}

#[test]
fn an_untraceable_plane_prevents_the_entire_column() {
    let gem = GemMaterial::diamond();
    let design = pleochroma_cut_core::Design::concave_fixture();
    let solved = design.solve().expect("the fixture solves");
    let mut planes = design.planes_from_solved(&solved);
    assert!(measure_column(&planes, &gem).is_some());
    let ((), count) = reference::count_columns(|| {
        assert_eq!(measure_column(&[], &gem), None);
        for offset in [f64::NAN, f64::INFINITY, f64::MAX] {
            planes[0].1 = offset;
            assert_eq!(measure_column(&planes, &gem), None);
            assert_eq!(measure_column_with_tools(&planes, &[], &gem), None);
            assert_eq!(measure_column_with_finishes(&planes, &[], &[], &gem), None);
        }
    });
    assert_eq!(count, 0);
}

#[test]
fn only_a_closed_stone_with_material_left_after_carving_can_be_measured() {
    let design = pleochroma_cut_core::Design::concave_fixture();
    let gem = GemMaterial::diamond();
    let solved = design.solve().expect("the fixture solves");
    let planes = design.planes_from_solved(&solved);
    let (tools, _) = design
        .concave_tools_from_planes(&planes)
        .expect("the tools resolve");
    let (column, measured) =
        reference::count_columns(|| measure_column_with_tools(&planes, &tools, &gem));
    assert_eq!(measured, 1);
    assert_eq!(column, Some(reference::canonical_column(&design, &gem)));

    // Center the fixture's spherical dimple over a block entirely inside it.
    let mut sphere = *tools.last().expect("the fixture has dimples");
    sphere.origin[..3].fill(0.0);
    let radius = f64::from(sphere.origin[3]);
    assert!(radius > 0.0);
    let mut block = design.preform.planes();
    for (_, offset) in &mut block {
        *offset = radius / 4.0;
    }
    assert!(measure_column(&block, &gem).is_some());
    let ((), count) = reference::count_columns(|| {
        assert_eq!(measure_column(&block[..1], &gem), None);
        assert_eq!(measure_column_with_tools(&block, &[sphere], &gem), None);
    });
    assert_eq!(count, 0);
}

/// Retarget's columns measure the stone with its concave tools; a flat design's column
/// is exactly the planes-only one.
#[test]
fn the_analysis_column_measures_the_stone_with_its_tools() {
    use crate::retarget::validity::analyze;
    use pleochroma_cut_core::{ConstraintTier, Design, PreformSpec, ScheduleMeta};

    let gem = GemMaterial::diamond();

    let flat_design = Design::new(
        PreformSpec::block(2.0, 1.0, 4.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    );
    let flat = analyze(&flat_design, false).expect("the standard brilliant closes");
    assert_eq!(flat.tools().expect("flat design").len(), 0);
    assert_eq!(
        measure_analysis_column(&flat, &gem),
        measure_column(&flat.planes, &gem)
    );

    let design = Design::concave_fixture();
    let concave = analyze(&design, false).expect("the fixture closes");
    let expected = reference::canonical_column(&design, &gem);
    let tools = concave.tools().expect("all tools resolve");
    assert_eq!(measure_analysis_column(&concave, &gem), Some(expected));
    assert_eq!(
        measure_column_with_tools(&concave.planes, &tools, &gem),
        Some(expected)
    );
    assert_eq!(tools.len(), 12, "one tool per placement");
    assert_ne!(
        measure_analysis_column(&concave, &gem),
        measure_column(&concave.planes, &gem),
        "the grooves and dimples change the column"
    );
}

/// Retarget's columns measure the frosted stone: a polished design's column is the flat
/// polished one, a frosted design's differs from its polished twin, and the
/// column is the explicit-finishes call on the analysis' own planes, tools and finishes.
#[test]
fn the_analysis_column_measures_the_frosted_stone() {
    use crate::retarget::validity::analyze;
    use pleochroma::optics::raytracer::FacetFinish;
    use pleochroma_cut_core::{
        ConstraintTier, Design, Edit, PreformSpec, ScheduleMeta, TierFrosting,
    };

    let gem = GemMaterial::diamond();
    let polished_design = Design::new(
        PreformSpec::block(2.0, 1.0, 4.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    );
    let mut frosted_design = polished_design.clone();
    frosted_design
        .apply_edit(Edit::SetTierFrosting {
            index: 5,
            frosting: Some(TierFrosting::Tier),
        })
        .expect("the pavilion main exists");

    let polished = analyze(&polished_design, false).expect("the brilliant closes");
    assert_eq!(
        polished.finishes().expect("polished"),
        [] as [FacetFinish; 0]
    );
    assert_eq!(
        measure_analysis_column(&polished, &gem),
        measure_column(&polished.planes, &gem)
    );

    let frosted = analyze(&frosted_design, false).expect("the brilliant closes");
    let finishes = frosted.finishes().expect("known finishes");
    assert!(finishes.contains(&FacetFinish::Frosted));
    let column = measure_analysis_column(&frosted, &gem);
    assert_eq!(
        column,
        Some(reference::canonical_column(&frosted_design, &gem))
    );
    assert_eq!(
        measure_analysis_column(&polished, &gem),
        Some(reference::canonical_column(&polished_design, &gem))
    );
    assert_ne!(
        column,
        measure_column(&frosted.planes, &gem),
        "the frosted facets change the column"
    );
    assert_eq!(
        column,
        measure_column_with_finishes(
            &frosted.planes,
            &frosted.tools().expect("flat design"),
            &finishes,
            &gem,
        )
    );
    assert_eq!(
        column,
        measure_analysis_column(&frosted, &gem),
        "a frosted column repeats exactly"
    );
}

/// A column is measured on the one shared plane conversion: the `(normal, offset)` pairs
/// become GPU planes through `solve_policy::gpu_planes`.
#[test]
fn a_column_is_measured_on_the_shared_gpu_planes() {
    use crate::retarget::validity::analyze;
    use pleochroma_cut_core::{ConstraintTier, Design, PreformSpec, ScheduleMeta};

    let gem = GemMaterial::diamond();
    let design = Design::new(
        PreformSpec::block(2.0, 1.0, 4.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    );
    let analysis = analyze(&design, false).expect("the brilliant closes");
    let planes = &analysis.planes;
    let gpu = crate::solve_policy::gpu_planes(planes).expect("usable planes");
    let tools: &[ToolPrimitive] = &[];
    let finishes: &[FacetFinish] = &[];
    let direct = measure_column_finished(
        FinishedStone::new(
            StoneGeometry {
                planes: &gpu,
                tools,
            },
            finishes,
        ),
        &gem,
    );
    assert!(direct.is_some(), "the brilliant is measured");
    assert_eq!(
        measure_column_with_finishes(planes, tools, finishes, &gem),
        direct
    );
}

/// A plane's offset reaches the GPU as its negation in `f32`: the shared conversion flips
/// the sign of the authored `(normal, offset)` pair.
#[test]
fn a_gpu_plane_offset_is_the_negated_offset_in_f32() {
    let planes = crate::solve_policy::gpu_planes(&[(DVec3::Y, 0.7)]).expect("a usable plane");
    assert_eq!(planes.len(), 1);
    assert_eq!(planes[0].d, -0.7_f32);
    assert_eq!(planes[0].normal, [0.0, 1.0, 0.0]);
    let tenth = crate::solve_policy::gpu_planes(&[(DVec3::Y, 0.1)]).expect("a usable plane");
    assert_eq!(tenth[0].d, -0.1_f32);
}

/// A stone with no plane has no column at all: every cell reads not available, never zero.
#[test]
fn a_stone_without_geometry_has_no_column() {
    let gem = GemMaterial::diamond();
    let empty = measure_column(&[], &gem);
    assert_eq!(empty, None);
    let metrics = RetargetMetrics {
        current_in_current: empty,
        current_in_target: empty,
        retargeted_in_target: empty,
    };
    assert_eq!(metrics.cells(), vec![NOT_AVAILABLE.to_string(); 9]);
    assert!(!metrics.any());
}

/// Fails when a view without a measurement gives a column of zeros, which the
/// verdict would read as a stone that returns no light.
#[test]
fn an_unmeasured_view_has_no_column() {
    let empty = FinishedStone::polished(StoneGeometry::planes_only(&[]));
    assert_eq!(
        measure_column_finished(empty, &GemMaterial::diamond()),
        None
    );
}

/// One prepared stone measures in a gem exactly as the analysis column function does: the
/// shared preparation of the frosted stone gives the same three figures, bit for bit.
#[test]
fn a_prepared_stone_measures_like_the_analysis_column() {
    use crate::retarget::validity::analyze;
    use pleochroma::optics::raytracer::FacetFinish;
    use pleochroma_cut_core::{
        ConstraintTier, Design, Edit, PreformSpec, ScheduleMeta, TierFrosting,
    };

    let gem = GemMaterial::diamond();
    let mut frosted_design = Design::new(
        PreformSpec::block(2.0, 1.0, 4.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    );
    frosted_design
        .apply_edit(Edit::SetTierFrosting {
            index: 5,
            frosting: Some(TierFrosting::Tier),
        })
        .expect("the pavilion main exists");
    let frosted = analyze(&frosted_design, false).expect("the brilliant closes");
    assert!(
        frosted
            .finishes()
            .expect("known finishes")
            .contains(&FacetFinish::Frosted)
    );
    let design = frosted.authored().expect("the analysis keeps its design");
    let prepared = frosted
        .prepare_rating(design)
        .expect("the frosted stone prepares");
    let shared = measure_column_finished(prepared.finished(), &gem).expect("measured");
    let column = measure_analysis_column(&frosted, &gem).expect("a closed stone");
    assert_eq!(
        shared.windowing_pct.to_bits(),
        column.windowing_pct.to_bits()
    );
    assert_eq!(
        shared.brilliance_pct.to_bits(),
        column.brilliance_pct.to_bits()
    );
    assert_eq!(
        shared.extinction_pct.to_bits(),
        column.extinction_pct.to_bits()
    );
    assert_eq!(
        shared.extinct_by_head_pct.map(f32::to_bits),
        column.extinct_by_head_pct.map(f32::to_bits)
    );
}

#[test]
fn the_cancellable_grade_keeps_the_same_frosted_column_bits() {
    use crate::retarget::validity::analyze;
    use pleochroma_cut_core::{ConstraintTier, Design, Edit, PreformSpec, ScheduleMeta, TierFrosting};

    let gem = GemMaterial::diamond();
    let mut design = Design::new(
        PreformSpec::block(2.0, 1.0, 4.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    );
    design
        .apply_edit(Edit::SetTierFrosting {
            index: 5,
            frosting: Some(TierFrosting::Tier),
        })
        .expect("the pavilion main exists");
    let analysis = analyze(&design, false).expect("the brilliant closes");
    let finishes = analysis.finishes().expect("known finishes");
    assert!(finishes.contains(&FacetFinish::Frosted));
    let before = measure_column_with_finishes(&analysis.planes, &[], &finishes, &gem)
        .expect("the ordinary table-up view is measured");
    let after = measure_column_with_finishes_while(&analysis.planes, &[], &finishes, &gem, &|| false)
        .expect("the same view is measured with cancellation enabled");
    let bits = |column: MetricColumn| {
        (
            column.windowing_pct.to_bits(),
            column.brilliance_pct.to_bits(),
            column.extinction_pct.to_bits(),
            column.extinct_by_head_pct.map(f32::to_bits),
        )
    };
    assert_eq!(bits(after), bits(before));
    assert_eq!(
        measure_column_with_finishes_while(&analysis.planes, &[], &finishes, &gem, &|| true),
        None,
    );
}
