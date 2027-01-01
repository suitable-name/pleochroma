//! The push of the shared Baseline view (`pleochroma_editor::baseline_view`) into
//! `BaselineModel`. What the strip says, its cells and its figures card are decided in the
//! editor crate.

use crate::{
    BaselineModel, MainWindow, PleoFigure,
    gui::light_rows::{changed_light, changed_notes},
};
use pleochroma_editor::{
    baseline_view::{
        CellView, View,
        present::{CardRow, card_of},
    },
    rating::FigureReadout,
};
use slint::{ComponentHandle, ModelRc, VecModel};

/// Puts `view` into `BaselineModel`.
pub(super) fn push(ui: &MainWindow, view: &View) {
    let model = ui.global::<BaselineModel>();
    model.set_has_baseline(view.has_baseline);
    model.set_label(view.label.as_str().into());
    set_card(&model, &view.cells, &view.readout.copy_light_line);
    model.set_stale(view.status.stale);
    model.set_measuring_tilt(view.status.measuring_tilt);
    model.set_note(view.note.as_str().into());
    model.set_note_names_baseline(view.note_names_baseline);
    set_readout(&model, &view.readout);
}

/// Puts what the figures card says beside its rows into `model`.
fn set_readout(model: &BaselineModel<'_>, readout: &FigureReadout) {
    model.set_card_extinction_note(readout.extinction_note.as_str().into());
    if let Some(light) = changed_light(&model.get_card_light(), &readout.light) {
        model.set_card_light(light);
    }
    if let Some(notes) = changed_notes(&model.get_card_comparison(), &readout.comparison) {
        model.set_card_comparison(notes);
    }
}

/// Puts the figures card built from `cells` into `model`; `light_line` is the last line of the
/// card's copied text, empty where the figures carry no light.
fn set_card(model: &BaselineModel<'_>, cells: &[CellView], light_line: &str) {
    let card = card_of(cells, light_line);
    model.set_card_subtitle(card.subtitle.as_str().into());
    model.set_card_open(kit_rows(&card.open));
    model.set_card_folded(kit_rows(&card.folded));
    model.set_card_divider_a(card.divider_a);
    model.set_card_divider_b(card.divider_b);
    model.set_card_has_tilt(card.has_tilt);
    model.set_card_compared(card.compared);
    model.set_card_copy(card.copy_text.as_str().into());
}

/// The rows of the figures card as the kit's figure struct. `ink` only colors the bars, which
/// the Edit card never shows, so it stays at its default.
fn kit_rows(rows: &[CardRow]) -> ModelRc<PleoFigure> {
    let rows: Vec<PleoFigure> = rows
        .iter()
        .map(|row| PleoFigure {
            name: row.name.as_str().into(),
            value: row.value.as_str().into(),
            delta: row.delta.as_str().into(),
            trend: row.trend,
            flag: row.flag,
            ..PleoFigure::default()
        })
        .collect();
    ModelRc::new(VecModel::from(rows))
}

/// Builds the card from the cells a harness scenario sets, with the production [`set_card`].
/// Not part of the app.
#[cfg(feature = "ui-harness")]
pub(in crate::gui::editor) fn show_harness_cells(ui: &MainWindow, cells: &[CellView]) {
    set_card(&ui.global::<BaselineModel>(), cells, "");
}

#[cfg(test)]
mod tests {
    use super::{BaselineModel, CellView, MainWindow, set_card};
    use pleochroma_cut_ui_units::on_ui_thread;
    use pleochroma_editor::live_deltas::DeltaFigure;
    use slint::{ComponentHandle, Model};

    fn cell(figure: DeltaFigure, value: &str, delta: &str, tone: i32, flag: bool) -> CellView {
        CellView {
            figure,
            short_label: figure.short_label().to_owned(),
            text: String::new(),
            tone,
            tooltip: String::new(),
            name: figure.label().to_owned(),
            value: value.to_owned(),
            delta: delta.to_owned(),
            flag,
        }
    }

    #[test]
    fn the_figures_card_is_built_from_the_cells() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window builds");
            let model = ui.global::<BaselineModel>();
            let cells = [
                cell(DeltaFigure::Brilliance, "77.1 %", "+1.8", 1, false),
                cell(DeltaFigure::Extinction, "20.0 %", "+3.0", 2, true),
                cell(DeltaFigure::TiltBrilliance, "70.0 %", "", 0, false),
            ];
            set_card(&model, &cells, "Light: 100 %");
            let open: Vec<_> = model.get_card_open().iter().collect();
            assert_eq!(open.len(), 3);
            for ((row, cell), trend) in open.iter().zip(&cells).zip([1, -1, 0]) {
                assert_eq!(row.name.as_str(), cell.name);
                assert_eq!(row.value.as_str(), cell.value);
                assert_eq!(row.delta.as_str(), cell.delta);
                assert_eq!(row.flag, cell.flag);
                assert_eq!(row.trend, trend);
            }
            let folded: Vec<_> = model
                .get_card_folded()
                .iter()
                .map(|row| row.name.to_string())
                .collect();
            assert_eq!(folded, ["Bril", "Ext"]);
            assert_eq!(model.get_card_divider_a(), 1);
            assert_eq!(model.get_card_divider_b(), 1);
            assert!(model.get_card_has_tilt());
            assert!(model.get_card_compared());
            let copy = model.get_card_copy();
            assert!(copy.contains("Brilliance 77.1 %"), "{copy}");
            assert!(copy.ends_with("Light: 100 %"), "{copy}");

            set_card(&model, &[], "");
            for rows in [model.get_card_open(), model.get_card_folded()] {
                assert_eq!(rows.row_count(), 5);
                assert!(rows.iter().all(|row| row.value.is_empty()));
            }
            assert_eq!(model.get_card_divider_a(), -1);
            assert_eq!(model.get_card_divider_b(), -1);
            assert_eq!(model.get_card_copy().as_str(), "");
            assert!(!model.get_card_compared());
            assert!(!model.get_card_has_tilt());
        });
    }
}
