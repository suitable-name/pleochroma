//! The browser's material picks.
//!
//! The "Set material" button on an inferred-material guess applies the material to the open
//! design through [`pick_edit_for`], the shared material-pick rule
//! (`pleochroma_editor::material_pick::material_pick_edit`): the material and, when the pick
//! changes the material to one whose look is a design effect (precious opal's play-of-color,
//! labradorite's schiller, moonstone's adularescence, white opal's milky body), that effect
//! switched on -- or the left material's untouched look switched off -- in the same undo step.
//! A pick in the Material list goes through
//! `pleochroma_editor::material_pick::combo_pick_edit`, the desktop's too.

use pleochroma_cut_core::{Design, Edit, MaterialSelection};
use pleochroma_editor::material_pick::material_pick_edit;

/// The undoable edit a browser pick of `selection` on `design` makes.
///
/// It sets the material and, when the pick changes the stone's look, the render effects in
/// the same undo step ([`pleochroma_editor::material_pick::material_pick_edit`]); otherwise
/// it is the plain `Edit::SetMaterial`.
#[must_use]
pub fn pick_edit_for(design: &Design, selection: MaterialSelection) -> Edit {
    material_pick_edit(design, selection)
}

#[cfg(test)]
mod tests;
