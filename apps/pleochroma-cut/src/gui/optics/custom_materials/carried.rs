//! What the material editor starts from for a material the open design's file carries.

use super::{save::row_of, transaction::EditorSource, validation::validate_stored_material};
use pleochroma_cut_core::native::CustomMaterialSnapshot;
use pleochroma_editor::material_editor::{carried_material, carried_record};
use pleochroma_vault::model::material::CustomMaterialRow;

/// The row the dialog shows for a copy, what a save starts from, and why it cannot be saved (""
/// when it can).
pub(super) fn carried_start(
    name: &str,
    snapshot: &CustomMaterialSnapshot,
    stone_width_mm: f64,
) -> (CustomMaterialRow, EditorSource, String) {
    match carried_material(name, snapshot, stone_width_mm) {
        Ok(carried) => {
            let row = row_of(carried.record.clone());
            match validate_stored_material(&row) {
                Ok(()) => (row, EditorSource::Carried(Box::new(carried)), String::new()),
                Err(sentence) => (row, EditorSource::Blank, sentence),
            }
        }
        Err(error) => (
            row_of(carried_record(name, snapshot)),
            EditorSource::Blank,
            error,
        ),
    }
}
