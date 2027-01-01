//! The Baseline card's Contrast cell and the Compare window's Contrast and zones rows.

use super::{
    super::{
        compare_windows::wait_for_comparison,
        editor::solved_template,
        main_window::{select_render_view, select_top_tab_model},
    },
    HELP_LABEL, MANUAL_LINK, ZONES_TITLE, any_label_contains, open_card_view, open_folded_card,
    set_interface,
};
use crate::support::{Ctx, HarnessApp, SecondaryWindow, app::pump, driving, reach, waits::WORKER};
use pleochroma_cut::{
    BaselineModel, CompareMetricRow, CompareModel, EditorModel, MainWindow, ViewportModel,
    gui::{harness_baseline_at_rest, harness_design_revision, harness_show_baseline_cells},
    harness_routes::control::Control,
    harness_support,
};
use pleochroma_editor::{
    baseline_view::CellView, live_deltas::DeltaFigure, long_jobs::LongJob,
};
use slint::{ComponentHandle, Model, ModelRc, VecModel};
use std::time::Duration;
use uiprobe::AccessibleRole;

pub(in super::super) const CONTRAST_CELL: Control<'static> =
    edit_figure("Contrast 27.3, change +9");
pub(in super::super) const BRILLIANCE_CELL: Control<'static> =
    edit_figure("Brilliance 62.1 %, change +1.8");

const fn edit_figure(label: &str) -> Control<'_> {
    Control::named(label)
        .role(AccessibleRole::Text)
        .inside_component("EditFigures")
}

/// The eleven Baseline cells of the Edit card, with Contrast after Extinction.
pub(in super::super) fn baseline_cells() -> Vec<CellView> {
    let cell =
        |figure: DeltaFigure, name: &str, short: &str, value: &str, delta: &str| CellView {
            figure,
            short_label: short.to_owned(),
            text: format!("{value} {delta}"),
            tone: 0,
            tooltip: String::new(),
            name: name.to_owned(),
            value: value.to_owned(),
            delta: delta.to_owned(),
            flag: false,
        };
    vec![
        cell(
            DeltaFigure::Brilliance,
            "Brilliance",
            "Bril.",
            "62.1 %",
            "+1.8",
        ),
        cell(DeltaFigure::Fire, "Fire", "Fire", "0.42", "+0.01"),
        cell(
            DeltaFigure::Scintillation,
            "Scintillation",
            "Scint.",
            "61.2 %",
            "-0.4",
        ),
        cell(
            DeltaFigure::Windowing,
            "Windowing",
            "Wind.",
            "9.0 %",
            "-0.7",
        ),
        cell(
            DeltaFigure::Extinction,
            "Extinction",
            "Ext.",
            "28.9 %",
            "-1.1",
        ),
        cell(DeltaFigure::Contrast, "Contrast", "Contr.", "27.3", "+9"),
        cell(DeltaFigure::Yield, "Yield", "Yield", "41 %", "0"),
        cell(
            DeltaFigure::Warnings,
            "Problem Facets",
            "Prob. Facets",
            "0",
            "0",
        ),
        cell(
            DeltaFigure::TiltBrilliance,
            "Brilliance, tilt",
            "Tilt B.",
            "55.0 %",
            "+1.0",
        ),
        cell(
            DeltaFigure::TiltWindowing,
            "Windowing, tilt",
            "Tilt W.",
            "12.0 %",
            "-0.5",
        ),
        cell(
            DeltaFigure::TiltExtinction,
            "Extinction, tilt",
            "Tilt E.",
            "30.0 %",
            "-0.9",
        ),
    ]
}

/// Waits for the Baseline hub to publish the real results for this open design. The hub can
/// still be waiting to start its own worker when the editor first reports a completed solve.
pub(in super::super) fn wait_for_live_baseline(app: &HarnessApp) -> Result<(), String> {
    let ui = app.ui();
    let revision = harness_design_revision().ok_or("the editor has no design revision")?;
    let editor = ui.global::<EditorModel>();
    let baseline = ui.global::<BaselineModel>();
    let current = || {
        editor.get_has_design()
            && !editor.get_solve_running()
            && harness_design_revision() == Some(revision)
            && harness_support::solved_masts_match_design()
    };
    let measured = || {
        baseline.get_has_baseline()
            && baseline.get_card_compared()
            && !baseline.get_card_copy().is_empty()
            && baseline.get_card_open().iter().any(|row| {
                row.name.as_str() == "Brilliance" && !row.value.is_empty() && !row.delta.is_empty()
            })
    };
    reach("the current design's Baseline figures are published", WORKER, || {
        current()
            && measured()
            && !baseline.get_stale()
            && harness_baseline_at_rest()
            && !harness_support::running_jobs().contains(&LongJob::BaselineFigures.id())
    })
    .map_err(|why| {
        format!(
            "{why}; revision {:?} (expected {revision:?}), current masts {}, measured comparison {}, stale {}, at rest {}, jobs {:?}",
            harness_design_revision(),
            current(),
            measured(),
            baseline.get_stale(),
            harness_baseline_at_rest(),
            harness_support::running_jobs(),
        )
    })
}

/// Shows one synthetic Edit card fixture. The caller waits for the real figure publication first
/// when it needs these rows to survive pending Baseline work.
pub(in super::super) fn show_baseline_cells(
    ui: &MainWindow,
    cells: impl IntoIterator<Item = CellView>,
) {
    let cells: Vec<CellView> = cells.into_iter().collect();
    let baseline = ui.global::<BaselineModel>();
    baseline.set_has_baseline(true);
    harness_show_baseline_cells(ui, &cells);
    pump(300);
}

/// The Compare window's rows: a Contrast row and, with `zones`, the Zones (ASET-style) row.
fn feed_compare(window: &pleochroma_cut::CompareWindow, zones: bool) {
    let compare = window.global::<CompareModel>();
    let row = |label: &str, before: &str, after: &str, change: &str, verdict: &str, tone: i32| {
        CompareMetricRow {
            label: label.into(),
            before: before.into(),
            after: after.into(),
            change: change.into(),
            verdict: verdict.into(),
            tone,
        }
    };
    compare.set_metric_rows(ModelRc::new(VecModel::from(vec![
        row("Brilliance", "62.1", "60.4", "-1.7", "about the same", 0),
        row("Contrast", "27.3", "36.1", "+8.8", "better", 1),
    ])));
    compare.set_metric_summary("The after side has more contrast (+9).".into());
    compare.set_has_aset(zones);
    if zones {
        compare.set_aset_before(ModelRc::new(VecModel::from(vec![44.0, 19.0, 33.0, 4.0])));
        compare.set_aset_after(ModelRc::new(VecModel::from(vec![44.0, 19.0, 16.0, 21.0])));
        compare.set_aset_change("Blue -17, Dark +17".into());
    } else {
        compare.set_aset_before(ModelRc::default());
        compare.set_aset_after(ModelRc::default());
        compare.set_aset_change("".into());
    }
    pump(300);
}

/// The Edit card's Contrast cell, then the Compare window's Contrast and zones rows.
pub(super) fn edit_and_compare(ctx: &mut Ctx<'_>) {
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();

    edit_card(ctx, &ui);

    // Compare: a snapshot, then the window.
    editor.invoke_snapshot_design();
    ctx.wait_for("a Baseline is held", Duration::from_secs(15), || {
        editor.get_has_snapshot()
    });
    ui.global::<CompareModel>().invoke_open_snapshot();
    let opened = ctx.wait_for("the Compare window opens", Duration::from_secs(10), || {
        harness_support::compare_window().is_some()
    });
    let Some(window) = harness_support::compare_window().filter(|_| opened) else {
        return;
    };
    compare_rows(ctx, &window);
}

/// The card's title with a real Baseline: "VS BASELINE" in Advanced, "FACE-UP" in Simple, and
/// "FIGURES" in Advanced without a comparison.
pub(super) fn changes_only_in_a_comparison(ctx: &mut Ctx<'_>) {
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    select_top_tab_model(ctx.app, 0);
    select_render_view(ctx.app, 1);
    editor.invoke_snapshot_design();
    let baseline = ui.global::<BaselineModel>();
    ctx.wait_for(
        "the card compares with the Baseline",
        Duration::from_secs(60),
        || baseline.get_card_compared(),
    );
    // A narrow picture starts with the card folded, which draws no title.
    open_folded_card(ctx);
    expect_title(ctx, "VS BASELINE", "Advanced");
    set_interface(ctx, true);
    expect_title(ctx, "FACE-UP", "Simple");
    set_interface(ctx, false);
    baseline.set_card_compared(false);
    pump(200);
    expect_title(ctx, "FIGURES", "Advanced without a comparison");
    ctx.check_health("figures card title");
}

fn expect_title(ctx: &mut Ctx<'_>, title: &str, step: &str) {
    let shown = ctx.app.main_view().has(title);
    ctx.expect(
        shown,
        "card-title",
        format!("{step}: the card is not titled {title:?}"),
    );
}

/// The Edit card: Contrast after Extinction, the popover, and the card without Contrast.
fn edit_card(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let ui = ui.clone_strong();
    select_top_tab_model(ctx.app, 0);
    select_render_view(ctx.app, 1);
    if let Err(why) = wait_for_live_baseline(ctx.app) {
        ctx.expect(false, "aset-edit-baseline", why);
        return;
    }
    // Beside the tier table the picture is narrow, and a narrow card starts folded to one
    // line (three figures, no ? button): it is opened with its own fold button first.
    open_folded_card(ctx);
    ctx.expect(
        CONTRAST_CELL.find_all(&ctx.app.main_view()).is_empty(),
        "aset-edit-contrast-before",
        "the real Baseline already shows the fixture's exact Contrast value and change",
    );
    show_baseline_cells(&ui, baseline_cells());
    open_folded_card(ctx);
    expect_edit_cells(ctx, true);
    let view = ctx.app.main_view();
    if let Some(open) = open_card_view(ctx, "edit card") {
        ctx.expect(
            !open.has(ZONES_TITLE),
            "aset-edit-no-zones",
            "the Edit figures card shows the zones block (it holds Contrast only)",
        );
    }
    ctx.expect(
        view.has(HELP_LABEL),
        "aset-edit-help",
        format!("the Edit figures card has no {HELP_LABEL:?} button"),
    );
    let viewport = ui.global::<ViewportModel>();
    match driving::press(ctx.app, Control::named(HELP_LABEL)) {
        Ok(credit) => {
            pump(300);
            let opened = viewport.get_figures_help_open();
            ctx.expect(
                opened,
                "aset-edit-help-open",
                "the Edit card's ? button did not open the popover",
            );
            credit.judge(opened);
            let popover = ctx.app.main_view();
            ctx.expect(
                popover.has(MANUAL_LINK),
                "aset-edit-popover-manual",
                format!("the Edit card's popover shows no {MANUAL_LINK:?} link"),
            );
            viewport.set_figures_help_open(false);
            pump(200);
        }
        Err(why) => {
            ctx.expect(false, "aset-edit-help", why);
        }
    }
    ctx.check_health("Edit card with Contrast");
    ctx.sweep_main_at_sizes("Design place, Baseline figures card with Contrast");
    let without: Vec<CellView> = baseline_cells()
        .into_iter()
        .filter(|cell| cell.figure != DeltaFigure::Contrast)
        .collect();
    show_baseline_cells(&ui, without);
    // The size sweep can mount the narrow card again with its own folded state.
    open_folded_card(ctx);
    if open_card_view(ctx, "edit card without Contrast").is_some() {
        expect_edit_cells(ctx, false);
    }
    show_baseline_cells(&ui, baseline_cells());
    open_folded_card(ctx);
    expect_edit_cells(ctx, true);
}

fn expect_edit_cells(ctx: &mut Ctx<'_>, with_contrast: bool) {
    let matches = |control: Control<'_>| {
        control
            .find_all(&ctx.app.main_view())
            .into_iter()
            .filter(|item| {
                let size = item.size();
                size.width > 0.0 && size.height > 0.0
            })
            .count()
    };
    let contrast_rows = || {
        ["Contrast ", "Contrast,"]
            .into_iter()
            .map(|prefix| {
                matches(
                    Control::starting(prefix)
                        .role(AccessibleRole::Text)
                        .inside_component("EditFigures"),
                )
            })
            .sum::<usize>()
    };
    let expected = if with_contrast {
        "the Edit card reads Brilliance 62.1 %, change +1.8 and Contrast 27.3, change +9"
    } else {
        "the Edit card keeps Brilliance 62.1 %, change +1.8 with no Contrast row"
    };
    let observed = reach(expected, WORKER, || {
        matches(BRILLIANCE_CELL) == 1
            && if with_contrast {
                matches(CONTRAST_CELL) == 1 && contrast_rows() == 1
            } else {
                contrast_rows() == 0
            }
    });
    let check = if with_contrast { "aset-edit-contrast" } else { "aset-edit-contrast-absent" };
    if let Err(why) = observed {
        let detail = format!(
            "{why}; matching Brilliance {}, exact Contrast {}, all Contrast rows {}",
            matches(BRILLIANCE_CELL),
            matches(CONTRAST_CELL),
            contrast_rows(),
        );
        ctx.expect(false, check, detail);
    }
}

/// The Compare window's Contrast and zones rows.
fn compare_rows(ctx: &mut Ctx<'_>, window: &pleochroma_cut::CompareWindow) {
    // The window's own solve lands later and rewrites the rows; they are written once it has.
    if let Err(why) = wait_for_comparison(Duration::from_secs(40)) {
        ctx.expect(false, "aset-compare-solved", why);
        return;
    }
    feed_compare(window, true);
    let view = Ctx::secondary_view(SecondaryWindow::Compare);
    let Some(view) = view else {
        ctx.expect(false, "aset-compare-view", "the Compare window has no view");
        return;
    };
    ctx.expect(
        any_label_contains(&view, "Contrast: 27.3 before"),
        "aset-compare-contrast",
        "the Compare table has no Contrast row",
    );
    ctx.expect(
        view.has("Zones (ASET-style): Blue -17, Dark +17 points"),
        "aset-compare-zones",
        "the Compare table has no Zones (ASET-style) row with its change",
    );
    ctx.expect(
        any_label_contains(&view, "The zones do not depend on the lighting.")
            && any_label_contains(&view, "Table up under the grading tray"),
        "aset-compare-footnote",
        "the Compare footnote does not name the grading tray and the zones alone",
    );
    ctx.expect(
        !any_label_contains(&view, "ASET Zones"),
        "aset-name-compare",
        "a label of the Compare window reads \"ASET Zones\"",
    );
    ctx.sweep_secondary(SecondaryWindow::Compare, "Compare, Contrast and zones rows");
    ctx.check_health("Compare with zones");

    feed_compare(window, false);
    if let Some(view) = Ctx::secondary_view(SecondaryWindow::Compare) {
        ctx.expect(
            any_label_contains(&view, "Contrast: 27.3 before")
                && !any_label_contains(&view, "Zones (ASET-style)"),
            "aset-compare-no-zones",
            "the Compare table is not on screen or shows a zones row although neither side has \
             zones",
        );
    } else {
        ctx.expect(false, "aset-compare-view", "the Compare window has no view");
    }
    window.global::<CompareModel>().invoke_close();
    pump(400);
    ctx.check_health("Compare closed");
}
