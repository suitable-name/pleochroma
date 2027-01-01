//! The data of the built-in gem reference table: one entry per `GemMaterial::name`.
//!
//! Every value is typical for the species, carries the sources it comes from, and keeps the
//! source's own words where sources differ (a [`SourceNote`]). A field no gemological or
//! mineralogical source gives is empty (`None`), never filled in: the toughness of the glasses,
//! Benitoite, Titanite and Nanosital, the cleavage of Nanosital, and the cleavage and fracture of
//! GGG.
//!
//! Source keys: `gia_c("x")` is the GIA care page of gem x, `GIA_CH` the GIA Gem Cleaning and
//! Display Chart, `GG97` the Gems & Gemology 1997 table, `hom("x")` the Handbook of Mineralogy
//! page, `wm("X")` webmineral, `igs("x")` the International Gem Society article, `wp("X")`
//! Wikipedia, `GG26` the Gems & Gemology 2026 glass-ceramics study, `RJ16` the manufacturer's
//! text in Russian Jeweller 2016.

use super::{
    Cleavage, CleavageQuality, CrystalForm, Fracture, GemData, GemSource, Toughness, ToughnessRange,
};

/// A value with its sources and confidence: `cited!(High, value, [source, ...])`.
macro_rules! cited {
    ($confidence:ident, $value:expr, [$($source:expr),+ $(,)?]) => {
        Cited {
            value: $value,
            sources: &[$($source),+],
            confidence: Confidence::$confidence,
        }
    };
}

/// A source note: `note!(Field, "text", [source, ...])`.
macro_rules! note {
    ($field:ident, $text:expr, [$($source:expr),+ $(,)?]) => {
        SourceNote {
            field: GemField::$field,
            text: $text,
            sources: &[$($source),+],
        }
    };
}

/// The cleavage note of the quartz varieties (Quartz, Amethyst, Citrine, Ametrine).
macro_rules! quartz_cleavage_notes {
    () => {
        &[note!(
            Cleavage,
            "Rarely seen in practice. The Handbook of Mineralogy lists {10-11}, {01-11}, {10-10} and others; the first is shown.",
            [hom("quartz")]
        )]
    };
}

/// The hardness note of the garnets that the GIA care guide covers only as a family.
macro_rules! garnet_family_hardness_notes {
    () => {
        &[note!(
            Hardness,
            "The GIA care guide gives only the garnet family range of 6.5 to 7.5; the species range is from the GIA chart and the Handbook of Mineralogy.",
            [gia_c("garnet")]
        )]
    };
}

/// One care note: `care!(Topic, High, "text", [source, ...])`.
macro_rules! care {
    ($topic:ident, $confidence:ident, $text:expr, [$($source:expr),+ $(,)?]) => {
        (CareTopic::$topic, cited!($confidence, $text, [$($source),+]))
    };
}

/// Care notes of the three corundum-like gems that share the GIA sapphire wording
/// (`corundum_care!("sapphire")`).
macro_rules! corundum_care {
    ($slug:literal) => {
        &[
            care!(Heat, High, "Stable to heat and light.", [gia_c($slug)]),
            care!(
                Chemicals,
                High,
                "Stable to common chemicals; boric acid etches the surface, and fracture-filled, cavity-filled and dyed stones are attacked even by mild acids.",
                [gia_c($slug)]
            ),
            care!(
                Cleaning,
                High,
                "Steam and ultrasonic are usually safe for untreated, heat-treated and lattice-diffusion stones; filled or dyed stones take a damp cloth only.",
                [gia_c($slug)]
            ),
        ]
    };
}

/// Care notes of beryl's aquamarine and morganite (`beryl_care!("aquamarine")`).
macro_rules! beryl_care {
    ($slug:literal) => {
        &[
            care!(
                Heat,
                High,
                "Avoid heat; the color is stable in light.",
                [gia_c($slug)]
            ),
            care!(
                Chemicals,
                High,
                "Attacked by hydrofluoric acid.",
                [gia_c($slug)]
            ),
        ]
    };
}

/// Care notes of amethyst, citrine and ametrine (`quartz_care!("amethyst")`).
macro_rules! quartz_care {
    ($slug:literal) => {
        &[
            care!(
                ThermalShock,
                High,
                "Abrupt temperature change can fracture it.",
                [gia_c($slug)]
            ),
            care!(
                Light,
                High,
                "Color can fade with prolonged exposure to intense light.",
                [gia_c($slug)]
            ),
            care!(Heat, High, "Do not expose it to heat.", [gia_c($slug)]),
            care!(
                Chemicals,
                High,
                "Attacked by hydrofluoric acid, ammonium fluoride and alkaline solutions.",
                [gia_c($slug)]
            ),
            care!(
                Cleaning,
                High,
                "Steam cleaning is not recommended.",
                [gia_c($slug)]
            ),
        ]
    };
}

/// Care notes of the garnets that share the GIA garnet wording (`garnet_care!(High)`).
macro_rules! garnet_care {
    ($confidence:ident) => {
        &[
            care!(
                Chemicals,
                $confidence,
                "Attacked by hydrofluoric acid.",
                [gia_c("garnet")]
            ),
            care!(
                Cleaning,
                $confidence,
                "Steam cleaning is not recommended.",
                [gia_c("garnet")]
            ),
            care!(ThermalShock, $confidence, "Avoid thermal shock.", [GIA_CH]),
        ]
    };
}

/// Care notes of opal and the precious opals (`opal_care!(High)`).
macro_rules! opal_care {
    ($confidence:ident) => {
        &[
            care!(
                Heat,
                $confidence,
                "Heat from intense light can cause crazing.",
                [gia_c("opal")]
            ),
            care!(
                ThermalShock,
                $confidence,
                "High heat or sudden temperature change can fracture it.",
                [gia_c("opal")]
            ),
            care!(
                Chemicals,
                $confidence,
                "Attacked by hydrofluoric acid and caustic alkaline solutions.",
                [gia_c("opal")]
            ),
            care!(
                Cleaning,
                $confidence,
                "Clean only with warm soapy water.",
                [gia_c("opal")]
            ),
            care!(
                Cleaning,
                $confidence,
                "Some opal is porous, so avoid liquids.",
                [GIA_CH]
            ),
        ]
    };
}

/// The GIA care page of a gem (`gia_c("topaz")` is `gia.edu/topaz-care-cleaning`).
const fn gia_c(slug: &'static str) -> GemSource {
    GemSource::GiaCare(slug)
}

/// A Handbook of Mineralogy page, by PDF file stem.
const fn hom(stem: &'static str) -> GemSource {
    GemSource::HandbookOfMineralogy(stem)
}

/// A webmineral page, by file stem.
const fn wm(stem: &'static str) -> GemSource {
    GemSource::Webmineral(stem)
}

/// An International Gem Society article, by the gem part of its slug.
const fn igs(gem: &'static str) -> GemSource {
    GemSource::Igs(gem)
}

/// A Wikipedia article, by title with underscores.
const fn wp(title: &'static str) -> GemSource {
    GemSource::Wikipedia(title)
}

/// A Schott optical glass datasheet.
const fn schott(glass: &'static str) -> GemSource {
    GemSource::Schott(glass)
}

/// The GIA Gem Cleaning and Display Chart, rev. Oct 2018.
const GIA_CH: GemSource = GemSource::GiaChart2018;

/// Gems & Gemology, Winter 1997, Table 1.
const GG97: GemSource = GemSource::GemsGemology1997;

/// Gems & Gemology 62(2), Summer 2026, the glass-ceramics (Nanosital) study.
const GG26: GemSource = GemSource::GemsGemology2026;

/// The manufacturer's Nanosital text in Russian Jeweller, 13 July 2016.
const RJ16: GemSource = GemSource::RussianJeweller2016;

/// A single toughness grade.
const fn grade(toughness: Toughness) -> ToughnessRange {
    ToughnessRange {
        low: toughness,
        high: toughness,
        directional: false,
    }
}

/// A range of toughness grades, weaker grade first.
const fn grades(low: Toughness, high: Toughness) -> ToughnessRange {
    ToughnessRange {
        low,
        high,
        directional: false,
    }
}

/// A cleavage direction.
const fn cleave(
    quality: CleavageQuality,
    indices: &'static str,
    name: Option<&'static str>,
) -> Cleavage {
    Cleavage {
        quality,
        form: CrystalForm { indices, name },
        directions: None,
    }
}

/// A crystal form for a parting.
const fn form(indices: &'static str, name: Option<&'static str>) -> CrystalForm {
    CrystalForm { indices, name }
}

/// No cleavage.
const NO_CLEAVAGE: &[Cleavage] = &[];

/// Conchoidal fracture.
const CONCHOIDAL: &[Fracture] = &[Fracture::Conchoidal];

/// "Uneven to conchoidal".
const UNEVEN_CONCHOIDAL: &[Fracture] = &[Fracture::Uneven, Fracture::Conchoidal];

/// "Conchoidal to uneven".
const CONCHOIDAL_UNEVEN: &[Fracture] = &[Fracture::Conchoidal, Fracture::Uneven];

/// Imperfect basal cleavage of beryl.
const BERYL_CLEAVAGE: &[Cleavage] = &[cleave(CleavageQuality::Imperfect, "{0001}", Some("basal"))];

/// The chrysoberyl cleavage of Alexandrite and Chrysoberyl (Yellow).
const CHRYSOBERYL_CLEAVAGE: &[Cleavage] = &[
    cleave(CleavageQuality::Distinct, "{110}", None),
    cleave(CleavageQuality::Imperfect, "{010}", None),
    cleave(CleavageQuality::Poor, "{001}", None),
];

/// The quartz cleavage of Quartz, Amethyst, Citrine and Ametrine.
const QUARTZ_CLEAVAGE: &[Cleavage] = &[cleave(
    CleavageQuality::Poor,
    "{10-11}",
    Some("rhombohedral"),
)];

/// The quartz parting: a rhombohedral parting without indices in the source.
const QUARTZ_PARTING: &[CrystalForm] = &[form("", Some("rhombohedral"))];

/// The corundum partings of Sapphire and Ruby.
const CORUNDUM_PARTING: &[CrystalForm] = &[
    form("{0001}", Some("basal")),
    form("{10-11}", Some("rhombohedral")),
];

mod rows_1;
mod rows_2;
mod rows_3;

/// The built-in gem reference table: the exact `GemMaterial::name` and its data.
pub(super) static TABLE: &[(&str, GemData)] = &[
    rows_1::DIAMOND,
    rows_1::SAPPHIRE,
    rows_1::RUBY,
    rows_1::EMERALD,
    rows_1::ZIRCON,
    rows_1::ALEXANDRITE,
    rows_1::TOPAZ,
    rows_1::SPINEL,
    rows_1::QUARTZ,
    rows_1::TOURMALINE,
    rows_1::TANZANITE,
    rows_1::SYNTHETIC_MOISSANITE,
    rows_1::CUBIC_ZIRCONIA,
    rows_2::AQUAMARINE,
    rows_2::MORGANITE,
    rows_2::CHRYSOBERYL_YELLOW,
    rows_2::AMETHYST,
    rows_2::CITRINE,
    rows_2::AMETRINE,
    rows_2::PYROPE_GARNET,
    rows_2::ALMANDINE_GARNET,
    rows_2::SPESSARTINE_GARNET,
    rows_2::COLOR_CHANGE_GARNET_PYROPE_SPESSARTINE,
    rows_2::GROSSULAR_GARNET_TSAVORITE,
    rows_2::ANDRADITE_GARNET_DEMANTOID,
    rows_2::PERIDOT,
    rows_3::YAG,
    rows_3::GGG,
    rows_3::BENITOITE,
    rows_3::ANDALUSITE,
    rows_3::OPAL,
    rows_3::GLASS_N_BK7,
    rows_3::GLASS_F2,
    rows_3::RUTILE,
    rows_3::PRECIOUS_OPAL_WHITE,
    rows_3::PRECIOUS_OPAL_BLACK,
    rows_3::LABRADORITE,
    rows_3::MOONSTONE,
    rows_3::TITANITE_SPHENE,
    rows_3::NANOSITAL,
];
