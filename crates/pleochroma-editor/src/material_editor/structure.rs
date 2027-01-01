//! The Gem Material Editor's Play-of-Color section: a custom material's own structure.
//!
//! The section holds the Stone tab card's controls ([`StructureControls`], with their defaults,
//! ranges, pattern indices and Reseed from [`crate::structure_card`]) and the built-in structure
//! the material imitates. [`StructureForm::from_stored`] opens a stored row and
//! [`StructureForm::resolve`] is what a save stores.

use pleochroma::optics::inclusions::bragg::StructureKind;
use pleochroma_cut_core::{
    StructureEffects,
    material::{CustomStructure, custom_structure_from_json},
};

use crate::structure_card::{
    StructureControls, controls_for, default_controls_for, effects_from_controls,
};

/// The kind index of a material that imitates a precious opal.
pub const KIND_OPAL: i32 = 0;

/// The kind index of a material that imitates a labradorite.
pub const KIND_LABRADORITE: i32 = 1;

/// The kind index of a stored choice that names no kind: kept, never rendered.
pub const KIND_UNAPPLIED: i32 = 2;

/// The section as the dialog holds it.
#[derive(Debug, Clone, PartialEq)]
pub struct StructureForm {
    /// [`KIND_OPAL`], [`KIND_LABRADORITE`] or [`KIND_UNAPPLIED`].
    pub kind: i32,
    /// The card's controls; `on` is whether the material has a structure at all.
    pub controls: StructureControls,
}

impl StructureForm {
    /// The section with the defaults of `kind` filled in, switched on when `enabled`. A kind
    /// other than labradorite starts from the opal's.
    #[must_use]
    pub fn with_defaults(kind: i32, enabled: bool) -> Self {
        let (kind, material) = if kind == KIND_LABRADORITE {
            (KIND_LABRADORITE, "Labradorite")
        } else {
            (KIND_OPAL, "Precious Opal (White)")
        };
        let mut controls = default_controls_for(material).unwrap_or_default();
        controls.on = enabled;
        Self { kind, controls }
    }

    /// The section as a stored row opens it: off, with the opal defaults, for a row with no
    /// (or unreadable) structure.
    #[must_use]
    pub fn from_stored(text: Option<&str>) -> Self {
        let Some(stored) = text.and_then(custom_structure_from_json) else {
            return Self::with_defaults(KIND_OPAL, false);
        };
        let kind = match stored.kind {
            Some(StructureKind::Opal) => KIND_OPAL,
            Some(StructureKind::Labradorite) => KIND_LABRADORITE,
            None => KIND_UNAPPLIED,
        };
        Self {
            kind,
            controls: controls_for(Some(&StructureEffects::from_spec(&stored.spec))),
        }
    }

    /// The structure to store, or `None` when the section is off. The values are kept inside
    /// the ranges the tracer works over, as a design's choice is.
    ///
    /// # Errors
    ///
    /// The sentence for the user when the colors cannot make a structure.
    pub fn resolve(&self) -> Result<Option<CustomStructure>, String> {
        let controls = &self.controls;
        if !controls.on {
            return Ok(None);
        }
        let finite = [
            controls.size,
            controls.low_nm,
            controls.high_nm,
            controls.purity,
            controls.coverage,
        ]
        .iter()
        .all(|v| v.is_finite());
        if !finite || controls.low_nm <= 0.0 || controls.high_nm < controls.low_nm {
            return Err(
                "The Play-of-Color section needs its longest color to be at least its shortest."
                    .to_owned(),
            );
        }
        let kind = match self.kind {
            KIND_OPAL => Some(StructureKind::Opal),
            KIND_LABRADORITE => Some(StructureKind::Labradorite),
            _ => None,
        };
        Ok(
            effects_from_controls(controls, None).map(|effects| CustomStructure {
                kind,
                spec: effects.to_spec(),
            }),
        )
    }
}
