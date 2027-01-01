//! What a chosen row stands for, for the design and for the view.

use pleochroma::optics::materials::{body_color::BODY_COLOR_PRESETS, variants::ColorVariant};
use pleochroma_cut_core::material::VariantChoice;
use pleochroma_editor::material::ColorEntry;

use crate::bridge::render_thread::ViewColor;

/// A legacy body-color override: the absorption triple `GemMaterial::with_body_color` takes, or
/// `None` for the material's own color.
pub type ColorOverride = Option<[f32; 3]>;

/// What a clicked row of the control means.
#[derive(Debug, Clone, PartialEq)]
pub enum Pick {
    /// "Material Default": the material's own color.
    MaterialDefault,
    /// A legacy single color: one of the presets, or a quick-picker triple.
    Triple([f32; 3]),
    /// A color variant: the material it belongs to and its snapshot.
    Variant {
        /// The material the variant belongs to (`ColorVariant::material`).
        material: String,
        /// The snapshot a design or the view stores.
        choice: VariantChoice,
    },
}

/// A change of the open design's color, as the editor side applies it (one undoable edit).
#[derive(Debug, Clone, PartialEq)]
pub enum ColorChange {
    /// A legacy override (`None` = the material's own color): replaces the design's pattern and
    /// every other color field.
    Legacy(ColorOverride),
    /// A color variant snapshot (a picked variant or a Custom Color): replaces the design's
    /// pattern and the legacy color fields.
    Variant(VariantChoice),
}

impl Pick {
    /// The change this pick makes to the open design.
    #[must_use]
    pub fn change(&self) -> ColorChange {
        match self {
            Self::MaterialDefault => ColorChange::Legacy(None),
            Self::Triple(rgb) => ColorChange::Legacy(Some(*rgb)),
            Self::Variant { choice, .. } => ColorChange::Variant(choice.clone()),
        }
    }

    /// The view color this pick sets (`None` = the material's own color).
    #[must_use]
    pub fn view_color(&self) -> Option<ViewColor> {
        match self {
            Self::MaterialDefault => None,
            Self::Triple(rgb) => Some(ViewColor::triple_only(*rgb)),
            Self::Variant { material, choice } => {
                Some(ViewColor::from_variant(material.clone(), choice.clone()))
            }
        }
    }
}

/// The pick a list entry stands for.
///
/// `variants` are the variants behind the list's rows (`ColorList::variants`). `None` for
/// "Custom" (the editor handles it), for a variant key the list does not hold and for an
/// out-of-range preset.
#[must_use]
pub fn pick_for_entry(entry: &ColorEntry, variants: &[ColorVariant]) -> Option<Pick> {
    match entry {
        ColorEntry::MaterialDefault => Some(Pick::MaterialDefault),
        ColorEntry::Preset(index) => BODY_COLOR_PRESETS
            .get(*index)
            .map(|preset| Pick::Triple(preset.absorption_rgb)),
        ColorEntry::Variant { key } => {
            variants
                .iter()
                .find(|variant| variant.key == *key)
                .map(|variant| Pick::Variant {
                    material: variant.material.clone(),
                    choice: VariantChoice::from_variant(variant),
                })
        }
        ColorEntry::Custom => None,
    }
}
