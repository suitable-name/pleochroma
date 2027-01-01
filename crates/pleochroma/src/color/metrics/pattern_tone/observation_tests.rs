//! The region lightness traces the rating's pose once on the grid the pattern
//! stack lays out, folds its leaves per region, stops on a cancel and measures the stone no
//! second time. The references are independent of the code under test: the grid comes from the
//! public pattern functions, the regions from the pattern stack's own table-up trace, and the
//! whole face from the tone sink of the ledger.

use std::{
    collections::BTreeSet,
    sync::atomic::{AtomicUsize, Ordering},
};

use super::{
    super::{
        ledger::{
            PoseFrame, PosePhase, StoneOutline, extent_measurements_on_this_thread,
            trace_pose_ledger, trace_pose_ledger_cancellable, view_cell_ray,
        },
        pattern::{evaluate_pattern_stack_finished, pattern_cell_point, pattern_grid_half_extent},
        prepared::PREPARES,
    },
    *,
};
use crate::{
    geometry::{
        cuts::StandardGemCuts, plane::GpuFacetPlane, stone_metrics::arrangement_walk_count,
        tool::StoneGeometry,
    },
    optics::{
        absorption::{AbsorptionBand, AbsorptionTensor},
        materials::{GemMaterial, body_color::BODY_COLOR_PRESETS},
        raytracer::LightingPreset,
    },
};

/// The cells of the region lightness grid.
const CELLS: usize = 40 * 40;
/// The cancel polls of one uncancelled pass: one before each of the 40 rows, one before the fold
/// and one before the reduction.
const POLLS: usize = 40 + 2;

fn environment() -> EnvironmentSource<'static> {
    LightingPreset::IsoHemisphere.studio(1.0, 0.85, 0.95)
}

fn illuminant() -> ToneIlluminant {
    ToneIlluminant::for_environment(environment())
}

/// A birefringent uniaxial stone that absorbs differently along its axes (tourmaline-like).
fn uniaxial_absorbing() -> GemMaterial {
    let mut material = GemMaterial::sapphire();
    material.absorption = AbsorptionTensor::uniaxial(
        vec![AbsorptionBand::new(580.0, 60.0, 0.5)],
        vec![AbsorptionBand::new(450.0, 50.0, 0.5)],
    );
    material
}

fn isotropic_absorbing() -> GemMaterial {
    GemMaterial::diamond().with_body_color(BODY_COLOR_PRESETS[1].absorption_rgb)
}

fn prepare<'a>(planes: &'a [GpuFacetPlane], material: &GemMaterial) -> PreparedEval<'a> {
    PreparedEval::new_finished(
        FinishedStone::polished(StoneGeometry::planes_only(planes)),
        material,
    )
    .expect("a brilliant prepares")
}

fn bits(regions: [f32; 3]) -> [u32; 3] {
    regions.map(f32::to_bits)
}

/// The reference grid of the pattern functions the pattern stack uses, and the regions the pattern
/// stack's own table-up trace gives.
fn reference_grid(planes: &[GpuFacetPlane], material: &GemMaterial) -> (Vec<(f32, f32)>, Vec<u8>) {
    let request = PatternRequest {
        grid: REGION_LIGHTNESS_GRID,
        rock_deg: [0.0; 3],
        rock_axes_deg: [0.0, 90.0],
        half_cell_shift: false,
    };
    let stack = evaluate_pattern_stack_finished(
        FinishedStone::polished(StoneGeometry::planes_only(planes)),
        material,
        &request,
        Some(1),
        &|| false,
    )
    .expect("not cancelled");
    let half_extent = pattern_grid_half_extent(planes).expect("a brilliant measures");
    let side = usize::from(REGION_LIGHTNESS_GRID);
    let points = (0..side)
        .flat_map(|row| {
            (0..side).map(move |col| {
                pattern_cell_point(half_extent, REGION_LIGHTNESS_GRID, false, row, col)
            })
        })
        .collect();
    (points, stack.region)
}

/// The cells the pose tracer ran against `prepared`, as `(row, column)`.
fn traced_cells(prepared: &PreparedEval<'_>) -> Vec<(u16, u16)> {
    prepared
        .pose_probe()
        .events()
        .iter()
        .filter(|event| event.phase == PosePhase::Traced)
        .map(|event| (event.row, event.column))
        .collect()
}

/// Fails when cell `(i, j)` of the traced ledger is not point `(i, j)` of the pattern grid,
/// so that a cell would take the region of another point.
#[test]
fn a_cell_of_the_ledger_is_the_point_of_the_pattern_grid() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = isotropic_absorbing();
    let prepared = prepare(&planes, &material);
    let ledger = trace_pose_ledger(
        &prepared,
        0.0,
        FACE_UP_PITCH,
        REGION_LIGHTNESS_GRID,
        Some(1),
        false,
    )
    .expect("traced");
    let (points, regions) = reference_grid(&planes, &material);
    let frame = PoseFrame::of(0.0, FACE_UP_PITCH);
    let mut checked = 0;
    for j in 0..REGION_LIGHTNESS_GRID {
        for i in 0..REGION_LIGHTNESS_GRID {
            let ray = view_cell_ray(
                frame,
                ledger.half,
                ledger.radius,
                REGION_LIGHTNESS_GRID,
                i,
                j,
                false,
            )
            .expect("a cell");
            let (x, z) = points[usize::from(j) * 40 + usize::from(i)];
            assert_eq!(
                [ray.origin.x.to_bits(), ray.origin.z.to_bits()],
                [x.to_bits(), z.to_bits()],
                "cell ({i}, {j})"
            );
            checked += 1;
        }
    }
    assert_eq!(checked, CELLS);
    assert_eq!(
        regions_of_ledger(&prepared, &ledger),
        regions,
        "the regions of the pattern stack"
    );
}

/// Fails when the shifted lightness traces the unshifted grid, or its cells take the regions
/// of other points than those of the shifted pattern grid.
#[test]
fn the_shifted_lightness_reads_the_shifted_pattern_grid() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = isotropic_absorbing();
    let stone = || FinishedStone::polished(StoneGeometry::planes_only(&planes));
    let plain =
        evaluate_region_lightness_finished(stone(), &material, environment(), Some(1), &|| false)
            .expect("not cancelled");
    let shifted = evaluate_region_lightness_shifted_finished(
        stone(),
        &material,
        environment(),
        Some(1),
        &|| false,
    )
    .expect("not cancelled");
    assert_ne!(bits(plain), bits(shifted));

    let prepared = prepare(&planes, &material);
    let ledger = trace_pose_ledger_cancellable(
        &prepared,
        (0.0, FACE_UP_PITCH),
        REGION_LIGHTNESS_GRID,
        true,
        Some(1),
        false,
        &|| false,
    )
    .expect("traced")
    .expect("not cancelled");
    let request = PatternRequest {
        grid: REGION_LIGHTNESS_GRID,
        rock_deg: [0.0; 3],
        rock_axes_deg: [0.0, 90.0],
        half_cell_shift: true,
    };
    let stack = evaluate_pattern_stack_finished(stone(), &material, &request, Some(1), &|| false)
        .expect("not cancelled");
    assert_eq!(regions_of_ledger(&prepared, &ledger), stack.region);
}

/// Fails when the pass prepares the stone again, traces more than one pose or leaves a
/// cell of the grid out.
#[test]
fn one_preparation_visits_all_cells() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = uniaxial_absorbing();
    let before = PREPARES.with(std::cell::Cell::get);
    let prepared = prepare(&planes, &material);
    let _ = region_lightness_prepared(&prepared, false, &material, environment(), Some(1), &|| {
        false
    })
    .expect("not cancelled");
    assert_eq!(PREPARES.with(std::cell::Cell::get) - before, 1);
    assert_eq!(prepared.pose_probe().requests().len(), 1);

    let traced = traced_cells(&prepared);
    assert_eq!(traced.len(), CELLS);
    assert_eq!(traced.iter().collect::<BTreeSet<_>>().len(), CELLS);
    let positions: BTreeSet<[u32; 2]> = prepared_grid_points(&prepared, &region_request(false))
        .iter()
        .map(|&(x, z)| [x.to_bits(), z.to_bits()])
        .collect();
    assert_eq!(positions.len(), CELLS);
}

/// Fails when the accumulators of the three regions do not add up to the tone of the whole
/// ledger, so that a leaf is lost, doubled or weighted differently.
#[test]
fn the_regions_recombine_to_the_whole_grid_face_up_value() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = uniaxial_absorbing();
    let prepared = prepare(&planes, &material);
    let (sky, head) = metric_sky(&environment()).expect("white paper is lit");
    let ledger = trace_pose_ledger(
        &prepared,
        0.0,
        FACE_UP_PITCH,
        REGION_LIGHTNESS_GRID,
        Some(1),
        true,
    )
    .expect("traced");
    let regions = regions_of_ledger(&prepared, &ledger);
    let accumulators = std::array::from_fn(|_| prepared.tone_accumulator());
    let folded = region_lightness_of(&ledger, &regions, &sky, head, accumulators);
    let mut sink = ToneSink::new(prepared.tone_accumulator(), sky, head, ledger.eye);
    ledger.replay(&mut sink);
    let whole = sink.into_accumulator();

    let mut merged = prepared.tone_accumulator();
    for region in folded.iter().flatten() {
        assert_ne!(region.principal_rays().len(), 0);
        for ray in region.principal_rays() {
            merged.offer_principal(ray.weight, ray.path_len, ray.principal_path);
        }
    }
    assert_eq!(folded.iter().flatten().count(), 3);
    assert_eq!(merged.principal_rays().len(), whole.principal_rays().len());

    let tone = |accumulator: &ToneAccumulator| {
        accumulator
            .observe_returning(&material, illuminant(), 0.5)
            .value
            .expect("the tone is measured")
    };
    let (merged, whole) = (tone(&merged), tone(&whole));
    assert!(whole.l_star > 0.0);
    assert!(
        (merged.l_star - whole.l_star).abs() < 1e-3,
        "{merged:?} {whole:?}"
    );
    assert!(
        (merged.chroma - whole.chroma).abs() < 1e-3,
        "{merged:?} {whole:?}"
    );
    assert!(
        (merged.mean_path_units - whole.mean_path_units).abs() < 1e-3,
        "{merged:?} {whole:?}"
    );
}

/// Fails when a cancel that comes while the pose is traced does not stop it.
///
/// The hook answers `true` from its twentieth call on: nineteen rows of 40 cells are traced,
/// whatever the number of workers.
#[test]
fn a_cancel_midway_stops_the_trace() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = isotropic_absorbing();
    for threads in [1, 3] {
        let prepared = prepare(&planes, &material);
        let polls = AtomicUsize::new(0);
        let result = region_lightness_prepared(
            &prepared,
            false,
            &material,
            environment(),
            Some(threads),
            &|| polls.fetch_add(1, Ordering::Relaxed) + 1 >= 20,
        );
        assert_eq!(result, None, "threads {threads}");
        assert_eq!(traced_cells(&prepared).len(), 19 * 40, "threads {threads}");
    }
}

/// Fails when the pass does not ask the hook before the fold or before the reduction, or
/// gives a result although the hook said to stop there.
#[test]
fn a_cancel_before_the_fold_or_the_reduction_gives_nothing() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = isotropic_absorbing();
    let prepared = prepare(&planes, &material);
    // The result and the polls of a pass whose hook answers `true` from call `from` on.
    let run = |from: usize| {
        let polls = AtomicUsize::new(0);
        let result =
            region_lightness_prepared(&prepared, false, &material, environment(), Some(1), &|| {
                polls.fetch_add(1, Ordering::Relaxed) + 1 >= from
            });
        (result, polls.load(Ordering::Relaxed))
    };
    let (complete, polls) = run(usize::MAX);
    assert!(complete.is_some());
    assert_eq!(polls, POLLS);
    // The call before the fold, then the one before the reduction.
    for from in [POLLS - 1, POLLS] {
        assert_eq!(run(from), (None, from), "from call {from}");
    }
}

/// A stone that carries its extent is not measured at all by the region lightness (no extent
/// measure and no arrangement walk: the grid reach travels with the outline), and one that
/// carries none is measured once, the grid reach read off the same vertices. The
/// result is bit for bit the same.
#[test]
fn the_region_lightness_measures_a_carried_extent_never_and_a_bare_stone_once() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = isotropic_absorbing();
    let bare = FinishedStone::polished(StoneGeometry::planes_only(&planes));
    let outline = StoneOutline::measure(&planes);
    let carried = bare.with_outline(&outline);
    let run = |stone: FinishedStone<'_>| {
        evaluate_region_lightness_finished(stone, &material, environment(), Some(1), &|| false)
            .expect("not cancelled")
    };

    let walks = arrangement_walk_count();
    let measures = extent_measurements_on_this_thread();
    let from_carried = run(carried);
    assert_eq!(
        arrangement_walk_count() - walks,
        0,
        "walks with a carried extent"
    );
    assert_eq!(extent_measurements_on_this_thread() - measures, 0);

    let walks = arrangement_walk_count();
    let _ = StoneOutline::measure(&planes);
    let walks_of_one_measure = arrangement_walk_count() - walks;
    assert!(walks_of_one_measure > 0);

    let walks = arrangement_walk_count();
    let measures = extent_measurements_on_this_thread();
    let from_bare = run(bare);
    assert_eq!(extent_measurements_on_this_thread() - measures, 1);
    assert_eq!(arrangement_walk_count() - walks, walks_of_one_measure);
    assert_eq!(bits(from_carried), bits(from_bare));
}

/// The table-up pass traces each cell of the grid once (one ray per cell, whatever the
/// thread count), and its result does not depend on the thread count.
#[test]
fn the_table_up_pass_traces_every_cell_exactly_once() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = uniaxial_absorbing();
    let mut results = Vec::new();
    for threads in [1, 3] {
        let prepared = prepare(&planes, &material);
        assert_eq!(traced_cells(&prepared).len(), 0);
        let regions = region_lightness_prepared(
            &prepared,
            false,
            &material,
            environment(),
            Some(threads),
            &|| false,
        )
        .expect("not cancelled");
        let traced = traced_cells(&prepared);
        assert_eq!(traced.len(), CELLS, "threads {threads}");
        assert_eq!(traced.iter().collect::<BTreeSet<_>>().len(), CELLS);
        results.push(bits(regions));
    }
    assert_eq!(results[0], results[1]);
}
