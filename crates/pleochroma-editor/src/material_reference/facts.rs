//! [`GemFacts`]: the gem data of one material as owned display text.
//!
//! A built-in material takes it from `pleochroma_cut_core::built_in_gem_data`, a custom one from
//! [`CustomGemData`]. Every front end renders this one type, so a value reads the same on the
//! Stone tab, in the Material Reference table, on the details page, on Android and in the CLI.

use pleochroma::optics::materials::CrystalSystem;
use pleochroma_cut_core::material::{
    CleavageQuality, GemBasis, GemData, GemField, GemSource, Toughness, ToughnessRange,
    built_in_gem_data, cleavage_summary, fracture_summary, mohs_label, parting_summary,
};

/// The text a field shows when a material's own facts leave it empty.
pub const NOT_RECORDED: &str = "Not recorded";
/// The text the toughness field shows for a built-in material no source grades.
pub const NOT_GRADED: &str = "Not graded";
/// The source line of a custom material's own facts.
pub const ENTERED_BY_YOU: &str = "Entered by you";

/// The gem data a user entered for a custom material.
///
/// Every field is optional; an empty one reads "Not recorded". Cleavage, fracture and care are free text: a cutter's own stone rarely has
/// Miller indices to hand.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CustomGemData {
    /// The stored crystal system, independent of any fallback used to render the material.
    pub crystal_system: Option<CrystalSystem>,
    /// Mohs hardness as `(from, to)`.
    pub mohs: Option<(f32, f32)>,
    /// Toughness as `(from, to)`, in either order.
    pub toughness: Option<(Toughness, Toughness)>,
    /// Cleavage as the user wrote it ("Perfect basal {001}").
    pub cleavage: Option<String>,
    /// Fracture as the user wrote it.
    pub fracture: Option<String>,
    /// Care notes as the user wrote them.
    pub care: Option<String>,
    /// Where the user's figures come from.
    pub source: Option<String>,
}

/// One material's gem data as display text, the same shape for a built-in and a custom material.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct GemFacts {
    /// The Mohs figure or range: "7.5–8".
    pub hardness: Option<String>,
    /// The Mohs range as numbers, for the hardness bar and for sorting.
    pub hardness_range: Option<(f32, f32)>,
    /// The Knoop figure where a source gives one: "HK 610 (Knoop)".
    pub knoop: Option<String>,
    /// The toughness grade or range: "Fair to good". `None`: no published grade.
    pub toughness: Option<String>,
    /// The weaker end of the toughness on the scale `VeryPoor` 0 to `Exceptional` 5, for sorting.
    pub toughness_rank: Option<u8>,
    /// The cleavage: "Perfect basal {001}", or "None" for a material without any.
    pub cleavage: Option<String>,
    /// The cleavage strength for sorting and for the warning: [`CleavageStrength::NoCleavage`]
    /// for a material with no cleavage, [`CleavageStrength::Quality`] with the best direction
    /// present otherwise, and `None` when the cleavage is not recorded.
    pub cleavage_strength: Option<CleavageStrength>,
    /// The parting forms as text.
    pub parting: Option<String>,
    /// The fracture as text.
    pub fracture: Option<String>,
    /// The care notes, one sentence each.
    pub care: Vec<String>,
    /// Remarks the data keeps: the basis of a value taken over from the species or computed from
    /// cited figures, and the places where sources differ.
    pub notes: Vec<String>,
    /// The citations, deduplicated, in field order.
    pub sources: Vec<String>,
    /// Whether these are a custom material's own facts.
    pub user_entered: bool,
}

/// How strongly a material cleaves: no cleavage at all, or its strongest cleavage direction.
///
/// A material whose cleavage is not recorded has [`GemFacts::cleavage_strength`] `None`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CleavageStrength {
    /// The material has no cleavage ("None"); it is weaker than every cleavage quality.
    NoCleavage,
    /// The strongest cleavage direction of the material.
    Quality(CleavageQuality),
}

/// The position of a cleavage quality on the scale `VeryPoor` 0 to `Perfect` 7: a higher rank is
/// a stronger cleavage.
const fn quality_rank(quality: CleavageQuality) -> u8 {
    match quality {
        CleavageQuality::Perfect => 7,
        CleavageQuality::Good => 6,
        CleavageQuality::Distinct => 5,
        CleavageQuality::Moderate => 4,
        CleavageQuality::Imperfect => 3,
        CleavageQuality::Indistinct => 2,
        CleavageQuality::Poor => 1,
        CleavageQuality::VeryPoor => 0,
    }
}

/// Whether `text` starts with the word `word`, so "poor" matches "poor cleavage" but not
/// "poorly".
fn starts_with_word(text: &str, word: &str) -> bool {
    text.strip_prefix(word)
        .is_some_and(|rest| !rest.starts_with(char::is_alphabetic))
}

impl CleavageStrength {
    /// Reads the strength from free text a cutter entered, ignoring case and surrounding
    /// blanks: "none" or "no cleavage" at the start gives [`Self::NoCleavage`]; otherwise the
    /// leading quality word ("perfect", "good", "distinct", "moderate", "imperfect",
    /// "indistinct", "very poor" or "poor") gives [`Self::Quality`]. Any other text gives
    /// `None`.
    #[must_use]
    pub fn of_text(text: &str) -> Option<Self> {
        let text = text.trim().to_lowercase();
        if starts_with_word(&text, "none") || starts_with_word(&text, "no cleavage") {
            return Some(Self::NoCleavage);
        }
        let quality = if starts_with_word(&text, "very poor") {
            CleavageQuality::VeryPoor
        } else if starts_with_word(&text, "perfect") {
            CleavageQuality::Perfect
        } else if starts_with_word(&text, "good") {
            CleavageQuality::Good
        } else if starts_with_word(&text, "distinct") {
            CleavageQuality::Distinct
        } else if starts_with_word(&text, "moderate") {
            CleavageQuality::Moderate
        } else if starts_with_word(&text, "imperfect") {
            CleavageQuality::Imperfect
        } else if starts_with_word(&text, "indistinct") {
            CleavageQuality::Indistinct
        } else if starts_with_word(&text, "poor") {
            CleavageQuality::Poor
        } else {
            return None;
        };
        Some(Self::Quality(quality))
    }

    /// The quality rank (`VeryPoor` 0 to `Perfect` 7) of a cleaving material; `None` for a
    /// material without cleavage.
    #[must_use]
    pub const fn quality_rank(self) -> Option<u8> {
        match self {
            Self::NoCleavage => None,
            Self::Quality(quality) => Some(quality_rank(quality)),
        }
    }

    /// The cleavage sort key: -1.0 for a material without cleavage, else the quality rank.
    #[must_use]
    pub fn sort_key(self) -> f64 {
        match self {
            Self::NoCleavage => -1.0,
            Self::Quality(quality) => f64::from(quality_rank(quality)),
        }
    }
}

/// Whether the strongest cleavage direction is Perfect, Good or Distinct, so a front end shows
/// the cleavage warning.
///
/// A built-in material is judged on [`GemFacts::cleavage_strength`] (the best direction). A
/// custom material's free text is read by [`CleavageStrength::of_text`]. A material without
/// cleavage, with a weaker cleavage, or whose cleavage is not recorded gives `false`.
#[must_use]
pub fn cleavage_warns(facts: &GemFacts) -> bool {
    const DISTINCT_RANK: u8 = quality_rank(CleavageQuality::Distinct);
    facts
        .cleavage_strength
        .and_then(CleavageStrength::quality_rank)
        .is_some_and(|rank| rank >= DISTINCT_RANK)
}

/// The Stone tab chip's toughness text, `None` when no toughness is recorded.
///
/// "Toughness Poor" for one grade, "Toughness Fair–good" for a range (en dash, the second word
/// in lower case). The "(by direction)" note of a directional range stays on the details page.
#[must_use]
pub fn toughness_chip_text(facts: &GemFacts) -> Option<String> {
    let label = facts.toughness.as_deref()?;
    let label = label
        .strip_suffix(" (by direction)")
        .unwrap_or(label)
        .trim();
    if label.is_empty() {
        return None;
    }
    Some(match label.split_once(" to ") {
        Some((low, high)) => format!("Toughness {low}\u{2013}{}", high.to_lowercase()),
        None => format!("Toughness {label}"),
    })
}

/// The text of a derived value's basis note, which always starts with the word "Derived".
#[must_use]
pub fn derived_note(note: &str) -> String {
    if note.starts_with("Derived") {
        note.to_owned()
    } else {
        format!("Derived: {note}")
    }
}

/// `value` without surrounding blanks, `None` when nothing is left.
fn trimmed(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
}

/// Adds the citations of `sources` to `list`, skipping any already there.
fn add_sources(list: &mut Vec<String>, sources: &[GemSource]) {
    for source in sources {
        let citation = source.citation();
        if !list.contains(&citation) {
            list.push(citation);
        }
    }
}

/// Adds the citations of the notes about `field` to `list`.
fn add_note_sources(list: &mut Vec<String>, data: &GemData, field: GemField) {
    for note in data.notes.iter().filter(|note| note.field == field) {
        add_sources(list, note.sources);
    }
}

impl GemFacts {
    /// The facts of a built-in material. A value taken over from the species or computed from
    /// cited figures carries its basis note first in [`Self::notes`].
    #[must_use]
    pub fn from_built_in(data: &GemData) -> Self {
        let mut sources = Vec::new();
        add_sources(&mut sources, data.mohs.sources);
        if let Some(knoop) = &data.knoop {
            add_sources(&mut sources, knoop.sources);
        }
        add_note_sources(&mut sources, data, GemField::Hardness);
        if let Some(toughness) = &data.toughness {
            add_sources(&mut sources, toughness.sources);
        }
        add_note_sources(&mut sources, data, GemField::Toughness);
        if let Some(cleavage) = &data.cleavage {
            add_sources(&mut sources, cleavage.sources);
        }
        add_note_sources(&mut sources, data, GemField::Cleavage);
        if let Some(parting) = &data.parting {
            add_sources(&mut sources, parting.sources);
        }
        add_note_sources(&mut sources, data, GemField::Parting);
        if let Some(fracture) = &data.fracture {
            add_sources(&mut sources, fracture.sources);
        }
        add_note_sources(&mut sources, data, GemField::Fracture);
        for (_, care) in data.care {
            add_sources(&mut sources, care.sources);
        }
        add_note_sources(&mut sources, data, GemField::Care);

        let mut notes = Vec::new();
        match data.basis {
            GemBasis::Species => {}
            GemBasis::Inferred(note) => notes.push(note.to_owned()),
            GemBasis::Derived(note) => notes.push(derived_note(note)),
        }
        notes.extend(data.notes.iter().map(|note| note.text.to_owned()));

        Self {
            hardness: Some(mohs_label(data.mohs.value)),
            hardness_range: Some(data.mohs.value),
            knoop: data
                .knoop
                .as_ref()
                .map(|knoop| format!("HK {} (Knoop)", knoop.value)),
            toughness: data.toughness.as_ref().map(|t| t.value.label()),
            toughness_rank: data.toughness.as_ref().map(|t| t.value.low.rank()),
            cleavage: data.cleavage.as_ref().map(|c| cleavage_summary(c.value)),
            cleavage_strength: data.cleavage.as_ref().map(|cleavage| {
                cleavage
                    .value
                    .iter()
                    .map(|direction| direction.quality)
                    .max_by_key(|&quality| quality_rank(quality))
                    .map_or(CleavageStrength::NoCleavage, CleavageStrength::Quality)
            }),
            parting: data.parting.as_ref().map(|p| parting_summary(p.value)),
            fracture: data.fracture.as_ref().map(|f| fracture_summary(f.value)),
            care: data
                .care
                .iter()
                .map(|(_, care)| care.value.to_owned())
                .collect(),
            notes,
            sources,
            user_entered: false,
        }
    }

    /// The facts a user entered for a custom material. Its sources are "Entered by you" and the
    /// user's own source text.
    #[must_use]
    pub fn from_custom(data: &CustomGemData) -> Self {
        let mohs = data
            .mohs
            .filter(|(low, high)| low.is_finite() && high.is_finite())
            .map(|(low, high)| (low.min(high), low.max(high)));
        let toughness = data.toughness.map(|(first, second)| ToughnessRange {
            low: first.min(second),
            high: first.max(second),
            directional: false,
        });
        let mut facts = Self::custom_empty();
        facts.hardness = mohs.map(mohs_label);
        facts.hardness_range = mohs;
        facts.toughness = toughness.map(ToughnessRange::label);
        facts.toughness_rank = toughness.map(|range| range.low.rank());
        facts.cleavage = trimmed(data.cleavage.as_deref());
        facts.cleavage_strength = facts
            .cleavage
            .as_deref()
            .and_then(CleavageStrength::of_text);
        facts.fracture = trimmed(data.fracture.as_deref());
        facts.care = trimmed(data.care.as_deref()).into_iter().collect();
        if let Some(source) = trimmed(data.source.as_deref()) {
            facts.sources.push(source);
        }
        facts
    }

    /// The facts of a custom material with no gem data: every field empty, the source line
    /// "Entered by you".
    #[must_use]
    pub fn custom_empty() -> Self {
        Self {
            sources: vec![ENTERED_BY_YOU.to_owned()],
            user_entered: true,
            ..Self::default()
        }
    }

    /// The facts of the material called `name`: a custom material's own (`is_custom`, with its
    /// stored `custom` data, if any) or a built-in's. A name with no gem data gives empty facts.
    #[must_use]
    pub fn for_material(name: &str, is_custom: bool, custom: Option<&CustomGemData>) -> Self {
        if is_custom {
            return custom.map_or_else(Self::custom_empty, Self::from_custom);
        }
        built_in_gem_data(name).map_or_else(Self::default, Self::from_built_in)
    }

    /// Whether no field holds a value.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.hardness.is_none()
            && self.toughness.is_none()
            && self.cleavage.is_none()
            && self.parting.is_none()
            && self.fracture.is_none()
            && self.care.is_empty()
    }

    /// The hardness line: "{h} (Mohs)", and, when a Knoop figure is recorded, "about {h} (Mohs) ·
    /// HK 610 (Knoop)".
    #[must_use]
    pub fn hardness_line(&self) -> Option<String> {
        let hardness = self.hardness.as_deref()?;
        Some(self.knoop.as_ref().map_or_else(
            || format!("{hardness} (Mohs)"),
            |knoop| format!("about {hardness} (Mohs) \u{b7} {knoop}"),
        ))
    }

    /// The Stone tab card's summary: "Mohs {h} · {toughness} · {cleavage}", for example
    /// "Mohs 9 · Excellent · None".
    ///
    /// "Not recorded" only when [`Self::is_empty`] (no field holds a value). Otherwise each
    /// part prints its own placeholder: "Hardness not recorded" without a hardness, "Not
    /// graded" for a built-in material's missing toughness and "Not recorded" for a custom
    /// one's, and "Cleavage not recorded" without a cleavage.
    #[must_use]
    pub fn summary(&self) -> String {
        if self.is_empty() {
            return NOT_RECORDED.to_owned();
        }
        let hardness = self.hardness.as_deref().map_or_else(
            || "Hardness not recorded".to_owned(),
            |h| format!("Mohs {h}"),
        );
        let missing_toughness = if self.user_entered {
            NOT_RECORDED
        } else {
            NOT_GRADED
        };
        format!(
            "{hardness} \u{b7} {} \u{b7} {}",
            self.toughness.as_deref().unwrap_or(missing_toughness),
            self.cleavage.as_deref().unwrap_or("Cleavage not recorded"),
        )
    }
}
