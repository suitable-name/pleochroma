//! The `[material.color_variant]` table of a design file: the conversion between a
//! [`VariantChoice`] and [`ColorVariantTable`], and the legacy triple an older build shows next
//! to it.

use super::convert::{body_color_to_table, narrow, stored_f64};
use crate::material::{VariantChoice, color::nearest_legacy_rgb};
use pleochroma::{
    color::{body_color::Illuminant, principal_axes::face_up_body_color},
    optics::materials::{
        AbsorptionUnit, GemMaterial,
        variants::{
            MAX_VARIANT_BANDS, VariantBandRow, VariantBandShape, VariantTensorRows, face_up_swatch,
            face_up_swatch_path,
        },
    },
};
use pleochroma_formats::native::{
    COLOR_VARIANT_SHAPE_ENERGY, COLOR_VARIANT_SHAPE_WAVELENGTH, COLOR_VARIANT_UNIT_MODEL_UNIT,
    COLOR_VARIANT_UNIT_PER_MM, ColorVariantBandTable, ColorVariantTable, MaterialTable,
    design::DesignFileError,
};

/// The legacy `body_color_override` triple an older build shows for `choice`: the nearest
/// triple ([`nearest_legacy_rgb`]) to the variant's face-up D65 color.
///
/// The face-up color is the tensor over [`face_up_swatch_path`] for `(unit, reference_path_mm)`.
/// That path is a stone as wide as the reference, never a light path. It is seen through the
/// default principal frame of the built-in host `host_name` (see [`face_up_swatch`]). A host
/// that is not a built-in has no frame, so the unpolarised color is read. A non-positive or
/// non-finite width reads at the default stone width.
///
/// Solved afresh on every call. A save asks through the document's
/// [`CompatColorMemo`](super::CompatColorMemo), and an identity does not ask at all (see
/// `LegacyColor::Omitted`).
pub(super) fn legacy_triple_for_variant(
    choice: &VariantChoice,
    host_name: Option<&str>,
) -> [f32; 3] {
    let width = swatch_width(choice);
    let host = built_in_host(host_name);
    let color = host.map_or_else(
        || {
            let path = face_up_swatch_path(choice.unit, width);
            face_up_body_color(&choice.absorption, None, path, Illuminant::D65)
        },
        |host| face_up_swatch(&choice.absorption, choice.unit, f64::from(width), host),
    );
    nearest_legacy_rgb(color.lab)
}

/// The stone width the swatch of `choice` is read at: its reference width, or `0.0` (the
/// default stone width) when that is not a positive number.
pub(super) fn swatch_width(choice: &VariantChoice) -> f32 {
    if choice.reference_path_mm.is_finite() && choice.reference_path_mm > 0.0 {
        choice.reference_path_mm
    } else {
        0.0
    }
}

/// The built-in material called `host_name`, ignoring ASCII case.
pub(super) fn built_in_host(host_name: Option<&str>) -> Option<&'static GemMaterial> {
    let name = host_name?;
    GemMaterial::built_in()
        .iter()
        .find(|m| m.name.eq_ignore_ascii_case(name))
}

/// `choice` as its on-disk `[material.color_variant]` table, with `fallback` (the legacy triple
/// written next to it) recorded as its `fallback_rgb`. Every `f32` goes through its shortest
/// round-trip decimal, so the file reads `peak = 0.35` and loads back bit for bit.
pub(super) fn color_variant_to_table(
    choice: &VariantChoice,
    fallback: Option<[f32; 3]>,
) -> ColorVariantTable {
    let rows = VariantTensorRows::from_tensor(&choice.absorption);
    let bands = |rows: &[VariantBandRow]| -> Vec<ColorVariantBandTable> {
        rows.iter().map(variant_band_to_table).collect()
    };
    ColorVariantTable {
        key: choice.key.clone(),
        label: choice.label.clone(),
        unit: match choice.unit {
            AbsorptionUnit::PerMm => COLOR_VARIANT_UNIT_PER_MM,
            AbsorptionUnit::ModelUnit => COLOR_VARIANT_UNIT_MODEL_UNIT,
        }
        .to_owned(),
        reference_path_mm: stored_f64(choice.reference_path_mm),
        fallback_rgb: fallback.map(body_color_to_table),
        o_ray: bands(&rows.o_ray),
        e_ray: bands(&rows.e_ray),
        beta_ray: rows.beta_ray.as_deref().map(bands),
        pleochroic: rows.pleochroic,
        unknown: toml::Table::new(),
    }
}

fn variant_band_to_table(row: &VariantBandRow) -> ColorVariantBandTable {
    ColorVariantBandTable {
        center_nm: stored_f64(row.center_nm),
        width_nm: stored_f64(row.width_nm),
        peak: stored_f64(row.peak),
        shape: match row.shape {
            VariantBandShape::Wavelength => COLOR_VARIANT_SHAPE_WAVELENGTH,
            VariantBandShape::Energy => COLOR_VARIANT_SHAPE_ENERGY,
        }
        .to_owned(),
        unknown: toml::Table::new(),
    }
}

/// Whether the two bands state the same band: the same center, width, peak (compared as `f32`
/// bits, the precision the design holds) and shape.
fn same_band(left: &ColorVariantBandTable, right: &ColorVariantBandTable) -> bool {
    let bits = |value: f64| narrow(value).to_bits();
    bits(left.center_nm) == bits(right.center_nm)
        && bits(left.width_nm) == bits(right.width_nm)
        && bits(left.peak) == bits(right.peak)
        && left.shape == right.shape
}

/// Whether any band of `table` carries a key this build does not claim.
pub(super) fn variant_bands_have_unknown_keys(table: &ColorVariantTable) -> bool {
    table
        .o_ray
        .iter()
        .chain(&table.e_ray)
        .chain(table.beta_ray.iter().flatten())
        .any(|band| !band.unknown.is_empty())
}

/// Copies the unknown keys of each band of `parked` (a variant table as read) onto the band of
/// `fresh` (the table written for the design's variant) at the same place, while that band still
/// states what the parked one did. A band the cutter changed, added or removed keeps no keys.
pub(super) fn carry_band_keys(fresh: &mut ColorVariantTable, parked: &ColorVariantTable) {
    let carry = |fresh: &mut [ColorVariantBandTable], parked: &[ColorVariantBandTable]| {
        for (band, old) in fresh.iter_mut().zip(parked) {
            if same_band(band, old) {
                band.unknown.clone_from(&old.unknown);
            }
        }
    };
    carry(&mut fresh.o_ray, &parked.o_ray);
    carry(&mut fresh.e_ray, &parked.e_ray);
    if let (Some(fresh_beta), Some(parked_beta)) = (fresh.beta_ray.as_mut(), &parked.beta_ray) {
        carry(fresh_beta, parked_beta);
    }
}

/// The unit a stored name stands for; `None` for a name this build does not know.
fn unit_from_name(name: &str) -> Option<AbsorptionUnit> {
    match name {
        COLOR_VARIANT_UNIT_PER_MM => Some(AbsorptionUnit::PerMm),
        COLOR_VARIANT_UNIT_MODEL_UNIT => Some(AbsorptionUnit::ModelUnit),
        _ => None,
    }
}

/// The band shape a stored name stands for; `None` for a name this build does not know.
fn shape_from_name(name: &str) -> Option<VariantBandShape> {
    match name {
        COLOR_VARIANT_SHAPE_WAVELENGTH => Some(VariantBandShape::Wavelength),
        COLOR_VARIANT_SHAPE_ENERGY => Some(VariantBandShape::Energy),
        _ => None,
    }
}

type NamedRay<'a> = (&'static str, &'a [ColorVariantBandTable]);

struct NamedRays<'a> {
    o: NamedRay<'a>,
    e: NamedRay<'a>,
    beta: Option<NamedRay<'a>>,
}

impl<'a> NamedRays<'a> {
    fn in_display_order(self) -> impl Iterator<Item = NamedRay<'a>> {
        [Some(self.o), self.beta, Some(self.e)].into_iter().flatten()
    }
}

/// Each band set with the name it has in the Material Editor.
fn named_rays(table: &ColorVariantTable) -> NamedRays<'_> {
    let beta = table.beta_ray.as_deref().map(|bands| ("the beta ray", bands));
    let (o, e) = if beta.is_some() {
        ("the alpha ray", "the gamma ray")
    } else if table.pleochroic {
        ("the ordinary ray", "the extraordinary ray")
    } else {
        ("the color", "the color")
    };
    NamedRays {
        o: (o, &table.o_ray),
        e: (e, &table.e_ray),
        beta,
    }
}

/// The first thing in `table` that a newer build may have introduced and this build cannot read:
/// a unit or a band shape whose name it does not know.
pub(super) fn unknown_variant_name(table: &ColorVariantTable) -> Option<String> {
    if unit_from_name(&table.unit).is_none() {
        return Some(format!("the unit '{}'", table.unit));
    }
    named_rays(table).in_display_order().find_map(|(ray, bands)| {
        bands.iter().enumerate().find_map(|(index, band)| {
            shape_from_name(&band.shape)
                .is_none()
                .then(|| format!("band {} of {ray}: the shape '{}'", index + 1, band.shape))
        })
    })
}

/// The inverse of [`color_variant_to_table`]. `None` when the table uses a unit or band shape
/// this build does not know. The design then opens with the legacy triple written next to the
/// table (a `warn!` says so), rather than refusing to open.
///
/// # Errors
///
/// [`DesignFileError::InvalidField`] for `material.color_variant` when a ray has more bands than
/// the GPU holds ([`MAX_VARIANT_BANDS`]), a value is not finite, a band's width is not positive
/// or its peak is negative, or the reference path is not positive.
pub(super) fn color_variant_from_table(
    table: &ColorVariantTable,
) -> Result<Option<VariantChoice>, DesignFileError> {
    if let Some(unknown) = unknown_variant_name(table) {
        tracing::warn!(
            label = %table.label,
            "the color variant uses {unknown}, which this version does not know: \
             the design opens with the legacy color written next to it"
        );
        return Ok(None);
    }
    let Some(unit) = unit_from_name(&table.unit) else {
        return Ok(None);
    };
    let reference_path_mm = narrow(table.reference_path_mm);
    if !reference_path_mm.is_finite() || reference_path_mm <= 0.0 {
        return Err(color_variant_file_error(format!(
            "the reference path {} mm is not a positive number",
            table.reference_path_mm
        )));
    }
    let rays = named_rays(table);
    let read = |(name, bands)| variant_rays_from_table(name, bands);
    let rows = VariantTensorRows {
        o_ray: read(rays.o)?,
        e_ray: read(rays.e)?,
        beta_ray: rays.beta.map(read).transpose()?,
        pleochroic: table.pleochroic,
    };
    Ok(Some(VariantChoice {
        key: table.key.clone(),
        label: table.label.clone(),
        absorption: rows.to_tensor(),
        unit,
        reference_path_mm,
    }))
}

pub(super) fn variant_rays_from_table(
    ray: &str,
    bands: &[ColorVariantBandTable],
) -> Result<Vec<VariantBandRow>, DesignFileError> {
    if bands.len() > MAX_VARIANT_BANDS {
        // The GPU buffer holds `MAX_VARIANT_BANDS` per ray and drops the rest, so a longer table
        // would render differently on the CPU and the GPU.
        return Err(color_variant_file_error(format!(
            "{ray} has {} bands, at most {MAX_VARIANT_BANDS} are allowed",
            bands.len()
        )));
    }
    bands
        .iter()
        .enumerate()
        .map(|(index, band)| {
            let Some(shape) = shape_from_name(&band.shape) else {
                return Err(color_variant_file_error(format!(
                    "band {} of {ray}: the shape '{}' is not \
                     '{COLOR_VARIANT_SHAPE_WAVELENGTH}' or '{COLOR_VARIANT_SHAPE_ENERGY}'",
                    index + 1,
                    band.shape
                )));
            };
            let row = VariantBandRow {
                center_nm: narrow(band.center_nm),
                width_nm: narrow(band.width_nm),
                peak: narrow(band.peak),
                shape,
            };
            let usable = row.center_nm.is_finite()
                && row.center_nm > 0.0
                && row.width_nm.is_finite()
                && row.width_nm > 0.0
                && row.peak.is_finite()
                && row.peak >= 0.0;
            if usable {
                Ok(row)
            } else {
                Err(color_variant_file_error(format!(
                    "band {} of {ray}: the center, width and peak must be finite, the center and \
                     width positive and the peak not negative",
                    index + 1
                )))
            }
        })
        .collect()
}

const fn color_variant_file_error(reason: String) -> DesignFileError {
    DesignFileError::InvalidField {
        field: "material.color_variant",
        reason,
    }
}

/// Whether the variant table of `table` still matches the file's color. True when no fallback
/// triple is recorded in it (a file from before that field existed, where the variant wins), or
/// when the top-level `body_color_override` still equals the recorded triple as `f32` bits.
///
/// A different or removed top-level triple means an older build changed the color after the
/// variant was written. The cutter's edit then wins over the variant.
pub(super) fn variant_is_current(table: &MaterialTable) -> bool {
    let Some(recorded) = table
        .color_variant
        .as_ref()
        .and_then(|variant| variant.fallback_rgb)
    else {
        return true;
    };
    let bits = |rgb: [f64; 3]| rgb.map(narrow).map(f32::to_bits);
    table
        .body_color_override
        .is_some_and(|top| bits(top) == bits(recorded))
}

/// Whether a variant table this build could not read still describes the color the design has:
/// the design holds no variant of its own and its legacy color is still the one recorded inside
/// the table (or the table records none). Then a save writes the table back.
pub(super) fn parked_variant_still_applies(
    parked: &ColorVariantTable,
    has_variant: bool,
    body_color: Option<[f32; 3]>,
) -> bool {
    if has_variant {
        return false;
    }
    let Some(recorded) = parked.fallback_rgb else {
        return true;
    };
    let bits = |rgb: [f32; 3]| rgb.map(f32::to_bits);
    body_color.is_some_and(|top| bits(top) == bits(recorded.map(narrow)))
}

#[cfg(test)]
mod tests;
