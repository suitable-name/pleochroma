//! Table rows of the built-in gem reference table: Diamond to Cubic Zirconia.

use super::{
    super::{
        CareTopic, Cited, Cleavage, CleavageQuality, Confidence, CrystalForm, Fracture, GemBasis,
        GemData, GemField, MaterialOrigin, SourceNote, Toughness, ToughnessRange,
    },
    BERYL_CLEAVAGE, CHRYSOBERYL_CLEAVAGE, CONCHOIDAL, CONCHOIDAL_UNEVEN, CORUNDUM_PARTING, GG97,
    GIA_CH, NO_CLEAVAGE, QUARTZ_CLEAVAGE, QUARTZ_PARTING, UNEVEN_CONCHOIDAL, cleave, form, gia_c,
    grade, grades, hom, wm, wp,
};

/// The row of Diamond.
pub(super) const DIAMOND: (&str, GemData) = (
    "Diamond",
    GemData {
        origin: MaterialOrigin::Natural,
        species: "Diamond",
        mohs: cited!(High, (10.0, 10.0), [hom("diamond"), GG97]),
        knoop: None,
        toughness: Some(cited!(
            High,
            ToughnessRange {
                low: Toughness::Good,
                high: Toughness::Exceptional,
                directional: true,
            },
            [GIA_CH]
        )),
        cleavage: Some(cited!(
            High,
            &[Cleavage {
                quality: CleavageQuality::Perfect,
                form: CrystalForm {
                    indices: "{111}",
                    name: Some("octahedral"),
                },
                directions: Some(4),
            }],
            [hom("diamond"), wm("Diamond")]
        )),
        parting: None,
        fracture: Some(cited!(High, CONCHOIDAL, [hom("diamond"), wm("Diamond")])),
        care: &[
            care!(
                ThermalShock,
                High,
                "Sudden extreme temperature change can crack it.",
                [GIA_CH]
            ),
            care!(Cutting, High, "Chips at thin girdles and points.", [GIA_CH]),
        ],
        notes: &[],
        basis: GemBasis::Species,
    },
);

/// The row of Sapphire.
pub(super) const SAPPHIRE: (&str, GemData) = (
    "Sapphire",
    GemData {
        origin: MaterialOrigin::Natural,
        species: "Corundum",
        mohs: cited!(
            High,
            (9.0, 9.0),
            [gia_c("sapphire"), hom("corundum"), GIA_CH]
        ),
        knoop: None,
        toughness: Some(cited!(
            High,
            grade(Toughness::Excellent),
            [gia_c("sapphire")]
        )),
        cleavage: Some(cited!(
            High,
            NO_CLEAVAGE,
            [hom("corundum"), gia_c("sapphire")]
        )),
        parting: Some(cited!(High, CORUNDUM_PARTING, [hom("corundum")])),
        fracture: Some(cited!(High, UNEVEN_CONCHOIDAL, [hom("corundum")])),
        care: corundum_care!("sapphire"),
        notes: &[],
        basis: GemBasis::Species,
    },
);

/// The row of Ruby.
pub(super) const RUBY: (&str, GemData) = (
    "Ruby",
    GemData {
        origin: MaterialOrigin::Natural,
        species: "Corundum",
        mohs: cited!(High, (9.0, 9.0), [gia_c("ruby"), hom("corundum"), GIA_CH]),
        knoop: None,
        toughness: Some(cited!(High, grade(Toughness::Excellent), [gia_c("ruby")])),
        cleavage: Some(cited!(High, NO_CLEAVAGE, [hom("corundum"), gia_c("ruby")])),
        parting: Some(cited!(High, CORUNDUM_PARTING, [hom("corundum")])),
        fracture: Some(cited!(High, UNEVEN_CONCHOIDAL, [hom("corundum")])),
        care: corundum_care!("ruby"),
        notes: &[],
        basis: GemBasis::Species,
    },
);

/// The row of Emerald.
pub(super) const EMERALD: (&str, GemData) = (
    "Emerald",
    GemData {
        origin: MaterialOrigin::Natural,
        species: "Beryl",
        mohs: cited!(High, (7.5, 8.0), [gia_c("emerald"), hom("beryl")]),
        knoop: None,
        toughness: Some(cited!(
            High,
            grades(Toughness::Fair, Toughness::Good),
            [gia_c("emerald")]
        )),
        cleavage: Some(cited!(High, BERYL_CLEAVAGE, [hom("beryl")])),
        parting: None,
        fracture: Some(cited!(High, CONCHOIDAL_UNEVEN, [hom("beryl")])),
        care: &[
            care!(
                Heat,
                High,
                "Heat can extend existing fractures.",
                [gia_c("emerald")]
            ),
            care!(
                Chemicals,
                High,
                "Light and chemicals can alter the fillers used in surface-reaching fractures.",
                [gia_c("emerald")]
            ),
            care!(
                Cleaning,
                High,
                "Risky to clean with steam or ultrasonic; use warm soapy water.",
                [gia_c("emerald")]
            ),
        ],
        notes: &[note!(
            Toughness,
            "Sources differ: the GIA chart grades emerald poor to good; the care guide's fair to good is shown.",
            [GIA_CH]
        )],
        basis: GemBasis::Species,
    },
);

/// The row of Zircon.
pub(super) const ZIRCON: (&str, GemData) = (
    "Zircon",
    GemData {
        origin: MaterialOrigin::Natural,
        species: "Zircon",
        mohs: cited!(High, (6.0, 7.5), [gia_c("zircon"), hom("zircon")]),
        knoop: None,
        toughness: Some(cited!(
            High,
            grades(Toughness::Fair, Toughness::Good),
            [gia_c("zircon")]
        )),
        cleavage: Some(cited!(
            High,
            &[
                cleave(CleavageQuality::Indistinct, "{110}", None),
                cleave(CleavageQuality::Indistinct, "{111}", None),
            ],
            [hom("zircon")]
        )),
        parting: None,
        fracture: Some(cited!(High, CONCHOIDAL, [hom("zircon")])),
        care: &[
            care!(
                Cutting,
                High,
                "Brittle: avoid hard rubbing and blows; it can abrade.",
                [gia_c("zircon")]
            ),
            care!(
                Heat,
                High,
                "Heat can alter the color of some zircon.",
                [gia_c("zircon")]
            ),
            care!(
                Cleaning,
                High,
                "Steam and ultrasonic are not recommended.",
                [gia_c("zircon")]
            ),
        ],
        notes: &[note!(
            Toughness,
            "Sources differ: the GIA chart grades heat-treated zircon poor to fair; the care guide's fair to good is shown.",
            [GIA_CH]
        )],
        basis: GemBasis::Species,
    },
);

/// The row of Alexandrite.
pub(super) const ALEXANDRITE: (&str, GemData) = (
    "Alexandrite",
    GemData {
        origin: MaterialOrigin::Natural,
        species: "Chrysoberyl",
        mohs: cited!(High, (8.5, 8.5), [gia_c("alexandrite"), hom("chrysoberyl")]),
        knoop: None,
        toughness: Some(cited!(
            High,
            grade(Toughness::Excellent),
            [gia_c("alexandrite")]
        )),
        cleavage: Some(cited!(High, CHRYSOBERYL_CLEAVAGE, [hom("chrysoberyl")])),
        parting: None,
        fracture: Some(cited!(High, UNEVEN_CONCHOIDAL, [hom("chrysoberyl")])),
        care: &[
            care!(
                Heat,
                High,
                "Resists heat, light and common chemicals.",
                [gia_c("alexandrite")]
            ),
            care!(
                Cleaning,
                High,
                "Steam and ultrasonic are usually safe; fracture-filled stones take warm soapy water only.",
                [gia_c("alexandrite")]
            ),
        ],
        notes: &[
            note!(
                Cleavage,
                "Sources differ: GIA reports no cleavage for alexandrite; the Handbook of Mineralogy's cleavage for chrysoberyl is shown.",
                [gia_c("alexandrite")]
            ),
            note!(
                Toughness,
                "Sources differ: the GIA chart grades chrysoberyl good to excellent; the care guide's excellent is shown.",
                [GIA_CH]
            ),
        ],
        basis: GemBasis::Species,
    },
);

/// The row of Topaz.
pub(super) const TOPAZ: (&str, GemData) = (
    "Topaz",
    GemData {
        origin: MaterialOrigin::Natural,
        species: "Topaz",
        mohs: cited!(High, (8.0, 8.0), [gia_c("topaz"), GIA_CH, hom("topaz")]),
        knoop: None,
        toughness: Some(cited!(High, grade(Toughness::Poor), [gia_c("topaz")])),
        cleavage: Some(cited!(
            High,
            &[cleave(CleavageQuality::Perfect, "{001}", Some("basal"))],
            [hom("topaz")]
        )),
        parting: None,
        fracture: Some(cited!(
            High,
            &[Fracture::Subconchoidal, Fracture::Uneven],
            [hom("topaz")]
        )),
        care: &[
            care!(
                Cutting,
                High,
                "The cleavage needs special care in cutting, polishing and mounting.",
                [gia_c("topaz")]
            ),
            care!(
                ThermalShock,
                High,
                "High heat or sudden temperature change can cause breaks; a hard blow might split it.",
                [gia_c("topaz")]
            ),
            care!(
                Light,
                High,
                "Prolonged heat or sunlight can fade some yellow-to-brown, reddish-brown and dark brown colors.",
                [gia_c("topaz")]
            ),
            care!(
                Cleaning,
                High,
                "Avoid steam and ultrasonic; warm soapy water works best.",
                [gia_c("topaz")]
            ),
        ],
        notes: &[],
        basis: GemBasis::Species,
    },
);

/// The row of Spinel.
pub(super) const SPINEL: (&str, GemData) = (
    "Spinel",
    GemData {
        origin: MaterialOrigin::Natural,
        species: "Spinel",
        mohs: cited!(High, (7.5, 8.0), [gia_c("spinel"), hom("Spinel")]),
        knoop: None,
        toughness: Some(cited!(High, grade(Toughness::Good), [gia_c("spinel")])),
        cleavage: Some(cited!(High, NO_CLEAVAGE, [hom("Spinel"), wm("Spinel")])),
        parting: Some(cited!(
            High,
            &[form("{111}", Some("octahedral"))],
            [hom("Spinel")]
        )),
        fracture: Some(cited!(
            High,
            &[Fracture::Conchoidal, Fracture::Uneven, Fracture::Splintery],
            [hom("Spinel")]
        )),
        care: &[
            care!(
                Heat,
                High,
                "High heat can fade some colors.",
                [gia_c("spinel")]
            ),
            care!(
                Cleaning,
                High,
                "Steam and ultrasonic are usually safe, but fractures can be a problem; fracture-filled stones take warm soapy water or a damp cloth only.",
                [gia_c("spinel")]
            ),
        ],
        notes: &[note!(
            Hardness,
            "Sources differ: the GIA care guide gives 8 and the Handbook of Mineralogy 7.5 to 8; the wider range is shown.",
            [gia_c("spinel"), hom("Spinel")]
        )],
        basis: GemBasis::Species,
    },
);

/// The row of Quartz.
pub(super) const QUARTZ: (&str, GemData) = (
    "Quartz",
    GemData {
        origin: MaterialOrigin::Natural,
        species: "Quartz",
        mohs: cited!(High, (7.0, 7.0), [GIA_CH, hom("quartz")]),
        knoop: None,
        toughness: Some(cited!(High, grade(Toughness::Good), [GIA_CH])),
        cleavage: Some(cited!(High, QUARTZ_CLEAVAGE, [hom("quartz")])),
        parting: Some(cited!(High, QUARTZ_PARTING, [hom("quartz")])),
        fracture: Some(cited!(High, CONCHOIDAL, [hom("quartz")])),
        care: &[
            care!(ThermalShock, High, "Avoid thermal shock.", [GIA_CH]),
            care!(
                Chemicals,
                High,
                "Attacked by hydrofluoric acid and alkalis.",
                [gia_c("amethyst")]
            ),
        ],
        notes: quartz_cleavage_notes!(),
        basis: GemBasis::Species,
    },
);

/// The row of Tourmaline.
pub(super) const TOURMALINE: (&str, GemData) = (
    "Tourmaline",
    GemData {
        origin: MaterialOrigin::Natural,
        species: "Tourmaline",
        mohs: cited!(High, (7.0, 7.5), [gia_c("tourmaline"), hom("elbaite")]),
        knoop: None,
        toughness: Some(cited!(High, grade(Toughness::Fair), [gia_c("tourmaline")])),
        cleavage: Some(cited!(
            High,
            &[
                cleave(CleavageQuality::VeryPoor, "{11-20}", None),
                cleave(CleavageQuality::VeryPoor, "{10-11}", None),
            ],
            [hom("elbaite")]
        )),
        parting: None,
        fracture: Some(cited!(High, UNEVEN_CONCHOIDAL, [hom("elbaite")])),
        care: &[
            care!(
                ThermalShock,
                High,
                "Sudden temperature change can fracture it.",
                [gia_c("tourmaline")]
            ),
            care!(
                Heat,
                High,
                "High heat can alter the color.",
                [gia_c("tourmaline")]
            ),
            care!(
                Cleaning,
                High,
                "Steam and ultrasonic are not recommended.",
                [gia_c("tourmaline")]
            ),
        ],
        notes: &[],
        basis: GemBasis::Species,
    },
);

/// The row of Tanzanite.
pub(super) const TANZANITE: (&str, GemData) = (
    "Tanzanite",
    GemData {
        origin: MaterialOrigin::Natural,
        species: "Zoisite",
        mohs: cited!(High, (6.0, 7.0), [gia_c("tanzanite"), hom("zoisite")]),
        knoop: None,
        toughness: Some(cited!(
            High,
            grades(Toughness::Poor, Toughness::Fair),
            [gia_c("tanzanite")]
        )),
        cleavage: Some(cited!(
            High,
            &[
                cleave(CleavageQuality::Perfect, "{010}", None),
                cleave(CleavageQuality::Imperfect, "{100}", None),
            ],
            [hom("zoisite")]
        )),
        parting: None,
        fracture: Some(cited!(High, UNEVEN_CONCHOIDAL, [hom("zoisite")])),
        care: &[
            care!(
                ThermalShock,
                High,
                "Avoid high heat and sudden temperature change.",
                [gia_c("tanzanite")]
            ),
            care!(
                Chemicals,
                High,
                "Attacked by hydrochloric and hydrofluoric acid.",
                [gia_c("tanzanite")]
            ),
            care!(
                Cleaning,
                High,
                "Steam and ultrasonic are never recommended.",
                [gia_c("tanzanite")]
            ),
        ],
        notes: &[note!(
            Cleavage,
            "Sources differ: webmineral gives {001}, a different axis setting; the Handbook of Mineralogy's {010} is shown.",
            [wm("Zoisite")]
        )],
        basis: GemBasis::Species,
    },
);

/// The row of Synthetic Moissanite.
pub(super) const SYNTHETIC_MOISSANITE: (&str, GemData) = (
    "Synthetic Moissanite",
    GemData {
        origin: MaterialOrigin::Synthetic,
        species: "Moissanite",
        mohs: cited!(High, (9.25, 9.25), [GG97]),
        knoop: None,
        toughness: Some(cited!(High, grade(Toughness::Excellent), [GG97])),
        // The Handbook describes the natural mineral, not the synthetic: Medium, as the
        // Rutile row.
        cleavage: Some(cited!(
            Medium,
            &[cleave(CleavageQuality::Poor, "{0001}", None)],
            [hom("Moissanite")]
        )),
        parting: None,
        fracture: Some(cited!(Medium, CONCHOIDAL, [hom("Moissanite")])),
        care: &[
            care!(
                Heat,
                High,
                "Reportedly stable in air to about 1700 °C.",
                [GG97]
            ),
            care!(
                Chemicals,
                High,
                "Inert to most chemicals except fluorine, chlorine, molten alkalis and some molten metals.",
                [GG97]
            ),
        ],
        notes: &[
            note!(
                Cleavage,
                "Sources differ: Gems & Gemology found no cleavage in a hammer test; the Handbook of Mineralogy's poor {0001} is shown.",
                [GG97, hom("Moissanite")]
            ),
            note!(
                Hardness,
                "The Handbook of Mineralogy gives Mohs 9.5 for the mineral; the synthetic's 9.25 is shown.",
                [hom("Moissanite")]
            ),
        ],
        basis: GemBasis::Species,
    },
);

/// The row of Cubic Zirconia.
pub(super) const CUBIC_ZIRCONIA: (&str, GemData) = (
    "Cubic Zirconia",
    GemData {
        origin: MaterialOrigin::Synthetic,
        species: "Zirconia",
        mohs: cited!(Medium, (8.0, 8.5), [GG97, wp("Cubic_zirconia")]),
        knoop: None,
        toughness: Some(cited!(Medium, grade(Toughness::Good), [GG97])),
        cleavage: Some(cited!(Medium, NO_CLEAVAGE, [wp("Cubic_zirconia")])),
        parting: None,
        fracture: Some(cited!(Medium, CONCHOIDAL, [wp("Cubic_zirconia")])),
        care: &[],
        notes: &[],
        basis: GemBasis::Species,
    },
);
