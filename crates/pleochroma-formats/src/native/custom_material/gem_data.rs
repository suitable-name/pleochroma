//! The `[material.custom.gem_data]` table of a custom material: Mohs hardness, toughness,
//! cleavage, fracture, care notes and source, each tolerant to a value of the wrong type.

use super::typed_or_park;
use crate::cast::f64_to_f32;

/// The toughness words of the file, weakest first. The position of a word is its rank on the
/// scale (`Toughness::rank` in `pleochroma-cut-core`).
pub const GEM_TOUGHNESS_WORDS: [&str; 6] = [
    "very_poor",
    "poor",
    "fair",
    "good",
    "excellent",
    "exceptional",
];

/// The Mohs scale's lower bound.
const MOHS_MIN: f64 = 1.0;
/// The Mohs scale's upper bound.
const MOHS_MAX: f64 = 10.0;

/// The gem data of a custom material as plain values, written as the
/// `[material.custom.gem_data]` sub-table:
///
/// ```toml
/// [material.custom.gem_data]
/// mohs = [7.5, 8.0]
/// toughness = ["good", "good"]
/// cleavage = "Imperfect basal"
/// fracture = "Conchoidal"
/// care = "Avoid sudden temperature changes while dopping."
/// source = "My notes, 2026"
/// ```
///
/// Every key is optional. The table keeps what the file says; the checked views
/// ([`Self::mohs_range`], [`Self::toughness_ranks`]) return `None` for a value that is not on
/// its scale, and [`Self::load_notes`] names each such value. A file therefore never fails
/// to load over a gem figure. A value of the wrong type loads as `None` and stays in
/// [`Self::unknown`] under its key, so the next save writes it back unchanged.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(from = "CustomGemDataTableWire")]
pub struct CustomGemDataTable {
    /// Mohs hardness as `[from, to]`, either order.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mohs: Option<[f64; 2]>,
    /// Toughness as `[from, to]` words of [`GEM_TOUGHNESS_WORDS`], either order.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub toughness: Option<[String; 2]>,
    /// Cleavage as the author wrote it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cleavage: Option<String>,
    /// Fracture as the author wrote it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fracture: Option<String>,
    /// Care notes as the author wrote them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub care: Option<String>,
    /// Where the author's figures come from.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// Keys this build does not claim, and the values of the keys above it could not read,
    /// written back as read. A caller that sets one of the fields above must remove the
    /// matching key here.
    #[serde(flatten, default)]
    pub unknown: toml::Table,
}

/// What [`CustomGemDataTable`] is parsed through: every figure held as a loose value, so a
/// wrong type can be parked in `unknown` (see [`typed_or_park`]).
#[derive(serde::Deserialize)]
struct CustomGemDataTableWire {
    #[serde(default)]
    mohs: Option<toml::Value>,
    #[serde(default)]
    toughness: Option<toml::Value>,
    #[serde(default)]
    cleavage: Option<toml::Value>,
    #[serde(default)]
    fracture: Option<toml::Value>,
    #[serde(default)]
    care: Option<toml::Value>,
    #[serde(default)]
    source: Option<toml::Value>,
    #[serde(flatten, default)]
    unknown: toml::Table,
}

impl From<CustomGemDataTableWire> for CustomGemDataTable {
    fn from(wire: CustomGemDataTableWire) -> Self {
        let CustomGemDataTableWire {
            mohs,
            toughness,
            cleavage,
            fracture,
            care,
            source,
            mut unknown,
        } = wire;
        Self {
            mohs: typed_or_park(mohs, "mohs", &mut unknown),
            toughness: typed_or_park(toughness, "toughness", &mut unknown),
            cleavage: typed_or_park(cleavage, "cleavage", &mut unknown),
            fracture: typed_or_park(fracture, "fracture", &mut unknown),
            care: typed_or_park(care, "care", &mut unknown),
            source: typed_or_park(source, "source", &mut unknown),
            unknown,
        }
    }
}

/// The position of `word` in [`GEM_TOUGHNESS_WORDS`], compared without case and with spaces
/// and hyphens read as underscores ("Very poor" is `very_poor`).
#[must_use]
pub fn gem_toughness_rank(word: &str) -> Option<u8> {
    let key = word.trim().to_ascii_lowercase().replace([' ', '-'], "_");
    GEM_TOUGHNESS_WORDS
        .iter()
        .position(|w| *w == key)
        .and_then(|i| u8::try_from(i).ok())
}

impl CustomGemDataTable {
    /// `true` when no field holds anything, not even a value kept in [`Self::unknown`]; such
    /// a table is not worth writing.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.mohs.is_none()
            && self.toughness.is_none()
            && self.cleavage.is_none()
            && self.fracture.is_none()
            && self.care.is_none()
            && self.source.is_none()
            && self.unknown.is_empty()
    }

    /// The Mohs figures as `f32`, `None` when absent or when either end is not finite or lies
    /// outside 1 to 10.
    #[must_use]
    pub fn mohs_range(&self) -> Option<(f32, f32)> {
        let [a, b] = self.mohs?;
        let on_scale = |v: f64| v.is_finite() && (MOHS_MIN..=MOHS_MAX).contains(&v);
        (on_scale(a) && on_scale(b)).then_some((f64_to_f32(a), f64_to_f32(b)))
    }

    /// The toughness ends as ranks on the scale of [`GEM_TOUGHNESS_WORDS`] (0 very poor to 5
    /// exceptional), `None` when absent or when either word is unknown.
    #[must_use]
    pub fn toughness_ranks(&self) -> Option<(u8, u8)> {
        let [a, b] = self.toughness.as_ref()?;
        Some((gem_toughness_rank(a)?, gem_toughness_rank(b)?))
    }

    /// One sentence for each stored value that the checked views leave out, for the load
    /// report.
    #[must_use]
    pub fn load_notes(&self) -> Vec<String> {
        let mut notes = Vec::new();
        if self.mohs.is_some() && self.mohs_range().is_none() {
            notes.push(
                "The custom material's Mohs hardness is outside 1 to 10 and is read as not recorded."
                    .to_owned(),
            );
        }
        if self.toughness.is_some() && self.toughness_ranks().is_none() {
            notes.push(
                "The custom material's toughness uses an unknown word and is read as not recorded."
                    .to_owned(),
            );
        }
        notes
    }
}
