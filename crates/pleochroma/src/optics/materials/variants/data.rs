//! The built-in color variant data files (`data/color_variants.toml` and its per-group files),
//! embedded and parsed once.
//!
//! The schema is documented at the top of the data file. Parsing validates every entry against
//! the built-in material it names, so a data error is a failure caught by the unit tests, exactly
//! like `data/chromophores.toml`: it panics on the first use of the variant list
//! (`file_entries`), and the tests parse every file, so a shipped build never reaches it.

use std::{collections::BTreeSet, sync::OnceLock};

use serde::Deserialize;

use super::{
    ColorVariant, VariantBandRow, VariantBandShape, VariantProvenance, VariantTensorRows,
    material_slug,
    validate::{VariantProblem, check_band_bounds},
};
use crate::optics::materials::{AbsorptionUnit, GemMaterial};

/// The data schema version this code reads.
pub const COLOR_VARIANTS_DATA_VERSION: u32 = 1;

/// The key suffix reserved for a material's own variant (`<slug>.default`).
pub(super) const DEFAULT_KEY_SUFFIX: &str = "default";

/// Parsed entries of the embedded data file, in file order.
static ENTRIES: OnceLock<Vec<ColorVariant>> = OnceLock::new();

/// The unit of an entry as the data file spells it.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum EntryUnit {
    PerMm,
    ModelUnit,
}

impl EntryUnit {
    const fn to_unit(self) -> AbsorptionUnit {
        match self {
            Self::PerMm => AbsorptionUnit::PerMm,
            Self::ModelUnit => AbsorptionUnit::ModelUnit,
        }
    }
}

/// One band row of a data file: a [`VariantBandRow`] and the marker of a stand-in band.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
struct EntryRow {
    center_nm: f32,
    width_nm: f32,
    peak: f32,
    shape: VariantBandShape,
    /// A band that stands in for a broad pedestal or an edge and lies outside the bounds every
    /// other band keeps (centre range, sigma below the energy of the centre), or for the UV edge
    /// of a ray that no spectrum in the repository determines; the bounds are not
    /// applied to it. A `User` variant that carries the same band is accepted too
    /// (`validate::check_user_band`), so a saved copy of the entry stays valid.
    #[serde(default)]
    stand_in: bool,
}

impl EntryRow {
    const fn row(self) -> VariantBandRow {
        VariantBandRow {
            center_nm: self.center_nm,
            width_nm: self.width_nm,
            peak: self.peak,
            shape: self.shape,
        }
    }
}

/// The `absorption` table of an entry: [`VariantTensorRows`] with the stand-in marker per band.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct EntryTensor {
    o_ray: Vec<EntryRow>,
    e_ray: Vec<EntryRow>,
    #[serde(default)]
    beta_ray: Option<Vec<EntryRow>>,
    pleochroic: bool,
}

impl EntryTensor {
    fn rows_of(rows: &[EntryRow]) -> Vec<VariantBandRow> {
        rows.iter().map(|r| r.row()).collect()
    }

    fn to_rows(&self) -> VariantTensorRows {
        VariantTensorRows {
            o_ray: Self::rows_of(&self.o_ray),
            e_ray: Self::rows_of(&self.e_ray),
            beta_ray: self.beta_ray.as_deref().map(Self::rows_of),
            pleochroic: self.pleochroic,
        }
    }

    /// Whether the entry is isotropic (`pleochroic = false`) while its two band sets differ: the
    /// renderer reads one set for every direction then, so the other would be silently ignored.
    fn isotropic_rays_differ(&self) -> bool {
        !self.pleochroic
            && (self.o_ray.len() != self.e_ray.len()
                || self
                    .o_ray
                    .iter()
                    .zip(&self.e_ray)
                    .any(|(o, e)| o.row() != e.row()))
    }

    /// The first bound a band not marked `stand_in` breaks. The numbers must be finite and above
    /// zero (checked by `ColorVariant::validate_for`).
    fn bounds_problem(&self) -> Option<VariantProblem> {
        [Some(&self.o_ray), Some(&self.e_ray), self.beta_ray.as_ref()]
            .into_iter()
            .flatten()
            .flatten()
            .filter(|r| !r.stand_in)
            .find_map(|r| check_band_bounds(&r.row().to_band()).err())
    }
}

/// One `[[variant]]` table.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    material: String,
    key: String,
    label: String,
    unit: EntryUnit,
    reference_path_mm: f32,
    estimated: bool,
    sources: Vec<String>,
    #[serde(default)]
    fit_record: Option<String>,
    absorption: EntryTensor,
}

/// The whole file.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    data_version: u32,
    #[serde(default, rename = "variant")]
    variants: Vec<Entry>,
}

/// The embedded data files, in listing order: the main file (schema notes) and one file per
/// material group, so each group's entries are written and reviewed on their own. Every file
/// has the same schema; keys are unique across all of them.
const DATA_FILES: [(&str, &str); 7] = [
    (
        "color_variants.toml",
        include_str!("../../../../data/color_variants.toml"),
    ),
    (
        "color_variants/corundum_spinel_chrysoberyl.toml",
        include_str!("../../../../data/color_variants/corundum_spinel_chrysoberyl.toml"),
    ),
    (
        "color_variants/beryl_topaz_tourmaline_andalusite.toml",
        include_str!("../../../../data/color_variants/beryl_topaz_tourmaline_andalusite.toml"),
    ),
    (
        "color_variants/garnet_peridot_zircon_benitoite_tanzanite.toml",
        include_str!(
            "../../../../data/color_variants/garnet_peridot_zircon_benitoite_tanzanite.toml"
        ),
    ),
    (
        "color_variants/quartz_diamond_opal_synthetics_glass.toml",
        include_str!("../../../../data/color_variants/quartz_diamond_opal_synthetics_glass.toml"),
    ),
    (
        "color_variants/diamond.toml",
        include_str!("../../../../data/color_variants/diamond.toml"),
    ),
    (
        "color_variants/nanosital.toml",
        include_str!("../../../../data/color_variants/nanosital.toml"),
    ),
];

/// The data files' entries in listing order (each file in file order), parsed once.
///
/// # Panics
///
/// Panics if an embedded data file fails to parse or validate, or two files share a key. A data
/// error panics on the first use of the variant list; the unit tests parse every file, so a
/// shipped build never reaches it.
pub(super) fn file_entries() -> &'static [ColorVariant] {
    ENTRIES.get_or_init(|| {
        parse_all(&DATA_FILES).expect("canonical color variant data must parse and validate")
    })
}

/// [`parse`] over several files, in order, with keys unique across all of them.
///
/// # Errors
///
/// A message naming the file and the offending entry.
pub(super) fn parse_all(files: &[(&str, &str)]) -> Result<Vec<ColorVariant>, String> {
    let mut keys = BTreeSet::new();
    let mut out = Vec::new();
    for (name, src) in files {
        for variant in parse(src).map_err(|e| format!("{name}: {e}"))? {
            if !keys.insert(variant.key.clone()) {
                return Err(format!("{name}: {}: duplicate key", variant.key));
            }
            out.push(variant);
        }
    }
    Ok(out)
}

/// Whether a key name (`ruby.pigeons_blood` has `pigeons_blood`) is made of the words of the
/// label it belongs to, in any order: the words are the label's letters and digits split at
/// every other character, apostrophes dropped. A qualifier in brackets (`Titanium Pink (Lab)`)
/// may be left out of the name. A key that names another stone than its label is a typo.
pub(super) fn key_follows_label(name: &str, label: &str) -> bool {
    let (mut all, mut outside): (Vec<String>, Vec<String>) = (Vec::new(), Vec::new());
    let (mut word, mut depth) = (String::new(), 0_u32);
    let mut flush = |word: &mut String, depth: u32| {
        if !word.is_empty() {
            all.push(word.clone());
            if depth == 0 {
                outside.push(word.clone());
            }
            word.clear();
        }
    };
    for c in label.chars() {
        if c.is_ascii_alphanumeric() {
            word.push(c.to_ascii_lowercase());
        } else if c != '\'' {
            flush(&mut word, depth);
            match c {
                '(' => depth += 1,
                ')' => depth = depth.saturating_sub(1),
                _ => {}
            }
        }
    }
    flush(&mut word, depth);
    let mut key: Vec<String> = name
        .split('_')
        .filter(|w| !w.is_empty())
        .map(str::to_owned)
        .collect();
    key.sort_unstable();
    all.sort_unstable();
    outside.sort_unstable();
    key == all || key == outside
}

/// Parses and validates variant data from TOML source text.
///
/// Validation: the data version, a built-in material of exactly that name for every entry, the
/// key `<slug>.<name>` with `<slug>` the material's slug and `<name>` neither empty nor the
/// reserved `default` and made of the words of the label ([`key_follows_label`]), unique keys,
/// a nonempty label and at least one source, an isotropic entry with equal `o_ray` and
/// `e_ray`, and [`ColorVariant::validate_for`] against the material.
///
/// # Errors
///
/// A message naming the offending entry.
pub(super) fn parse(src: &str) -> Result<Vec<ColorVariant>, String> {
    let file: File = toml::from_str(src).map_err(|e| format!("TOML parse error: {e}"))?;
    if file.data_version != COLOR_VARIANTS_DATA_VERSION {
        return Err(format!(
            "color variant data_version {} is not the supported {COLOR_VARIANTS_DATA_VERSION}",
            file.data_version
        ));
    }
    let table = GemMaterial::built_in();
    let mut keys = BTreeSet::new();
    let mut out = Vec::with_capacity(file.variants.len());
    for entry in file.variants {
        let host = table
            .iter()
            .find(|m| m.name == entry.material)
            .ok_or_else(|| format!("{}: no built-in material {:?}", entry.key, entry.material))?;
        let prefix = format!("{}.", material_slug(&host.name));
        let name = entry.key.strip_prefix(&prefix).unwrap_or_default();
        if name.is_empty() || name == DEFAULT_KEY_SUFFIX {
            return Err(format!(
                "{}: the key must be {prefix}<name>, with a name other than {DEFAULT_KEY_SUFFIX:?}",
                entry.key
            ));
        }
        if !keys.insert(entry.key.clone()) {
            return Err(format!("{}: duplicate key", entry.key));
        }
        if entry.label.trim().is_empty() || entry.sources.is_empty() {
            return Err(format!(
                "{}: needs a label and at least one source",
                entry.key
            ));
        }
        if !key_follows_label(name, &entry.label) {
            return Err(format!(
                "{}: the key name {name:?} is not made of the words of the label {:?}",
                entry.key, entry.label
            ));
        }
        if entry.absorption.isotropic_rays_differ() {
            return Err(format!(
                "{}: an isotropic entry (pleochroic = false) needs o_ray equal to e_ray",
                entry.key
            ));
        }
        let entry_bounds = entry.absorption.bounds_problem();
        let variant = ColorVariant {
            key: entry.key,
            label: entry.label,
            material: host.name.clone(),
            absorption: entry.absorption.to_rows().to_tensor(),
            unit: entry.unit.to_unit(),
            reference_path_mm: entry.reference_path_mm,
            provenance: VariantProvenance::BuiltIn {
                sources: entry.sources,
                fit_record: entry.fit_record,
                estimated: entry.estimated,
            },
        };
        variant
            .validate_for(host)
            .map_err(|p: VariantProblem| format!("{}: {p}", variant.key))?;
        if let Some(problem) = entry_bounds {
            return Err(format!("{}: {problem}", variant.key));
        }
        out.push(variant);
    }
    Ok(out)
}

/// The bands a data file marks `stand_in = true`, for the tests (the parsed entries drop the
/// flag): entry key, ray name (`"o_ray"`, `"e_ray"`, `"beta_ray"`) and centre of each.
///
/// # Errors
///
/// A message when the text is not a variant file.
#[cfg(test)]
pub(super) fn stand_in_bands(src: &str) -> Result<Vec<(String, &'static str, f32)>, String> {
    let file: File = toml::from_str(src).map_err(|e| format!("TOML parse error: {e}"))?;
    let mut out = Vec::new();
    for entry in file.variants {
        let tensor = &entry.absorption;
        let rays = [
            ("o_ray", Some(&tensor.o_ray)),
            ("e_ray", Some(&tensor.e_ray)),
            ("beta_ray", tensor.beta_ray.as_ref()),
        ];
        for (ray, rows) in rays {
            for row in rows.into_iter().flatten().filter(|r| r.stand_in) {
                out.push((entry.key.clone(), ray, row.center_nm));
            }
        }
    }
    Ok(out)
}
