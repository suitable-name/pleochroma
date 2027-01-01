//! The picture toolbar's quick color change, as the render pipeline sees it.
//!
//! A cutter can recolor the rendered stone from the toolbar without making a custom
//! material. When the view shows the editor's open design with the render material linked
//! to it, the pick is the design's own color override and already travels in
//! `RenderContext::material_override` (see
//! `gui::editor::view::inspector::sync_viewport_material_link`).
//! In every other case (a library design, or the render material unlinked) the pick is
//! only a view setting: [`RenderContext::view_body_color`]. It is never written to a design.
//!
//! The view color is a color variant of the viewed material (a picked variant or a per-axis
//! Custom Color, [`ViewVariant`]) or a legacy color: the triple and seven-band rows. A variant
//! is applied with `GemMaterial::with_color_variant_tensor`, so a pleochroic stone keeps its
//! pleochroism. A legacy color is a single color and flattens it.
//!
//! [`RenderContext::tinted_material_override`] is the ONE hook that turns the view setting
//! into the material every consumer renders: the render loop's frame snapshot, the export
//! and tilt-video scene snapshot (which the remote workers are sent), and the tilt
//! analysis. The decisions are plain functions ([`color_target`], [`effective_view_color`])
//! so they are tested without a window.

use super::{PlanesOwner, RenderContext};
use pleochroma::render_setup::find_material;
use pleochroma::optics::{
    absorption::AbsorptionBand,
    materials::{
        GemMaterial,
        variants::{ColorVariant, VariantProvenance},
    },
};
use pleochroma_cut_core::{
    MaterialSelection,
    material::{CUSTOM_VARIANT_KEY, VariantChoice},
};

/// Who a color pick in the picture toolbar changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColorTarget {
    /// The open design's own color override: an undoable edit, like the Stone tab's
    /// color box.
    Design,
    /// Only the color the view renders; the design and the catalogue are not touched.
    View,
}

/// Where a color pick goes: into the design only while the view shows the editor's
/// open design (`owner`) with the render material linked to it (`linked`).
#[must_use]
pub const fn color_target(linked: bool, owner: PlanesOwner) -> ColorTarget {
    if linked && matches!(owner, PlanesOwner::Editor { .. }) {
        ColorTarget::Design
    } else {
        ColorTarget::View
    }
}

/// A color variant as the view holds it: the snapshot of the tensor (a picked variant, or a
/// Custom Color authored per axis) and the name of the material it was made for.
///
/// The snapshot is what renders, so the view colors the stone the same without the variant
/// library, after a restart and on a remote worker.
#[derive(Debug, Clone, PartialEq)]
pub struct ViewVariant {
    /// The material the variant belongs to (the host's name when it was picked). A Custom
    /// Color ([`CUSTOM_VARIANT_KEY`]) belongs to no material: it fits any host of its rank.
    pub material: String,
    /// The snapshot: key, label, per-axis tensor, unit and reference path.
    pub choice: VariantChoice,
}

impl ViewVariant {
    /// The variant `choice` of `material`.
    #[must_use]
    pub fn new(material: impl Into<String>, choice: VariantChoice) -> Self {
        Self {
            material: material.into(),
            choice,
        }
    }

    /// Whether this variant can color `host`: it is a Custom Color or was made for the same
    /// material (ASCII case ignored), and `ColorVariant::validate_for` accepts its tensor for
    /// the host (a pleochroic host never receives an isotropic color, an isotropic one never a
    /// pleochroic color). A variant that does not fit is dormant: the host keeps its own color.
    #[must_use]
    pub fn fits(&self, host: &GemMaterial) -> bool {
        let belongs =
            self.choice.key == CUSTOM_VARIANT_KEY || self.material.eq_ignore_ascii_case(&host.name);
        belongs
            && ColorVariant {
                key: self.choice.key.clone(),
                label: self.choice.label.clone(),
                material: self.material.clone(),
                absorption: self.choice.absorption.clone(),
                unit: self.choice.unit,
                reference_path_mm: self.choice.reference_path_mm,
                provenance: VariantProvenance::User,
            }
            .validate_for(host)
            .is_ok()
    }

    /// Whether both variants render the same, as the scene identity compares them. Numbers are
    /// compared as bit patterns (a floating point `NaN` equals itself): the unit, the reference
    /// path, every band of every ray, the material and whether it is a Custom Color (both decide
    /// [`Self::fits`]). The label and key text do not count. Nothing is allocated.
    #[must_use]
    pub fn renders_like(&self, other: &Self) -> bool {
        let (mine, theirs) = (&self.choice, &other.choice);
        let (tensor, other_tensor) = (&mine.absorption, &theirs.absorption);
        mine.unit == theirs.unit
            && mine.reference_path_mm.to_bits() == theirs.reference_path_mm.to_bits()
            && tensor.pleochroic() == other_tensor.pleochroic()
            && (mine.key == CUSTOM_VARIANT_KEY) == (theirs.key == CUSTOM_VARIANT_KEY)
            && self.material == other.material
            && bands_alike(&tensor.o_ray, &other_tensor.o_ray)
            && bands_alike(&tensor.e_ray, &other_tensor.e_ray)
            && match (&tensor.beta_ray, &other_tensor.beta_ray) {
                (None, None) => true,
                (Some(mine), Some(theirs)) => bands_alike(mine, theirs),
                _ => false,
            }
    }
}

/// Whether two band sets have the same bands, bit for bit.
fn bands_alike(mine: &[AbsorptionBand], theirs: &[AbsorptionBand]) -> bool {
    mine.len() == theirs.len()
        && mine.iter().zip(theirs).all(|(a, b)| {
            a.center_nm.to_bits() == b.center_nm.to_bits()
                && a.width_nm.to_bits() == b.width_nm.to_bits()
                && a.peak.to_bits() == b.peak.to_bits()
                && a.shape == b.shape
        })
}

/// The picture toolbar's view-only color.
///
/// A color variant ([`Self::variant`]: a picked variant or a per-axis Custom Color) keeps every
/// direction of a pleochroic stone and wins over the legacy fields. The legacy triple is a single
/// color. The seven-band rows, from the L*C*h editor, win over the triple.
#[derive(Debug, Clone, PartialEq)]
pub struct ViewColor {
    /// The absorption triple `GemMaterial::with_body_color` takes. `[0.0; 3]` and unused while
    /// [`Self::variant`] is set.
    pub triple: [f32; 3],
    /// The L*C*h editor's band rows `[centre_nm, width_nm, amplitude_per_mm]`; `None` for a
    /// color that is only the triple (a preset or the quick picker).
    pub bands: Option<Vec<[f32; 3]>>,
    /// The color variant, `None` for a legacy color.
    pub variant: Option<ViewVariant>,
}

impl ViewColor {
    /// A color that is only the legacy triple (no band rows, no variant).
    #[must_use]
    pub const fn triple_only(triple: [f32; 3]) -> Self {
        Self {
            triple,
            bands: None,
            variant: None,
        }
    }

    /// A color variant of `material` (see [`ViewVariant`]); the legacy fields stay empty.
    #[must_use]
    pub fn from_variant(material: impl Into<String>, choice: VariantChoice) -> Self {
        Self {
            triple: [0.0; 3],
            bands: None,
            variant: Some(ViewVariant::new(material, choice)),
        }
    }

    /// This color as the color fields of a design's [`MaterialSelection`] (a variant snapshot,
    /// else the triple with its band rows), so the shared color list of the editor
    /// (`pleochroma_editor::material`) can say which of its entries shows it.
    #[must_use]
    pub fn as_selection(&self) -> MaterialSelection {
        if let Some(variant) = &self.variant {
            return MaterialSelection::none().with_color_variant(Some(variant.choice.clone()));
        }
        self.band_rows().map_or_else(
            || MaterialSelection::none().with_body_color(Some(self.triple)),
            |rows| {
                MaterialSelection::none().with_body_color_bands(
                    Some(self.triple),
                    Some(rows.to_vec()),
                    None,
                )
            },
        )
    }

    /// The band rows when there are any to render (`None` and an empty list both mean the
    /// triple alone).
    #[must_use]
    pub fn band_rows(&self) -> Option<&[[f32; 3]]> {
        self.bands.as_deref().filter(|rows| !rows.is_empty())
    }

    /// Whether both colors render the same, as the scene identity compares them: the triple,
    /// the band rows ([`Self::band_rows`]) and the variants ([`ViewVariant::renders_like`]),
    /// numbers as bit patterns. Nothing is allocated.
    #[must_use]
    pub fn renders_like(&self, other: &Self) -> bool {
        let rows_alike = match (self.band_rows(), other.band_rows()) {
            (None, None) => true,
            (Some(mine), Some(theirs)) => {
                mine.len() == theirs.len()
                    && mine
                        .iter()
                        .zip(theirs)
                        .all(|(a, b)| a.map(f32::to_bits) == b.map(f32::to_bits))
            }
            _ => false,
        };
        self.triple.map(f32::to_bits) == other.triple.map(f32::to_bits)
            && rows_alike
            && match (&self.variant, &other.variant) {
                (None, None) => true,
                (Some(mine), Some(theirs)) => mine.renders_like(theirs),
                _ => false,
            }
    }
}

/// The view color that is in force: `view` only when picks go to the view ([`ColorTarget::View`])
/// and the traced material does not define its own color (`physics`).
///
/// A design's own override is never a view color, and a material with a physics recipe is never
/// recolored.
#[must_use]
pub fn effective_view_color<T>(view: Option<T>, target: ColorTarget, physics: bool) -> Option<T> {
    match (target, physics) {
        (ColorTarget::View, false) => view,
        _ => None,
    }
}

impl RenderContext {
    /// Who a color pick changes right now: see [`color_target`].
    #[must_use]
    pub const fn color_target(&self) -> ColorTarget {
        color_target(self.follows.material_linked, self.planes_owner)
    }

    /// The view-only body color that applies to the stone being rendered, if any: see
    /// [`effective_view_color`]. Part of the scene identity, so a change restarts the
    /// accumulation (local and remote).
    #[must_use]
    pub fn effective_view_body_color(&self) -> Option<&ViewColor> {
        // Asked every frame: nothing else is computed while the setting is off or dormant.
        let view = self.view_body_color.as_ref()?;
        if self.color_target() != ColorTarget::View || self.current_view_color_pattern().is_some() {
            return None;
        }
        effective_view_color(
            Some(view),
            self.color_target(),
            self.physics_color() || self.zoned_material(),
        )
    }

    /// Whether the material being traced (the override when set, else the by-name lookup) has
    /// color zones. Its color is its zones, so no view color applies to it (like a physics
    /// recipe, see [`effective_view_color`]).
    #[must_use]
    pub fn zoned_material(&self) -> bool {
        if let Some(pattern) = self.current_view_color_pattern() {
            return !pattern.zones.is_empty();
        }
        self.base_material().is_some_and(|material| material.zoning.is_some())
    }

    /// The face-up colors of the zones of the material being traced (the base zone first, each a
    /// two-color zone's unpolarised blend), as sRGB in `[0, 1]`; empty for a material without
    /// zones. The Material chip draws them as a strip.
    #[must_use]
    pub fn zone_swatch_colors(&self) -> Vec<[f32; 3]> {
        self.patterned_view_material()
            .or_else(|| self.base_material().cloned())
            .map_or_else(Vec::new, |material| {
                // The colors a viewer sees through the table: the stone's own Crystal Axis and
                // Second Axis decide which of a two-color zone's colors that is.
                let material = pleochroma_editor::stone_orientation::with_orientation(
                    material,
                    self.c_axis_override
                        .map(|gamma| (gamma, self.alpha_axis_override)),
                );
                pleochroma::optics::materials::zone_swatches_face_up(&material, self.stone_width_mm)
            })
    }

    /// [`Self::material_override`] with the view color applied: the material every
    /// render of this context uses in place of the raw override.
    ///
    /// With no view color in force this is exactly `material_override.clone()`. With one,
    /// the material that would have been rendered (the override, or the by-name lookup) is
    /// recolored the way a design's own color override recolors it
    /// (`GemMaterial::with_body_color`): same species, optics and name, isotropic absorption
    /// of the chosen color. A color that carries the L*C*h editor's band rows takes them
    /// instead (`GemMaterial::with_body_color_bands`, per millimetre like a design's own
    /// bands; the render setup then sizes the material from the stone width). A name that
    /// resolves to nothing stays unresolved (`None` with no override).
    /// A scoped preview pattern takes precedence over the view-only body color.
    #[must_use]
    pub fn tinted_material_override(&self) -> Option<GemMaterial> {
        if let Some(material) = self.patterned_view_material() {
            return Some(material);
        }
        let Some(color) = self.effective_view_body_color() else {
            return self.material_override.clone();
        };
        self.base_material().cloned().map(|material| recolored(material, color))
    }

    /// The material whose colors the toolbar offers: the traced material (the override's name,
    /// else `material_name`) WITHOUT any color applied, so its rank, its own tensor and its
    /// variants are the host's. `None` when the name resolves to nothing.
    #[must_use]
    pub fn color_host(&self) -> Option<GemMaterial> {
        let name = self
            .material_override
            .as_ref()
            .map_or(self.material_name.as_str(), |material| {
                material.name.as_str()
            });
        find_material(&self.custom_materials, name).cloned()
    }
}

/// `material` with the view color `color` applied.
///
/// A color variant replaces only the absorption tensor and its unit
/// (`GemMaterial::with_color_variant_tensor`), so a pleochroic stone keeps every direction.
/// A variant that does not fit the material ([`ViewVariant::fits`]) leaves its own color.
/// A legacy color uses the band rows (per millimetre, keeping the material's path scale)
/// when it has them, else the triple.
fn recolored(material: GemMaterial, color: &ViewColor) -> GemMaterial {
    if let Some(variant) = &color.variant {
        return if variant.fits(&material) {
            material
                .with_color_variant_tensor(variant.choice.absorption.clone(), variant.choice.unit)
        } else {
            material
        };
    }
    match color.band_rows() {
        Some(rows) => {
            let scale = material.absorption_path_scale;
            material.with_body_color_bands(rows, scale)
        }
        None => material.with_body_color(color.triple),
    }
}

#[cfg(test)]
mod tests;
