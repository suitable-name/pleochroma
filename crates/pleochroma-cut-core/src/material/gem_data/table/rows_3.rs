//! Table rows of the built-in gem reference table: YAG to Nanosital: the synthetics, the glasses, the opals and the remaining species.

use super::{
    super::{
        CareTopic, Cited, CleavageQuality, Confidence, Fracture, GemBasis, GemData, GemField,
        MaterialOrigin, SourceNote, Toughness,
    },
    CONCHOIDAL, CONCHOIDAL_UNEVEN, GG26, GG97, GIA_CH, NO_CLEAVAGE, RJ16, UNEVEN_CONCHOIDAL,
    cleave, form, gia_c, grade, grades, hom, igs, schott, wm, wp,
};

/// The row of YAG.
pub(super) const YAG: (&str, GemData) = (
    "YAG",
    GemData {
        origin: MaterialOrigin::Synthetic,
        species: "Yttrium aluminum garnet",
        mohs: cited!(Medium, (8.25, 8.25), [GG97]),
        knoop: None,
        toughness: Some(cited!(Medium, grade(Toughness::Good), [GG97])),
        cleavage: Some(cited!(
            Medium,
            NO_CLEAVAGE,
            [wp("Yttrium_aluminium_garnet")]
        )),
        parting: None,
        fracture: Some(cited!(
            Medium,
            CONCHOIDAL_UNEVEN,
            [wp("Yttrium_aluminium_garnet")]
        )),
        care: &[],
        notes: &[note!(
            Hardness,
            "Wikipedia gives Mohs 8.5; the Gems & Gemology figure is shown.",
            [wp("Yttrium_aluminium_garnet")]
        )],
        basis: GemBasis::Species,
    },
);

/// The row of GGG.
pub(super) const GGG: (&str, GemData) = (
    "GGG",
    GemData {
        origin: MaterialOrigin::Synthetic,
        species: "Gadolinium gallium garnet",
        mohs: cited!(Medium, (6.5, 6.5), [GG97]),
        knoop: None,
        toughness: Some(cited!(
            Medium,
            grades(Toughness::Fair, Toughness::Good),
            [GG97]
        )),
        cleavage: None,
        parting: None,
        fracture: None,
        care: &[],
        notes: &[],
        basis: GemBasis::Species,
    },
);

/// The row of Benitoite.
pub(super) const BENITOITE: (&str, GemData) = (
    "Benitoite",
    GemData {
        origin: MaterialOrigin::Natural,
        species: "Benitoite",
        mohs: cited!(High, (6.0, 6.5), [hom("benitoite")]),
        knoop: None,
        toughness: None,
        cleavage: Some(cited!(
            High,
            &[cleave(CleavageQuality::Poor, "{10-11}", None)],
            [hom("benitoite")]
        )),
        parting: None,
        fracture: Some(cited!(High, CONCHOIDAL, [hom("benitoite")])),
        care: &[
            care!(
                Heat,
                High,
                "Heat treatment can destroy stones whose inclusions explode.",
                [igs("benitoite")]
            ),
            care!(
                Cleaning,
                High,
                "Avoid steam and ultrasonic because of inclusions.",
                [igs("benitoite")]
            ),
        ],
        notes: &[],
        basis: GemBasis::Species,
    },
);

/// The row of Andalusite.
pub(super) const ANDALUSITE: (&str, GemData) = (
    "Andalusite",
    GemData {
        origin: MaterialOrigin::Natural,
        species: "Andalusite",
        mohs: cited!(High, (6.5, 7.5), [hom("andalusite"), GIA_CH]),
        knoop: None,
        toughness: Some(cited!(
            High,
            grades(Toughness::Fair, Toughness::Good),
            [GIA_CH]
        )),
        cleavage: Some(cited!(
            High,
            &[
                cleave(CleavageQuality::Good, "{110}", None),
                cleave(CleavageQuality::Poor, "{100}", None),
            ],
            [hom("andalusite")]
        )),
        parting: None,
        fracture: Some(cited!(
            High,
            &[Fracture::Uneven, Fracture::Subconchoidal],
            [hom("andalusite")]
        )),
        care: &[care!(
            Cleaning,
            High,
            "Take extra care with ultrasonic cleaning when liquid inclusions are present.",
            [GIA_CH]
        )],
        notes: &[],
        basis: GemBasis::Species,
    },
);

/// The row of Opal.
pub(super) const OPAL: (&str, GemData) = (
    "Opal",
    GemData {
        origin: MaterialOrigin::Natural,
        species: "Opal",
        mohs: cited!(High, (5.0, 6.5), [gia_c("opal"), wm("Opal")]),
        knoop: None,
        toughness: Some(cited!(
            High,
            grades(Toughness::VeryPoor, Toughness::Fair),
            [gia_c("opal"), GIA_CH]
        )),
        cleavage: Some(cited!(High, NO_CLEAVAGE, [wm("Opal")])),
        parting: None,
        fracture: Some(cited!(High, CONCHOIDAL, [wm("Opal")])),
        care: opal_care!(High),
        notes: &[
            note!(
                Hardness,
                "Sources differ: the GIA chart gives Mohs 4.5 to 6; the care guide's 5 to 6.5 is shown.",
                [GIA_CH]
            ),
            note!(
                Toughness,
                "Sources differ: the GIA chart grades opal poor to fair; the care guide's very poor to fair is shown.",
                [GIA_CH]
            ),
        ],
        basis: GemBasis::Species,
    },
);

/// The row of Glass (N-BK7).
pub(super) const GLASS_N_BK7: (&str, GemData) = (
    "Glass (N-BK7)",
    GemData {
        origin: MaterialOrigin::Glass,
        species: "Glass",
        mohs: cited!(Medium, (5.5, 5.5), [wp("Mohs_scale")]),
        knoop: Some(cited!(High, 610, [schott("N-BK7")])),
        toughness: None,
        cleavage: Some(cited!(Medium, NO_CLEAVAGE, [wp("Conchoidal_fracture")])),
        parting: None,
        fracture: Some(cited!(Medium, CONCHOIDAL, [wp("Conchoidal_fracture")])),
        care: &[
            care!(Heat, High, "Glass transition at 557 °C.", [schott("N-BK7")]),
            care!(
                Chemicals,
                High,
                "Acid resistance class SR 1, alkali resistance class AR 2.3.",
                [schott("N-BK7")]
            ),
        ],
        notes: &[note!(
            Hardness,
            "Mohs 5.5 is the generic figure for glass; Schott gives only the Knoop hardness.",
            [wp("Mohs_scale"), schott("N-BK7")]
        )],
        basis: GemBasis::Species,
    },
);

/// The row of Glass (F2).
pub(super) const GLASS_F2: (&str, GemData) = (
    "Glass (F2)",
    GemData {
        origin: MaterialOrigin::Glass,
        species: "Glass",
        mohs: cited!(Medium, (5.5, 5.5), [wp("Mohs_scale")]),
        knoop: Some(cited!(Medium, 420, [schott("F2HT")])),
        toughness: None,
        cleavage: Some(cited!(Medium, NO_CLEAVAGE, [wp("Conchoidal_fracture")])),
        parting: None,
        fracture: Some(cited!(Medium, CONCHOIDAL, [wp("Conchoidal_fracture")])),
        care: &[
            care!(
                Cutting,
                Medium,
                "Lead flint glass, softer than N-BK7 (Knoop 420 against 610).",
                [schott("F2HT")]
            ),
            care!(
                Heat,
                Medium,
                "Glass transition at 434 °C.",
                [schott("F2HT")]
            ),
        ],
        notes: &[note!(
            Hardness,
            "Knoop hardness and glass transition are taken from the F2HT datasheet, which has the same refractive index and Abbe number as F2. Mohs 5.5 is the generic figure for glass.",
            [schott("F2HT"), wp("Mohs_scale")]
        )],
        basis: GemBasis::Species,
    },
);

/// The row of Rutile.
pub(super) const RUTILE: (&str, GemData) = (
    "Rutile",
    GemData {
        origin: MaterialOrigin::Synthetic,
        species: "Rutile",
        mohs: cited!(Medium, (6.0, 6.5), [hom("rutile"), GG97]),
        knoop: None,
        toughness: Some(cited!(
            Medium,
            grades(Toughness::Poor, Toughness::Fair),
            [GG97]
        )),
        cleavage: Some(cited!(
            Medium,
            &[
                cleave(CleavageQuality::Good, "{110}", None),
                cleave(CleavageQuality::Moderate, "{100}", None),
            ],
            [hom("rutile")]
        )),
        parting: None,
        fracture: Some(cited!(Medium, CONCHOIDAL_UNEVEN, [hom("rutile")])),
        care: &[
            care!(
                Cutting,
                Medium,
                "Somewhat vulnerable to scratches; use a protective setting.",
                [igs("rutile")]
            ),
            care!(
                Cleaning,
                Medium,
                "Clean with a soft brush, mild detergent and warm water.",
                [igs("rutile")]
            ),
        ],
        notes: &[
            note!(
                Cleavage,
                "Cleavage and fracture are those of the natural mineral (Handbook of Mineralogy).",
                [hom("rutile")]
            ),
            note!(
                Fracture,
                "The Handbook of Mineralogy lists conchoidal, subconchoidal and uneven.",
                [hom("rutile")]
            ),
        ],
        basis: GemBasis::Species,
    },
);

/// The row of Precious Opal (White).
pub(super) const PRECIOUS_OPAL_WHITE: (&str, GemData) = (
    "Precious Opal (White)",
    GemData {
        origin: MaterialOrigin::Natural,
        species: "Opal",
        mohs: cited!(Medium, (5.0, 6.5), [gia_c("opal"), wm("Opal")]),
        knoop: None,
        toughness: Some(cited!(
            Medium,
            grades(Toughness::VeryPoor, Toughness::Fair),
            [gia_c("opal"), GIA_CH]
        )),
        cleavage: Some(cited!(Medium, NO_CLEAVAGE, [wm("Opal")])),
        parting: None,
        fracture: Some(cited!(Medium, CONCHOIDAL, [wm("Opal")])),
        care: opal_care!(Medium),
        notes: &[
            note!(
                Hardness,
                "Sources differ: the GIA chart gives Mohs 4.5 to 6; the care guide's 5 to 6.5 is shown.",
                [GIA_CH]
            ),
            note!(
                Toughness,
                "Sources differ: the GIA chart grades opal poor to fair; the care guide's very poor to fair is shown.",
                [GIA_CH]
            ),
        ],
        basis: GemBasis::Inferred("Values of the opal species."),
    },
);

/// The row of Precious Opal (Black).
pub(super) const PRECIOUS_OPAL_BLACK: (&str, GemData) = (
    "Precious Opal (Black)",
    GemData {
        origin: MaterialOrigin::Natural,
        species: "Opal",
        mohs: cited!(Medium, (5.0, 6.5), [gia_c("opal"), wm("Opal")]),
        knoop: None,
        toughness: Some(cited!(
            Medium,
            grades(Toughness::VeryPoor, Toughness::Fair),
            [gia_c("opal"), GIA_CH]
        )),
        cleavage: Some(cited!(Medium, NO_CLEAVAGE, [wm("Opal")])),
        parting: None,
        fracture: Some(cited!(Medium, CONCHOIDAL, [wm("Opal")])),
        care: opal_care!(Medium),
        notes: &[
            note!(
                Hardness,
                "Sources differ: the GIA chart gives Mohs 4.5 to 6; the care guide's 5 to 6.5 is shown.",
                [GIA_CH]
            ),
            note!(
                Toughness,
                "Sources differ: the GIA chart grades opal poor to fair; the care guide's very poor to fair is shown.",
                [GIA_CH]
            ),
        ],
        basis: GemBasis::Inferred("Values of the opal species."),
    },
);

/// The row of Labradorite.
pub(super) const LABRADORITE: (&str, GemData) = (
    "Labradorite",
    GemData {
        origin: MaterialOrigin::Natural,
        species: "Plagioclase feldspar",
        mohs: cited!(High, (6.0, 6.5), [GIA_CH, hom("anorthite")]),
        knoop: None,
        toughness: Some(cited!(High, grade(Toughness::Poor), [GIA_CH])),
        cleavage: Some(cited!(
            High,
            &[
                cleave(CleavageQuality::Perfect, "{001}", None),
                cleave(CleavageQuality::Good, "{010}", None),
                cleave(CleavageQuality::Distinct, "{110}", None),
            ],
            [wm("Labradorite"), wp("Labradorite"), hom("anorthite")]
        )),
        parting: None,
        fracture: Some(cited!(
            High,
            UNEVEN_CONCHOIDAL,
            [wm("Labradorite"), hom("anorthite")]
        )),
        care: &[
            care!(Heat, High, "Avoid heat.", [GIA_CH]),
            care!(Cutting, High, "Mind the cleavage.", [GIA_CH]),
        ],
        notes: &[
            note!(
                Cleavage,
                "Sources differ: the Handbook of Mineralogy (anorthite) calls {010} less perfect than {001} and {110} imperfect; webmineral's good {010} (about 90° to {001}) and distinct {110}, which Wikipedia shares, are shown.",
                [wm("Labradorite"), wp("Labradorite"), hom("anorthite")]
            ),
            note!(
                Hardness,
                "Webmineral's Mohs 7 is a lone outlier against 6 to 6.5 elsewhere and is not used.",
                [wm("Labradorite")]
            ),
        ],
        basis: GemBasis::Species,
    },
);

/// The row of Moonstone.
pub(super) const MOONSTONE: (&str, GemData) = (
    "Moonstone",
    GemData {
        origin: MaterialOrigin::Natural,
        species: "Alkali feldspar",
        mohs: cited!(High, (6.0, 6.5), [gia_c("moonstone"), hom("orthoclase")]),
        knoop: None,
        toughness: Some(cited!(High, grade(Toughness::Poor), [gia_c("moonstone")])),
        cleavage: Some(cited!(
            High,
            &[
                cleave(CleavageQuality::Perfect, "{001}", None),
                cleave(CleavageQuality::Perfect, "{010}", None),
            ],
            [hom("orthoclase")]
        )),
        parting: Some(cited!(
            High,
            &[
                form("{100}", None),
                form("{110}", None),
                form("{1-10}", None),
                form("{-201}", None),
            ],
            [hom("orthoclase")]
        )),
        fracture: Some(cited!(High, CONCHOIDAL_UNEVEN, [hom("orthoclase")])),
        care: &[
            care!(
                ThermalShock,
                High,
                "High heat or sudden temperature change can cause breaks.",
                [gia_c("moonstone")]
            ),
            care!(
                Chemicals,
                High,
                "Harmed by hydrofluoric acid.",
                [gia_c("moonstone")]
            ),
            care!(
                Cleaning,
                High,
                "Steam and ultrasonic are never recommended.",
                [gia_c("moonstone")]
            ),
        ],
        notes: &[note!(
            Cleavage,
            "Sources differ on {010}: the Handbook of Mineralogy grades both cleavages perfect, webmineral grades {010} good; the Handbook's grading is shown.",
            [hom("orthoclase"), wm("Orthoclase")]
        )],
        basis: GemBasis::Species,
    },
);

/// The row of Titanite (Sphene).
pub(super) const TITANITE_SPHENE: (&str, GemData) = (
    "Titanite (Sphene)",
    GemData {
        origin: MaterialOrigin::Natural,
        species: "Titanite",
        mohs: cited!(Medium, (5.0, 5.5), [hom("titanite")]),
        knoop: None,
        toughness: None,
        cleavage: Some(cited!(
            Medium,
            &[cleave(CleavageQuality::Good, "{110}", None)],
            [hom("titanite")]
        )),
        parting: Some(cited!(Medium, &[form("{221}", None)], [hom("titanite")])),
        fracture: Some(cited!(Medium, &[Fracture::Subconchoidal], [wm("Titanite")])),
        care: &[
            care!(Cutting, Medium, "Hard to polish well.", [igs("sphene")]),
            care!(Heat, Medium, "Heat changes its color.", [igs("sphene")]),
            care!(
                Cleaning,
                Medium,
                "Never use steam or ultrasonic.",
                [igs("sphene")]
            ),
            care!(Chemicals, Medium, "Protect it from acids.", [igs("sphene")]),
        ],
        notes: &[note!(
            Parting,
            "The parting is due to twinning on {221}.",
            [hom("titanite")]
        )],
        basis: GemBasis::Species,
    },
);

/// The row of Nanosital.
pub(super) const NANOSITAL: (&str, GemData) = (
    "Nanosital",
    GemData {
        origin: MaterialOrigin::Glass,
        species: "Glass-ceramic",
        mohs: cited!(Medium, (7.0, 7.0), [RJ16]),
        knoop: None,
        toughness: None,
        cleavage: None,
        parting: None,
        fracture: Some(cited!(Medium, CONCHOIDAL, [GG26])),
        care: &[care!(
            Heat,
            Medium,
            "Keeps its color through the heat of casting, so it can be set in the wax before the metal is cast.",
            [GG26, RJ16]
        )],
        notes: &[
            note!(
                Hardness,
                "Mohs 7 is the manufacturer's figure; no independent measurement is published.",
                [RJ16]
            ),
            note!(
                Fracture,
                "Gems & Gemology lists conchoidal fractures among the inclusions of the transparent stones.",
                [GG26]
            ),
        ],
        basis: GemBasis::Species,
    },
);
