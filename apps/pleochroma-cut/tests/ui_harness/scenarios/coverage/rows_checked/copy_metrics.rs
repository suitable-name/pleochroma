//! The direct metrics copy from a real library view over an unsaved editor design.

use super::super::setups::wait_editor_design;
use crate::{
    scenarios::dialogs::nudge_first_tier,
    support::{WindowView, reach},
};
use pleochroma_cut::{
    EditorModel, LibraryModel, MainWindow, SolidPreviewModel, ViewportModel,
    harness_effects::judges::{
        captures::Captures,
        cards::{CopyMetricsValues, fold_problem, metrics_unready},
    },
    harness_support::{
        self,
        captures::{CaptureKind, CaptureScope, Receipts},
    },
};
use slint::{ComponentHandle, Model};
use std::time::Duration;
use uiprobe::AccessibleRole;

/// One real library selection and its optical evaluation may run on separate workers.
const FIGURES_WAIT: Duration = Duration::from_secs(60);
const PATH_TRACED: i32 = 1;
const LIBRARY_OWNER: i32 = 2;
const HELD_FOR_UNSAVED_EDITS: i32 = 1;

fn select_view_over_unsaved_design(ui: &MainWindow) -> Result<(i32, String), String> {
    if !nudge_first_tier(ui) {
        return Err("could not edit the fresh editor design before viewing another stone".into());
    }
    wait_editor_design(ui)?;
    let editor = ui.global::<EditorModel>();
    if !editor.get_is_dirty() {
        return Err("the edit did not leave the editor design unsaved".into());
    }
    let unsaved =
        harness_support::editor_design_dump().ok_or("the editor has no design to keep")?;
    let library = ui.global::<LibraryModel>();
    let selected = library.get_selected_entry_id();
    let entry = library
        .get_diagram_list()
        .iter()
        .find(|row| row.id >= 0 && row.id != selected)
        .ok_or("the library has no second design to view")?
        .id;
    if ui.get_active_tab() != 0 {
        ui.set_active_tab(0);
        ui.invoke_active_tab_changed();
    }
    let preview = ui.global::<SolidPreviewModel>();
    preview.set_view_mode(PATH_TRACED);
    preview.invoke_view_mode_changed(PATH_TRACED);
    library.invoke_select_diagram(entry);
    Ok((entry, unsaved))
}

fn current_measured_stone(ui: &MainWindow, entry: i32) -> Result<String, String> {
    let viewport = ui.global::<ViewportModel>();
    let library = ui.global::<LibraryModel>();
    if ui.get_active_tab() != 0
        || library.get_selected_entry_id() != entry
        || viewport.get_view_owner() != LIBRARY_OWNER
        || !viewport.get_view_only()
        || viewport.get_view_only_reason() != HELD_FOR_UNSAVED_EDITS
    {
        return Err(
            "the selected library row is not the visible view over the unsaved editor".into(),
        );
    }
    let (_, held) = harness_support::held_stone()
        .filter(|(row, _)| *row == Some(i64::from(entry)))
        .ok_or("the viewport does not hold the selected library stone")?;
    if let Some(why) = metrics_unready(
        &held,
        &viewport.get_figures_stone(),
        viewport.get_figures_measured(),
        viewport.get_figures_no_light(),
        &viewport.get_figures_failure(),
    ) {
        return Err(why.to_owned());
    }
    Ok(held)
}

fn live_card(ui: &MainWindow) -> Result<WindowView, String> {
    let view = WindowView::of("MainWindow", ui);
    let card = view
        .root
        .query_descendants()
        .match_inherits("LiveFigures")
        .find_first()
        .ok_or("the library's LiveFigures card is not visible")?;
    Ok(WindowView::subtree("LiveFigures", card, view.size))
}

fn open_card(ui: &MainWindow) -> Result<(), String> {
    let card = live_card(ui)?;
    let labels = card.labels();
    if fold_problem(&labels, false).is_none() {
        return Ok(());
    }
    fold_problem(&labels, true).map_or(Ok(()), Err)?;
    let show = card
        .root
        .query_descendants()
        .match_accessible_role(AccessibleRole::Button)
        .match_accessible_label("Show Figures")
        .find_first()
        .ok_or("the folded live card has no Show Figures button")?;
    if show.accessible_enabled() != Some(true) {
        return Err("the Show Figures button is disabled".to_owned());
    }
    show.invoke_accessible_default_action();
    reach(
        "the library figures card is open",
        Duration::from_secs(5),
        || live_card(ui).is_ok_and(|card| fold_problem(&card.labels(), false).is_none()),
    )
}

fn card_values(viewport: &ViewportModel<'_>) -> CopyMetricsValues {
    let contrast = viewport.get_contrast();
    CopyMetricsValues {
        brilliance: viewport.get_brilliance_pct(),
        fire: viewport
            .get_figures_fire_measured()
            .then(|| viewport.get_fire_index()),
        scintillation: viewport
            .get_figures_scintillation_measured()
            .then(|| viewport.get_scintillation_pct()),
        windowing: viewport.get_windowing_pct(),
        extinction: viewport.get_extinction_pct(),
        contrast: (contrast >= 0.0).then_some(contrast),
    }
}

fn capture_metrics(viewport: &ViewportModel<'_>) -> Result<Receipts, String> {
    // Capture only work from this invocation. Any later unconsumed receipt in this scope is
    // charged as a direct-invocation failure to this callback by the scenario's receipt check.
    let guard = CaptureScope::enter(
        "ViewportModel.copy_metrics",
        CaptureKind::Direct(Captures::Nothing),
    );
    let scope = guard.scope();
    viewport.invoke_copy_metrics();
    let mut observed = Receipts::default();
    reach(
        "the metrics copy worker finishes",
        Duration::from_secs(5),
        || {
            let receipts = scope.take();
            observed.copies.extend(receipts.copies);
            observed.opens.extend(receipts.opens);
            receipts.pending == 0
        },
    )?;
    Ok(observed)
}

pub(super) fn copy_current_metrics(ui: &MainWindow) -> Result<(), String> {
    let (entry, unsaved) = select_view_over_unsaved_design(ui)?;
    reach(
        "measured figures of the selected library stone",
        FIGURES_WAIT,
        || current_measured_stone(ui, entry).is_ok(),
    )
    .map_err(|why| match current_measured_stone(ui, entry) {
        Ok(_) => why,
        Err(detail) => format!("{why}: {detail}"),
    })?;
    open_card(ui)?;

    let stone = current_measured_stone(ui, entry)?;
    let viewport = ui.global::<ViewportModel>();
    let values = card_values(&viewport);
    if let Some(why) = values.displayed_problem(&live_card(ui)?.labels()) {
        return Err(why);
    }
    let scored = viewport.get_figures_scored_line();
    if scored.trim().is_empty() {
        return Err("the live figures have no scoring caption".into());
    }
    let receipt = capture_metrics(&viewport)?;
    if current_measured_stone(ui, entry)? != stone {
        return Err("the viewport changed stones while copying the figures".into());
    }
    let editor = ui.global::<EditorModel>();
    if !editor.get_is_dirty()
        || editor.get_unsaved_dialog_open()
        || harness_support::editor_design_dump().as_deref() != Some(unsaved.as_str())
    {
        return Err("viewing the library stone did not preserve the unsaved editor design".into());
    }
    values
        .receipt_problem(&scored, &receipt.copies, &receipt.opens)
        .map_or(Ok(()), Err)
}
