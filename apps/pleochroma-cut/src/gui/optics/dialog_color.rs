//! The body color the material editor dialog is holding, beside [`super::physics_state`].
//!
//! The dialog's preset row is a three-value RGB triple; the path-aware L*C*h editor
//! (`pleochroma_editor::lch_color`) solves a seven-band color next to the nearest triple. This
//! module remembers the band rows of that solve until "Save" writes them to the vault row
//! (`CustomMaterialRow::absorption_bands_json`). The value is held by the window's
//! [`super::draft_session::DraftSession`], one per main window. It is filled from the selected
//! material when the dialog's pre-fill is pushed, replaced by an editor "Apply color" and by a
//! preset swatch; Custom (keep) puts the kept color back, see `DraftSession::choose_keep`.
//! Physics state is never touched.

use pleochroma_cut_core::{MaterialSelection, material::RayBandRows};
use pleochroma_editor::material_editor::KeptFrom;

/// The color behind the "Keep" swatch, and where it comes from.
#[derive(Debug, Clone, PartialEq)]
pub struct KeptColor {
    /// The whole color: triple and rows.
    pub color: DialogColor,
    /// Where it comes from.
    pub from: KeptFrom,
}

/// The color of the dialog's material.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DialogColor {
    /// The seven-band rows `[centre_nm, width_nm, amplitude_per_mm]`, `None` for none.
    pub bands: Option<Vec<[f32; 3]>>,
    /// The three-value triple of the preset row or the solve, `None` for a new material. With
    /// [`Self::rays`] it is the nearest triple to the face-up color, which an older build shows.
    pub triple: Option<[f32; 3]>,
    /// The per-direction rows of a material whose color depends on the direction (one row set per
    /// ray, see [`RayBandRows`]), `None` for the single color of [`Self::bands`]. Only one of the
    /// two is ever held.
    pub rays: Option<RayBandRows>,
}

impl DialogColor {
    /// A preset swatch was chosen: the bands and per-direction rows go and the triple becomes
    /// the preset's.
    pub fn preset_chosen(&mut self, triple: [f32; 3]) {
        self.bands = None;
        self.rays = None;
        self.triple = Some(triple);
    }
}

/// The held color as a selection, which is what `lch_color::lch_from_material` seeds the
/// editor's sliders from.
#[must_use]
pub fn as_selection(color: &DialogColor) -> MaterialSelection {
    MaterialSelection::none().with_body_color_bands(color.triple, color.bands.clone(), None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_preset_pick_drops_the_bands_and_sets_the_triple() {
        let mut held = DialogColor {
            bands: Some(vec![[460.0, 45.0, 0.25]]),
            triple: Some([0.1, 0.2, 0.3]),
            ..DialogColor::default()
        };
        held.preset_chosen([0.4, 0.5, 0.6]);
        assert_eq!(held.bands, None);
        assert_eq!(held.triple, Some([0.4, 0.5, 0.6]));
    }

    fn two_directions() -> RayBandRows {
        RayBandRows {
            o: vec![[460.0, 2500.0, 0.25]],
            e: vec![[540.0, 2500.0, 0.1]],
            beta: None,
        }
    }

    #[test]
    fn a_preset_pick_drops_the_per_direction_rows() {
        let mut slot = DialogColor {
            triple: Some([0.1, 0.2, 0.3]),
            rays: Some(two_directions()),
            ..DialogColor::default()
        };
        slot.preset_chosen([0.4, 0.5, 0.6]);
        assert_eq!(slot.rays, None);
        assert_eq!(slot.triple, Some([0.4, 0.5, 0.6]));
    }

    #[test]
    fn the_selection_carries_triple_and_bands() {
        let color = DialogColor {
            bands: Some(vec![[460.0, 45.0, 0.25]]),
            triple: Some([0.1, 0.2, 0.3]),
            ..DialogColor::default()
        };
        let selection = as_selection(&color);
        assert_eq!(selection.body_color_override, Some([0.1, 0.2, 0.3]));
        assert_eq!(
            selection.body_color_bands_override,
            Some(vec![[460.0, 45.0, 0.25]])
        );
        assert_eq!(
            as_selection(&DialogColor::default()),
            MaterialSelection::none()
        );
    }
}
