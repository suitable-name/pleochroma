//! What the browser's Angle Sweep dialog shows in Two Tiers mode, mapped onto `SweepModel`.
//!
//! The builders come from the shared editor crate (`pleochroma_editor::sweep::dialog2d` and
//! `pleochroma_editor::sweep::heatmap`); this file maps their plain views onto the Slint
//! structs, turns the heat map and its color scale into Slint images and copies everything
//! into the model.

use super::push::stale_text;
use crate::{AppWindow, SweepModel};
use pleochroma::cast::f64_to_f32;
use pleochroma_editor::sweep::{
    Checked2d, Fields, NOT_SHOWN, Pixels, TwoTierDialog, axis_label, center_of,
    dialog2d::{figures_of, readout, result_title, use_refusal},
    figure_label, heat_view,
};
use slint::{
    ComponentHandle, Image, ModelRc, Rgba8Pixel, SharedPixelBuffer, SharedString, VecModel,
};

fn model_of<T: Clone + 'static>(items: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(items))
}

/// A count as the model's `int`.
fn int_of(count: usize) -> i32 {
    i32::try_from(count).unwrap_or(i32::MAX)
}

/// The center of the cell `(column, row)` as fractions of the image, or the model's "not shown".
fn center_f32(cell: Option<(usize, usize)>, columns: usize, rows: usize) -> (f32, f32) {
    let (x, y) = center_of(cell, columns, rows);
    (f64_to_f32(x), f64_to_f32(y))
}

/// The editor's RGBA pixels as a Slint image; a picture whose size does not match its bytes
/// gives the empty image.
fn image_of(pixels: &Pixels) -> Image {
    let (Ok(width), Ok(height)) = (u32::try_from(pixels.width), u32::try_from(pixels.height))
    else {
        return Image::default();
    };
    let expected = pixels.width.saturating_mul(pixels.height).saturating_mul(4);
    if pixels.rgba.len() != expected {
        return Image::default();
    }
    Image::from_rgba8(SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(
        &pixels.rgba,
        width,
        height,
    ))
}

/// Shows what the Two Tiers form comes to: the summary line, or why it cannot run.
pub(super) fn push_check_2d(ui: &AppWindow, checked: &Checked2d) {
    let model = ui.global::<SweepModel>();
    match checked {
        Checked2d::Ready { summary, .. } => {
            model.set_cells_summary(summary.as_str().into());
            model.set_form_ok_2d(true);
        }
        Checked2d::Refused(message) => {
            model.set_cells_summary(message.as_str().into());
            model.set_form_ok_2d(false);
        }
    }
}

/// Puts the two tiers' ranges into the six number fields.
pub(super) fn push_fields_2d(ui: &AppWindow, across: &Fields, down: &Fields) {
    let model = ui.global::<SweepModel>();
    model.set_from_text(across.from.as_str().into());
    model.set_to_text(across.to.as_str().into());
    model.set_step_text(across.step.as_str().into());
    model.set_from_b_text(down.from.as_str().into());
    model.set_to_b_text(down.to.as_str().into());
    model.set_step_b_text(down.step.as_str().into());
}

/// Copies everything the finished sweep shows into the model: the figure choice, the heat map
/// and its color scale, the axes, the title and the best pair; or clears them when there is
/// no sweep to show. `old` says that the cells describe an earlier design.
pub(super) fn push_results(ui: &AppWindow, state: &TwoTierDialog, old: bool) {
    let model = ui.global::<SweepModel>();
    model.set_stale_text_2d(stale_text(old));
    let Some(outcome) = &state.outcome else {
        model.set_has_results_2d(false);
        model.set_heat_figure_options(model_of(Vec::new()));
        model.set_heatmap_image(Image::default());
        model.set_legend_image(Image::default());
        model.set_heat_cols(0);
        model.set_heat_rows(0);
        let not_shown = f64_to_f32(NOT_SHOWN);
        model.set_heat_best_x(not_shown);
        model.set_heat_best_y(not_shown);
        push_marks(ui, state, old);
        return;
    };
    let metric = state.metric();
    let view = heat_view(outcome, metric, state.contour);
    let (columns, rows) = (outcome.plan.columns(), outcome.plan.rows());
    model.set_has_results_2d(true);
    model.set_result_title_2d(result_title(outcome).into());
    let options: Vec<SharedString> = figures_of(outcome)
        .into_iter()
        .map(|figure| SharedString::from(figure_label(figure)))
        .collect();
    model.set_heat_figure_options(model_of(options));
    model.set_heat_figure_index(int_of(state.figure_position()));
    model.set_contour(state.contour);
    model.set_heatmap_image(image_of(&view.heat));
    model.set_legend_image(image_of(&view.legend));
    let aspect = if view.heat.height == 0 {
        1.0
    } else {
        view.heat.width as f32 / view.heat.height as f32
    };
    model.set_heat_aspect(aspect);
    model.set_heat_cols(int_of(columns));
    model.set_heat_rows(int_of(rows));
    model.set_heat_cell_w(1.0 / columns.max(1) as f32);
    model.set_heat_cell_h(1.0 / rows.max(1) as f32);
    model.set_legend_low(view.legend_low.into());
    model.set_legend_high(view.legend_high.into());
    model.set_legend_note(view.legend_note.into());
    model.set_across_label(axis_label(&outcome.plan.tier_a_name, &outcome.plan.angles_a).into());
    model.set_down_label(axis_label(&outcome.plan.tier_b_name, &outcome.plan.angles_b).into());
    let (best_x, best_y) = center_f32(view.best, columns, rows);
    model.set_heat_best_x(best_x);
    model.set_heat_best_y(best_y);
    push_marks(ui, state, old);
}

/// Copies the marks that follow the pointer and the selection, the readout, and the state of
/// "Use These Angles" and "Refine Around This".
pub(super) fn push_marks(ui: &AppWindow, state: &TwoTierDialog, old: bool) {
    let model = ui.global::<SweepModel>();
    model.set_use_reason_2d(use_refusal(state).into());
    let not_shown = f64_to_f32(NOT_SHOWN);
    let Some(outcome) = &state.outcome else {
        model.set_heat_current_x(not_shown);
        model.set_heat_current_y(not_shown);
        model.set_heat_selected_x(not_shown);
        model.set_heat_selected_y(not_shown);
        model.set_heat_hover_x(not_shown);
        model.set_heat_hover_y(not_shown);
        model.set_selected_cell_text("".into());
        model.set_selected_pair_text("".into());
        model.set_readout_items(model_of(Vec::new()));
        model.set_readout_tones(model_of(Vec::new()));
        model.set_readout_notes("".into());
        model.set_cells_usable(false);
        model.set_cell_selected(false);
        return;
    };
    let (columns, rows) = (outcome.plan.columns(), outcome.plan.rows());
    let own = outcome.current_cell().map(|cell| (cell.col, cell.row));
    let (x, y) = center_f32(own, columns, rows);
    model.set_heat_current_x(x);
    model.set_heat_current_y(y);
    let (x, y) = center_f32(state.selected, columns, rows);
    model.set_heat_selected_x(x);
    model.set_heat_selected_y(y);
    let (x, y) = center_f32(state.hover, columns, rows);
    model.set_heat_hover_x(x);
    model.set_heat_hover_y(y);
    let (cell, hovering) = match (state.hover, state.selected) {
        (Some(hover), _) => (Some(hover), true),
        (None, selected) => (selected, false),
    };
    let chosen = readout(outcome, state.selected, false);
    model.set_selected_pair_text(chosen.head.into());
    let readout = readout(outcome, cell, hovering);
    model.set_selected_cell_text(readout.head.into());
    let (items, tones): (Vec<SharedString>, Vec<i32>) = readout
        .items
        .into_iter()
        .map(|(text, tone)| (SharedString::from(text), tone))
        .unzip();
    model.set_readout_items(model_of(items));
    model.set_readout_tones(model_of(tones));
    model.set_readout_notes(readout.notes.into());
    model.set_cells_usable(!old && state.pick().is_some());
    model.set_cell_selected(state.selected.is_some());
}
