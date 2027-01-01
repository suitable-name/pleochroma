//! The angle-sweep jobs through the solve handler: the wire mirror round trip and the
//! counts the Worker answers for One Tier and Two Tiers.

use std::{
    cell::Cell,
    sync::atomic::{AtomicBool, Ordering},
};

use pleochroma::color::metrics::{
    ActiveEnergy, AsetAreaShares, FaceAppearance, HeadLadder, LightBudget,
};
use pleochroma_cut_core::{Design, FreshDesignSpec, MaterialSelection, PreformSpec};
use pleochroma_editor::{
    EditorSession,
    material_lookup::design_stone_material,
    sweep::{
        RowMetrics, Sweep2dCell, Sweep2dOutcome, Sweep2dPlan, SweepOptions, SweepOutcome,
        SweepPlan, SweepRange, SweepRow, TiltAverages, plan_sweep, plan_sweep_2d, sweep_tier_angle,
    },
};

use super::*;
use crate::{
    protocol::{FromWorker, PROTOCOL_VERSION, ToWorker, WorkerRole},
    solve::{
        JobProgress, SolveHooks, SolveRequest, SolveResponse, design_from_toml, design_to_toml,
        handle_solve, handle_solve_with,
    },
    worker::{CancelProbe, WorkerHandler},
};

/// The Rich Teaching Design (template 5), as `solve/analysis/tests.rs` builds it.
fn template_design(template_index: i32) -> Design {
    EditorSession::from_template(
        FreshDesignSpec {
            gear_teeth: 96,
            symmetry_order: 8,
            mirror: true,
            material: MaterialSelection::none(),
            preform: PreformSpec::cylinder(96, 1.5, 1.0, 1.5),
        },
        template_index,
    )
    .design
}

/// A row without the four figure groups and the three comparison values; every other field
/// is non-default, so a field either conversion drops shows in the equality.
fn figures() -> RowMetrics {
    RowMetrics {
        brilliance_pct: 61.5,
        windowing_pct: 4.25,
        extinction_pct: 12.0,
        fire_index: 3.5,
        scintillation_pct: 47.0,
        yield_pct: Some(38.25),
        warning_count: 2,
        has_girdle: true,
        active_energy: None,
        budget: None,
        appearance: None,
        ladder: None,
        fire_unpaired_pct: None,
        fire_spread_deg: None,
        rock_difference: None,
        tilt: Some(TiltAverages {
            brilliance_pct: 55.0,
            windowing_pct: 3.5,
            extinction_pct: 9.75,
        }),
        aset: Some(AsetAreaShares {
            red_pct: 41.0,
            green_pct: 22.5,
            blue_pct: 11.25,
            leak_pct: 6.5,
            lost_pct: 18.75,
            contrast: 73.0,
        }),
    }
}

/// Fails when the wire form loses one of the four groups of the pose or another field of
/// a measured row, or carries one of the three comparison values.
#[test]
fn a_row_crosses_the_wire_with_its_budget() {
    let measured = RowMetrics {
        active_energy: Some(ActiveEnergy {
            brilliance_pct: 62.0,
            glare_pct: 4.0,
            brightness_pct: 66.0,
            head_shadow_pct: 9.0,
            unresolved_pct: 0.5,
            samples: 1700,
            unresolved_bounds_error: true,
        }),
        budget: Some(LightBudget {
            brilliance_pct: 58.0,
            glare_pct: 3.5,
            head_shadow_pct: 8.5,
            leak_pct: 17.0,
            dark_sky_pct: 12.5,
            unresolved_pct: 0.5,
            samples: 1700,
        }),
        appearance: Some(FaceAppearance {
            lit_pct: 70.0,
            window_pct: 12.0,
            extinct_pct: 18.0,
            extinct_by_head_pct: 7.0,
        }),
        ladder: Some(HeadLadder {
            brilliance: [75.0, 68.0, 62.0, 51.0, 40.0],
            glare: [6.0, 5.0, 4.0, 3.0, 2.0],
            sky_brightness: [71.0, 49.0, 57.0],
        }),
        fire_unpaired_pct: Some(1.25),
        fire_spread_deg: Some(2.5),
        rock_difference: Some(14.0),
        ..figures()
    };
    let data = RowMetricsData::from(&measured);
    let bytes = postcard::to_allocvec(&data).expect("encodes");
    let decoded: RowMetricsData = postcard::from_bytes(&bytes).expect("decodes");
    let back = decoded.to_editor();
    assert_eq!(
        back.active_energy
            .map(|energy| (energy.brightness_pct, energy.samples)),
        Some((66.0, 1700))
    );
    assert_eq!(back.budget.map(|budget| budget.dark_sky_pct), Some(12.5));
    assert_eq!(
        back.appearance.map(|face| face.extinct_by_head_pct),
        Some(7.0)
    );
    assert_eq!(
        back.ladder.map(|ladder| ladder.sky_brightness),
        Some([71.0, 49.0, 57.0])
    );
    assert_eq!(
        (
            back.fire_unpaired_pct,
            back.fire_spread_deg,
            back.rock_difference
        ),
        (None, None, None),
        "the browser shows no comparison row"
    );
    // Everything else comes back bit for bit.
    assert_eq!(
        back,
        RowMetrics {
            fire_unpaired_pct: None,
            fire_spread_deg: None,
            rock_difference: None,
            ..measured
        }
    );
}

/// The standard round brilliant's crown main and pavilion main grid: 3 by 3 cells.
fn standard_grid(design: &Design) -> Sweep2dPlan {
    plan_sweep_2d(
        design,
        5,
        &SweepRange {
            from_deg: 34.0,
            to_deg: 35.0,
            step_deg: 0.5,
        },
        0,
        &SweepRange {
            from_deg: 40.5,
            to_deg: 41.5,
            step_deg: 0.5,
        },
    )
    .expect("the crown main and the pavilion main sweep together")
}

#[test]
fn a_plan_and_an_outcome_cross_the_wire_unchanged() {
    let plan = SweepPlan {
        tier: 3,
        tier_name: "Pavilion Main".to_string(),
        current_deg: -41.0,
        step_deg: 0.5,
        angles: vec![-40.5, -41.0, -41.5],
        current_row: 1,
    };
    let data = SweepPlanData::from(&plan);
    assert_eq!(data.to_editor(), plan);
    let bytes = postcard::to_allocvec(&data).expect("encodes");
    let decoded: SweepPlanData = postcard::from_bytes(&bytes).expect("decodes");
    assert_eq!(decoded, data);

    let outcome = SweepOutcome {
        tier: 3,
        tier_name: "Pavilion Main".to_string(),
        current_deg: -41.0,
        requested: 2,
        cancelled: true,
        tilt_average: true,
        rows: vec![
            SweepRow {
                angle_deg: -40.5,
                is_current: false,
                metrics: Some(figures()),
                notes: vec!["A note about this angle.".to_string()],
            },
            SweepRow {
                angle_deg: -41.0,
                is_current: true,
                metrics: None,
                notes: vec!["The facets do not close into a stone at this angle.".to_string()],
            },
        ],
    };
    let data = SweepOutcomeData::from(&outcome);
    assert_eq!(data.to_editor(), outcome);
    let bytes = postcard::to_allocvec(&data).expect("encodes");
    let decoded: SweepOutcomeData = postcard::from_bytes(&bytes).expect("decodes");
    assert_eq!(decoded, data);

    let plan = Sweep2dPlan {
        tier_a: 2,
        tier_a_name: "Crown Main".to_string(),
        current_a_deg: 34.5,
        angles_a: vec![34.0, 34.5, 35.0],
        step_a_deg: 0.5,
        current_col: 1,
        tier_b: 5,
        tier_b_name: "Pavilion Main".to_string(),
        current_b_deg: -41.0,
        angles_b: vec![-40.5, -41.0, -41.5],
        step_b_deg: 0.5,
        current_row: 1,
    };
    let data = Sweep2dPlanData::from(&plan);
    assert_eq!(data.to_editor(), plan);
    let bytes = postcard::to_allocvec(&data).expect("encodes");
    let decoded: Sweep2dPlanData = postcard::from_bytes(&bytes).expect("decodes");
    assert_eq!(decoded, data);

    let outcome = Sweep2dOutcome {
        plan,
        requested: 9,
        cancelled: true,
        tilt_average: true,
        cells: vec![
            Sweep2dCell {
                col: 0,
                row: 0,
                angle_a: 34.0,
                angle_b: -40.5,
                metrics: Some(figures()),
                notes: vec!["A note about this pair of angles.".to_string()],
                is_current: false,
            },
            Sweep2dCell {
                col: 1,
                row: 1,
                angle_a: 34.5,
                angle_b: -41.0,
                metrics: None,
                notes: vec!["Does not close.".to_string()],
                is_current: true,
            },
        ],
    };
    let data = Sweep2dOutcomeData::from(&outcome);
    assert_eq!(data.to_editor(), outcome);
    let bytes = postcard::to_allocvec(&data).expect("encodes");
    let decoded: Sweep2dOutcomeData = postcard::from_bytes(&bytes).expect("decodes");
    assert_eq!(decoded, data);
}

#[test]
fn the_worker_sweeps_the_lesson_pavilion() {
    let design = template_design(5);
    // The Rich Teaching Design's pavilion main, first in its cutting order.
    let pavilion_main = 0;
    let plan = plan_sweep(
        &design,
        pavilion_main,
        SweepRange {
            from_deg: 38.0,
            to_deg: 42.0,
            step_deg: 1.0,
        },
    )
    .expect("the rich design's pavilion main sweeps");
    assert_eq!(plan.angles.len(), 5);
    let toml = design_to_toml(&design).expect("encodes");
    let request = SolveRequest::AngleSweep {
        params: SweepParams {
            plan: SweepPlanData::from(&plan),
            tilt_average: false,
        },
        custom_materials: Vec::new(),
    };
    assert!(request.streams_progress());
    assert!(request.supports_graceful_cancel());
    let response = handle_solve(&toml, &request);
    let SolveResponse::AngleSwept(data) = response else {
        panic!("expected an angle sweep outcome, got {response:?}");
    };
    let outcome = data.to_editor();
    assert_eq!(outcome.rows.len(), 5);
    assert_eq!(outcome.rows.iter().filter(|row| row.is_current).count(), 1);
    assert!(outcome.rows.iter().any(SweepRow::is_valid));
    assert!(!outcome.cancelled);
    assert_eq!(outcome.tier, pavilion_main);
    assert_eq!(outcome.requested, 5);
}

#[test]
fn a_cancelled_sweep_keeps_its_finished_rows() {
    let design = template_design(5);
    let plan = plan_sweep(
        &design,
        0,
        SweepRange {
            from_deg: 38.0,
            to_deg: 42.0,
            step_deg: 1.0,
        },
    )
    .expect("the rich design's pavilion main sweeps");
    let toml = design_to_toml(&design).expect("encodes");
    let cancel = AtomicBool::new(false);
    let reports = Cell::new(0usize);
    let on_job = |_progress: JobProgress| {
        reports.set(reports.get() + 1);
        if reports.get() == 2 {
            cancel.store(true, Ordering::Relaxed);
        }
    };
    let response = handle_solve_with(
        &toml,
        &SolveRequest::AngleSweep {
            params: SweepParams {
                plan: SweepPlanData::from(&plan),
                tilt_average: false,
            },
            custom_materials: Vec::new(),
        },
        &SolveHooks {
            on_job: &on_job,
            ..SolveHooks::quiet(&cancel)
        },
    );
    let SolveResponse::AngleSwept(data) = response else {
        panic!("expected an angle sweep outcome, got {response:?}");
    };
    let outcome = data.to_editor();
    assert!(outcome.cancelled);
    assert_eq!(outcome.rows.len(), 2);
    assert_eq!(reports.get(), 2);
    assert_eq!(outcome.requested, 5);
}

#[test]
fn the_two_tier_job_answers_a_grid() {
    let design = template_design(1);
    let plan = standard_grid(&design);
    assert_eq!(plan.angles_a.len(), 3);
    assert_eq!(plan.angles_b.len(), 3);
    let toml = design_to_toml(&design).expect("encodes");
    let request = SolveRequest::TwoTierSweep {
        params: Sweep2dParams {
            plan: Sweep2dPlanData::from(&plan),
            tilt_average: false,
        },
        custom_materials: Vec::new(),
    };
    assert!(request.streams_progress());
    assert!(request.supports_graceful_cancel());
    let response = handle_solve(&toml, &request);
    let SolveResponse::TwoTierSwept(data) = response else {
        panic!("expected a two-tier sweep outcome, got {response:?}");
    };
    let outcome = data.to_editor();
    assert_eq!(outcome.cells.len(), 9);
    assert_eq!(
        outcome.cells.iter().filter(|cell| cell.is_current).count(),
        1
    );
    assert!(!outcome.cancelled);
    assert_eq!(outcome.requested, 9);
    assert_eq!(outcome.plan, plan);
}

/// The one-tier sweep's row for the pair (`crown`, `pavilion`) of the round brilliant: the
/// crown main (tier 5) is written into the design and the pavilion main (tier 0) swept over
/// that one angle, so no grid index is involved.
fn one_point(toml: &str, crown: f64, pavilion: f64) -> SweepRow {
    let mut design = design_from_toml(toml).expect("decodes");
    design.tiers[5].angle_deg = crown;
    let magnitude = pavilion.abs();
    let plan = plan_sweep(
        &design,
        0,
        SweepRange {
            from_deg: magnitude,
            to_deg: magnitude,
            step_deg: 1.0,
        },
    )
    .expect("the pavilion main sweeps");
    let material = design_stone_material(&design, &[]).expect("the design has a material");
    let outcome = sweep_tier_angle(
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
    outcome
        .rows
        .into_iter()
        .find(|row| (row.angle_deg - pavilion).abs() < 1e-9)
        .expect("the asked angle is a row")
}

/// Runs the grid `plan` as the browser does: the request encoded and decoded, the job run by
/// the Worker's handler, and the reply encoded and decoded.
fn through_the_worker(toml: &str, plan: &Sweep2dPlan) -> Sweep2dOutcome {
    let message = ToWorker::Solve {
        job_id: 9,
        design_toml: toml.to_owned(),
        request: SolveRequest::TwoTierSweep {
            params: Sweep2dParams {
                plan: Sweep2dPlanData::from(plan),
                tilt_average: false,
            },
            custom_materials: Vec::new(),
        },
    };
    let bytes = postcard::to_allocvec(&message).expect("the request encodes");
    let message: ToWorker = postcard::from_bytes(&bytes).expect("the request decodes");
    let mut handler = WorkerHandler::new();
    let ready = handler.handle(
        ToWorker::Init {
            protocol_version: PROTOCOL_VERSION,
            role: WorkerRole::Solve,
            worker_index: 1,
        },
        &|| 0.0,
    );
    assert!(matches!(ready, Some(FromWorker::Ready { .. })));
    let reply = handler
        .handle_probed(message, &|| 0.0, &|_| {}, &|_| CancelProbe::Live)
        .expect("the job answers");
    let bytes = postcard::to_allocvec(&reply).expect("the reply encodes");
    let reply: FromWorker = postcard::from_bytes(&bytes).expect("the reply decodes");
    let FromWorker::SolveResult {
        job_id: 9,
        response,
        ..
    } = reply
    else {
        panic!("expected the sweep's result, got {reply:?}");
    };
    let SolveResponse::TwoTierSwept(data) = *response else {
        panic!("expected a two-tier sweep outcome");
    };
    data.to_editor()
}

/// A grid of 4 columns by 2 rows with different signed ranges and
/// steps crosses the Worker's wire both ways. A row and column swap on either side, or a
/// flattening with the height as the stride, puts another pair's figures in a cell.
///
/// The lower girdle follows `pavilion + crown - 33`, which reaches 90 degrees only for the
/// crown at 35 with the pavilion at 88: the one invalid cell, off the diagonal.
#[test]
fn an_asymmetric_pair_sweep_keeps_every_cell_in_place_across_the_wire() {
    let mut session = EditorSession::from_template(
        FreshDesignSpec {
            gear_teeth: 96,
            symmetry_order: 8,
            mirror: true,
            material: MaterialSelection::none(),
            preform: PreformSpec::cylinder(96, 1.5, 1.0, 1.5),
        },
        1,
    );
    session
        .set_tier_relation(6, "[Pavilion Main] + [Crown Main] - 33")
        .expect("the lower girdle takes the relation");
    let design = session.design;
    let range = |from_deg, to_deg, step_deg| SweepRange {
        from_deg,
        to_deg,
        step_deg,
    };
    let plan = plan_sweep_2d(
        &design,
        5,
        &range(29.0, 35.0, 3.0),
        0,
        &range(41.0, 88.0, 47.0),
    )
    .expect("a valid grid");
    assert_eq!(plan.angles_a, [29.0, 32.0, 34.5, 35.0]);
    assert_eq!(plan.angles_b, [-41.0, -88.0]);
    let toml = design_to_toml(&design).expect("encodes");
    let outcome = through_the_worker(&toml, &plan);

    assert_eq!(outcome.plan, plan);
    assert_eq!((outcome.plan.current_col, outcome.plan.current_row), (2, 0));
    let places: Vec<(usize, usize, f64, f64)> = outcome
        .cells
        .iter()
        .map(|cell| (cell.col, cell.row, cell.angle_a, cell.angle_b))
        .collect();
    assert_eq!(
        places,
        [
            (0, 0, 29.0, -41.0),
            (1, 0, 32.0, -41.0),
            (2, 0, 34.5, -41.0),
            (3, 0, 35.0, -41.0),
            (0, 1, 29.0, -88.0),
            (1, 1, 32.0, -88.0),
            (2, 1, 34.5, -88.0),
            (3, 1, 35.0, -88.0),
        ]
    );
    let current: Vec<(usize, usize)> = outcome
        .cells
        .iter()
        .filter(|cell| cell.is_current)
        .map(|cell| (cell.col, cell.row))
        .collect();
    assert_eq!(current, [(2, 0)]);

    let cell = |col, row| outcome.cell_at(col, row).expect("the cell finished");
    // The one-point rows are direct; what the wire does not carry is taken off them.
    let as_wired = |metrics: Option<RowMetrics>| {
        metrics.map(|metrics| RowMetricsData::from(&metrics).to_editor())
    };
    let checked = one_point(&toml, 32.0, -41.0);
    assert!(checked.metrics.is_some(), "{:?}", checked.notes);
    assert_eq!(cell(1, 0).metrics, as_wired(checked.metrics));
    let transposed = one_point(&toml, 29.0, -88.0);
    assert_eq!(cell(0, 1).metrics, as_wired(transposed.metrics));
    assert_ne!(cell(1, 0).metrics, cell(0, 1).metrics);

    let refused = one_point(&toml, 35.0, -88.0);
    assert_eq!(refused.metrics, None);
    assert_eq!(cell(3, 1).metrics, None);
    assert_eq!(cell(3, 1).notes, refused.notes);
    assert!(
        cell(3, 1).notes_text().contains("90.00°"),
        "{:?}",
        cell(3, 1).notes
    );
}

#[test]
fn a_design_with_no_usable_material_is_refused_with_the_catalogs_sentence() {
    let mut design = template_design(5);
    let plan = plan_sweep(
        &design,
        0,
        SweepRange {
            from_deg: 39.0,
            to_deg: 40.0,
            step_deg: 1.0,
        },
    )
    .expect("the rich design's pavilion main sweeps");
    // A nameless design whose index matches no listed material cannot be rated.
    design.meta.refractive_index = 1.9;
    let toml = design_to_toml(&design).expect("encodes");
    assert_eq!(
        handle_solve(
            &toml,
            &SolveRequest::AngleSweep {
                params: SweepParams {
                    plan: SweepPlanData::from(&plan),
                    tilt_average: false,
                },
                custom_materials: Vec::new(),
            },
        ),
        SolveResponse::AnalysisFailed {
            message: "Pick a target material in the Stone tab: this design names none, and its \
                      refractive index 1.9000 matches no listed material within 0.02."
                .to_string(),
            missing_anchor: false,
        }
    );
}

#[test]
fn a_plan_for_a_tier_the_design_no_longer_has_is_refused() {
    let planned = template_design(1);
    let plan = plan_sweep(
        &planned,
        5,
        SweepRange {
            from_deg: 34.0,
            to_deg: 35.0,
            step_deg: 1.0,
        },
    )
    .expect("the standard round brilliant's crown main sweeps");
    let grid = standard_grid(&planned);
    // The Simple Teaching Design has three tiers, so neither plan's tiers exist there.
    let shorter = template_design(4);
    assert_eq!(shorter.tiers.len(), 3);
    let toml = design_to_toml(&shorter).expect("encodes");
    assert_eq!(
        handle_solve(
            &toml,
            &SolveRequest::AngleSweep {
                params: SweepParams {
                    plan: SweepPlanData::from(&plan),
                    tilt_average: false,
                },
                custom_materials: Vec::new(),
            },
        ),
        SolveResponse::AnalysisFailed {
            message: "That tier is not in the design.".to_string(),
            missing_anchor: false,
        }
    );
    assert_eq!(
        handle_solve(
            &toml,
            &SolveRequest::TwoTierSweep {
                params: Sweep2dParams {
                    plan: Sweep2dPlanData::from(&grid),
                    tilt_average: false,
                },
                custom_materials: Vec::new(),
            },
        ),
        SolveResponse::AnalysisFailed {
            message: "That tier is not in the design.".to_string(),
            missing_anchor: false,
        }
    );
}
