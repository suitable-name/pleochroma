//! Scenarios: the desktop's Angle Sweep answers with the editor crate's rules (the
//! shared sweep rules). The finished sweeps are written by hand and
//! delivered the way the worker thread's answer is, so every expected value is fixed here. The
//! table's columns are read off such a sweep too (rows with remarks of different lengths).

mod pairs;

pub(super) use pairs::{click_pair, dialogs_sweep_published_pairs, pair_outcome};

use crate::scenarios::editor::{Card, template_design};
use crate::support::{
    Ctx,
    app::pump,
    driving,
};
use pleochroma::color::metrics::AsetAreaShares;
use pleochroma_cut::{
    EditorModel, MainWindow, SweepModel, harness_routes::control::Control, harness_support,
};
use pleochroma_editor::sweep::{RowMetrics, SweepOutcome, SweepRow, TiltAverages};
use slint::{
    ComponentHandle, LogicalPosition, Model,
    platform::{PointerEventButton, WindowEvent},
};
use std::time::Duration;
use uiprobe::{AccessibleRole, ElementHandle};

/// The position and stored angle of the tier called `name`.
pub(super) fn tier(name: &str) -> Option<(usize, f64)> {
    let design = harness_support::editor_design()?;
    (0..design.tiers.len())
        .find(|&at| pleochroma_editor::retarget::plan::tier_display_name(&design, at) == name)
        .map(|at| (at, design.tiers[at].angle_deg))
}

/// The stored angle of the tier at `at`.
fn angle_of(at: usize) -> f64 {
    harness_support::editor_design()
        .and_then(|design| design.tiers.get(at).map(|tier| tier.angle_deg))
        .unwrap_or(f64::NAN)
}

/// Figures that differ only in the brilliance.
pub(super) const fn metrics(brilliance_pct: f32) -> RowMetrics {
    RowMetrics {
        brilliance_pct,
        windowing_pct: 10.0,
        extinction_pct: 10.0,
        fire_index: 1.0,
        scintillation_pct: 20.0,
        yield_pct: None,
        warning_count: 0,
        has_girdle: true,
        active_energy: None,
        budget: None,
        appearance: None,
        ladder: None,
        fire_unpaired_pct: None,
        fire_spread_deg: None,
        rock_difference: None,
        tilt: None,
        aset: None,
    }
}

/// Creates the template design and opens the dialog once its first solve has ended.
pub(super) fn open_dialog(ctx: &mut Ctx<'_>) -> Option<MainWindow> {
    open_dialog_with_size(ctx, None)
}

/// Loads the template before narrowing the window, then opens Sweep at the actual minimum.
pub(super) fn open_small_dialog(ctx: &mut Ctx<'_>) -> Option<MainWindow> {
    open_dialog_with_size(ctx, Some((720, 480)))
}

fn open_dialog_with_size(ctx: &mut Ctx<'_>, size: Option<(u32, u32)>) -> Option<MainWindow> {
    if !template_design(ctx, Card::First) {
        return None;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    if !ctx.wait_for(
        "the new design's first solve ends",
        Duration::from_secs(60),
        || !editor.get_solve_running(),
    ) {
        return None;
    }
    if let Some((width, height)) = size {
        ctx.app.set_size(width, height);
        let (actual_w, actual_h) = ctx.app.main_view().size;
        if !ctx.expect(
            (actual_w - width as f32).abs() <= 0.5 && (actual_h - height as f32).abs() <= 0.5,
            "sweep-window-size",
            format!("the window measures {actual_w} by {actual_h}, expected {width} by {height}"),
        ) {
            return None;
        }
    }
    ui.global::<SweepModel>().invoke_open_dialog();
    let app = &*ctx.app;
    let opened = crate::support::reach("the Angle Sweep dialog is open", Duration::from_secs(5), || {
        ui.global::<SweepModel>().get_dialog_open() && app.main_view().has("Angle Sweep")
    });
    match opened {
        Ok(()) => Some(ui),
        Err(why) => {
            ctx.expect(false, "sweep-opens", why);
            None
        }
    }
}

/// Whether the row at `at` of the table is marked as the design's own.
fn row_is_current(sweep: &SweepModel<'_>, at: usize) -> bool {
    sweep
        .get_rows()
        .row_data(at)
        .is_some_and(|row| row.is_current)
}

/// Whether the first figure of the row at `at` is marked as the best one.
fn row_is_best(sweep: &SweepModel<'_>, at: usize) -> bool {
    sweep
        .get_rows()
        .row_data(at)
        .and_then(|row| row.cells.row_data(0))
        .is_some_and(|cell| cell.best)
}

/// Rows at -40, -41 (the design's own), -42 and an unusable -43: the pick, its label, the
/// applied signed angle, the current mark and the refused repeat.
pub(super) fn dialogs_sweep_published_rows(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_dialog(ctx) else {
        return;
    };
    let sweep = ui.global::<SweepModel>();
    let Some((pavilion, _)) = tier("Pavilion Main") else {
        ctx.expect(false, "sweep-rows", "the template has no Pavilion Main");
        return;
    };
    let row = |angle_deg: f64, is_current: bool, brilliance: Option<f32>| SweepRow {
        angle_deg,
        is_current,
        metrics: brilliance.map(metrics),
        notes: Vec::new(),
    };
    let published = harness_support::publish_sweep(SweepOutcome {
        tier: pavilion,
        tier_name: "Pavilion Main".to_owned(),
        current_deg: -41.0,
        requested: 4,
        cancelled: false,
        tilt_average: false,
        rows: vec![
            row(-40.0, false, Some(70.0)),
            row(-41.0, true, Some(50.0)),
            row(-42.0, false, Some(50.0)),
            row(-43.0, false, None),
        ],
    });
    pump(200);
    ctx.expect(
        published && row_is_best(&sweep, 0) && !row_is_best(&sweep, 2) && row_is_current(&sweep, 1),
        "sweep-rows",
        "the best cell is not the first row's, or 41 is not marked current",
    );
    sweep.invoke_select_row(1);
    pump(100);
    let reason = in_dialog(ctx, AccessibleRole::Button)
        .into_iter()
        .find(|button| button.accessible_label().as_deref() == Some("Use This Angle"))
        .and_then(|button| button.accessible_description());
    ctx.expect(
        reason.as_deref() == Some("The design already has this angle. Select another one."),
        "sweep-rows",
        format!("the greyed-out button of the current row says {reason:?}"),
    );
    sweep.invoke_select_row(3);
    ctx.expect(
        !sweep.get_selected_usable() && sweep.get_use_label() == "Use This Angle",
        "sweep-rows",
        "the row without a stone can be used",
    );
    sweep.invoke_select_row(2);
    ctx.expect(
        sweep.get_selected_usable() && sweep.get_use_label() == "Use 42.00\u{b0}",
        "sweep-rows",
        format!("the 42 degree row offers {:?}", sweep.get_use_label()),
    );
    let handles = (
        sweep.get_rows(),
        sweep.get_columns(),
        sweep.get_paths(),
        sweep.get_legend(),
    );
    sweep.invoke_use_selected();
    pump(300);
    ctx.expect(
        (angle_of(pavilion) + 42.0).abs() < 1e-9,
        "sweep-rows",
        format!("Use stored {}", angle_of(pavilion)),
    );
    ctx.expect(
        handles.0 == sweep.get_rows()
            && handles.1 == sweep.get_columns()
            && handles.2 == sweep.get_paths()
            && handles.3 == sweep.get_legend(),
        "sweep-rows",
        "Use installed a new model for a list of the table",
    );
    ctx.expect(
        row_is_current(&sweep, 2)
            && !row_is_current(&sweep, 1)
            && !sweep.get_selected_usable()
            && sweep.get_use_label() == "Use This Angle",
        "sweep-rows",
        "the applied row is not the only current one, or it can be picked again",
    );
    let generation = harness_support::editor_generation();
    sweep.invoke_use_selected();
    pump(100);
    ctx.expect(
        harness_support::editor_generation() == generation,
        "sweep-rows",
        "a repeat Use edited the design",
    );
    ctx.press("Escape");
    ctx.check_health("Angle Sweep with published rows");
}

/// Rows at -40, -41 (the design's own), -42 and an unusable -43 of the Pavilion Main tier.
fn four_rows_outcome(pavilion: usize) -> SweepOutcome {
    let row = |angle_deg: f64, is_current: bool, brilliance: Option<f32>| SweepRow {
        angle_deg,
        is_current,
        metrics: brilliance.map(metrics),
        notes: Vec::new(),
    };
    SweepOutcome {
        tier: pavilion,
        tier_name: "Pavilion Main".to_owned(),
        current_deg: -41.0,
        requested: 4,
        cancelled: false,
        tilt_average: false,
        rows: vec![
            row(-40.0, false, Some(70.0)),
            row(-41.0, true, Some(50.0)),
            row(-42.0, false, Some(50.0)),
            row(-43.0, false, None),
        ],
    }
}

/// The status line of each mode, through the mode pills and a new session.
pub(super) fn each_mode_shows_its_own_status_line(ctx: &mut Ctx<'_>) {
    const ONE: &str = "Done: 4 angles, 3 valid.";
    const TWO: &str = "Done: 15 angle pairs, 14 valid.";
    let Some(ui) = open_dialog(ctx) else {
        return;
    };
    let sweep = ui.global::<SweepModel>();
    let Some((pavilion, _)) = tier("Pavilion Main") else {
        ctx.expect(false, "sweep-status", "the template has no Pavilion Main");
        return;
    };
    let line = |ctx: &mut Ctx<'_>, expected: &str| {
        ctx.expect(
            sweep.get_status_text() == expected,
            "sweep-status",
            format!("the line is {:?}, not {expected:?}", sweep.get_status_text()),
        );
    };
    let pill = |ctx: &mut Ctx<'_>, label: &str, mode: i32| {
        let pressed = driving::press(ctx.app, Control::named(label));
        pump(200);
        let picked = sweep.get_mode() == mode;
        let said = pressed.map(|credit| credit.judge(picked));
        ctx.expect(
            picked && said.is_ok(),
            "sweep-status",
            format!("no pill {label}: {said:?}"),
        );
    };
    line(ctx, "");
    ctx.expect(
        harness_support::publish_sweep(four_rows_outcome(pavilion)),
        "sweep-status",
        "no dialog took the rows",
    );
    pump(200);
    line(ctx, ONE);
    pill(ctx, "Two Tiers", 1);
    line(ctx, "");
    let published = pair_outcome().is_some_and(harness_support::publish_sweep_2d);
    pump(200);
    ctx.expect(published, "sweep-status", "no dialog took the cells");
    line(ctx, TWO);
    pill(ctx, "One Tier", 0);
    line(ctx, ONE);
    pill(ctx, "Two Tiers", 1);
    line(ctx, TWO);
    sweep.invoke_close_dialog();
    pump(100);
    sweep.invoke_open_dialog();
    pump(200);
    line(ctx, "");
    pill(ctx, "Two Tiers", 1);
    line(ctx, "");
    ctx.press("Escape");
    ctx.check_health("Angle Sweep status lines");
}

/// Clicks the actual sweep backdrop, beside the centered card and below the menu bar.
fn click_sweep_backdrop(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let view = ctx.app.main_view();
    let Some(dialog) = view.root.query_descendants().match_inherits("SweepDialog").find_first()
    else {
        return ctx.expect(false, "sweep-backdrop", "the dialog has no mounted backdrop");
    };
    let origin = dialog.absolute_position();
    let (width, height) = (dialog.size().width, dialog.size().height);
    // The card is centered and at most dialog width minus 48 px. Use the middle of
    // the left margin, relative to the mounted overlay rather than the window header.
    let position = LogicalPosition::new(origin.x + 12.0, height.mul_add(0.5, origin.y));
    if !ctx.expect(
        width > 48.0 && position.x >= 0.0 && position.x < view.size.0
            && position.y >= 0.0 && position.y < view.size.1,
        "sweep-backdrop",
        format!("the backdrop point {position:?} is outside the window"),
    ) {
        return false;
    }
    let window = ui.window();
    let button = PointerEventButton::Left;
    window.dispatch_event(WindowEvent::PointerMoved { position });
    window.dispatch_event(WindowEvent::PointerPressed { position, button });
    window.dispatch_event(WindowEvent::PointerReleased { position, button });
    pump(300);
    true
}

/// A click beside the card keeps a dialog with results in either mode; Escape closes it, and
/// an empty dialog closes on the click.
pub(super) fn a_click_beside_the_sweep_keeps_its_results(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_dialog(ctx) else {
        return;
    };
    let sweep = ui.global::<SweepModel>();
    let Some((pavilion, _)) = tier("Pavilion Main") else {
        ctx.expect(false, "sweep-outside", "the template has no Pavilion Main");
        return;
    };
    ctx.expect(
        harness_support::publish_sweep(four_rows_outcome(pavilion)),
        "sweep-outside",
        "no dialog took the rows",
    );
    pump(200);
    let one = (sweep.get_result_title(), sweep.get_rows().row_count());
    if !click_sweep_backdrop(ctx, &ui) {
        return;
    }
    ctx.expect(
        sweep.get_dialog_open() && sweep.get_has_results() && one.1 == 4
            && (sweep.get_result_title(), sweep.get_rows().row_count()) == one,
        "sweep-outside",
        "a click beside the card dropped or changed the One Tier results",
    );
    let two = driving::press(ctx.app, Control::named("Two Tiers"));
    pump(200);
    let picked = sweep.get_mode() == 1;
    let two = two.map(|credit| credit.judge(picked));
    ctx.expect(
        picked && two.is_ok(),
        "sweep-outside",
        format!("no pill Two Tiers: {two:?}"),
    );
    let Some(outcome) = pair_outcome() else {
        ctx.expect(false, "sweep-outside", "the template gives no angle-pair grid");
        return;
    };
    if !ctx.expect(
        harness_support::publish_sweep_2d(outcome),
        "sweep-outside",
        "the Two Tiers dialog took no angle pairs",
    ) {
        return;
    }
    let grid = || (sweep.get_result_title_2d(), sweep.get_heat_cols(), sweep.get_heat_rows());
    let two = grid();
    if !click_sweep_backdrop(ctx, &ui) {
        return;
    }
    ctx.expect(
        sweep.get_dialog_open() && sweep.get_has_results_2d() && grid() == two
            && two.1 == 5 && two.2 == 3,
        "sweep-outside",
        "a click beside the card dropped or changed the Two Tiers results",
    );
    ctx.press("Escape");
    pump(200);
    ctx.expect(!sweep.get_dialog_open(), "sweep-outside", "Escape did not close");
    sweep.invoke_open_dialog();
    pump(300);
    if !ctx.expect(
        sweep.get_dialog_open() && !sweep.get_running()
            && !sweep.get_has_results() && !sweep.get_has_results_2d(),
        "sweep-outside",
        "reopening the sweep did not show an empty dialog",
    ) || !click_sweep_backdrop(ctx, &ui) {
        return;
    }
    ctx.expect(
        !sweep.get_dialog_open(),
        "sweep-outside",
        "a click beside the empty dialog did not close it",
    );
    ctx.check_health("click beside the Angle Sweep");
}

/// The elements of `role` inside the sweep dialog.
pub(super) fn in_dialog(ctx: &Ctx<'_>, role: AccessibleRole) -> Vec<ElementHandle> {
    ctx.app
        .main_view()
        .root
        .query_descendants()
        .match_inherits("SweepDialog")
        .find_first()
        .map_or_default(|dialog| {
            dialog
                .query_descendants()
                .match_accessible_role(role)
                .find_all()
        })
}

/// The top, height and right edge of `element`.
fn edges_of(element: &ElementHandle) -> (f32, f32, f32) {
    let (at, size) = (element.absolute_position(), element.size());
    (at.y, size.height, at.x + size.width)
}

/// The first figure of the table that does not end where its heading ends, for the first
/// three rows; `None` when every one does. `heading_line` is the top of the heading line of a
/// table that is scrolled sideways: only the headings on that line are looked at, and a column
/// whose heading is scrolled out of sight is passed over. Without it every column must show.
fn misplaced_figure(
    ctx: &Ctx<'_>,
    sweep: &SweepModel<'_>,
    heading_line: Option<f32>,
) -> Option<String> {
    let lines = in_dialog(ctx, AccessibleRole::ListItem);
    let texts = in_dialog(ctx, AccessibleRole::Text);
    let titles: Vec<_> = sweep.get_columns().iter().map(|c| c.title).collect();
    let mut first_top = None;
    let mut checked = 0_usize;
    for row in sweep.get_rows().iter().take(3) {
        let start = format!("Angle {}", row.angle);
        let Some(line) = lines.iter().find(|line| {
            line.accessible_label()
                .is_some_and(|label| label.starts_with(&start))
        }) else {
            return Some(format!("no row of {}", row.angle));
        };
        let (line_top, line_height, _) = edges_of(line);
        let above = *first_top.get_or_insert(line_top);
        for (title, cell) in titles.iter().zip(row.cells.iter()) {
            // The heading is the lowest text of its name above the first row.
            let Some((_, _, right)) = texts
                .iter()
                .filter(|text| text.accessible_label().as_deref() == Some(title.as_str()))
                .map(edges_of)
                .filter(|&(top, height, _)| top + height <= above + 0.5)
                .filter(|&(top, _, _)| heading_line.is_none_or(|line| (top - line).abs() < 1.0))
                .max_by(|a, b| a.0.total_cmp(&b.0))
            else {
                if heading_line.is_some() {
                    continue;
                }
                return Some(format!("no heading {title}"));
            };
            checked += 1;
            let stands = texts
                .iter()
                .filter(|text| text.accessible_label().as_deref() == Some(cell.text.as_str()))
                .map(edges_of)
                .any(|(top, height, end)| {
                    let middle = top + height / 2.0;
                    middle > line_top
                        && middle < line_top + line_height
                        && (end - right).abs() < 1.0
                });
            if !stands {
                return Some(format!(
                    "the figure {} of {} is not under {title}",
                    cell.text, row.angle
                ));
            }
        }
    }
    (checked == 0).then(|| "no figure stands under a heading".to_owned())
}

/// Rows with no remark, a long one and a longer one: every figure still ends where its
/// column's heading ends. Fails when a column's width follows the texts of its own line.
pub(super) fn dialogs_sweep_table_columns(ctx: &mut Ctx<'_>) {
    ctx.app.set_size(1600, 1400);
    let Some(ui) = open_dialog(ctx) else {
        return;
    };
    let sweep = ui.global::<SweepModel>();
    let Some((pavilion, _)) = tier("Pavilion Main") else {
        ctx.expect(false, "sweep-columns", "the template has no Pavilion Main");
        return;
    };
    let rows = [-40.0, -41.0, -42.0]
        .into_iter()
        .zip(0_usize..)
        .map(|(angle_deg, nth)| SweepRow {
            angle_deg,
            is_current: nth == 1,
            metrics: Some(metrics(70.0)),
            notes: (nth > 0)
                .then(|| "A long remark about this angle. ".repeat(nth * 3))
                .into_iter()
                .collect(),
        })
        .collect();
    let published = harness_support::publish_sweep(SweepOutcome {
        tier: pavilion,
        tier_name: "Pavilion Main".to_owned(),
        current_deg: -41.0,
        requested: 3,
        cancelled: false,
        tilt_average: false,
        rows,
    });
    pump(300);
    ctx.expect(published, "sweep-columns", "no dialog took the rows");
    let misplaced = misplaced_figure(ctx, &sweep, None);
    ctx.expect(
        misplaced.is_none(),
        "sweep-columns",
        misplaced.unwrap_or_default(),
    );
    ctx.press("Escape");
    ctx.check_health("Angle Sweep table columns");
}

/// The text of the dialog labelled `label` that stands lowest.
fn lowest_text(ctx: &Ctx<'_>, label: &str) -> Option<ElementHandle> {
    in_dialog(ctx, AccessibleRole::Text)
        .into_iter()
        .filter(|text| text.accessible_label().as_deref() == Some(label))
        .max_by(|a, b| a.absolute_position().y.total_cmp(&b.absolute_position().y))
}

/// Turns the wheel by `(delta_x, delta_y)` at `at`.
fn turn_wheel(ui: &MainWindow, at: LogicalPosition, delta_x: f32, delta_y: f32) {
    let window = ui.window();
    window.dispatch_event(WindowEvent::PointerMoved { position: at });
    window.dispatch_event(WindowEvent::PointerScrolled {
        position: at,
        delta_x,
        delta_y,
    });
    pump(500);
}

/// Two rows that carry all ten figures.
fn ten_figure_outcome(pavilion: usize) -> SweepOutcome {
    let mut figures = metrics(70.0);
    figures.yield_pct = Some(40.0);
    figures.tilt = Some(TiltAverages {
        brilliance_pct: 45.0,
        windowing_pct: 6.0,
        extinction_pct: 11.0,
    });
    figures.aset = Some(AsetAreaShares {
        red_pct: 44.0,
        green_pct: 19.0,
        blue_pct: 16.0,
        leak_pct: 9.0,
        lost_pct: 12.0,
        contrast: 27.5,
    });
    let row = |angle_deg: f64, is_current: bool| SweepRow {
        angle_deg,
        is_current,
        metrics: Some(figures),
        notes: Vec::new(),
    };
    SweepOutcome {
        tier: pavilion,
        tier_name: "Pavilion Main".to_owned(),
        current_deg: -41.0,
        requested: 2,
        cancelled: false,
        tilt_average: true,
        rows: vec![row(-40.0, false), row(-41.0, true)],
    }
}

/// The ten-figure table in the smallest window: it scrolls sideways to its notes, and every
/// figure in sight keeps its width and stands under its heading.
pub(super) fn dialogs_sweep_ten_columns_in_the_smallest_window(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_small_dialog(ctx) else {
        return;
    };
    let sweep = ui.global::<SweepModel>();
    let Some((pavilion, _)) = tier("Pavilion Main") else {
        ctx.expect(false, "sweep-ten", "the template has no Pavilion Main");
        return;
    };
    let published = harness_support::publish_sweep(ten_figure_outcome(pavilion));
    pump(300);
    ctx.expect(published, "sweep-ten", "no dialog took the rows");
    ctx.expect(
        sweep.get_columns().row_count() == 10,
        "sweep-ten",
        format!("{} columns", sweep.get_columns().row_count()),
    );
    // The body scrolls down to the table first.
    if let Some(title) = lowest_text(ctx, "Angle Sweep") {
        let at = LogicalPosition::new(
            title.absolute_position().x + 20.0,
            title.absolute_position().y + title.size().height + 40.0,
        );
        turn_wheel(&ui, at, 0.0, -3000.0);
    }
    ctx.expect(
        lowest_text(ctx, "Notes").is_none(),
        "sweep-ten",
        "the Notes heading shows before the table is scrolled",
    );
    let Some(status) = lowest_text(ctx, "Status") else {
        ctx.expect(false, "sweep-ten", "the table has no heading line in sight");
        return;
    };
    let (status_at, status_size) = (status.absolute_position(), status.size());
    let over_the_heading = LogicalPosition::new(
        status_at.x + status_size.width / 2.0,
        status_at.y + status_size.height / 2.0,
    );
    turn_wheel(&ui, over_the_heading, -3000.0, 0.0);
    // The card is 672 px wide, 24 px from each side of the window.
    let inside = lowest_text(ctx, "Notes").is_some_and(|notes| {
        let at = notes.absolute_position();
        at.x >= 24.0 && at.x + notes.size().width <= 696.0
    });
    ctx.expect(
        inside,
        "sweep-ten",
        "the Notes heading is not inside the dialog after the scroll",
    );
    expect_wide_headings(ctx, &sweep, status_at.y);
    let misplaced = misplaced_figure(ctx, &sweep, Some(status_at.y));
    ctx.expect(
        misplaced.is_none(),
        "sweep-ten",
        misplaced.unwrap_or_default(),
    );
    ctx.press("Escape");
    ctx.check_health("ten figures in the smallest window");
}

/// Every figure heading in sight on the line at `line` is at least 48 px wide.
fn expect_wide_headings(ctx: &mut Ctx<'_>, sweep: &SweepModel<'_>, line: f32) {
    let texts = in_dialog(ctx, AccessibleRole::Text);
    for column in sweep.get_columns().iter() {
        for heading in texts.iter().filter(|text| {
            text.accessible_label().as_deref() == Some(column.title.as_str())
                && (text.absolute_position().y - line).abs() < 1.0
        }) {
            let width = heading.size().width;
            ctx.expect(
                width >= 47.5,
                "sweep-ten",
                format!("the heading {} is {width} px wide", column.title),
            );
        }
    }
}
