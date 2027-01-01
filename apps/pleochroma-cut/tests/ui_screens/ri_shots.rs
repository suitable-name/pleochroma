//! The shots of the cutter-feedback screens: the geometric hint and the traced chip on the Stone
//! tab, the RI range field of Design Settings, the RI chart, the material reference's
//! "Designs that work here", the Compute RI Ranges dialog, the tilt figures of Compare and
//! Baseline (at the default ±90° and at ±30°) and Preferences' "Figures" section.
//!
//! Each function takes `small`: the `_640` shots shrink the window before the state opens. The
//! ±30° shots set the preference through `PreferencesModel.tilt_range_changed`.

mod baseline_card;

use self::baseline_card::{
    BaselineReading, BaselineTiltCard, baseline_scored, baseline_state, measured_baseline_labels,
    reveal_baseline_tilt,
};
use crate::{
    dialog_shots::{card_shot, wait_component},
    frame::{Pane, ScreenRect, card_rect, find_inherits, heading, panel_rect},
    kit::{
        NARROW_SIZE, NEUTRAL_RENDER_CACHE, SMALL_SIZE, Sc, click_first, narrow_on_picture, size_window,
        sized_shots, unfold_card,
    },
    nav::{FVS, STUDIO},
    support::{ElementHandle, WindowView, app::pump, reach},
    window_shots::{finish_tilt_average, open_compare, press_pill, settle_comparison, snap_compare},
};
use pleochroma_cut::{
    BaselineModel, CompareModel, MaterialReferenceModel, PreferencesModel, RiBatchModel,
    RiChartModel, RiFieldModel, RiRangeModel, TiltWindows, harness_support,
};
use pleochroma_cut_test_support::{
    screen_rect::Rect,
    shot_rules::{card_shown, hint_shown, holds_row, listed, load_by_hand, tilt_rows_shown},
};
use slint::{ComponentHandle, Model, platform::WindowEvent};
use std::time::{Duration, Instant};
use uiprobe::{
    AccessibleRole,
    screenshot::{self, Shot},
};

/// How long the trace of a design's RI range may take, in seconds.
const RANGE_SECS: u64 = 240;
/// How long the tilt average may take, in seconds.
const TILT_SECS: u64 = 600;
/// The index of "±30°" among the Tilt Average Range choices.
const RANGE_30: i32 = 2;
const TILT_TO_90: &str = "to \u{b1}90\u{b0}";
const TILT_TO_30: &str = "to \u{b1}30\u{b0}";

/// The side panel as a rectangle.
fn dock_rect(sc: &Sc<'_, '_>) -> Result<Rect, String> {
    panel_rect(&sc.view())
}

/// The state of the Stone tab's RI chip: 0 hidden, 1 hint, 2 traced.
fn chip_state(sc: &Sc<'_, '_>) -> i32 {
    sc.ui().global::<RiRangeModel>().get_chip_state()
}

/// Waits until the chip shows the traced range.
fn wait_traced(sc: &Sc<'_, '_>) -> Result<(), String> {
    reach(
        "the traced RI range",
        Duration::from_secs(RANGE_SECS),
        || chip_state(sc) == 2,
    )?;
    pump(800);
    Ok(())
}

/// `stone_ri_hint.png`: the Stone tab while the chip still shows the geometric hint.
///
/// The hint shows until the trace lands, so the trace's answer is held until the window is
/// captured. The design is opened by the click with the tab already open.
fn stone_ri_hint_at(sc: &Sc<'_, '_>, small: bool) -> Result<Shot, String> {
    let hold = harness_support::RANGE_TRACES.hold_next();
    sc.select_row(FVS)?;
    sc.show_tab(0);
    if small {
        sc.small();
    }
    let ui = sc.ui();
    sc.show_panel(1);
    let editor = ui.global::<pleochroma_cut::EditorModel>();
    let start = Instant::now();
    let mut load_selected = false;
    reach(
        "the RI chip of the Stone tab",
        Duration::from_secs(180),
        || {
            // The click opens the design after its rest; Load Selected opens it when the click
            // holds back.
            if load_by_hand(load_selected, editor.get_has_design(), start.elapsed()) {
                load_selected = true;
                editor.invoke_load_selected();
            }
            chip_state(sc) != 0
        },
    )?;
    hint_shown(chip_state(sc))?;
    let shot = screenshot::capture(sc.ctx.app.ui().window())?;
    sc.privacy(&sc.view())?;
    drop(hold);
    Ok(dock_rect(sc)?.crop(&shot))
}

sized_shots!(
    "The Stone tab with the geometric RI hint.",
    stone_ri_hint,
    stone_ri_hint_640,
    stone_ri_hint_at
);

/// `stone_ri_traced.png`: the Stone tab after the trace, with the chip "RI 1.63 and up".
fn stone_ri_traced_at(sc: &Sc<'_, '_>, small: bool) -> Result<Shot, String> {
    sc.open_in_editor(FVS)?;
    if small {
        sc.small();
    }
    sc.show_panel(1);
    wait_traced(sc)?;
    let shot = sc.snap_aside()?;
    Ok(dock_rect(sc)?.crop(&shot))
}

sized_shots!(
    "The Stone tab with the traced RI chip.",
    stone_ri_traced,
    stone_ri_traced_640,
    stone_ri_traced_at
);

/// `design_settings_ri_range.png`: the Design Settings sheet with the RI range field on
/// "Pleochroma Estimate".
fn design_settings_ri_range_at(sc: &Sc<'_, '_>, small: bool) -> Result<Shot, String> {
    sc.open_in_editor(FVS)?;
    wait_traced(sc)?;
    if small {
        sc.small();
    }
    if !click_first(&sc.view(), "Edit Design Settings") {
        return Err("the Tiers tab has no Edit Design Settings button".to_owned());
    }
    pump(800);
    let ui = sc.ui();
    let field = ui.global::<RiFieldModel>();
    field.set_source_index(2);
    field.invoke_source_chosen(2);
    reach(
        "the Pleochroma estimate of the RI range",
        Duration::from_secs(RANGE_SECS),
        || field.get_preview().contains("(Pleochroma estimate; "),
    )?;
    pump(800);
    wait_component(sc, "DesignSheet")?;
    let row = |view: &WindowView| -> Option<ElementHandle> {
        find_inherits(view, "DesignSheet")?
            .query_descendants()
            .find_all()
            .into_iter()
            .find(|element| {
                element
                    .accessible_label()
                    .is_some_and(|label| label == "RI range")
            })
    };
    let ui = sc.ui();
    let sheet = Pane::largest_in(&ui, "MainWindow", "DesignSheet")?;
    let whole = row(&sheet.view()).is_some_and(|element| {
        let of = Rect::of(&element);
        sheet.visible(of).is_some_and(|part| part.h >= of.h - 1.0)
    });
    if !whole {
        sheet.bring_to_top("the RI range row", row)?;
    }
    // The sheet's scroll area fills its card. The largest element below the sheet may be the
    // scrolled content, which reaches past the card.
    let shot = sc.snap_aside()?;
    Ok(sheet.rect().crop(&shot))
}

sized_shots!(
    "The Design Settings sheet with the RI range field.",
    design_settings_ri_range,
    design_settings_ri_range_640,
    design_settings_ri_range_at
);

/// `ri_chart.png`: the RI chart of the open design.
fn ri_chart_at(sc: &Sc<'_, '_>, small: bool) -> Result<Shot, String> {
    sc.open_in_editor(FVS)?;
    if small {
        sc.small();
    }
    let ui = sc.ui();
    let chart = ui.global::<RiChartModel>();
    chart.invoke_open_chart();
    if !Sc::wait(30, || chart.get_open()) {
        return Err("the RI chart did not open".to_owned());
    }
    if !Sc::wait(RANGE_SECS, || chart.get_ready()) {
        return Err(format!(
            "the RI chart has no range after {RANGE_SECS} s: {}",
            chart.get_message()
        ));
    }
    wait_component(sc, "RiChartDialog")?;
    pump(800);
    card_shot(sc, "RiChartDialog")
}

sized_shots!(
    "The RI chart of the open design.",
    ri_chart,
    ri_chart_640,
    ri_chart_at
);

/// `material_reference_designs.png`: the material reference's detail page scrolled to
/// "Designs that work here". The design is opened in the editor first, so its traced range is in
/// the library.
fn material_reference_designs_at(sc: &Sc<'_, '_>, small: bool) -> Result<Shot, String> {
    sc.open_in_editor(FVS)?;
    wait_traced(sc)?;
    sc.show_panel(1);
    pump(600);
    let opener = sc
        .view()
        .elements()
        .into_iter()
        .find(|element| {
            element
                .accessible_label()
                .is_some_and(|label| label.to_lowercase().contains("material details"))
        })
        .ok_or("the Stone tab has no Material Details button")?;
    opener.invoke_accessible_default_action();
    if !Sc::wait(30, || {
        harness_support::material_reference_window().is_some()
    }) {
        return Err("the Material Reference window did not open".to_owned());
    }
    let window = harness_support::material_reference_window().ok_or("no reference window")?;
    size_window(&window, if small { (640, 480) } else { (1180, 780) });
    let model = window.global::<MaterialReferenceModel>();
    let position = model
        .get_rows()
        .iter()
        .position(|row| row.name.as_str() == "Diamond");
    if let Some(row) = position.and_then(|row| i32::try_from(row).ok()) {
        model.invoke_row_opened(row);
    }
    pump(1000);
    listed(
        "the designs that work in Diamond",
        model.get_design_rows().row_count(),
    )?;
    let pane = Pane::largest_in(&window, "MaterialReferenceWindow", "DetailPage")?;
    pane.bring_to_top("the card of the designs that work here", |view| {
        find_inherits(view, "DesignsCard")
    })?;
    pump(500);
    // The card can be higher than the window, so the picture is asked for its title.
    let view = pane.view();
    let title = heading("DESIGNS THAT WORK HERE")(&view).map(|element| Rect::of(&element));
    let (w, h) = view.size;
    let picture = Rect {
        x: 0.0,
        y: 0.0,
        w,
        h,
    };
    holds_row("the heading \"DESIGNS THAT WORK HERE\"", picture, title)?;
    sc.snap_window("MaterialReferenceWindow", &window)
}

sized_shots!(
    "The material reference's list of the designs that work in the material.",
    material_reference_designs,
    material_reference_designs_640,
    material_reference_designs_at
);

/// `ri_range_batch.png`: the Compute RI Ranges dialog at its confirm step. Its Compute button is
/// never pressed: it would trace every design of the library.
fn ri_range_batch_at(sc: &Sc<'_, '_>, small: bool) -> Result<Shot, String> {
    sc.select_design(STUDIO)?;
    if small {
        sc.small();
    }
    let ui = sc.ui();
    let batch = ui.global::<RiBatchModel>();
    batch.invoke_open_batch();
    if !Sc::wait(30, || batch.get_visible()) {
        return Err("the Compute RI Ranges dialog did not open".to_owned());
    }
    reach("the number of designs", Duration::from_secs(60), || {
        batch.get_design_count() >= 0
    })?;
    wait_component(sc, "RiRangeBatchDialog")?;
    pump(600);
    card_shot(sc, "RiRangeBatchDialog")
}

sized_shots!(
    "The Compute RI Ranges dialog.",
    ri_range_batch,
    ri_range_batch_640,
    ri_range_batch_at
);

/// Sets the Tilt Average Range choice (an index into its six options).
fn set_tilt_range(sc: &Sc<'_, '_>, index: i32) {
    sc.ui()
        .global::<PreferencesModel>()
        .invoke_tilt_range_changed(index);
    pump(800);
}

/// Runs `shoot` with the range at ±30°.
fn at_range_30(
    sc: &Sc<'_, '_>,
    shoot: impl FnOnce() -> Result<Shot, String>,
) -> Result<Shot, String> {
    set_tilt_range(sc, RANGE_30);
    shoot()
}

/// The measured layout uses one caption plus three rows, each 18 logical pixels high.
/// This guides scrolling until their actual rectangles are available.
const TILT_GROUP_HEIGHT: f32 = 72.0;

fn tilt_caption(element: &ElementHandle) -> Option<(String, Rect)> {
    let title = element.accessible_label()?;
    title.starts_with("Tilt average ").then(|| (title.to_string(), Rect::of(element)))
}

fn visible_tilt_caption(view: &WindowView) -> Option<Rect> {
    find_inherits(view, "CompareMetricsStrip")?
        .query_descendants()
        .find_all()
        .iter()
        .find_map(tilt_caption)
        .map(|(_, rect)| rect)
}

/// The caption and the three individually identified tilt rows of the mounted metrics strip.
struct TiltRows {
    caption: String,
    title: Rect,
    rows: [Rect; 3],
}

impl TiltRows {
    fn read(view: &WindowView) -> Result<Option<Self>, String> {
        let Some(strip) = find_inherits(view, "CompareMetricsStrip") else {
            return Ok(None);
        };
        let elements = strip.query_descendants().find_all();
        let Some(caption) = elements.iter().find_map(tilt_caption) else {
            return Ok(None);
        };

        let mut rows = Vec::new();
        for element in elements {
            if element.accessible_role() != Some(AccessibleRole::ListItem) {
                continue;
            }
            if let Some(label) = element.accessible_label()
                && let Some((name, _)) = label.split_once(": ")
                && matches!(name, "Tilt Brilliance" | "Tilt Windowing" | "Tilt Extinction")
            {
                rows.push((name.to_owned(), Rect::of(&element)));
            }
        }
        if rows.len() < 3 {
            return Ok(None);
        }
        rows.sort_by(|(_, a), (_, b)| a.y.total_cmp(&b.y));
        let [(brilliance, first), (windowing, second), (extinction, third)] = rows.as_slice() else {
            return Err(format!("expected three tilt metrics, found {rows:?}"));
        };
        if [caption.1, *first, *second, *third].iter().any(|rect| rect.h <= 0.0 || rect.w <= 0.0)
            || [brilliance.as_str(), windowing.as_str(), extinction.as_str()]
            != ["Tilt Brilliance", "Tilt Windowing", "Tilt Extinction"]
            || caption.1.bottom() > first.y + 1.0
            || first.bottom() > second.y + 1.0
            || second.bottom() > third.y + 1.0
        {
            return Err(format!("the tilt caption and rows are out of order: {caption:?}, {rows:?}"));
        }
        Ok(Some(Self {
            caption: caption.0,
            title: caption.1,
            rows: [*first, *second, *third],
        }))
    }

    fn bounds(&self) -> Rect {
        self.rows.iter().copied().fold(self.title, Rect::union)
    }

    fn check(&self, range: &str, areas: [Rect; 2]) -> Result<(), String> {
        tilt_rows_shown(range, Some((&self.caption, self.title)), &self.rows, areas)
            .map_err(|why| format!("{why}; clip areas {areas:?}, tilt group {:?}", self.bounds()))
    }
}

/// Scrolls the comparison to its tilt rows without changing either picture or its pose.
fn tilt_rows_into_view(sc: &Sc<'_, '_>, range: &str) -> Result<(), String> {
    let ui = sc.ui();
    let outer = Pane::by_id(&ui, "MainWindow", "OptimizerComparePane::comparison_scroll")?;
    let current = || harness_support::settled_compare_view(harness_support::CompareSurface::Pane);
    let before = current()?;
    let inner = outer.discover("the comparison figures pane", || {
        Pane::by_id(&ui, "MainWindow", "CompareMetricsStrip::narrow_scroll")
            .or_else(|_| Pane::by_id(&ui, "MainWindow", "CompareMetricsStrip::wide_scroll"))
            .ok()
    })?;
    let group = |view: &WindowView| TiltRows::read(view).map(|rows| rows.map(|rows| rows.bounds()));
    outer.discover_nested(&inner, TILT_GROUP_HEIGHT, visible_tilt_caption, group)?;
    outer.reveal_nested(&inner, |view| {
        group(view)?.ok_or_else(|| "scrolling clipped part of the tilt group".to_owned())
    })?;
    settle_comparison(sc)?;
    if current()? != before {
        return Err("scrolling the tilt figures changed the comparison pictures or pose".to_owned());
    }
    let model = ui.global::<CompareModel>();
    if !model.get_optimizer_inline_open() || model.get_mode_index() != 0
        || model.get_renderer_index() != 1
        || [model.get_before_image(), model.get_after_image()]
            .iter()
            .any(|image| {
                let size = image.size();
                size.width == 0 || size.height == 0
            })
    {
        return Err("the comparison does not hold both Side by Side Path-Traced pictures".to_owned());
    }
    let displayed = ui.global::<TiltWindows>().get_displayed();
    if displayed.as_str() != range {
        return Err(format!("the comparison is showing the {displayed:?} range, expected {range:?}"));
    }
    TiltRows::read(&sc.view())?
        .ok_or("the caption or a tilt row left the picture before capture")?
        .check(range, [outer.rect(), inner.rect()])
}

/// Compare with the Tilt Average measured, the pane scrolled to its tilt rows.
fn compare_with_tilt(sc: &Sc<'_, '_>, small: bool) -> Result<(), String> {
    open_compare(sc)?;
    press_pill(sc, "Side by Side")?;
    press_pill(sc, "Path-Traced")?;
    finish_tilt_average(sc)?;
    if small {
        // The comparison is drawn in the picture's place, and the small window shows the side
        // panel of an open design until the picture's pane is asked for.
        sc.small_on_picture();
    }
    pump(1000);
    let (width, height) = sc.view().size;
    if small && ((f64::from(width) - f64::from(SMALL_SIZE.0)).abs() >= 1.0
        || (f64::from(height) - f64::from(SMALL_SIZE.1)).abs() >= 1.0)
    {
        return Err(format!("the narrow comparison is {width} x {height}, expected 640 x 480"));
    }
    // The pictures of the pane's present size, traced beside the tilt average until now.
    settle_comparison(sc)?;
    // The tilt rows and their caption are the last of the table: at 640 x 480 they are below the
    // fold.
    tilt_rows_into_view(sc, TILT_TO_90)
}

/// `compare_tilt.png`: Compare after the Tilt Average, at the default ±90°.
fn compare_tilt_at(sc: &Sc<'_, '_>, small: bool) -> Result<Shot, String> {
    compare_with_tilt(sc, small)?;
    snap_compare(sc)
}

sized_shots!(
    "Compare after the Tilt Average, at the default range.",
    compare_tilt,
    compare_tilt_640,
    compare_tilt_at
);

/// `compare_tilt_range_30.png`: the same Compare with the preference at ±30°.
fn compare_tilt_range_30_at(sc: &Sc<'_, '_>, small: bool) -> Result<Shot, String> {
    compare_with_tilt(sc, small)?;
    at_range_30(sc, || {
        // The new range reuses the measured profiles and builds the table for the shorter span.
        settle_comparison(sc)?;
        tilt_rows_into_view(sc, TILT_TO_30)?;
        snap_compare(sc)
    })
}

sized_shots!(
    "Compare after the Tilt Average, with the range at 30 degrees.",
    compare_tilt_range_30,
    compare_tilt_range_30_640,
    compare_tilt_range_30_at
);

/// The Design place's Baseline figures with a fresh measurement of the requested tilt range.
fn baseline_with_tilt(sc: &Sc<'_, '_>, small: bool, range: &str) -> Result<(), String> {
    sc.open_in_editor(FVS)?;
    if small {
        // The figures card is on the picture; the folded panel leaves the picture the room.
        narrow_on_picture(sc, NARROW_SIZE);
    }
    let ui = sc.ui();
    if !Sc::wait(180, || baseline_scored(&ui, range)) {
        return Err(format!(
            "the Baseline did not settle for {range:?} within 180 s: {}",
            baseline_state(&ui)
        ));
    }
    let baseline = ui.global::<BaselineModel>();
    if baseline.get_card_has_tilt() {
        return Err(format!(
            "the fresh Baseline already has tilt results: {}",
            baseline_state(&ui)
        ));
    }
    baseline.invoke_measure_tilt();
    if !Sc::wait(TILT_SECS, || measured_baseline_labels(&ui, range).is_ok()) {
        return Err(format!(
            "the Baseline did not measure {range:?} within {TILT_SECS} s: {}",
            baseline_state(&ui)
        ));
    }
    Ok(())
}

/// The open Baseline figures card as a picture.
fn snap_baseline(sc: &Sc<'_, '_>, range: &str) -> Result<Shot, String> {
    let ui = sc.ui();
    let folded = BaselineReading::read(&ui, range, "before unfolding")?;
    unfold_card(sc)?;
    exit_baseline_pointer(&ui);
    sc.settle_picture()?;
    let reference = BaselineReading::read(&ui, range, "after unfolding and settling the picture")?;
    folded.check_unfolded(&reference)?;
    let prefix = "Tilt average";
    reveal_baseline_tilt(&ui, prefix, range, &reference.labels)?;
    reference.check(&ui, range, "after revealing the tilt rows")?;
    exit_baseline_pointer(&ui);
    sc.settle_picture()?;
    reference.check(&ui, range, "after the pointer exited the open card")?;
    let card = BaselineTiltCard::read(&ui)?;
    let group = card.group(prefix, range, &reference.labels)?;
    card_shown(
        range,
        Some((&group.caption.0, group.caption.1)),
        card.card,
        card.picture,
    )?;
    let shot = sc.snap_main()?;
    reference.check(&ui, range, "after capturing the Baseline")?;
    let after = BaselineTiltCard::read(&ui)?;
    let shown = after.group(prefix, range, &reference.labels)?;
    card_shown(
        range,
        Some((&shown.caption.0, shown.caption.1)),
        after.card,
        after.picture,
    )?;
    if card.card != after.card || card.picture != after.picture || group != shown {
        return Err("the Baseline tilt card or its rows moved during capture".to_owned());
    }
    Ok(card.card.crop(&shot))
}

fn exit_baseline_pointer(ui: &pleochroma_cut::MainWindow) {
    ui.window().dispatch_event(WindowEvent::PointerExited);
    pump(0);
}

/// `baseline_tilt.png`: the Baseline card after Measure Tilt, caption "Tilt average to ±90°".
fn baseline_tilt_at(sc: &Sc<'_, '_>, small: bool) -> Result<Shot, String> {
    baseline_with_tilt(sc, small, TILT_TO_90)?;
    snap_baseline(sc, TILT_TO_90)
}

sized_shots!(
    "The Baseline card after Measure Tilt, at the default range.",
    "The same state in a window 640 px wide.",
    baseline_tilt,
    baseline_tilt_640,
    baseline_tilt_at
);

/// `baseline_tilt_range_30.png`: the same card with the preference at ±30°.
fn baseline_tilt_range_30_at(sc: &Sc<'_, '_>, small: bool) -> Result<Shot, String> {
    at_range_30(sc, || {
        baseline_with_tilt(sc, small, TILT_TO_30)?;
        snap_baseline(sc, TILT_TO_30)
    })
}

sized_shots!(
    "The Baseline card after Measure Tilt, with the range at 30 degrees.",
    "The same state in a window 640 px wide.",
    baseline_tilt_range_30,
    baseline_tilt_range_30_640,
    baseline_tilt_range_30_at
);

/// `preferences_figures.png`: Preferences scrolled to its "Figures" section.
fn preferences_figures_at(sc: &Sc<'_, '_>, small: bool) -> Result<Shot, String> {
    sc.select_design(STUDIO)?;
    if small {
        sc.small();
    }
    let ui = sc.ui();
    let prefs = ui.global::<PreferencesModel>();
    prefs.set_path_cache_dir(NEUTRAL_RENDER_CACHE.into());
    prefs.set_dialog_open(true);
    wait_component(sc, "PreferencesDialog")?;
    let pane = Pane::largest_in(&ui, "MainWindow", "PreferencesDialog")?;
    let title = pane.bring_to_top("the Figures heading", heading("Figures"))?;
    pump(500);
    let card = card_rect(&sc.view(), "PreferencesDialog")?;
    holds_row("the heading \"Figures\"", card, Some(title))?;
    card_shot(sc, "PreferencesDialog")
}

sized_shots!(
    "Preferences at its Figures section.",
    preferences_figures,
    preferences_figures_640,
    preferences_figures_at
);
