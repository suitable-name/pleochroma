//! The Material Reference table: one [`ReferenceRow`] per catalogue material.
//!
//! It adds sorting, filtering and the tab-separated copy text. Rows are plain owned data; each
//! front end maps them to its own row type.

use std::cmp::Ordering;

use pleochroma::optics::materials::{GemMaterial, OpticalCharacter, variants::face_up_swatch};
use pleochroma_cut_core::material::{
    GemData, MaterialCatalogue, MaterialEntry, MaterialKind, MaterialLookup, MaterialOrigin,
    built_in_gem_data,
};

use super::{
    detail::birefringence_at_d,
    facts::{CleavageStrength, CustomGemData, GemFacts},
    text::{self, DASH},
};

/// The stone width, in millimeters, a row's swatch is evaluated at.
const SWATCH_STONE_WIDTH_MM: f64 = 7.0;

/// What a material is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    /// A natural gem material.
    Natural,
    /// A laboratory-grown crystal.
    Synthetic,
    /// A glass.
    Glass,
    /// A material of the user's own.
    Custom,
}

impl Origin {
    /// The mini-chip beside the name: "Synthetic", "Glass", "Mine", and an empty string for a
    /// natural material.
    #[must_use]
    pub const fn tag(self) -> &'static str {
        match self {
            Self::Natural => "",
            Self::Synthetic => "Synthetic",
            Self::Glass => "Glass",
            Self::Custom => "Mine",
        }
    }

    /// The origin of a material: a material of the user's own is [`Origin::Custom`]; a built-in
    /// takes the origin of its gem `data`, and a built-in without gem data is [`Origin::Natural`].
    /// The table row and the details header both read it, so they never disagree.
    #[must_use]
    pub const fn of(is_custom: bool, data: Option<&GemData>) -> Self {
        if is_custom {
            return Self::Custom;
        }
        match data {
            Some(data) => match data.origin {
                MaterialOrigin::Natural => Self::Natural,
                MaterialOrigin::Synthetic => Self::Synthetic,
                MaterialOrigin::Glass => Self::Glass,
            },
            None => Self::Natural,
        }
    }
}

impl From<MaterialOrigin> for Origin {
    fn from(origin: MaterialOrigin) -> Self {
        match origin {
            MaterialOrigin::Natural => Self::Natural,
            MaterialOrigin::Synthetic => Self::Synthetic,
            MaterialOrigin::Glass => Self::Glass,
        }
    }
}

/// A table column.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Column {
    /// The material's name.
    Name,
    /// The crystal system.
    CrystalSystem,
    /// The optic character.
    OpticCharacter,
    /// The refractive index `n_D` of the base curve.
    Ri,
    /// The birefringence.
    Birefringence,
    /// The dispersion, in the row's chosen scale.
    Dispersion,
    /// The specific gravity.
    SpecificGravity,
    /// The Mohs hardness.
    Hardness,
    /// The toughness.
    Toughness,
    /// The cleavage.
    Cleavage,
}

/// A filter chip of the table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Filter {
    /// Every material.
    All,
    /// Natural materials.
    Natural,
    /// Synthetic crystals.
    Synthetic,
    /// Glasses.
    Glass,
    /// The user's own materials.
    Custom,
}

impl Filter {
    /// Whether a row of `origin` passes this filter.
    #[must_use]
    pub fn admits(self, origin: Origin) -> bool {
        match self {
            Self::All => true,
            Self::Natural => origin == Origin::Natural,
            Self::Synthetic => origin == Origin::Synthetic,
            Self::Glass => origin == Origin::Glass,
            Self::Custom => origin == Origin::Custom,
        }
    }
}

/// Which dispersion convention the table's Dispersion column shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DispersionScale {
    /// `n(430.8 nm) - n(686.7 nm)`, the figure gem references print.
    BG,
    /// `n(486.1 nm) - n(656.3 nm)`, the optical figure the Material Editor uses.
    FC,
}

impl DispersionScale {
    /// The heading of the Dispersion column for this scale: "Disp. (B–G)".
    #[must_use]
    pub const fn column_label(self) -> &'static str {
        match self {
            Self::BG => "Disp. (B\u{2013}G)",
            Self::FC => "Disp. (F\u{2013}C)",
        }
    }
}

/// The numeric sort keys of a row. A key a material has no value for is `None`, and such a row
/// sorts after every row that has one, in either direction. Keys are never NaN.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct SortKeys {
    /// `n_D` of the base curve.
    pub ri: Option<f64>,
    /// The birefringence magnitude at the D line, from the material's index curves, 0.0 for
    /// an isotropic material, so a stone without birefringence sorts first under lowest
    /// birefringence first.
    pub birefringence: Option<f64>,
    /// The B-G dispersion.
    pub dispersion_bg: Option<f64>,
    /// The F-C dispersion, the Dispersion sort key under `DispersionScale::FC`.
    pub dispersion_fc: Option<f64>,
    /// The specific gravity; `None` when none is recorded or the figure is not usable (zero,
    /// negative or not a number).
    pub sg: Option<f64>,
    /// The upper end of the Mohs range, the primary hardness key.
    pub hardness_high: Option<f64>,
    /// The lower end of the Mohs range, the hardness tie-break.
    pub hardness_low: Option<f64>,
    /// The weaker end of the toughness, the primary toughness key.
    pub toughness_low: Option<f64>,
    /// The stronger end of the toughness, the toughness tie-break.
    pub toughness_high: Option<f64>,
    /// The cleavage sort key: -1.0 for a material without cleavage, else the strongest cleavage
    /// quality's rank (`VeryPoor` 0 to `Perfect` 7); `None` when the cleavage is not recorded.
    pub cleavage: Option<f64>,
}

/// One row of the reference table.
#[derive(Debug, Clone, PartialEq)]
pub struct ReferenceRow {
    /// The material's name.
    pub name: String,
    /// Natural, synthetic, glass or the user's own.
    pub origin: Origin,
    /// The mineral species ("Corundum"); empty for a custom material.
    pub species: String,
    /// The face-up D65 color at 7 mm, sRGB.
    pub swatch: [u8; 3],
    /// The recorded crystal system, or "Not recorded" for a custom material without one.
    pub crystal_system: String,
    /// The optic character: "Uniaxial (−)", "Biaxial (+)", "Isotropic".
    pub optic_character: String,
    /// `n_D` of the base curve (`n_o`, or `n_beta` for a biaxial material), three decimals.
    pub ri_text: String,
    /// The birefringence at the D line, from the material's index curves, to three decimals,
    /// or "None" for an isotropic material.
    pub birefringence_text: String,
    /// The B-G dispersion to three decimals.
    pub dispersion_bg_text: String,
    /// The F-C dispersion to three decimals.
    pub dispersion_fc_text: String,
    /// The specific gravity to two decimals, or a dash when none is recorded or the figure is
    /// not usable (zero, negative or not a number).
    pub sg_text: String,
    /// Hardness, toughness, cleavage and the rest of the gem data.
    pub gem: GemFacts,
    /// The numeric sort keys.
    pub sort: SortKeys,
    /// The folded search key: the name, species, crystal system, optic character and cleavage
    /// text in lowercase, with an ASCII hyphen-minus written as the minus sign U+2212, joined
    /// by U+0000 so a query cannot match across two fields. Derived from the other fields;
    /// never shown.
    pub(crate) search_key: String,
}

/// `value`, or a dash when the field is empty.
fn or_dash(value: Option<&str>) -> &str {
    value.unwrap_or(DASH)
}

/// A copy-table cell: `text` itself, or, when it holds a tab, carriage return or line feed,
/// a copy where each run of those characters is one space.
fn tsv_cell(text: &str) -> std::borrow::Cow<'_, str> {
    if !text.chars().any(|ch| matches!(ch, '\t' | '\r' | '\n')) {
        return std::borrow::Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    let mut in_break = false;
    for ch in text.chars() {
        if matches!(ch, '\t' | '\r' | '\n') {
            if !in_break {
                out.push(' ');
                in_break = true;
            }
        } else {
            out.push(ch);
            in_break = false;
        }
    }
    std::borrow::Cow::Owned(out)
}

/// A specific gravity that can be shown and compared: finite and positive.
///
/// A figure that is not recorded, zero, negative or not a number gives `None` and reads "Not
/// recorded" (a dash in the table).
pub(crate) fn usable_sg(sg: Option<f64>) -> Option<f64> {
    sg.filter(|value| value.is_finite() && *value > 0.0)
}

/// The sort keys of one material.
fn sort_keys(
    entry: &MaterialEntry,
    gem: &GemMaterial,
    facts: &GemFacts,
    toughness_high: Option<u8>,
) -> SortKeys {
    SortKeys {
        ri: Some(entry.ri_d),
        birefringence: Some(f64::from(birefringence_at_d(gem))),
        dispersion_bg: Some(f64::from(gem.dispersion.delta_b_g())),
        dispersion_fc: Some(f64::from(gem.dispersion.delta_f_c())),
        sg: usable_sg(entry.sg),
        hardness_high: facts.hardness_range.map(|(_, high)| f64::from(high)),
        hardness_low: facts.hardness_range.map(|(low, _)| f64::from(low)),
        toughness_low: facts.toughness_rank.map(f64::from),
        toughness_high: toughness_high.map(f64::from),
        cleavage: facts.cleavage_strength.map(CleavageStrength::sort_key),
    }
}

/// The stronger end of a built-in material's toughness on the scale 0 to 5.
fn built_in_toughness_high(data: Option<&GemData>) -> Option<u8> {
    data?.toughness.as_ref().map(|t| t.value.high.rank())
}

/// The stronger end of a custom material's toughness on the scale 0 to 5.
fn custom_toughness_high(data: Option<&CustomGemData>) -> Option<u8> {
    data?
        .toughness
        .map(|(first, second)| first.max(second).rank())
}

/// Builds the row of one catalogue entry.
fn build_row(
    entry: &MaterialEntry,
    gem: &GemMaterial,
    custom_gem: &[(String, CustomGemData)],
) -> ReferenceRow {
    let is_custom = entry.kind == MaterialKind::Custom;
    let custom_data = custom_gem
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case(&entry.name))
        .map(|(_, data)| data);
    let built_in = if is_custom {
        None
    } else {
        built_in_gem_data(&entry.name)
    };
    let (facts, toughness_high) = if is_custom {
        (
            GemFacts::for_material(&entry.name, true, custom_data),
            custom_toughness_high(custom_data),
        )
    } else {
        (
            built_in.map_or_else(GemFacts::default, GemFacts::from_built_in),
            built_in_toughness_high(built_in),
        )
    };
    let origin = Origin::of(is_custom, built_in);
    let swatch = face_up_swatch(
        &gem.absorption,
        gem.absorption_unit,
        SWATCH_STONE_WIDTH_MM,
        gem,
    )
    .srgb;
    let birefringence_text = if gem.optical_character == OpticalCharacter::Isotropic {
        text::NONE_TEXT.to_owned()
    } else {
        format!("{:.3}", birefringence_at_d(gem))
    };
    let sort = sort_keys(entry, gem, &facts, toughness_high);
    let name = entry.name.clone();
    let species = built_in.map_or_else(String::new, |data| data.species.to_owned());
    let crystal_system = text::crystal_system_text(gem, is_custom, custom_data).to_owned();
    let optic_character = text::optic_character_text(gem.optical_character).to_owned();
    let search_key = folded_search_key(
        &name,
        &species,
        &crystal_system,
        &optic_character,
        facts.cleavage.as_deref(),
    );
    ReferenceRow {
        name,
        origin,
        species,
        swatch,
        crystal_system,
        optic_character,
        ri_text: format!("{:.3}", entry.ri_d),
        birefringence_text,
        dispersion_bg_text: text::dispersion_chip_text(gem),
        dispersion_fc_text: text::dispersion_fc_text(gem),
        sg_text: usable_sg(entry.sg).map_or_else(|| DASH.to_owned(), |sg| format!("{sg:.2}")),
        gem: facts,
        sort,
        search_key,
    }
}

/// The rows of every material in `catalogue`, in the catalogue's order.
///
/// Built-ins come first, then the user's own materials by name. A material `lookup` cannot
/// resolve has no row. `custom_gem` holds the gem data of custom materials by name; a custom material without an entry reads
/// "Not recorded".
#[must_use]
pub fn reference_rows(
    catalogue: &MaterialCatalogue,
    lookup: &dyn MaterialLookup,
    custom_gem: &[(String, CustomGemData)],
) -> Vec<ReferenceRow> {
    catalogue
        .entries()
        .iter()
        .filter_map(|entry| {
            let gem = lookup.lookup(&entry.name)?;
            Some(build_row(entry, &gem, custom_gem))
        })
        .collect()
}

/// `order` reversed when `descending`.
const fn directed(order: Ordering, descending: bool) -> Ordering {
    if descending { order.reverse() } else { order }
}

/// Compares two optional keys: a present key before an absent one in either direction, present
/// keys by value (reversed when `descending`).
fn missing_last(first: Option<f64>, second: Option<f64>, descending: bool) -> Ordering {
    match (first, second) {
        (Some(a), Some(b)) => directed(a.total_cmp(&b), descending),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    }
}

/// Case-insensitive text order: each character is compared at its lowercase mapping, with no
/// string allocated.
pub(crate) fn cmp_ignore_case(first: &str, second: &str) -> Ordering {
    let mut left = first.chars().flat_map(char::to_lowercase);
    let mut right = second.chars().flat_map(char::to_lowercase);
    loop {
        match (left.next(), right.next()) {
            (Some(a), Some(b)) => {
                if a != b {
                    return a.cmp(&b);
                }
            }
            (Some(_), None) => return Ordering::Greater,
            (None, Some(_)) => return Ordering::Less,
            (None, None) => return Ordering::Equal,
        }
    }
}

/// Names, case-insensitively, then exactly.
fn name_order(first: &ReferenceRow, second: &ReferenceRow) -> Ordering {
    cmp_ignore_case(&first.name, &second.name).then_with(|| first.name.cmp(&second.name))
}

/// The primary and the secondary numeric keys of `row` for `column`; the Dispersion column
/// uses the figure of `scale`.
const fn numeric_keys(
    row: &ReferenceRow,
    column: Column,
    scale: DispersionScale,
) -> (Option<f64>, Option<f64>) {
    let sort = &row.sort;
    match column {
        Column::Ri => (sort.ri, None),
        Column::Birefringence => (sort.birefringence, None),
        Column::Dispersion => match scale {
            DispersionScale::BG => (sort.dispersion_bg, None),
            DispersionScale::FC => (sort.dispersion_fc, None),
        },
        Column::SpecificGravity => (sort.sg, None),
        Column::Hardness => (sort.hardness_high, sort.hardness_low),
        Column::Toughness => (sort.toughness_low, sort.toughness_high),
        Column::Cleavage => (sort.cleavage, None),
        Column::Name | Column::CrystalSystem | Column::OpticCharacter => (None, None),
    }
}

/// How `first` and `second` compare in `column` (the Dispersion column under `scale`), ending
/// in the name order.
fn compare(
    first: &ReferenceRow,
    second: &ReferenceRow,
    column: Column,
    descending: bool,
    scale: DispersionScale,
) -> Ordering {
    let by_column = match column {
        Column::Name => return directed(name_order(first, second), descending),
        Column::CrystalSystem => directed(
            cmp_ignore_case(&first.crystal_system, &second.crystal_system),
            descending,
        ),
        Column::OpticCharacter => directed(
            cmp_ignore_case(&first.optic_character, &second.optic_character),
            descending,
        ),
        _ => {
            let (a_primary, a_secondary) = numeric_keys(first, column, scale);
            let (b_primary, b_secondary) = numeric_keys(second, column, scale);
            missing_last(a_primary, b_primary, descending)
                .then_with(|| missing_last(a_secondary, b_secondary, descending))
        }
    };
    by_column.then_with(|| name_order(first, second))
}

/// Sorts `rows` by `column`; the Dispersion column sorts by the figure of `scale`.
///
/// Ties fall to the column's secondary key (hardness: the low end of the range; toughness: the
/// stronger end), then to the name, so the order is total and the same on every platform. A row
/// with no value in the column sorts last, ascending or descending.
pub fn sort_rows(
    rows: &mut [ReferenceRow],
    column: Column,
    descending: bool,
    scale: DispersionScale,
) {
    rows.sort_by(|first, second| compare(first, second, column, descending, scale));
}

/// `text` folded for the search: lowercase, with an ASCII hyphen-minus written as the minus
/// sign U+2212 that the optic character texts use, so a typed "uniaxial (-)" finds
/// "Uniaxial (−)" and "n-bk7" still finds "N-BK7".
pub(crate) fn search_fold(text: &str) -> String {
    text.to_lowercase().replace('-', "\u{2212}")
}

/// The search key of one row: its name, species, crystal system, optic character and cleavage
/// text, each folded by `search_fold`, joined by U+0000 so a query cannot match across two
/// fields.
fn folded_search_key(
    name: &str,
    species: &str,
    crystal_system: &str,
    optic_character: &str,
    cleavage: Option<&str>,
) -> String {
    [
        name,
        species,
        crystal_system,
        optic_character,
        cleavage.unwrap_or(""),
    ]
    .map(search_fold)
    .join("\u{0}")
}

/// Whether `row` matches the folded `needle`: a substring of the folded name, species, crystal
/// system, optic character or cleavage text of the row. [`filter_rows`] excludes the separator
/// from the needle before scanning the rows.
fn matches_query(row: &ReferenceRow, needle: &str) -> bool {
    row.search_key.contains(needle)
}

/// The rows that pass `filter` and match `query`, in the order of `rows`.
///
/// A row matches when its name, species, crystal system, optic character or cleavage text
/// contains `query` (case-insensitive substring; a typed hyphen-minus matches the optic sign's
/// minus sign). Literal NUL is reserved for field boundaries and never matches. A blank
/// query admits every row.
#[must_use]
pub fn filter_rows<'a>(
    rows: &'a [ReferenceRow],
    filter: Filter,
    query: &str,
) -> Vec<&'a ReferenceRow> {
    // U+0000 separates fields in the key. A literal separator must never bridge them.
    if query.contains('\0') {
        return Vec::new();
    }
    let needle = search_fold(query.trim());
    rows.iter()
        .filter(|row| filter.admits(row.origin))
        .filter(|row| needle.is_empty() || matches_query(row, &needle))
        .collect()
}

/// How many rows each filter chip admits, in the order All, Natural, Synthetic, Glass, Custom.
#[must_use]
pub fn filter_counts<'a>(rows: impl IntoIterator<Item = &'a ReferenceRow>) -> [usize; 5] {
    let mut counts = [0; 5];
    for row in rows {
        counts[0] += 1;
        let slot = match row.origin {
            Origin::Natural => 1,
            Origin::Synthetic => 2,
            Origin::Glass => 3,
            Origin::Custom => 4,
        };
        counts[slot] += 1;
    }
    counts
}

/// The tab-separated text of `rows`, header first, one line per row (Copy Table, the CLI).
///
/// The Dispersion column holds the figure of `scale` and says so in its heading; a value that is not
/// recorded is a dash. A tab or line break inside a value becomes a space, so each row stays one
/// line of ten cells.
#[must_use]
pub fn table_text(rows: &[&ReferenceRow], scale: DispersionScale) -> String {
    let header = [
        text::column_label(Column::Name),
        text::column_label(Column::CrystalSystem),
        text::column_label(Column::OpticCharacter),
        text::column_label(Column::Ri),
        text::column_label(Column::Birefringence),
        scale.column_label(),
        text::column_label(Column::SpecificGravity),
        text::column_label(Column::Hardness),
        text::column_label(Column::Toughness),
        text::column_label(Column::Cleavage),
    ];
    let header: Vec<std::borrow::Cow<'_, str>> = header.into_iter().map(tsv_cell).collect();
    let mut out = header.join("\t");
    out.push('\n');
    for row in rows {
        let dispersion = match scale {
            DispersionScale::BG => &row.dispersion_bg_text,
            DispersionScale::FC => &row.dispersion_fc_text,
        };
        let fields = [
            row.name.as_str(),
            row.crystal_system.as_str(),
            row.optic_character.as_str(),
            row.ri_text.as_str(),
            row.birefringence_text.as_str(),
            dispersion.as_str(),
            row.sg_text.as_str(),
            or_dash(row.gem.hardness.as_deref()),
            or_dash(row.gem.toughness.as_deref()),
            or_dash(row.gem.cleavage.as_deref()),
        ];
        let fields: Vec<std::borrow::Cow<'_, str>> = fields.into_iter().map(tsv_cell).collect();
        out.push_str(&fields.join("\t"));
        out.push('\n');
    }
    out
}
