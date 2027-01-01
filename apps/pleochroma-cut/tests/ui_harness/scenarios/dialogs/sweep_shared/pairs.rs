//! The Two Tiers sweep: a hand-written map of pairs, its colors, "Refine Around This" and "Use
//! These Angles".

use super::{angle_of, metrics, open_dialog, tier};
use crate::support::{
    Ctx,
    app::{pump, wait_until},
};
use pleochroma_cut::{SweepModel, harness_support};
use pleochroma_editor::sweep::{Sweep2dCell, Sweep2dOutcome, SweepRange, plan_sweep_2d};
use slint::ComponentHandle;
use std::time::Duration;

/// A 5 by 3 grid (half a degree across, one down) around the design's own pair: the best cell
/// at the top left, an unusable one at the bottom right.
pub(in super::super) fn pair_outcome() -> Option<Sweep2dOutcome> {
    let design = harness_support::editor_design()?;
    let (crown, crown_deg) = tier("Crown Main")?;
    let (pavilion, pavilion_deg) = tier("Pavilion Main")?;
    let range = |angle: f64, half: f64, step_deg: f64| SweepRange {
        from_deg: angle.abs() - half,
        to_deg: angle.abs() + half,
        step_deg,
    };
    let plan = plan_sweep_2d(
        &design,
        crown,
        &range(crown_deg, 1.0, 0.5),
        pavilion,
        &range(pavilion_deg, 1.0, 1.0),
    )
    .ok()?;
    let mut cells = Vec::new();
    for (row, &angle_b) in plan.angles_b.iter().enumerate() {
        for (col, &angle_a) in plan.angles_a.iter().enumerate() {
            let brilliance = if (col, row) == (0, 0) { 70.0 } else { 50.0 };
            cells.push(Sweep2dCell {
                col,
                row,
                angle_a,
                angle_b,
                metrics: ((col, row) != (4, 2)).then(|| metrics(brilliance)),
                notes: Vec::new(),
                is_current: (col, row) == (plan.current_col, plan.current_row),
            });
        }
    }
    Some(Sweep2dOutcome {
        requested: cells.len(),
        cancelled: false,
        tilt_average: false,
        plan,
        cells,
    })
}

/// Selects the pair `(column, row)` of the 5 by 3 map with a click.
pub(in super::super) fn click_pair(sweep: &SweepModel<'_>, column: u8, row: u8) {
    sweep.invoke_heat_pointer(
        (f32::from(column) + 0.5) / 5.0,
        (f32::from(row) + 0.5) / 3.0,
        1,
    );
    pump(100);
}

/// The red, green and blue of the map at `(x, y)` pixels.
fn map_color(sweep: &SweepModel<'_>, x: u32, y: u32) -> Option<[u8; 3]> {
    let buffer = sweep.get_heatmap_image().to_rgba8()?;
    let at = usize::try_from(y * buffer.width() + x).ok()?;
    buffer
        .as_slice()
        .get(at)
        .map(|pixel| [pixel.r, pixel.g, pixel.b])
}

/// Whether the two range texts are centred on the magnitude of `angle_deg`.
fn centred(from: &str, to: &str, angle_deg: f64) -> bool {
    match (from.parse::<f64>(), to.parse::<f64>()) {
        (Ok(from), Ok(to)) => (f64::midpoint(from, to) - angle_deg.abs()).abs() < 1e-9,
        _ => false,
    }
}

/// The map's colors, "Refine Around This" halving both steps around the chosen pair, and
/// "Use These Angles" storing both signed angles.
pub(in super::super) fn dialogs_sweep_published_pairs(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_dialog(ctx) else {
        return;
    };
    let sweep = ui.global::<SweepModel>();
    sweep.set_mode(1);
    sweep.invoke_mode_changed();
    pump(200);
    let Some(outcome) = pair_outcome() else {
        ctx.expect(false, "sweep-pairs", "the template gives no 5 by 3 grid");
        return;
    };
    let (across, down) = (outcome.plan.tier_a, outcome.plan.tier_b);
    let chosen = (outcome.plan.angles_a[1], outcome.plan.angles_b[1]);
    ctx.expect(
        harness_support::publish_sweep_2d(outcome),
        "sweep-pairs",
        "no dialog took the cells",
    );
    sweep.set_contour(false);
    sweep.invoke_contour_changed();
    pump(200);
    // Blocks are 32 pixels square: the best pair, another valid one and the hatched one.
    let colors = [
        map_color(&sweep, 16, 16),
        map_color(&sweep, 48, 16),
        map_color(&sweep, 144, 80),
        map_color(&sweep, 148, 80),
    ];
    ctx.expect(
        colors
            == [
                Some([253, 231, 37]),
                Some([68, 1, 84]),
                Some([124, 132, 146]),
                Some([52, 58, 70]),
            ],
        "sweep-pairs",
        format!("the map's colors are {colors:?}"),
    );
    click_pair(&sweep, 4, 2);
    ctx.expect(
        !sweep.get_cells_usable(),
        "sweep-pairs",
        "the pair without a stone can be used",
    );
    click_pair(&sweep, 1, 1);
    sweep.invoke_refine();
    ctx.expect(
        sweep.get_running() && !sweep.get_has_results_2d(),
        "sweep-pairs",
        "Refine Around This did not start the finer sweep by itself",
    );
    ctx.expect(
        sweep.get_step_text() == "0.25"
            && sweep.get_step_b_text() == "0.5"
            && centred(&sweep.get_from_text(), &sweep.get_to_text(), chosen.0)
            && centred(&sweep.get_from_b_text(), &sweep.get_to_b_text(), chosen.1),
        "sweep-pairs",
        format!(
            "the refined form is {} to {} by {} and {} to {} by {} around {chosen:?}",
            sweep.get_from_text(),
            sweep.get_to_text(),
            sweep.get_step_text(),
            sweep.get_from_b_text(),
            sweep.get_to_b_text(),
            sweep.get_step_b_text(),
        ),
    );
    sweep.invoke_cancel();
    ctx.expect(
        wait_until(Duration::from_secs(180), || !sweep.get_running()),
        "sweep-pairs",
        "the refinement did not stop",
    );
    use_the_pair(ctx, &sweep, across, down);
    ctx.press("Escape");
    ctx.check_health("Angle Sweep with published pairs");
}

/// "Use These Angles" on a pair off the design's own stores both signed angles.
fn use_the_pair(ctx: &mut Ctx<'_>, sweep: &SweepModel<'_>, across: usize, down: usize) {
    let Some(outcome) = pair_outcome() else {
        ctx.expect(false, "sweep-pairs", "no grid after the refinement");
        return;
    };
    let pair = (outcome.plan.angles_a[3], outcome.plan.angles_b[0]);
    let published = harness_support::publish_sweep_2d(outcome);
    click_pair(sweep, 3, 0);
    sweep.invoke_use_cells();
    pump(300);
    ctx.expect(
        published
            && pair.0 > 0.0
            && pair.1 < 0.0
            && (angle_of(across) - pair.0).abs() < 1e-9
            && (angle_of(down) - pair.1).abs() < 1e-9,
        "sweep-pairs",
        format!(
            "Use stored {} and {} for the pair {pair:?}",
            angle_of(across),
            angle_of(down)
        ),
    );
}
