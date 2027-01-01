//! Opening, closing and resuming the color editor of the host that asks for it.

use std::sync::PoisonError;

use slint::ComponentHandle as _;

use super::{HeldEditor, LchOpenPorts, label_rows, open_design_rows, show_single, sliders};
use crate::{
    BodyColorEditorModel, ColorEditorHost, MainWindow, ViewportModel,
    gui::editor::render_color::{
        AxisState, SharedAxes, TARGET_DIALOG, clear_axis_rows,
        dialog_rows::{dialog_single_seed, open_dialog_rows},
        has_axis_rows,
        hosts::{self, Closed},
        is_design_target, lock_axes, push_axes, push_sliders,
    },
};

/// Ends what still runs for the editor that was shown: its match, a finished save's claim on it,
/// a name on its way.
pub(super) fn withdraw_all(ui: &MainWindow, ports: &LchOpenPorts) {
    ports.matching.withdraw();
    let _ = ports.worker.cancel();
    ports.opening.withdraw();
    ports.naming.withdraw();
    let model = ui.global::<BodyColorEditorModel>();
    model.set_naming(false);
    model.set_busy(false);
    model.set_has_solution(false);
    *ports.last.lock().unwrap_or_else(PoisonError::into_inner) = None;
}

/// Shows the editor of `host`: seeds the sliders from its target's stored color and solves. An
/// editor shown elsewhere waits with what it held.
pub(super) fn open_editor(ui: &MainWindow, ports: &LchOpenPorts, host: ColorEditorHost) {
    let model = ui.global::<BodyColorEditorModel>();
    let held = HeldEditor {
        axes: lock_axes(&ports.axes).clone(),
        target: model.get_target(),
        sliders: sliders(&model),
    };
    // The borrow ends with this statement, before a model property is set.
    ports.hosts.borrow_mut().open(host, || held);
    withdraw_all(ui, ports);
    let target = hosts::target_of(
        host,
        ui.global::<ViewportModel>()
            .get_render_color_targets_design(),
    );
    model.set_target(target);
    model.set_open_host(host);
    let size = (ports.size_of)(target);
    if has_axis_rows(target) {
        open_design_rows(ui, ports, target, size);
        return;
    }
    // The other targets are not saved as a variant of a material.
    model.set_can_save_variant(false);
    // The material editor dialog's material has rows too while it is uniaxial or biaxial.
    let character_idx = model.get_dialog_character_idx();
    if target == TARGET_DIALOG && open_dialog_rows(ui, ports, character_idx, size) {
        return;
    }
    // One color and no rows. (The design and the view-only color have rows and open above.)
    let seeded = dialog_single_seed(&ports.drafts, character_idx, size);
    let lch = seeded.unwrap_or_else(|| sliders(&model));
    show_single(ui, ports, lch);
}

/// Closes the editor of `host`. The host that waited last comes back with what it held.
pub(super) fn close_editor(ui: &MainWindow, ports: &LchOpenPorts, host: ColorEditorHost) {
    // The borrow ends with this statement, before a model property is set.
    let closed = ports.hosts.borrow_mut().close(host);
    let Closed::Shown(next) = closed else {
        return;
    };
    withdraw_all(ui, ports);
    let model = ui.global::<BodyColorEditorModel>();
    if let Some((waiting, held)) = next {
        show_held(ui, &ports.axes, &held);
        model.set_open_host(waiting);
        // Finished rows are kept by the solve, so they are on offer again at once.
        if held.axes.lch.is_empty() {
            let [tone, chroma, hue] = held.sliders;
            (ports.start)(ui, [tone, chroma, hue]);
        } else {
            (ports.start_axes)(ui);
        }
    } else {
        *lock_axes(&ports.axes) = AxisState::closed();
        clear_axis_rows(&model);
        model.set_can_save_variant(false);
        model.set_open_host(ColorEditorHost::None);
    }
}

/// Writes what `held` holds into `axes` and the model. Starts no match.
pub(super) fn show_held(ui: &MainWindow, axes: &SharedAxes, held: &HeldEditor) {
    let model = ui.global::<BodyColorEditorModel>();
    *lock_axes(axes) = held.axes.clone();
    model.set_target(held.target);
    push_sliders(&model, held.sliders);
    if held.axes.lch.is_empty() {
        clear_axis_rows(&model);
    } else {
        label_rows(&model, held.axes.rank, &held.axes.lch);
        model.set_axis_active(i32::try_from(held.axes.active).unwrap_or(0));
        push_axes(&model, &held.axes);
    }
    model.set_can_save_variant(held.axes.host_known && is_design_target(held.target));
}
