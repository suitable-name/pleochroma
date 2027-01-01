//! The command palette.

use super::super::{
    cutting,
    operator::{Operator, Pause},
    table::Step,
};
use crate::{CommandPaletteModel, SolidPreviewModel};
use slint::{ComponentHandle, Model};

/// Opens the palette with Ctrl+K unless it is open.
fn open_palette(op: &mut dyn Operator) -> Result<(), String> {
    let ui = op.ui();
    let palette = ui.global::<CommandPaletteModel>();
    if palette.get_open() {
        return Ok(());
    }
    op.keys("Ctrl+K")?;
    let limit = op.timeout();
    if !op.wait(limit, &mut || palette.get_open()) {
        return Err("Ctrl+K did not open the command palette".into());
    }
    op.pause(Pause::Menu)
}

/// Ctrl+K, "diag", Enter on the highlighted Diagram View row, as the palette lesson asks.
///
/// # Errors
///
/// The row was not offered, or Enter did not close the palette on the Diagram view.
pub fn choose_diagram_view(op: &mut dyn Operator) -> Result<(), String> {
    open_palette(op)?;
    let ui = op.ui();
    let palette = ui.global::<CommandPaletteModel>();
    op.type_text(None, "diag")?;
    let limit = op.timeout();
    if !op.wait(limit, &mut || {
        palette.get_query() == "diag"
            && palette
                .get_rows()
                .row_data(0)
                .is_some_and(|row| row.title == "Diagram View")
    }) {
        return Err("after typing diag the highlighted palette row is not Diagram View".into());
    }
    op.pause(Pause::Menu)?;
    op.keys("Return")?;
    let solid = ui.global::<SolidPreviewModel>();
    if !op.wait(limit, &mut || {
        !palette.get_open() && cutting::is_diagram(&ui)
    }) {
        return Err(format!(
            "Enter on Diagram View left the palette open={} with view mode {}",
            palette.get_open(),
            solid.get_view_mode()
        ));
    }
    op.credit("CommandPaletteModel.activate");
    Ok(())
}

pub(super) fn diagram_view(op: &mut dyn Operator, _: Step<'_>) -> Result<(), String> {
    choose_diagram_view(op)
}
