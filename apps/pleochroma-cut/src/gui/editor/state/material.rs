//! Material/RI and gear-tooth view-model helpers. The logic lives in
//! `pleochroma_editor::material` (shared with the web app); this file keeps the
//! desktop's cache accessor on [`EditorState`] and the thin adapter from the plain
//! gear-remap preview rows to the Slint `GearRemapRow`.

use super::core::EditorState;
use crate::GearRemapRow;
use pleochroma::optics::materials::GemMaterial;
use pleochroma_cut_core::{Design, RemapRounding};

impl EditorState {
    /// Whether the cutter picked "Custom RI..." for the design as it is now and has not typed the
    /// index yet.
    pub(in crate::gui::editor) fn custom_ri_pending(&self) -> bool {
        self.custom_ri_question
            .is_open_for(&self.current_design_id())
    }

    /// [`pleochroma_editor::material::design_material_options`], rebuilt only when
    /// `custom`'s own name list has changed since the last call -- see
    /// [`pleochroma_editor::material::MaterialComboCache`].
    /// `view::inspector::refresh_design_settings` calls this on every refresh; only a
    /// save, delete or rename in the material editor (which changes `custom`'s names)
    /// pays for a rebuild.
    pub(in crate::gui::editor) fn material_combo_options(
        &self,
        custom: &[GemMaterial],
    ) -> Vec<String> {
        self.material_combo_cache.borrow_mut().options(custom)
    }
}

/// [`pleochroma_editor::material::gear_remap_preview`], mapped to the gear-remap
/// confirmation panel's Slint rows; `Err` is the remap's refusal sentence.
pub(in crate::gui::editor) fn gear_remap_preview(
    design: &Design,
    from_gear: i32,
    to_gear: i32,
    rounding: RemapRounding,
) -> Result<Vec<GearRemapRow>, String> {
    Ok(
        pleochroma_editor::material::gear_remap_preview(design, from_gear, to_gear, rounding)?
            .into_iter()
            .map(|row| GearRemapRow {
                name: row.name.into(),
                old_indices: row.old_indices.into(),
                new_indices: row.new_indices.into(),
                non_integral: row.non_integral,
            })
            .collect(),
    )
}
