//! The two-tier map of hand-written cells: its colors, "Refine Around This" at half the
//! steps and the signed pair "Use These Angles" writes.

use pleochroma_web::{
    SweepModel,
    harness::{Browser, Page},
};
use pleochroma_web_core::{
    host::native::workers::WorkerId,
    protocol::{FromWorker, ToWorker},
    solve::{
        RowMetricsData, SolveRequest, SolveResponse, Sweep2dCellData, Sweep2dOutcomeData,
        Sweep2dPlanData,
    },
};
use slint::ComponentHandle;

use crate::{
    designs::{center_points, open},
    sweep::{ACROSS, DOWN, angle, click_map, open_dialog, pick_tier, select_tier},
};

/// Flat tier positions of the center-point design.
const P1: usize = 1;
const C1: usize = 3;

/// The newest two-tier sweep a Worker holds: the Worker, the job and the grid it asks for.
fn newest_grid(page: &Page) -> (WorkerId, u64, Sweep2dPlanData) {
    let workers = page.workers();
    let _booted = workers.boot();
    workers
        .alive()
        .into_iter()
        .flat_map(|worker| {
            workers
                .inbox(worker.id)
                .into_iter()
                .filter_map(move |message| match message {
                    ToWorker::Solve {
                        job_id,
                        request: SolveRequest::TwoTierSweep { params, .. },
                        ..
                    } => Some((worker.id, job_id, params.plan)),
                    _ => None,
                })
        })
        .max_by_key(|&(_, job_id, _)| job_id)
        .expect("a two-tier sweep is waiting")
}

/// Answers the waiting grid by hand: the pair at the top left is the best (brilliance 70
/// against 50) and the one at the bottom right gives no stone.
pub fn answer_grid(page: &Page) -> Sweep2dPlanData {
    let (worker, job_id, plan) = newest_grid(page);
    let figures = |brilliance_pct| RowMetricsData {
        brilliance_pct,
        windowing_pct: 10.0,
        extinction_pct: 10.0,
        fire_index: 1.0,
        scintillation_pct: 20.0,
        yield_pct: None,
        warning_count: 0,
        has_girdle: true,
        tilt: None,
        aset: None,
        active_energy: None,
        budget: None,
        appearance: None,
        ladder: None,
    };
    let mut cells = Vec::new();
    for (row, &angle_b) in (0_u64..).zip(&plan.angles_b) {
        for (col, &angle_a) in (0_u64..).zip(&plan.angles_a) {
            let brilliance = if (col, row) == (0, 0) { 70.0 } else { 50.0 };
            cells.push(Sweep2dCellData {
                col,
                row,
                angle_a,
                angle_b,
                metrics: ((col, row) != (4, 2)).then(|| figures(brilliance)),
                notes: Vec::new(),
                is_current: (col, row) == (plan.current_col, plan.current_row),
            });
        }
    }
    let data = Sweep2dOutcomeData {
        plan: plan.clone(),
        requested: u64::try_from(cells.len()).expect("a small grid"),
        cancelled: false,
        tilt_average: false,
        cells,
    };
    page.workers().answer(
        worker,
        FromWorker::SolveResult {
            job_id,
            response: Box::new(SolveResponse::TwoTierSwept(data)),
            elapsed_ms: 1.0,
        },
    );
    page.wait_ms(300);
    plan
}

/// The red, green and blue of the map at `(x, y)` pixels.
fn map_color(page: &Page, x: u32, y: u32) -> [u8; 3] {
    let buffer = page
        .ui()
        .global::<SweepModel>()
        .get_heatmap_image()
        .to_rgba8()
        .expect("a map");
    let at = usize::try_from(y * buffer.width() + x).expect("inside");
    let pixel = buffer.as_slice()[at];
    [pixel.r, pixel.g, pixel.b]
}

/// Clicks the pair `(column, row)` of the 5 by 3 map.
fn click_pair(page: &Page, column: u8, row: u8) {
    click_map(
        page,
        (f32::from(column) + 0.5) / 5.0,
        (f32::from(row) + 0.5) / 3.0,
    );
}

fn close_to(angles: &[f64], expected: &[f64]) -> bool {
    angles.len() == expected.len()
        && angles
            .iter()
            .zip(expected)
            .all(|(angle, expected)| (angle - expected).abs() < 1e-9)
}

/// Two Tiers with C1 across (33.5 to 35.5 by 0.5) and P1 down (40 to 42 by 1), run.
pub fn run_five_by_three(page: &Page) {
    page.resize(1600, 1000);
    open(page, &center_points(41.0));
    select_tier(page, P1);
    // The view's figures are done first: they would keep the sweep waiting in its lane.
    page.wait_ms(600);
    page.workers().finish_solves();
    open_dialog(page);
    page.click_control("Two Tiers");
    pick_tier(page, ACROSS, "C1");
    pick_tier(page, DOWN, "P1");
    for (field, nth, text) in [
        ("From (degrees)", 0, "33.5"),
        ("To (degrees)", 0, "35.5"),
        ("Step (degrees)", 0, "0.5"),
        ("From (degrees)", 1, "40"),
        ("To (degrees)", 1, "42"),
        ("Step (degrees)", 1, "1"),
    ] {
        page.click_nth_control(field, nth);
        page.press("Ctrl+A");
        page.type_text(text);
    }
    page.settle();
    page.click_control("Run");
    page.wait_ms(100);
}

/// A 5 by 3 grid at steps of 0.5 and 1 draws the fixed colors,
/// refines around an interior pair at exactly 0.25 and 0.5, and the pair of the refined map
/// is stored signed. Fails when the factor is not two, the map is transposed or an angle
/// loses its sign.
#[test]
fn refine_halves_both_steps_around_the_chosen_pair() {
    Browser::new().page(|page| {
        run_five_by_three(page);
        let first = answer_grid(page);
        assert!(close_to(&first.angles_a, &[33.5, 34.0, 34.5, 35.0, 35.5]));
        assert!(close_to(&first.angles_b, &[-40.0, -41.0, -42.0]));

        let model = page.ui().global::<SweepModel>();
        if model.get_contour() {
            page.click_control("Outline the Best Cells");
        }
        assert!(!model.get_contour());
        // Blocks are 32 pixels square: the best pair, another valid one and the hatched one.
        let colors = [(16, 16), (48, 16), (144, 80), (148, 80)].map(|(x, y)| map_color(page, x, y));
        assert_eq!(
            colors,
            [[253, 231, 37], [68, 1, 84], [124, 132, 146], [52, 58, 70]]
        );
        click_pair(page, 4, 2);
        assert!(!model.get_cells_usable(), "the pair without a stone");

        click_pair(page, 1, 1);
        page.click_control("Refine Around This");
        page.wait_ms(100);
        assert_eq!(model.get_step_text().as_str(), "0.25");
        assert_eq!(model.get_step_b_text().as_str(), "0.5");
        for (text, expected) in [
            (model.get_from_text(), 33.5),
            (model.get_to_text(), 34.5),
            (model.get_from_b_text(), 40.5),
            (model.get_to_b_text(), 41.5),
        ] {
            let shown: f64 = text.parse().expect("a number");
            assert!((shown - expected).abs() < 1e-9, "{shown} for {expected}");
        }
        let finer = answer_grid(page);
        assert!((finer.step_a_deg - 0.25).abs() < 1e-12);
        assert!((finer.step_b_deg - 0.5).abs() < 1e-12);
        assert!(close_to(&finer.angles_a, &[33.5, 33.75, 34.0, 34.25, 34.5]));
        assert!(close_to(&finer.angles_b, &[-40.5, -41.0, -41.5]));

        click_pair(page, 3, 0);
        page.click_control("Use These Angles");
        page.wait_ms(300);
        page.workers().finish_solves();
        page.wait_ms(300);
        assert!(
            (angle(page, C1) - 34.25).abs() < 1e-9,
            "{}",
            angle(page, C1)
        );
        assert!((angle(page, P1) + 40.5).abs() < 1e-9, "{}", angle(page, P1));
    });
}
