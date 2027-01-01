//! Numeric hue rows of the swatches the recipe builder and the variant list offer: one row per
//! swatch, printed with L*, a*, b*, C* and h.
//!
//! The swatch is the unpolarised D65 body color over the face-up path of a 7 mm stone
//! (`face_up_swatch_path`), the definition the written targets of `data/color_variants/diamond.toml`
//! use ("Face-up color over 9.905 mm (D65)"). The canonical grading environment is D65 as well
//! (`canonical_environment`, the ISO hemisphere), so no lighting enters the swatch.
//!
//! Every row has a window. A row with a written numeric record (a target in
//! `data/color_variants/*.toml` or the unpolarised column of `docs/color_variants/fit_records`)
//! takes the record's hue +- 15 degrees and lightness +- 8. A recipe row with a color name only
//! takes the hue family of that name and a chroma of at least 2 (about the just-noticeable
//! CIELAB difference of 2.3, rounded down).

use crate::{
    color::body_color::{Illuminant, body_colors, lab_to_lch},
    optics::{
        absorption::{AbsorptionBand, AbsorptionTensor},
        chromophore::{ChromophoreCatalogue, ColorRecipe, resolve},
        materials::{
            AbsorptionUnit,
            variants::{built_in_variants, face_up_swatch_path},
        },
    },
};

/// Where the tensor of a row comes from.
enum Source {
    /// The built-in variant `key` of `material`; `None` is the material's own default tensor.
    Variant(&'static str, Option<&'static str>),
    /// The absorption of an individual isotropic catalogue centre at a specified amount.
    Centre(&'static str, &'static str, f64),
    /// A catalogue recipe of `host` with `(element, amount)` entries and treatments.
    Recipe(
        &'static str,
        &'static [(&'static str, f64)],
        &'static [&'static str],
    ),
}

/// The window a swatch has to sit in. A hue pair with `lo > hi` runs through 360 degrees.
struct Window {
    hue: (f64, f64),
    /// `None` for a recipe row with a color name only.
    lightness: Option<(f64, f64)>,
    /// The least C* the swatch must have.
    chroma_at_least: f64,
}

struct Row {
    id: &'static str,
    source: Source,
    window: Window,
}

/// Rows whose printed numbers missed their window and wait for the owner's answer on the data of
/// the catalogue entry: `(id, printed numbers and the family missed)`. A row listed here is
/// skipped by the window assertion; the list must stay empty (`no_swatch_row_is_an_open_data_question`).
const OPEN_DATA_QUESTIONS: &[(&str, &str)] = &[];

/// Whether `hue` lies inside the pair; a pair with `lo > hi` runs through 360 degrees.
fn hue_inside(hue: f64, (lo, hi): (f64, f64)) -> bool {
    if lo <= hi {
        (lo..=hi).contains(&hue)
    } else {
        hue >= lo || hue <= hi
    }
}

/// A record row: hue +- 15 degrees around `hue` and lightness +- 8 around `lightness`.
fn record_window(hue: f64, lightness: f64) -> Window {
    Window {
        hue: ((hue - 15.0 + 360.0) % 360.0, (hue + 15.0) % 360.0),
        lightness: Some((lightness - 8.0, lightness + 8.0)),
        chroma_at_least: 0.0,
    }
}

/// A recipe row with a color name only: a hue family and a chroma floor of 2.
const fn family_window(lo: f64, hi: f64) -> Window {
    Window {
        hue: (lo, hi),
        lightness: None,
        chroma_at_least: 2.0,
    }
}

/// The rows, each with its record: the variant rows, then the recipe rows.
fn rows() -> Vec<Row> {
    let mut all = variant_rows();
    all.extend(recipe_rows());
    all
}

/// The rows of built-in variants and of a material's own tensor.
fn variant_rows() -> Vec<Row> {
    vec![
        Row {
            id: "diamond C centre",
            // The Ns0 (C centre) entry `diamond.canary`. Record: target L* 86, C* 72, h 90 in
            // `data/color_variants/diamond.toml`, line 58 ("Face-up color over 9.905 mm (D65)").
            source: Source::Variant("Diamond", Some("diamond.canary")),
            window: record_window(90.0, 86.0),
        },
        Row {
            id: "blue topaz",
            // Record: unpolarised L* 86.5 / C* 6.5 / h 211, `fit_records/beryl_topaz_tourmaline_andalusite.md`, line 104.
            source: Source::Variant("Topaz", Some("topaz.sky")),
            window: record_window(211.0, 86.5),
        },
        Row {
            id: "tourmaline.pink",
            // Record: unpolarised L* 78.7 / C* 29.2 / h 354, same file, line 109. The hue window
            // 339..9 runs through 360.
            source: Source::Variant("Tourmaline", Some("tourmaline.pink")),
            window: record_window(354.0, 78.7),
        },
        Row {
            id: "smoky quartz",
            // Record: unpolarised L* 54.9 / C* 15.4 / h 65,
            // `fit_records/quartz_diamond_opal_synthetics_glass.md`, line 23.
            source: Source::Variant("Quartz", Some("quartz.smoky")),
            window: record_window(65.0, 54.9),
        },
        Row {
            id: "chrome tourmaline",
            // Record: unpolarised L* 60.0 / C* 89.5 / h 169,
            // `fit_records/beryl_topaz_tourmaline_andalusite.md`, line 112.
            source: Source::Variant("Tourmaline", Some("tourmaline.chrome")),
            window: record_window(169.0, 60.0),
        },
        Row {
            id: "YAG Cr",
            // Record: unpolarised L* 69.2 / C* 74.5 / h 169,
            // `fit_records/quartz_diamond_opal_synthetics_glass.md`, line 37.
            source: Source::Variant("YAG", Some("yag.cr_green")),
            window: record_window(169.0, 69.2),
        },
        Row {
            id: "heliodor",
            // Record: unpolarised L* 85.6 / C* 63.7 / h 92,
            // `fit_records/beryl_topaz_tourmaline_andalusite.md`, line 93.
            source: Source::Variant("Aquamarine", Some("aquamarine.heliodor")),
            window: record_window(92.0, 85.6),
        },
        Row {
            id: "andradite (Topazolite)",
            // The Topazolite entry of the Andradite host. Record: unpolarised L* 74.3 / C* 53.5 /
            // h 98, `fit_records/garnet_peridot_zircon_benitoite_tanzanite.md`, line 30.
            source: Source::Variant(
                "Andradite Garnet (Demantoid)",
                Some("andradite_garnet__demantoid_.topazolite"),
            ),
            window: record_window(98.0, 74.3),
        },
        Row {
            id: "andalusite",
            // The material's own tensor (0.65 x the Fe-Ti crystal plus 0.35 x the Greener variant).
            // Record: unpolarised L* 85.7 / C* 22.6 / h 101.6, the last sentence of the Andalusite
            // strength row of `docs/chromophores/calibration-records.md` (line 393); the L* 89 /
            // C* 9 / h 60 before it is the crystal alone.
            source: Source::Variant("Andalusite", None),
            window: record_window(101.6, 85.7),
        },
    ]
}

/// The rows of catalogue recipes with their treatments.
fn recipe_rows() -> Vec<Row> {
    vec![
        Row {
            id: "rose quartz Fe+Ti",
            // The pair at the top of its conc_typical (acceptance_tests.rs). Color name only:
            // pink. Source of the entry: `data/chromophores.toml`, "Report p.27 (Rose, Fe2+-Ti4+
            // IVCT row)"; the cause (dumortierite fibres) is Goreva, Ma and Rossman, Am. Mineral.
            // 86, 270 (2001), `docs/chromophores/quartz_diamond_zoisite_synthetics_glass.md`, line 177.
            source: Source::Recipe("quartz", &[("Fe", 200.0), ("Ti", 200.0)], &[]),
            window: family_window(330.0, 30.0),
        },
        Row {
            id: "diamond H3/H4",
            // 1500 ppma of nitrogen, the irradiation + anneal treatment. Color name only: the
            // research record of the centre says 'yellow-green to orange-yellow'
            // (`docs/chromophores/quartz_diamond_zoisite_synthetics_glass.md`, line 335), and
            // the treatment is named 'yellow to green-yellow'. Yellow is the diamond record h 90
            // (`data/color_variants/diamond.toml`, line 58) +- 15, which holds the orange-yellow
            // h 85 of `fit_records/diamond.md`, line 22; the green-yellow end is 130.
            source: Source::Recipe("diamond", &[("N", 1500.0)], &["irradiation_anneal_h3"]),
            window: family_window(75.0, 130.0),
        },
        Row {
            id: "diamond Cape",
            // 1500 ppma of aggregated nitrogen, the top of the Cape entry's conc_typical. Record:
            // the Cape Yellow target h 103 (`data/color_variants/diamond.toml`, line 21) +- 15.
            source: Source::Recipe("diamond", &[("N", 1500.0)], &[]),
            window: family_window(88.0, 118.0),
        },
        Row {
            id: "diamond NV",
            // Preserve the pink-to-red check of the NV contribution at 1 ppma. A real recipe
            // with this dose also has unconverted isolated N, whose yellow absorption contributes
            // to its swatch. Treatment tests cover that mixed spectrum and precursor balance.
            source: Source::Centre("diamond", "NV0 / NV- (pink)", 1.0),
            window: family_window(315.0, 11.0),
        },
        Row {
            id: "beryl Fe, low end",
            // The Fe2+-Fe3+ pair of beryl gives a visible color from 0.1 wt% iron oxide
            // on (`chromophore/resolve/tests.rs`, `beryl_iron_pair_...`). Color name only: the
            // blue family of the Aquamarine record, h 247 (`docs/chromophores/calibration-records.md`,
            // line 74) and h 233 (line 542); the Fe3+ share of the same iron moves the swatch to
            // the greenish side of it, as in `aquamarine.greenish` (unpolarised h 204, fit record
            // line 419).
            source: Source::Recipe("beryl", &[("Fe", 0.1)], &[]),
            window: family_window(200.0, 265.0),
        },
        Row {
            id: "beryl Fe, heated, low end",
            // 0.1 wt% iron oxide with the heat treatment. Record: the measured blue aquamarine
            // GRR 1488 without added Fe3+, unpolarised h 247 (`docs/chromophores/calibration-records.md`,
            // line 74) +- 15. Heating removes the Fe3+ yellow
            // (`fit_records/beryl_topaz_tourmaline_andalusite.md`, line 384).
            source: Source::Recipe("beryl", &[("Fe", 0.1)], &["heat_treatment_400"]),
            window: family_window(232.0, 262.0),
        },
        Row {
            id: "beryl Fe, heated",
            // 0.7 wt% iron oxide, the same treatment and record.
            source: Source::Recipe("beryl", &[("Fe", 0.7)], &["heat_treatment_400"]),
            window: family_window(232.0, 262.0),
        },
        Row {
            id: "benitoite Fe",
            // Iron alone colors benitoite blue (`chromophore/resolve/tests.rs`,
            // `benitoite_iron_alone_colors_linearly`). The amount is the upper end of the Fe entry's
            // `conc_typical = [0.0, 0.3]` (wt% FeO) in `data/chromophores.toml`, line 197. Color
            // name only: the family of `benitoite.light_blue`, h 263
            // (`fit_records/garnet_peridot_zircon_benitoite_tanzanite.md`, line 41).
            source: Source::Recipe("benitoite", &[("Fe", 0.3)], &[]),
            window: family_window(245.0, 285.0),
        },
    ]
}

/// The tensor of a row and the unit it is stored in.
fn tensor_of(source: &Source) -> (AbsorptionTensor, AbsorptionUnit) {
    match source {
        Source::Variant(material, key) => {
            let variants = built_in_variants(material);
            let variant = match key {
                Some(key) => variants
                    .into_iter()
                    .find(|v| v.key == *key)
                    .unwrap_or_else(|| panic!("no variant {key} of {material}")),
                None => variants
                    .into_iter()
                    .next()
                    .unwrap_or_else(|| panic!("no built-in material {material}")),
            };
            (variant.absorption, variant.unit)
        }
        Source::Centre(host, centre, amount) => {
            let host = ChromophoreCatalogue::global().host(host).unwrap();
            let chromophore = host
                .chromophores
                .iter()
                .find(|row| row.id == *centre)
                .unwrap();
            let to_f32 = crate::cast::f64_to_f32;
            let bands = chromophore
                .usable_bands()
                .map(|band| {
                    let peak = amount * band.peak_coeff.unwrap() * band.pol["o"] / 10.0;
                    AbsorptionBand::energy(
                        to_f32(band.centre_nm),
                        to_f32(band.fwhm_cm1.unwrap()),
                        to_f32(peak),
                    )
                })
                .collect();
            (AbsorptionTensor::isotropic(bands), AbsorptionUnit::PerMm)
        }
        Source::Recipe(host, entries, treatments) => {
            let catalogue = ChromophoreCatalogue::global();
            let mut recipe = ColorRecipe::new(*host, catalogue.data_version);
            for (id, amount) in *entries {
                assert!(recipe.set_amount(id, *amount), "{host}: no entry {id}");
            }
            recipe.treatments = treatments.iter().map(|t| (*t).to_string()).collect();
            let (tensor, _) = resolve(&recipe, catalogue).expect("the recipe resolves");
            (tensor, AbsorptionUnit::PerMm)
        }
    }
}

/// `[L*, a*, b*, C*, h]` of a row's unpolarised D65 swatch over the face-up path of a 7 mm stone.
fn swatch_of(source: &Source) -> [f64; 5] {
    let (tensor, unit) = tensor_of(source);
    let path = face_up_swatch_path(unit, 7.0);
    let lab = body_colors(&tensor, path, Illuminant::D65).unpolarised.lab;
    let [l, c, h] = lab_to_lch(lab);
    [l, lab[1], lab[2], c, h]
}

/// Every listed swatch sits in its window: hue, lightness where the row has a record, and the
/// chroma floor.
#[test]
fn every_listed_swatch_is_in_its_hue_family() {
    for row in &rows() {
        let [lightness, a_star, b_star, chroma, hue] = swatch_of(&row.source);
        println!(
            "swatch {}: L* {lightness:.2} a* {a_star:.2} b* {b_star:.2} C* {chroma:.2} h {hue:.1}",
            row.id
        );
        assert!(
            lightness > 0.0 && lightness <= 100.0,
            "{}: L* {lightness:.2}",
            row.id
        );
        if OPEN_DATA_QUESTIONS.iter().any(|(id, _)| *id == row.id) {
            continue;
        }
        let w = &row.window;
        assert!(
            hue_inside(hue, w.hue),
            "{}: hue {hue:.1} outside {:?}",
            row.id,
            w.hue
        );
        if let Some(range) = w.lightness {
            assert!(
                (range.0..=range.1).contains(&lightness),
                "{}: L* {lightness:.2} outside {range:?}",
                row.id
            );
        }
        assert!(
            chroma >= w.chroma_at_least,
            "{}: C* {chroma:.2} under {}",
            row.id,
            w.chroma_at_least
        );
    }
}

/// The blue of low-iron beryl sits in the e-ray: its hue is in the blue family, and it is the
/// more chromatic and the darker of the two rays (decision D-G for the host recipe).
#[test]
fn the_blue_of_low_iron_beryl_sits_in_the_e_ray() {
    let rows = rows();
    let row = rows
        .iter()
        .find(|r| r.id == "beryl Fe, low end")
        .expect("the beryl row");
    let (tensor, unit) = tensor_of(&row.source);
    let colors = body_colors(&tensor, face_up_swatch_path(unit, 7.0), Illuminant::D65);
    let [l_o, c_o, h_o] = lab_to_lch(colors.o_ray.lab);
    let [l_e, c_e, h_e] = lab_to_lch(colors.e_ray.lab);
    println!("beryl o-ray: L* {l_o:.2} C* {c_o:.2} h {h_o:.1}");
    println!("beryl e-ray: L* {l_e:.2} C* {c_e:.2} h {h_e:.1}");
    assert!(hue_inside(h_e, (200.0, 265.0)), "e-ray hue {h_e:.1}");
    assert!(c_e > c_o, "e-ray C* {c_e:.2} against o-ray {c_o:.2}");
    assert!(l_e < l_o, "e-ray L* {l_e:.2} against o-ray {l_o:.2}");
}

/// A hue window with `lo > hi` takes both sides of 360.
#[test]
fn a_hue_window_through_360_takes_both_sides() {
    assert!(hue_inside(354.0, (339.0, 9.0)));
    assert!(hue_inside(5.0, (339.0, 9.0)));
    assert!(!hue_inside(20.0, (339.0, 9.0)));
    assert!(!hue_inside(338.0, (339.0, 9.0)));
    assert!(hue_inside(90.0, (75.0, 105.0)));
    assert!(!hue_inside(106.0, (75.0, 105.0)));
}

/// The beryl Fe low-end row and the benitoite Fe row are catalogue recipes, not variants of
/// the host.
#[test]
fn the_beryl_fe_and_benitoite_fe_rows_are_recipes() {
    let rows = rows();
    for (id, expected_host) in [
        ("beryl Fe, low end", "beryl"),
        ("benitoite Fe", "benitoite"),
    ] {
        let row = rows
            .iter()
            .find(|r| r.id == id)
            .unwrap_or_else(|| panic!("no row {id}"));
        match &row.source {
            Source::Recipe(host, _, _) => assert_eq!(*host, expected_host, "{id}"),
            Source::Variant(..) | Source::Centre(..) => panic!("{id} is not a recipe row"),
        }
    }
}

/// No row waits for an answer on the data of its catalogue entry.
#[test]
fn no_swatch_row_is_an_open_data_question() {
    assert_eq!(
        OPEN_DATA_QUESTIONS.len(),
        0,
        "open data questions: {OPEN_DATA_QUESTIONS:?}"
    );
}
