//! The picture's view color settings: the lenient readers of the three
//! `render_body_color_*` keys of [`AppSettings`] and the stored form of the view color variant.

#[cfg(doc)]
use super::AppSettings;
use pleochroma::optics::materials::{
    AbsorptionUnit,
    variants::{MAX_VARIANT_BANDS, VariantBandRow, VariantTensorRows},
};
use pleochroma_cut_core::material::VariantChoice;
use serde::{Deserialize, Serialize};

/// The largest absorption value one channel of
/// [`AppSettings::render_body_color_override`] may hold (the built-in presets stay under 3).
pub const MAX_RENDER_BODY_COLOR_CHANNEL: f32 = 10.0;

/// Reads [`AppSettings::render_body_color_override`] leniently: anything but three finite
/// numbers loads as `None` (so a hand-edited file cannot fail the whole settings load) and
/// each channel is limited to zero up to [`MAX_RENDER_BODY_COLOR_CHANNEL`].
pub(super) fn deserialize_render_body_color<'de, D>(
    deserializer: D,
) -> Result<Option<[f32; 3]>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Lenient {
        Triple([f32; 3]),
        Other(serde::de::IgnoredAny),
    }
    Ok(match Option::<Lenient>::deserialize(deserializer)? {
        Some(Lenient::Triple(rgb)) if rgb.iter().all(|c| c.is_finite()) => {
            Some(rgb.map(|c| c.clamp(0.0, MAX_RENDER_BODY_COLOR_CHANNEL)))
        }
        _ => None,
    })
}

/// The most band rows [`AppSettings::render_body_color_bands`] keeps (the editor makes seven).
pub const MAX_RENDER_BODY_COLOR_BANDS: usize = 16;

/// Reads [`AppSettings::render_body_color_bands`] leniently: anything but a list of rows
/// loads as `None`, a row that is not three finite positive numbers is dropped, and a list
/// with no row left is `None` (so a hand-edited file cannot fail the whole settings load).
pub(super) fn deserialize_render_body_color_bands<'de, D>(
    deserializer: D,
) -> Result<Option<Vec<[f32; 3]>>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Row {
        Triple([f32; 3]),
        Other(serde::de::IgnoredAny),
    }
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Lenient {
        Rows(Vec<Row>),
        Other(serde::de::IgnoredAny),
    }
    let Some(Lenient::Rows(rows)) = Option::<Lenient>::deserialize(deserializer)? else {
        return Ok(None);
    };
    let kept: Vec<[f32; 3]> = rows
        .into_iter()
        .filter_map(|row| match row {
            Row::Triple(values) if values.iter().all(|v| v.is_finite() && *v > 0.0) => Some(values),
            _ => None,
        })
        .take(MAX_RENDER_BODY_COLOR_BANDS)
        .collect();
    Ok((!kept.is_empty()).then_some(kept))
}

/// The longest key, label or material name [`AppSettings::render_body_color_variant`] keeps.
pub const MAX_RENDER_BODY_COLOR_VARIANT_TEXT: usize = 120;

/// The largest reference path (millimetres) [`AppSettings::render_body_color_variant`] keeps.
pub const MAX_RENDER_BODY_COLOR_VARIANT_PATH_MM: f32 = 1000.0;

/// What a stored view color variant's amplitudes are per (the spelling of
/// `AbsorptionUnit` in the settings file).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RenderBodyColorUnit {
    /// Per millimetre.
    PerMm,
    /// Per model unit, calibrated for a 7 mm stone.
    ModelUnit,
}

impl RenderBodyColorUnit {
    /// The spelling of `unit`.
    const fn of(unit: AbsorptionUnit) -> Self {
        match unit {
            AbsorptionUnit::PerMm => Self::PerMm,
            AbsorptionUnit::ModelUnit => Self::ModelUnit,
        }
    }

    /// The unit this spelling stands for.
    const fn unit(self) -> AbsorptionUnit {
        match self {
            Self::PerMm => AbsorptionUnit::PerMm,
            Self::ModelUnit => AbsorptionUnit::ModelUnit,
        }
    }
}

/// The settings file's form of the picture's view color variant
/// ([`AppSettings::render_body_color_variant`]): a snapshot of the key, label, unit, reference
/// path and per-axis band rows (explicit band shape per row, an exact round trip of the tensor).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RenderBodyColorVariant {
    /// The variant's stable key (`"sapphire.padparadscha"`, `"user.<uuid>"`, `"custom"`).
    pub key: String,
    /// The display label (Title Case).
    pub label: String,
    /// The material the variant was picked for; a Custom Color fits any material of its rank.
    /// A file without the key loads an empty name.
    #[serde(default)]
    pub material: String,
    /// What the amplitudes are per.
    pub unit: RenderBodyColorUnit,
    /// The path (millimetres) the variant's face-up color is calibrated at.
    pub reference_path_mm: f32,
    /// The per-axis tensor as band rows.
    pub tensor: VariantTensorRows,
}

impl RenderBodyColorVariant {
    /// The stored form of `choice`, picked for `material`.
    #[must_use]
    pub fn from_choice(material: &str, choice: &VariantChoice) -> Self {
        Self {
            key: choice.key.clone(),
            label: choice.label.clone(),
            material: material.to_owned(),
            unit: RenderBodyColorUnit::of(choice.unit),
            reference_path_mm: choice.reference_path_mm,
            tensor: VariantTensorRows::from_tensor(&choice.absorption),
        }
    }

    /// The snapshot this stored form stands for (exact: `from_choice(..).to_choice()` equals the
    /// original, bit for bit).
    #[must_use]
    pub fn to_choice(&self) -> VariantChoice {
        VariantChoice {
            key: self.key.clone(),
            label: self.label.clone(),
            absorption: self.tensor.to_tensor(),
            unit: self.unit.unit(),
            reference_path_mm: self.reference_path_mm,
        }
    }

    /// Whether the renderer can use this record: a key and a label of at most
    /// [`MAX_RENDER_BODY_COLOR_VARIANT_TEXT`] characters, a material name within the same limit, a
    /// finite reference path above zero and at most
    /// [`MAX_RENDER_BODY_COLOR_VARIANT_PATH_MM`], and band rows that are finite with a positive
    /// centre and width and a nonnegative peak, at most `MAX_VARIANT_BANDS` per ray, with no ray
    /// empty while another is not (an all-empty tensor is a valid colorless color). A hand-edited
    /// value that fails this loads as no variant.
    #[must_use]
    pub fn is_usable(&self) -> bool {
        let text_ok = |text: &str| text.chars().count() <= MAX_RENDER_BODY_COLOR_VARIANT_TEXT;
        let row_ok = |row: &VariantBandRow| {
            [row.center_nm, row.width_nm, row.peak]
                .iter()
                .all(|v| v.is_finite())
                && row.center_nm > 0.0
                && row.width_nm > 0.0
                && row.peak >= 0.0
        };
        let mut rays: Vec<&[VariantBandRow]> =
            vec![self.tensor.o_ray.as_slice(), self.tensor.e_ray.as_slice()];
        if let Some(beta) = &self.tensor.beta_ray {
            rays.push(beta.as_slice());
        }
        let any_empty = rays.iter().any(|ray| ray.is_empty());
        let any_filled = rays.iter().any(|ray| !ray.is_empty());
        !self.key.trim().is_empty()
            && !self.label.trim().is_empty()
            && text_ok(&self.key)
            && text_ok(&self.label)
            && text_ok(&self.material)
            && self.reference_path_mm.is_finite()
            && self.reference_path_mm > 0.0
            && self.reference_path_mm <= MAX_RENDER_BODY_COLOR_VARIANT_PATH_MM
            && !(any_empty && any_filled)
            && rays
                .iter()
                .all(|ray| ray.len() <= MAX_VARIANT_BANDS && ray.iter().all(row_ok))
    }
}

/// Reads [`AppSettings::render_body_color_variant`] leniently: anything that is not a usable
/// record ([`RenderBodyColorVariant::is_usable`]) loads as `None`, so a hand-edited file cannot
/// fail the whole settings load.
pub(super) fn deserialize_render_body_color_variant<'de, D>(
    deserializer: D,
) -> Result<Option<RenderBodyColorVariant>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Lenient {
        Variant(RenderBodyColorVariant),
        Other(serde::de::IgnoredAny),
    }
    Ok(match Option::<Lenient>::deserialize(deserializer)? {
        Some(Lenient::Variant(variant)) if variant.is_usable() => Some(variant),
        _ => None,
    })
}
