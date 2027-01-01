//! Table rows of the built-in gem reference table: Aquamarine to Peridot: the beryls, the quartz varieties, the garnets and Peridot.

use super::{
    super::{
        CareTopic, Cited, CleavageQuality, Confidence, Fracture, GemBasis, GemData, GemField,
        MaterialOrigin, SourceNote, Toughness,
    },
    BERYL_CLEAVAGE, CHRYSOBERYL_CLEAVAGE, CONCHOIDAL, CONCHOIDAL_UNEVEN, GIA_CH, NO_CLEAVAGE,
    QUARTZ_CLEAVAGE, QUARTZ_PARTING, UNEVEN_CONCHOIDAL, cleave, form, gia_c, grade, grades, hom,
    wm,
};

/// The row of Aquamarine.
pub(super) const AQUAMARINE: (&str, GemData) = (
    "Aquamarine",
    GemData {
        origin: MaterialOrigin::Natural,
        species: "Beryl",
        mohs: cited!(
            High,
            (7.5, 8.0),
            [gia_c("aquamarine"), GIA_CH, hom("beryl")]
        ),
        knoop: None,
        toughness: Some(cited!(High, grade(Toughness::Good), [GIA_CH])),
        cleavage: Some(cited!(High, BERYL_CLEAVAGE, [hom("beryl")])),
        parting: None,
        fracture: Some(cited!(High, CONCHOIDAL_UNEVEN, [hom("beryl")])),
        care: beryl_care!("aquamarine"),
        notes: &[],
        basis: GemBasis::Species,
    },
);

/// The row of Morganite.
pub(super) const MORGANITE: (&str, GemData) = (
    "Morganite",
    GemData {
        origin: MaterialOrigin::Natural,
        species: "Beryl",
        mohs: cited!(High, (7.5, 8.0), [gia_c("morganite"), GIA_CH, hom("beryl")]),
        knoop: None,
        toughness: Some(cited!(High, grade(Toughness::Good), [GIA_CH])),
        cleavage: Some(cited!(High, BERYL_CLEAVAGE, [hom("beryl")])),
        parting: None,
        fracture: Some(cited!(High, CONCHOIDAL_UNEVEN, [hom("beryl")])),
        care: beryl_care!("morganite"),
        notes: &[],
        basis: GemBasis::Species,
    },
);

/// The row of Chrysoberyl (Yellow).
pub(super) const CHRYSOBERYL_YELLOW: (&str, GemData) = (
    "Chrysoberyl (Yellow)",
    GemData {
        origin: MaterialOrigin::Natural,
        species: "Chrysoberyl",
        mohs: cited!(High, (8.5, 8.5), [hom("chrysoberyl"), GIA_CH]),
        knoop: None,
        toughness: Some(cited!(
            High,
            grades(Toughness::Good, Toughness::Excellent),
            [GIA_CH]
        )),
        cleavage: Some(cited!(High, CHRYSOBERYL_CLEAVAGE, [hom("chrysoberyl")])),
        parting: None,
        fracture: Some(cited!(High, UNEVEN_CONCHOIDAL, [hom("chrysoberyl")])),
        care: &[care!(
            Heat,
            Medium,
            "Resists heat and chemicals.",
            [gia_c("alexandrite")]
        )],
        notes: &[],
        basis: GemBasis::Inferred(
            "Values of the chrysoberyl species; only the care note is taken from alexandrite.",
        ),
    },
);

/// The row of Amethyst.
pub(super) const AMETHYST: (&str, GemData) = (
    "Amethyst",
    GemData {
        origin: MaterialOrigin::Natural,
        species: "Quartz",
        mohs: cited!(High, (7.0, 7.0), [gia_c("amethyst"), hom("quartz")]),
        knoop: None,
        toughness: Some(cited!(High, grade(Toughness::Good), [gia_c("amethyst")])),
        cleavage: Some(cited!(High, QUARTZ_CLEAVAGE, [hom("quartz")])),
        parting: Some(cited!(High, QUARTZ_PARTING, [hom("quartz")])),
        fracture: Some(cited!(High, CONCHOIDAL, [hom("quartz")])),
        care: quartz_care!("amethyst"),
        notes: quartz_cleavage_notes!(),
        basis: GemBasis::Species,
    },
);

/// The row of Citrine.
pub(super) const CITRINE: (&str, GemData) = (
    "Citrine",
    GemData {
        origin: MaterialOrigin::Natural,
        species: "Quartz",
        mohs: cited!(High, (7.0, 7.0), [gia_c("citrine"), hom("quartz")]),
        knoop: None,
        toughness: Some(cited!(High, grade(Toughness::Good), [gia_c("citrine")])),
        cleavage: Some(cited!(High, QUARTZ_CLEAVAGE, [hom("quartz")])),
        parting: Some(cited!(High, QUARTZ_PARTING, [hom("quartz")])),
        fracture: Some(cited!(High, CONCHOIDAL, [hom("quartz")])),
        care: quartz_care!("citrine"),
        notes: quartz_cleavage_notes!(),
        basis: GemBasis::Species,
    },
);

/// The row of Ametrine.
pub(super) const AMETRINE: (&str, GemData) = (
    "Ametrine",
    GemData {
        origin: MaterialOrigin::Natural,
        species: "Quartz",
        mohs: cited!(High, (7.0, 7.0), [gia_c("ametrine"), hom("quartz")]),
        knoop: None,
        toughness: Some(cited!(High, grade(Toughness::Good), [gia_c("ametrine")])),
        cleavage: Some(cited!(High, QUARTZ_CLEAVAGE, [hom("quartz")])),
        parting: Some(cited!(High, QUARTZ_PARTING, [hom("quartz")])),
        fracture: Some(cited!(High, CONCHOIDAL, [hom("quartz")])),
        care: quartz_care!("ametrine"),
        notes: quartz_cleavage_notes!(),
        basis: GemBasis::Species,
    },
);

/// The row of Pyrope Garnet.
pub(super) const PYROPE_GARNET: (&str, GemData) = (
    "Pyrope Garnet",
    GemData {
        origin: MaterialOrigin::Natural,
        species: "Pyrope",
        mohs: cited!(High, (7.0, 7.5), [hom("Pyrope"), GIA_CH]),
        knoop: None,
        toughness: Some(cited!(
            High,
            grades(Toughness::Fair, Toughness::Good),
            [gia_c("garnet")]
        )),
        cleavage: Some(cited!(High, NO_CLEAVAGE, [hom("Pyrope")])),
        parting: None,
        fracture: Some(cited!(High, CONCHOIDAL, [hom("Pyrope")])),
        care: garnet_care!(High),
        notes: garnet_family_hardness_notes!(),
        basis: GemBasis::Species,
    },
);

/// The row of Almandine Garnet.
pub(super) const ALMANDINE_GARNET: (&str, GemData) = (
    "Almandine Garnet",
    GemData {
        origin: MaterialOrigin::Natural,
        species: "Almandine",
        mohs: cited!(High, (7.0, 7.5), [hom("almandine"), GIA_CH]),
        knoop: None,
        toughness: Some(cited!(
            High,
            grades(Toughness::Fair, Toughness::Good),
            [gia_c("garnet")]
        )),
        cleavage: Some(cited!(High, NO_CLEAVAGE, [hom("almandine")])),
        parting: Some(cited!(High, &[form("{110}", None)], [hom("almandine")])),
        fracture: Some(cited!(High, &[Fracture::Subconchoidal], [hom("almandine")])),
        care: garnet_care!(High),
        notes: garnet_family_hardness_notes!(),
        basis: GemBasis::Species,
    },
);

/// The row of Spessartine Garnet.
pub(super) const SPESSARTINE_GARNET: (&str, GemData) = (
    "Spessartine Garnet",
    GemData {
        origin: MaterialOrigin::Natural,
        species: "Spessartine",
        mohs: cited!(High, (7.0, 7.5), [hom("spessartine"), GIA_CH]),
        knoop: None,
        toughness: Some(cited!(
            High,
            grades(Toughness::Fair, Toughness::Good),
            [gia_c("garnet")]
        )),
        cleavage: Some(cited!(High, NO_CLEAVAGE, [hom("spessartine")])),
        parting: None,
        fracture: Some(cited!(High, UNEVEN_CONCHOIDAL, [hom("spessartine")])),
        care: garnet_care!(High),
        notes: garnet_family_hardness_notes!(),
        basis: GemBasis::Species,
    },
);

/// The row of Color-Change Garnet (Pyrope-Spessartine).
pub(super) const COLOR_CHANGE_GARNET_PYROPE_SPESSARTINE: (&str, GemData) = (
    "Color-Change Garnet (Pyrope-Spessartine)",
    GemData {
        origin: MaterialOrigin::Natural,
        species: "Pyrope-spessartine",
        mohs: cited!(
            Medium,
            (7.0, 7.5),
            [hom("Pyrope"), hom("spessartine"), gia_c("garnet")]
        ),
        knoop: None,
        toughness: Some(cited!(
            Medium,
            grades(Toughness::Fair, Toughness::Good),
            [gia_c("garnet")]
        )),
        cleavage: Some(cited!(
            Medium,
            NO_CLEAVAGE,
            [hom("Pyrope"), hom("spessartine")]
        )),
        parting: None,
        fracture: Some(cited!(
            Medium,
            CONCHOIDAL_UNEVEN,
            [hom("Pyrope"), hom("spessartine")]
        )),
        care: garnet_care!(Medium),
        notes: &[],
        basis: GemBasis::Inferred("Taken from the end-members pyrope and spessartine."),
    },
);

/// The row of Grossular Garnet (Tsavorite).
pub(super) const GROSSULAR_GARNET_TSAVORITE: (&str, GemData) = (
    "Grossular Garnet (Tsavorite)",
    GemData {
        origin: MaterialOrigin::Natural,
        species: "Grossular",
        mohs: cited!(
            High,
            (6.5, 7.5),
            [hom("grossular"), gia_c("garnet"), GIA_CH]
        ),
        knoop: None,
        toughness: Some(cited!(
            High,
            grades(Toughness::Fair, Toughness::Good),
            [gia_c("garnet")]
        )),
        cleavage: Some(cited!(High, NO_CLEAVAGE, [hom("grossular")])),
        parting: Some(cited!(High, &[form("{110}", None)], [hom("grossular")])),
        fracture: Some(cited!(High, UNEVEN_CONCHOIDAL, [hom("grossular")])),
        care: garnet_care!(High),
        notes: &[
            note!(
                Hardness,
                "The Handbook of Mineralogy gives 6.5 to 7 for grossular; the GIA range of 6.5 to 7.5, with tsavorite on the harder side, is shown.",
                [hom("grossular"), gia_c("garnet")]
            ),
            note!(
                Parting,
                "The parting is rarely observed.",
                [hom("grossular")]
            ),
        ],
        basis: GemBasis::Species,
    },
);

/// The row of Andradite Garnet (Demantoid).
pub(super) const ANDRADITE_GARNET_DEMANTOID: (&str, GemData) = (
    "Andradite Garnet (Demantoid)",
    GemData {
        origin: MaterialOrigin::Natural,
        species: "Andradite",
        mohs: cited!(High, (6.5, 7.0), [GIA_CH, hom("andradite")]),
        knoop: None,
        toughness: Some(cited!(
            High,
            grades(Toughness::Fair, Toughness::Good),
            [gia_c("garnet")]
        )),
        cleavage: Some(cited!(High, NO_CLEAVAGE, [hom("andradite")])),
        parting: None,
        fracture: Some(cited!(High, UNEVEN_CONCHOIDAL, [hom("andradite")])),
        care: &[
            care!(
                Cutting,
                High,
                "Softer than the other garnets.",
                [gia_c("garnet")]
            ),
            care!(
                Chemicals,
                High,
                "Attacked by hydrofluoric acid.",
                [gia_c("garnet")]
            ),
            care!(
                Cleaning,
                High,
                "Steam cleaning is not recommended.",
                [gia_c("garnet")]
            ),
            care!(
                Cleaning,
                High,
                "Avoid ultrasonic cleaning when liquid inclusions are present.",
                [GIA_CH]
            ),
            care!(ThermalShock, High, "Avoid thermal shock.", [GIA_CH]),
        ],
        notes: &[
            note!(
                Hardness,
                "The GIA care guide gives only the garnet family range of 6.5 to 7.5 and calls demantoid a bit softer; the species range is from the GIA chart and the Handbook of Mineralogy.",
                [gia_c("garnet")]
            ),
            note!(
                Care,
                "The GIA care guide says ultrasonic cleaning is usually safe except for fractured stones; the chart's liquid-inclusion caution is shown.",
                [gia_c("garnet"), GIA_CH]
            ),
        ],
        basis: GemBasis::Species,
    },
);

/// The row of Peridot.
pub(super) const PERIDOT: (&str, GemData) = (
    "Peridot",
    GemData {
        origin: MaterialOrigin::Natural,
        species: "Olivine",
        mohs: cited!(High, (6.5, 7.0), [gia_c("peridot"), hom("forsterite")]),
        knoop: None,
        toughness: Some(cited!(
            High,
            grades(Toughness::Fair, Toughness::Good),
            [gia_c("peridot")]
        )),
        cleavage: Some(cited!(
            High,
            &[
                cleave(CleavageQuality::Imperfect, "{010}", None),
                cleave(CleavageQuality::Imperfect, "{100}", None),
            ],
            [hom("forsterite")]
        )),
        parting: None,
        fracture: Some(cited!(High, CONCHOIDAL, [hom("forsterite")])),
        care: &[
            care!(
                ThermalShock,
                High,
                "Rapid or uneven heat can fracture it.",
                [gia_c("peridot")]
            ),
            care!(
                Chemicals,
                High,
                "Easily attacked by sulfuric acid, less easily by hydrochloric acid.",
                [gia_c("peridot")]
            ),
            care!(
                Cleaning,
                High,
                "Steam and ultrasonic are not recommended.",
                [gia_c("peridot")]
            ),
        ],
        notes: &[note!(
            Cleavage,
            "Sources differ: webmineral indexes the cleavage as {001} and {010}, a different axis setting; the Handbook of Mineralogy's {010} and {100} are shown.",
            [wm("Forsterite")]
        )],
        basis: GemBasis::Species,
    },
);
