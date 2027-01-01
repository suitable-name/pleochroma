//! The angle sweep scores the stone with its concave tools, as the Compare window draws it.
//!
//! Table-up figures and tilt averages come from the carved stone. A flat design is checked
//! against a direct score in
//! `tests::the_current_row_matches_a_direct_score_of_the_design`.

use super::*;
use glam::DVec3;
use pleochroma::{
    color::metrics::{
        FinishedStone, canonical_environment, evaluate_all_axes_profiles_stepped_finished_threaded,
        evaluate_gem_optical_metrics_geom,
    },
    geometry::{
        StoneGeometry, meet_solver::SolvedTier, stone_metrics::measure_solid_with_vertices,
    },
    optics::materials::GemMaterial,
};
use pleochroma_cut_core::{
    DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2, ManufacturabilityWarning, TierId,
    check_manufacturability,
    design::{ConcaveTier, ConcaveTool, ToolMotion, concave_frame},
    volumetric_yield,
};
use std::f32::consts::FRAC_PI_2;

/// Index of the concave fixture's pavilion tier, pinned at -42 degrees.
const FIXTURE_PAVILION: usize = 1;

/// A one-angle sweep (the pavilion tier's own angle) of `design`.
fn row_of(design: &Design, tilt_average: bool) -> SweepRow {
    let plan = plan_sweep(
        design,
        FIXTURE_PAVILION,
        SweepRange {
            from_deg: 42.0,
            to_deg: 42.0,
            step_deg: 1.0,
        },
    )
    .expect("a pavilion sweep");
    let material = test_support::diamond();
    let outcome = sweep_tier_angle(
        design,
        &plan,
        &material,
        &SweepOptions {
            tilt_average,
            workers: 1,
        },
        &AtomicBool::new(false),
        &|_, _| {},
    );
    assert_eq!(outcome.rows.len(), 1);
    outcome.rows[0].clone()
}

/// A one-angle sweep (the pavilion tier's own angle) of the concave fixture.
fn current_row(tilt_average: bool) -> SweepRow {
    row_of(&Design::concave_fixture(), tilt_average)
}

/// The `[X, Y, Z]` displacement that puts concave tier `tier`'s tool centre at `target`,
/// inverting the frame and contact point the resolver uses.
fn displacement_to(design: &Design, solved: &[SolvedTier], tier: usize, target: DVec3) -> [f64; 3] {
    let (metrics, vertices) = measure_solid_with_vertices(&design.planes_from_solved(solved))
        .expect("the fixture closes");
    let concave = &design.concave_tiers[tier];
    let frame = concave_frame::try_dop_frame(
        concave.angle_deg,
        concave.indices[0],
        design.meta.gear_index_offset,
        design.meta.gear_teeth,
    )
    .expect("a valid dop frame");
    let (u, v, n) = frame;
    let contact = concave_frame::support_vertex_in(
        design.concave_frame,
        &vertices,
        frame,
        metrics.width_axis,
    )
    .expect("the stone has corners");
    let offset = (target - contact) / metrics.width_axis;
    [offset.dot(u), offset.dot(v), -offset.dot(n)]
}

#[test]
fn the_figures_of_a_concave_design_are_those_of_the_stone_with_its_tools() {
    let design = Design::concave_fixture();
    let solved = design.solve().expect("the fixture pins every mast");
    let planes = design.planes_from_solved(&solved);
    let gpu = crate::solve_policy::design_to_gpu_planes_from_solved(&design, &solved);
    let tools = design.tools_for_scoring(&planes);
    assert_eq!(tools.len(), design.concave_placement_count());

    let material = GemMaterial::diamond();
    let carved = evaluate_gem_optical_metrics_geom(
        StoneGeometry {
            planes: &gpu,
            tools: &tools,
        },
        &material,
        0.0,
        FRAC_PI_2,
        canonical_environment(),
    );
    let shell = evaluate_gem_optical_metrics_geom(
        StoneGeometry::planes_only(&gpu),
        &material,
        0.0,
        FRAC_PI_2,
        canonical_environment(),
    );

    let row = current_row(false);
    assert!(row.is_current && row.is_valid(), "{:?}", row.notes);
    let swept = row.metrics.expect("scored");
    assert_eq!(
        swept.brilliance_pct.to_bits(),
        carved.brilliance_pct.to_bits()
    );
    assert_eq!(
        swept.windowing_pct.to_bits(),
        carved.windowing_pct.to_bits()
    );
    assert_eq!(
        swept.extinction_pct.to_bits(),
        carved.extinction_pct.to_bits()
    );
    assert_eq!(swept.fire_index.to_bits(), carved.fire_index.to_bits());
    assert_eq!(
        swept.scintillation_pct.to_bits(),
        carved.scintillation_pct.to_bits()
    );
    assert!(
        swept.brilliance_pct.to_bits() != shell.brilliance_pct.to_bits()
            || swept.windowing_pct.to_bits() != shell.windowing_pct.to_bits()
            || swept.extinction_pct.to_bits() != shell.extinction_pct.to_bits(),
        "the tools change the figures: carved {carved:?}, flat shell {shell:?}"
    );
}

#[test]
fn the_yield_of_a_concave_design_reads_the_carved_volume() {
    let design = Design::concave_fixture();
    let solved = design.solve().expect("the fixture pins every mast");
    let planes = design.planes_from_solved(&solved);
    let tools = design.tools_for_scoring(&planes);
    let flat = measure_solid(&planes).expect("the flat stone measures");
    let carved = Design::carved_metrics(Some(flat), &planes, &tools)
        .expect("the tools leave a closed stone");
    assert!(
        carved.volume < flat.volume,
        "the tools remove material: carved {} flat {}",
        carved.volume,
        flat.volume
    );

    let preform = measure_solid(&design.preform.planes())
        .expect("the preform measures")
        .volume;
    let expected = volumetric_yield(carved.volume, preform).map(|fraction| fraction * 100.0);
    let flat_yield = volumetric_yield(flat.volume, preform).map(|fraction| fraction * 100.0);
    let row = current_row(false);
    let swept = row.metrics.expect("scored").yield_pct;
    assert_eq!(swept.map(f64::to_bits), expected.map(f64::to_bits));
    assert_ne!(swept.map(f64::to_bits), flat_yield.map(f64::to_bits));
}

#[test]
fn the_tilt_averages_of_a_concave_design_are_those_of_the_stone_with_its_tools() {
    let design = Design::concave_fixture();
    let solved = design.solve().expect("the fixture pins every mast");
    let planes = design.planes_from_solved(&solved);
    let gpu = crate::solve_policy::design_to_gpu_planes_from_solved(&design, &solved);
    let tools = design.tools_for_scoring(&planes);
    let material = GemMaterial::diamond();
    let axes = evaluate_all_axes_profiles_stepped_finished_threaded(
        FinishedStone::polished(StoneGeometry {
            planes: &gpu,
            tools: &tools,
        }),
        &material,
        None,
        &mut |_| true,
    )
    .expect("the workers start")
    .expect("the sweep is not stopped");
    let direct = crate::metric_deltas::average_axis_profiles(&axes).expect("measured tilts");

    let swept = current_row(true)
        .metrics
        .expect("scored")
        .tilt
        .expect("the tilt averages were asked for");
    assert_eq!(swept, direct);
}

/// The fixture with one vertical plunge cylinder through the middle of the stone: it leaves
/// the top and the bottom at once, so it cuts clean through.
fn pierced_design() -> Design {
    let mut design = Design::concave_fixture();
    design.concave_tiers = vec![ConcaveTier {
        name: "Hole".to_owned(),
        angle_deg: 89.0,
        indices: vec![0.0],
        instructions: String::new(),
        tool: ConcaveTool::Cylinder,
        tool_azimuth_deg: 0.0,
        displacement: [0.0, 0.0, 0.0],
        diameter_ratio: 0.08,
        tool_angle_deg: None,
        motion: ToolMotion::Plunge,
    }];
    design.concave_tier_ids.clear();
    design.ensure_concave_tier_ids();
    let solved = design.solve().expect("the design solves");
    let displacement = displacement_to(&design, &solved, 0, DVec3::new(0.0, -0.09, 0.0));
    design.concave_tiers[0].displacement = displacement;
    design
}

#[test]
fn a_tool_that_cuts_through_makes_the_row_invalid() {
    let design = pierced_design();
    let solved = design.solve().expect("the design still solves");
    let warnings = check_manufacturability(&design, &solved, DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2);
    assert!(
        warnings
            .iter()
            .any(|warning| matches!(warning, ManufacturabilityWarning::ToolBreaksThrough { .. })),
        "premise: the tool cuts through the stone: {warnings:?}"
    );
    let row = row_of(&design, false);
    assert!(
        !row.is_valid(),
        "a stone with a hole is no stone: {:?}",
        row.metrics
    );
    assert!(
        row.notes
            .iter()
            .any(|note| note == "A concave tool cuts through the stone at this angle."),
        "{:?}",
        row.notes
    );
}

#[test]
fn a_tool_that_misses_keeps_the_row_with_a_note() {
    let mut design = Design::concave_fixture();
    // The dimples sit three stone widths off their facet, clear of the stone.
    design.concave_tiers[1].displacement = [3.0, 0.0, 0.0];
    let row = row_of(&design, false);
    assert!(
        row.is_valid(),
        "a tool clear of the stone cuts nothing: {:?}",
        row.notes
    );
    let sentence = "A concave tool misses the stone at this angle.";
    assert_eq!(
        row.notes
            .iter()
            .filter(|note| note.as_str() == sentence)
            .count(),
        1,
        "the four missed placements give one note: {:?}",
        row.notes
    );
}

#[test]
fn a_cell_with_a_missed_tool_names_the_pair_of_angles() {
    let mut design = Design::concave_fixture();
    design.concave_tiers[1].displacement = [3.0, 0.0, 0.0];
    let across = SweepRange {
        from_deg: 32.0,
        to_deg: 32.0,
        step_deg: 1.0,
    };
    let down = SweepRange {
        from_deg: 42.0,
        to_deg: 42.0,
        step_deg: 1.0,
    };
    let plan = plan_sweep_2d(&design, 3, &across, FIXTURE_PAVILION, &down).expect("a grid");
    let material = test_support::diamond();
    let outcome = sweep_two_tier_angles(
        &design,
        &plan,
        &material,
        &SweepOptions {
            tilt_average: false,
            workers: 1,
        },
        &AtomicBool::new(false),
        &|_, _| {},
    );
    assert_eq!(outcome.cells.len(), 1);
    let cell = &outcome.cells[0];
    assert!(cell.is_valid(), "{:?}", cell.notes);
    assert!(
        cell.notes
            .iter()
            .any(|note| note == "A concave tool misses the stone at this pair of angles."),
        "{:?}",
        cell.notes
    );
}

#[test]
fn a_tool_inside_the_stone_keeps_the_row_with_one_note() {
    let warnings = [
        ManufacturabilityWarning::ToolEnclosed {
            tier: 1,
            placement: 0,
        },
        ManufacturabilityWarning::ToolEnclosed {
            tier: 1,
            placement: 3,
        },
        ManufacturabilityWarning::VanishingFacet {
            tier_index: 0,
            tier_id: TierId(0),
            tier_name: "P1".to_owned(),
            vanished: 2,
            total: 8,
        },
    ];
    let mut notes = Vec::new();
    let count = rows::count_warnings(&warnings, "at this angle", &mut notes);
    assert_eq!(count, 2, "a tool inside the stone is no problem facet");
    assert_eq!(
        notes,
        [
            "2 facets vanish.",
            "A concave tool sits inside the stone at this angle."
        ]
    );
}
