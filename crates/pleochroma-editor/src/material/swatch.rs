//! The face-up color a color selection shows, for the dots and swatches of a front end.

use std::borrow::Cow;

use pleochroma::{
    color::body_color::{Illuminant, body_colors},
    optics::{
        absorption::{AbsorptionTensor, legacy_rgb_bands},
        materials::{GemMaterial, variants::face_up_swatch},
    },
};
use pleochroma_cut_core::{
    MaterialSelection,
    material::{VariantChoice, color::swatch_path_units},
};

/// The stand-in host of a material that cannot be resolved: an isotropic material with no name,
/// so a color list on it is Material Default, the presets and Custom.
#[must_use]
pub fn unresolved_host() -> GemMaterial {
    GemMaterial::new_custom("", 1.5, 0.0, 0.0, [0.0; 3])
}

/// The sRGB color (D65) a stone with this absorption triple shows at `stone_width_mm` (`0.0` = no
/// size set).
///
/// The path is `render_setup::MODEL_UNIT_FACE_UP_PATH` scaled by the stone width
/// ([`swatch_path_units`], `width / 7 mm`), so the dot darkens with the stone as the face-up render
/// does. With no size or 7 mm it is the 1-unit reference.
#[must_use]
pub fn display_rgb_for_stone(absorption: [f32; 3], stone_width_mm: f32) -> [u8; 3] {
    let tensor = AbsorptionTensor::isotropic(legacy_rgb_bands(absorption));
    body_colors(&tensor, swatch_path_units(stone_width_mm), Illuminant::D65)
        .unpolarised
        .srgb
}

/// The face-up sRGB color (D65) of a color variant at `stone_width_mm` on `host`: the dot the
/// toolbar shows for it.
///
/// It is the oriented face-up color of `variants::face_up_swatch` (the host's own crystal axis
/// through the table; the unpolarised color of a one-color tensor), in the variant's own unit and
/// for the stone's width: a built-in or saved variant and a Custom Color alike (a variant's
/// `reference_path_mm` is the stone width its numbers are calibrated for, not a path). `0.0` is
/// "no size set", the 7 mm default.
#[must_use]
pub fn variant_swatch(choice: &VariantChoice, stone_width_mm: f32, host: &GemMaterial) -> [u8; 3] {
    face_up_swatch(
        &choice.absorption,
        choice.unit,
        f64::from(stone_width_mm),
        host,
    )
    .srgb
}

/// The dot a color selection shows: the face-up color of its variant, else of its legacy band
/// rows, else of its legacy triple; `None` (a hollow ring) for the material's own color.
///
/// The order is that of the render: variant, rows, triple. A variant and band rows are drawn on
/// `host` (`None`: a one-color stand-in).
#[must_use]
pub fn shown_swatch(
    selection: &MaterialSelection,
    stone_width_mm: f32,
    host: Option<&GemMaterial>,
) -> Option<[u8; 3]> {
    if let Some(choice) = &selection.color_variant_override {
        let host: Cow<'_, GemMaterial> =
            host.map_or_else(|| Cow::Owned(unresolved_host()), Cow::Borrowed);
        return Some(variant_swatch(choice, stone_width_mm, &host));
    }
    if let Some(rows) = selection
        .body_color_bands_override
        .as_deref()
        .filter(|rows| !rows.is_empty())
    {
        let host = host.map_or_else(|| Cow::Owned(unresolved_host()), Cow::Borrowed);
        let path_scale = host.absorption_path_scale;
        let banded = host.into_owned().with_body_color_bands(rows, path_scale);
        let width = f64::from(stone_width_mm);
        return Some(
            face_up_swatch(&banded.absorption, banded.absorption_unit, width, &banded).srgb,
        );
    }
    selection
        .body_color_override
        .map(|rgb| display_rgb_for_stone(rgb, stone_width_mm))
}

#[cfg(test)]
mod tests;
