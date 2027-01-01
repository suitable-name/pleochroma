//! The main material editor's optics form and its restored values.

use crate::{MainWindow, PhysicscolorModel};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};

use super::super::physics_state::{DraftOptics, DraftOpticsParts};

pub(super) fn read_draft_optics(ui: &MainWindow) -> Option<DraftOptics> {
    let model = ui.global::<PhysicscolorModel>();
    DraftOptics::new(
        model.get_draft_values().iter().collect(),
        model.get_draft_choices().iter().collect(),
        model
            .get_draft_coefficients()
            .iter()
            .map(|text| text.to_string())
            .collect(),
        [
            model.get_draft_dispersion_left_at().iter().collect(),
            model.get_draft_axes_left_at().iter().collect(),
        ],
    )
}

pub(super) fn push_restored_optics(ui: &MainWindow, optics: DraftOptics) {
    let model = ui.global::<PhysicscolorModel>();
    let DraftOpticsParts {
        values,
        choices,
        coefficients,
        left_at: [dispersion_left_at, axes_left_at],
    } = optics.into_parts();
    model.set_restored_values(ModelRc::new(VecModel::from(values)));
    model.set_restored_choices(ModelRc::new(VecModel::from(choices)));
    let coefficients: Vec<SharedString> = coefficients
        .into_iter()
        .map(SharedString::from)
        .collect();
    model.set_restored_coefficients(ModelRc::new(VecModel::from(coefficients)));
    model.set_restored_dispersion_left_at(ModelRc::new(VecModel::from(dispersion_left_at)));
    model.set_restored_axes_left_at(ModelRc::new(VecModel::from(axes_left_at)));
    model.set_restore_serial(model.get_restore_serial().wrapping_add(1));
}
