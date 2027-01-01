//! Tests of the table rows, the sort, the filter, the copy text and the shared wording.

use pleochroma::optics::materials::{CrystalSystem, GemMaterial};
use pleochroma_cut_core::material::{
    BuiltinMaterials, CleavageQuality, MaterialCatalogue, Toughness, built_in_gem_data,
};

use crate::{
    material_lookup::EditorMaterialLookup,
    material_reference::{
        CleavageStrength, Column, CustomGemData, DispersionScale, Filter, GemFacts, Origin,
        ReferenceRow, dispersion_chip_text, family_line, filter_counts, filter_rows,
        reference_rows, table_text,
        text::{DASH, NONE_TEXT, sg_basis_note},
    },
};

const DASH_TEXT: &str = DASH;

pub(super) fn built_in_rows() -> Vec<ReferenceRow> {
    let catalogue = MaterialCatalogue::build(&[]);
    reference_rows(&catalogue, &BuiltinMaterials, &[])
}

fn custom_stone() -> GemMaterial {
    GemMaterial::new_custom("My Stone", 1.6, 0.012, 0.0, [0.9, 0.9, 0.9])
}

fn rows_with_custom(custom_gem: &[(String, CustomGemData)]) -> Vec<ReferenceRow> {
    rows_with_stone(custom_stone(), custom_gem)
}

fn rows_with_stone(
    stone: GemMaterial,
    custom_gem: &[(String, CustomGemData)],
) -> Vec<ReferenceRow> {
    let customs = [stone];
    let catalogue = MaterialCatalogue::build(&customs);
    let lookup = EditorMaterialLookup::new(&customs);
    reference_rows(&catalogue, &lookup, custom_gem)
}

pub(super) fn row<'a>(rows: &'a [ReferenceRow], name: &str) -> &'a ReferenceRow {
    rows.iter()
        .find(|row| row.name == name)
        .unwrap_or_else(|| panic!("no row named {name}"))
}

/// One row per catalogue material, with the origin and tags right.
#[test]
fn rows_cover_the_catalogue_with_origin_and_tags() {
    let rows = built_in_rows();
    let names: Vec<String> = GemMaterial::all_materials()
        .into_iter()
        .map(|gem| gem.name)
        .collect();
    assert_eq!(rows.len(), 40);
    assert_eq!(
        rows.iter().map(|r| r.name.clone()).collect::<Vec<_>>(),
        names
    );
    for row in &rows {
        let data = built_in_gem_data(&row.name).expect("every built-in has gem data");
        assert_eq!(row.origin, Origin::from(data.origin), "{}", row.name);
        assert_eq!(row.species, data.species, "{}", row.name);
    }
    assert_eq!(row(&rows, "Diamond").origin, Origin::Natural);
    assert_eq!(row(&rows, "Diamond").origin.tag(), "");
    assert_eq!(row(&rows, "Glass (N-BK7)").origin, Origin::Glass);
    assert_eq!(row(&rows, "Glass (N-BK7)").origin.tag(), "Glass");
    assert_eq!(row(&rows, "Synthetic Moissanite").origin, Origin::Synthetic);
    assert_eq!(row(&rows, "Synthetic Moissanite").origin.tag(), "Synthetic");
    // The glass-ceramic Nanosital is a manufactured imitation, filed with the glasses.
    assert_eq!(row(&rows, "Nanosital").origin, Origin::Glass);
    assert_eq!(row(&rows, "Nanosital").species, "Glass-ceramic");
}

/// The texts of one well-known row.
#[test]
fn diamond_row_texts() {
    let rows = built_in_rows();
    let diamond = row(&rows, "Diamond");
    assert_eq!(diamond.ri_text, "2.417");
    assert_eq!(diamond.birefringence_text, NONE_TEXT);
    assert_eq!(diamond.dispersion_bg_text, "0.044");
    assert_eq!(diamond.dispersion_fc_text, "0.026");
    assert_eq!(diamond.sg_text, "3.52");
    assert_eq!(diamond.crystal_system, "Cubic");
    assert_eq!(diamond.optic_character, "Isotropic");
    assert_eq!(diamond.gem.hardness.as_deref(), Some("10"));
    assert!(!diamond.gem.user_entered);
    let sapphire = row(&rows, "Sapphire");
    assert_eq!(sapphire.optic_character, "Uniaxial (\u{2212})");
    assert_eq!(sapphire.crystal_system, "Trigonal");
    assert_ne!(sapphire.birefringence_text, DASH_TEXT);
}

/// A custom material gets a Custom row, "Not recorded" facts and its own gem data.
#[test]
fn custom_rows_read_not_recorded_or_their_own_data() {
    let plain = rows_with_custom(&[]);
    assert_eq!(plain.len(), 41);
    let mine = row(&plain, "My Stone");
    assert_eq!(mine.origin, Origin::Custom);
    assert_eq!(mine.origin.tag(), "Mine");
    assert!(mine.gem.user_entered);
    assert!(mine.gem.is_empty());
    assert_eq!(mine.gem.summary(), "Not recorded");
    assert_eq!(mine.sg_text, DASH_TEXT);
    assert_eq!(mine.birefringence_text, NONE_TEXT);
    assert_eq!(mine.species, "");

    let data = CustomGemData {
        crystal_system: None,
        mohs: Some((7.5, 7.0)),
        toughness: Some((Toughness::Good, Toughness::Fair)),
        cleavage: Some("Imperfect basal".to_owned()),
        fracture: Some("  ".to_owned()),
        care: Some("Avoid sudden temperature changes.".to_owned()),
        source: Some("My notes, 2026".to_owned()),
    };
    let filled = rows_with_custom(&[("my stone".to_owned(), data)]);
    let mine = row(&filled, "My Stone");
    assert_eq!(mine.gem.hardness.as_deref(), Some("7\u{2013}7.5"));
    assert_eq!(mine.gem.toughness.as_deref(), Some("Fair to good"));
    assert_eq!(mine.gem.cleavage.as_deref(), Some("Imperfect basal"));
    assert_eq!(mine.gem.fracture, None);
    assert_eq!(mine.gem.care, vec!["Avoid sudden temperature changes."]);
    assert_eq!(mine.gem.sources, vec!["Entered by you", "My notes, 2026"]);
    assert_eq!(
        mine.gem.summary(),
        "Mohs 7\u{2013}7.5 \u{b7} Fair to good \u{b7} Imperfect basal"
    );
    assert_eq!(mine.sort.hardness_high, Some(7.5));
    assert_eq!(mine.sort.hardness_low, Some(7.0));
}

#[test]
fn a_custom_material_without_a_stored_system_reads_not_recorded() {
    let stone = GemMaterial::new_custom("My Stone", 1.62, 0.010, 0.01, [0.1, 0.0, 0.0]);
    assert_eq!(stone.crystal_system, CrystalSystem::Trigonal);
    let absent = rows_with_stone(stone.clone(), &[]);
    assert_eq!(row(&absent, "My Stone").crystal_system, "Not recorded");
    assert_eq!(
        filter_rows(&absent, Filter::Custom, "Trigonal"),
        [] as [&ReferenceRow; 0]
    );
    assert_eq!(
        row(&rows_with_custom(&[]), "My Stone").crystal_system,
        "Not recorded"
    );

    for (crystal_system, expected) in [
        (None, "Not recorded"),
        (Some(CrystalSystem::Orthorhombic), "Orthorhombic"),
    ] {
        let data = CustomGemData {
            crystal_system,
            mohs: Some((7.0, 7.5)),
            ..CustomGemData::default()
        };
        let rows = rows_with_stone(
            stone.clone(),
            &[
                ("my stone".to_owned(), data.clone()),
                ("Sapphire".to_owned(), data),
            ],
        );
        assert_eq!(row(&rows, "My Stone").crystal_system, expected);
        assert_eq!(row(&rows, "Sapphire").crystal_system, "Trigonal");
        assert_eq!(filter_rows(&rows, Filter::Custom, expected).len(), 1);
    }
}

/// The card summaries for graded, ungraded and glass materials.
#[test]
fn facts_summaries_and_hardness_lines() {
    let topaz = GemFacts::for_material("Topaz", false, None);
    assert!(
        topaz.summary().starts_with("Mohs 8 \u{b7} "),
        "{}",
        topaz.summary()
    );
    assert_eq!(topaz.hardness_line().as_deref(), Some("8 (Mohs)"));
    assert!(
        topaz
            .cleavage
            .as_deref()
            .is_some_and(|c| c.starts_with("Perfect"))
    );
    assert_eq!(
        topaz.cleavage_strength,
        Some(CleavageStrength::Quality(CleavageQuality::Perfect))
    );
    assert_eq!(
        topaz
            .cleavage_strength
            .and_then(CleavageStrength::quality_rank),
        Some(7)
    );
    assert_ne!(topaz.sources, [] as [String; 0]);

    let glass = GemFacts::for_material("Glass (N-BK7)", false, None);
    assert_eq!(glass.toughness, None);
    assert!(
        glass.summary().contains("Not graded"),
        "{}",
        glass.summary()
    );
    let line = glass.hardness_line().expect("glass has a hardness");
    assert!(
        line.starts_with("about ") && line.ends_with("(Knoop)"),
        "{line}"
    );

    let unknown = GemFacts::for_material("Nothing", false, None);
    assert!(unknown.is_empty());
    assert_eq!(unknown.summary(), "Not recorded");

    let derived = GemFacts::for_material("Color-Change Garnet (Pyrope-Spessartine)", false, None);
    assert!(derived.notes.iter().any(|note| !note.is_empty()));
    assert!(sg_basis_note("Morganite").is_some_and(|note| note.starts_with("Derived")));
    assert_eq!(sg_basis_note("Diamond"), None);
}

/// The cleavage warning covers Perfect, Good and Distinct on the strongest direction.
#[test]
fn cleavage_warns_for_distinct_or_better() {
    use crate::material_reference::facts::cleavage_warns;

    // Topaz: perfect basal cleavage.
    assert!(cleavage_warns(&GemFacts::for_material(
        "Topaz", false, None
    )));
    // Alexandrite: strongest direction distinct {110}.
    assert!(cleavage_warns(&GemFacts::for_material(
        "Alexandrite",
        false,
        None
    )));
    // No data, and a glass with no cleavage.
    assert!(!cleavage_warns(&GemFacts::default()));
    assert!(!cleavage_warns(&GemFacts::for_material(
        "Glass (N-BK7)",
        false,
        None
    )));
    // Every built-in: the warning agrees with the strongest rank (5 is Distinct).
    for row in built_in_rows() {
        assert_eq!(
            cleavage_warns(&row.gem),
            row.gem
                .cleavage_strength
                .and_then(CleavageStrength::quality_rank)
                .is_some_and(|rank| rank >= 5),
            "{}",
            row.name
        );
    }

    let custom = |text: Option<&str>| {
        GemFacts::for_material(
            "Mine",
            true,
            Some(&CustomGemData {
                cleavage: text.map(str::to_owned),
                ..CustomGemData::default()
            }),
        )
    };
    assert!(cleavage_warns(&custom(Some("Perfect basal {001}"))));
    assert!(cleavage_warns(&custom(Some("  good in two directions"))));
    assert!(cleavage_warns(&custom(Some("DISTINCT, rhombohedral"))));
    assert!(!cleavage_warns(&custom(Some("Imperfect"))));
    assert!(!cleavage_warns(&custom(Some("None"))));
    assert!(!cleavage_warns(&custom(Some("not perfect"))));
    assert!(!cleavage_warns(&custom(None)));
}

/// A custom material's free-text cleavage is ranked by its leading word.
#[test]
fn a_custom_cleavage_text_is_ranked() {
    let strength = |text: &str| {
        GemFacts::from_custom(&CustomGemData {
            cleavage: Some(text.to_owned()),
            ..CustomGemData::default()
        })
        .cleavage_strength
    };
    assert_eq!(
        strength("Perfect basal {001}"),
        Some(CleavageStrength::Quality(CleavageQuality::Perfect))
    );
    assert_eq!(
        strength("Good in two directions"),
        Some(CleavageStrength::Quality(CleavageQuality::Good))
    );
    assert_eq!(
        strength("distinct, rhombohedral"),
        Some(CleavageStrength::Quality(CleavageQuality::Distinct))
    );
    assert_eq!(
        strength("Moderate"),
        Some(CleavageStrength::Quality(CleavageQuality::Moderate))
    );
    assert_eq!(
        strength("imperfect"),
        Some(CleavageStrength::Quality(CleavageQuality::Imperfect))
    );
    assert_eq!(
        strength("Indistinct"),
        Some(CleavageStrength::Quality(CleavageQuality::Indistinct))
    );
    assert_eq!(
        strength("Poor {001}"),
        Some(CleavageStrength::Quality(CleavageQuality::Poor))
    );
    assert_eq!(
        strength("very poor"),
        Some(CleavageStrength::Quality(CleavageQuality::VeryPoor))
    );
    assert_eq!(strength("none"), Some(CleavageStrength::NoCleavage));
    assert_eq!(strength("No cleavage"), Some(CleavageStrength::NoCleavage));
    assert_eq!(strength("conchoidal"), None);
    assert_eq!(strength("not perfect"), None);
    assert_eq!(CleavageStrength::NoCleavage.sort_key(), -1.0);
    assert_eq!(
        CleavageStrength::Quality(CleavageQuality::VeryPoor).sort_key(),
        0.0
    );
    assert_eq!(
        CleavageStrength::Quality(CleavageQuality::Perfect).sort_key(),
        7.0
    );
}

/// The Stone tab chip's toughness text: a grade, a range, a directional range, and no grade.
#[test]
fn toughness_chip_text_for_grades_ranges_and_gaps() {
    use crate::material_reference::facts::toughness_chip_text;

    let chip = |name: &str| toughness_chip_text(&GemFacts::for_material(name, false, None));
    // The table grades Topaz Poor (GIA).
    assert_eq!(chip("Topaz").as_deref(), Some("Toughness Poor"));
    assert_eq!(chip("Sapphire").as_deref(), Some("Toughness Excellent"));
    // "Fair to good" and "Poor to fair" are ranges.
    assert_eq!(
        chip("Emerald").as_deref(),
        Some("Toughness Fair\u{2013}good")
    );
    assert_eq!(
        chip("Tanzanite").as_deref(),
        Some("Toughness Poor\u{2013}fair")
    );
    // Diamond is "Good to exceptional (by direction)"; the note stays off the chip.
    assert_eq!(
        chip("Diamond").as_deref(),
        Some("Toughness Good\u{2013}exceptional")
    );
    // No published grade.
    assert_eq!(chip("Glass (N-BK7)"), None);
    assert_eq!(toughness_chip_text(&GemFacts::default()), None);
    // A custom range.
    let custom = GemFacts::from_custom(&CustomGemData {
        toughness: Some((Toughness::Good, Toughness::VeryPoor)),
        ..CustomGemData::default()
    });
    assert_eq!(
        toughness_chip_text(&custom).as_deref(),
        Some("Toughness Very poor\u{2013}good")
    );
}

/// The filter chips, the search over name, species, system, optic character and cleavage,
/// and the counts.
#[test]
fn filter_and_search_cover_the_documented_fields() {
    let rows = rows_with_custom(&[]);
    let counts = filter_counts(&rows);
    assert_eq!(counts[0], 41);
    assert_eq!(counts[4], 1);
    assert_eq!(counts[1] + counts[2] + counts[3] + counts[4], counts[0]);
    assert_eq!(counts[3], 3);
    assert_eq!(filter_rows(&rows, Filter::All, "").len(), 41);
    assert_eq!(filter_rows(&rows, Filter::All, "   ").len(), 41);
    assert_eq!(filter_rows(&rows, Filter::Custom, "").len(), 1);
    assert_eq!(filter_rows(&rows, Filter::Glass, "").len(), counts[3]);
    assert_eq!(filter_rows(&rows, Filter::Natural, "").len(), counts[1]);
    assert_eq!(filter_rows(&rows, Filter::Synthetic, "").len(), counts[2]);

    let by_name = filter_rows(&rows, Filter::All, "TOPAZ");
    assert!(by_name.iter().any(|r| r.name == "Topaz"));
    assert_eq!(
        by_name.len(),
        filter_rows(&rows, Filter::All, "topaz").len()
    );

    let species = built_in_gem_data("Ruby")
        .expect("ruby")
        .species
        .to_lowercase();
    let by_species = filter_rows(&rows, Filter::All, &species);
    assert!(by_species.iter().any(|r| r.name == "Ruby"));

    let by_system = filter_rows(&rows, Filter::All, "trigonal");
    assert_ne!(by_system, [] as [&ReferenceRow; 0]);
    assert!(by_system.iter().all(|r| {
        r.crystal_system == "Trigonal"
            || r.name.to_lowercase().contains("trigonal")
            || r.species.to_lowercase().contains("trigonal")
            || r.optic_character.to_lowercase().contains("trigonal")
            || r.gem
                .cleavage
                .as_deref()
                .is_some_and(|c| c.to_lowercase().contains("trigonal"))
    }));

    let by_character = filter_rows(&rows, Filter::All, "biaxial");
    assert_ne!(by_character, [] as [&ReferenceRow; 0]);
    assert!(
        by_character
            .iter()
            .all(|r| r.optic_character.starts_with("Biaxial"))
    );

    let by_cleavage = filter_rows(&rows, Filter::All, "perfect");
    assert!(by_cleavage.iter().any(|r| r.name == "Topaz"));
    assert!(by_cleavage.iter().all(|r| {
        r.gem
            .cleavage
            .as_deref()
            .is_some_and(|c| c.to_lowercase().contains("perfect"))
            || r.name.to_lowercase().contains("perfect")
    }));

    assert_eq!(filter_rows(&rows, Filter::Glass, "n-bk7").len(), 1);
    assert_eq!(
        filter_rows(&rows, Filter::Natural, "n-bk7"),
        [] as [&ReferenceRow; 0]
    );
    assert_eq!(
        filter_rows(&rows, Filter::All, "no such material"),
        [] as [&ReferenceRow; 0]
    );
}

/// The header, one line per row, ten fields per line, and the B-G / F-C switch.
#[test]
fn table_text_has_a_header_and_switches_scale() {
    let rows = built_in_rows();
    let visible = filter_rows(&rows, Filter::All, "diamond");
    let bg = table_text(&visible, DispersionScale::BG);
    let lines: Vec<&str> = bg.lines().collect();
    assert_eq!(
        lines[0],
        "Material\tCrystal System\tOptic Character\tRI\tBiref.\tDisp. (B\u{2013}G)\tSG\tHardness\tToughness\tCleavage"
    );
    assert_eq!(lines.len(), visible.len() + 1);
    assert!(bg.ends_with('\n'));
    for line in &lines {
        assert_eq!(line.split('\t').count(), 10, "{line}");
    }
    let diamond: Vec<&str> = lines
        .iter()
        .find(|line| line.starts_with("Diamond\t"))
        .expect("a Diamond line")
        .split('\t')
        .collect();
    assert_eq!(diamond[3], "2.417");
    assert_eq!(diamond[4], NONE_TEXT);
    assert_eq!(diamond[5], "0.044");
    assert_eq!(diamond[6], "3.52");
    assert_eq!(diamond[7], "10");

    let fc = table_text(&visible, DispersionScale::FC);
    assert!(
        fc.lines()
            .next()
            .is_some_and(|l| l.contains("Disp. (F\u{2013}C)"))
    );
    let fc_diamond = fc
        .lines()
        .find(|line| line.starts_with("Diamond\t"))
        .expect("a Diamond line");
    assert_eq!(fc_diamond.split('\t').nth(5), Some("0.026"));

    let none: Vec<&ReferenceRow> = Vec::new();
    assert_eq!(table_text(&none, DispersionScale::BG).lines().count(), 1);

    let glass = filter_rows(&rows, Filter::Glass, "");
    let text = table_text(&glass, DispersionScale::BG);
    assert!(
        text.contains(DASH_TEXT),
        "a glass has no toughness grade: {text}"
    );
}

/// A tab or line break pasted into a custom material's name or cleavage stays inside its cell.
#[test]
fn a_tab_or_line_break_in_a_value_stays_inside_its_cell() {
    let customs = [GemMaterial::new_custom(
        "Tab\tStone",
        1.6,
        0.012,
        0.0,
        [0.9, 0.9, 0.9],
    )];
    let catalogue = MaterialCatalogue::build(&customs);
    let lookup = EditorMaterialLookup::new(&customs);
    let data = CustomGemData {
        cleavage: Some("Perfect\r\nbasal".to_owned()),
        ..CustomGemData::default()
    };
    let custom_gem = [("Tab\tStone".to_owned(), data)];
    let rows = reference_rows(&catalogue, &lookup, &custom_gem);
    let refs: Vec<&ReferenceRow> = rows.iter().collect();
    let text = table_text(&refs, DispersionScale::BG);
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), rows.len() + 1);
    let line = lines
        .iter()
        .find(|line| line.starts_with("Tab Stone\t"))
        .unwrap_or_else(|| panic!("no cleaned line for the custom material in {text:?}"));
    assert_eq!(line.matches('\t').count(), 9, "{line}");
    assert!(line.contains("Tab Stone"), "{line}");
    assert!(line.contains("Perfect basal"), "{line}");
}

/// The chip text is the B-G figure to three decimals.
#[test]
fn dispersion_chip_text_is_the_bg_figure() {
    let diamond = GemMaterial::by_name("Diamond").expect("diamond");
    assert_eq!(dispersion_chip_text(&diamond), "0.044");
    let sapphire = GemMaterial::by_name("Sapphire").expect("sapphire");
    assert_eq!(dispersion_chip_text(&sapphire), "0.018");
    assert_ne!(
        dispersion_chip_text(&diamond),
        format!("{:.3}", diamond.dispersion.delta_f_c())
    );
    let tooltip = crate::material_reference::text::dispersion_chip_tooltip(&diamond);
    assert!(tooltip.contains("F\u{2013}C, is 0.026"), "{tooltip}");
}

/// The family line is the one text the desktop and the mobile Stone tab show.
#[test]
fn family_line_keeps_the_stone_tab_format() {
    let diamond = GemMaterial::by_name("Diamond").expect("diamond");
    assert_eq!(
        family_line(&diamond, Origin::Natural),
        "Cubic \u{b7} isotropic \u{b7} built-in"
    );
    let sapphire = GemMaterial::by_name("Sapphire").expect("sapphire");
    assert_eq!(
        family_line(&sapphire, Origin::Natural),
        "Trigonal \u{b7} uniaxial (\u{2212}) \u{b7} built-in"
    );
    assert!(family_line(&sapphire, Origin::Synthetic).ends_with("built-in"));
    assert!(family_line(&custom_stone(), Origin::Custom).ends_with("custom"));
}

/// The window's phrases from the string table.
#[test]
fn window_phrases_match_the_string_table() {
    use crate::material_reference::text::{copied_text, footer_text, subtitle};
    assert_eq!(
        subtitle(40, 0),
        "40 built-in materials. Click a column heading to sort; open a row for its curves, spectra and colors."
    );
    assert!(subtitle(40, 2).starts_with("40 built-in materials and 2 of your own. Click"));
    assert_eq!(
        footer_text(42, Column::Hardness, true),
        "42 materials, hardest first. Values are typical for each species; a dash means not recorded."
    );
    assert_eq!(copied_text(3), "Copied 3 materials as a table.");
}

/// A built-in without gem data is Natural, the same in the table and on the details header;
/// only a material of the user's own is Custom.
#[test]
fn origin_of_a_built_in_without_gem_data_is_natural() {
    assert_eq!(Origin::of(false, None), Origin::Natural);
    assert_eq!(Origin::of(true, None), Origin::Custom);
    assert_eq!(
        Origin::of(false, built_in_gem_data("Cubic Zirconia")),
        Origin::Synthetic
    );
    assert_eq!(
        Origin::of(true, built_in_gem_data("Cubic Zirconia")),
        Origin::Custom
    );
}

/// One row or table reads in the singular; every other count reads in the plural.
#[test]
fn counts_read_in_the_singular_for_one() {
    use crate::material_reference::text::{copied_text, footer_text};
    assert!(footer_text(1, Column::Name, false).starts_with("1 material, by name."));
    assert!(footer_text(0, Column::Name, false).starts_with("0 materials, by name."));
    assert_eq!(copied_text(1), "Copied 1 material as a table.");
    assert_eq!(copied_text(2), "Copied 2 materials as a table.");
}

/// Typing the optic sign with an ASCII hyphen-minus finds the rows that print the minus sign.
#[test]
fn a_hyphen_minus_finds_the_optic_sign() {
    let rows = built_in_rows();
    let names = |query: &str| -> Vec<String> {
        filter_rows(&rows, Filter::All, query)
            .iter()
            .map(|r| r.name.clone())
            .collect()
    };
    let typed = names("uniaxial (-)");
    assert!(!typed.is_empty(), "the hyphen-minus query finds rows");
    assert_eq!(typed, names("uniaxial (\u{2212})"));
    assert_eq!(filter_rows(&rows, Filter::All, "n-bk7").len(), 1);
}

/// The search placeholder names every field the search reads, and each field of one row
/// alone finds that row.
#[test]
fn the_search_placeholder_names_every_searched_field() {
    use crate::material_reference::text::{SEARCH_MATCHES, SEARCH_PLACEHOLDER};
    assert_eq!(
        SEARCH_MATCHES,
        "Matches the name, species, crystal system, optic character and cleavage."
    );
    for text in [SEARCH_PLACEHOLDER, SEARCH_MATCHES] {
        for field in ["name", "species", "system", "optic character", "cleavage"] {
            assert!(text.contains(field), "{field:?} is missing from {text:?}");
        }
    }
    let rows = built_in_rows();
    let sapphire = row(&rows, "Sapphire");
    let fields = [
        sapphire.name.clone(),
        sapphire.species.clone(),
        sapphire.crystal_system.clone(),
        sapphire.optic_character.clone(),
        sapphire
            .gem
            .cleavage
            .clone()
            .expect("Sapphire records its cleavage"),
    ];
    for query in &fields {
        assert!(
            filter_rows(&rows, Filter::All, query)
                .iter()
                .any(|found| found.name == "Sapphire"),
            "{query:?} finds Sapphire"
        );
    }
}

/// A custom material's summary prints what was recorded and each part's own placeholder for
/// what was not; only a material with nothing recorded reads "Not recorded".
#[test]
fn a_custom_summary_shows_what_was_recorded() {
    let cleavage_only = GemFacts::from_custom(&CustomGemData {
        cleavage: Some("Perfect basal".to_owned()),
        ..CustomGemData::default()
    });
    assert_eq!(
        cleavage_only.summary(),
        "Hardness not recorded \u{b7} Not recorded \u{b7} Perfect basal"
    );
    assert_eq!(GemFacts::custom_empty().summary(), "Not recorded");
    let hardness_only = GemFacts::from_custom(&CustomGemData {
        mohs: Some((8.0, 8.0)),
        ..CustomGemData::default()
    });
    assert_eq!(
        hardness_only.summary(),
        "Mohs 8 \u{b7} Not recorded \u{b7} Cleavage not recorded"
    );
}

/// A specific gravity that is not finite or not positive is not recorded: the table prints a
/// dash and the sort key is empty.
///
/// A positive figure prints to two decimals and sorts by value.
#[test]
fn an_unusable_specific_gravity_reads_as_a_dash() {
    let customs = [custom_stone()];
    let lookup = EditorMaterialLookup::new(&customs);
    for sg in [f64::NAN, 0.0, -2.0, f64::INFINITY] {
        let catalogue = MaterialCatalogue::build_with_sg(&customs, &[("My Stone".to_owned(), sg)]);
        let rows = reference_rows(&catalogue, &lookup, &[]);
        let mine = row(&rows, "My Stone");
        assert_eq!(mine.sg_text, DASH_TEXT, "sg {sg}");
        assert_eq!(mine.sort.sg, None, "sg {sg}");
    }
    let catalogue = MaterialCatalogue::build_with_sg(&customs, &[("My Stone".to_owned(), 3.5)]);
    let rows = reference_rows(&catalogue, &lookup, &[]);
    let mine = row(&rows, "My Stone");
    assert_eq!(mine.sg_text, "3.50");
    assert_eq!(mine.sort.sg, Some(3.5));
}

/// A Knoop figure makes the hardness line approximate; without one the line is the Mohs figure.
#[test]
fn a_knoop_figure_makes_the_hardness_line_approximate() {
    let knoop = GemFacts {
        hardness: Some("6".to_owned()),
        knoop: Some("HK 610 (Knoop)".to_owned()),
        ..GemFacts::default()
    };
    assert_eq!(
        knoop.hardness_line().as_deref(),
        Some("about 6 (Mohs) \u{b7} HK 610 (Knoop)")
    );
    let plain = GemFacts {
        hardness: Some("6".to_owned()),
        ..GemFacts::default()
    };
    assert_eq!(plain.hardness_line().as_deref(), Some("6 (Mohs)"));
}

/// The row's search key is its five searched fields, folded and joined by U+0000, so a query
/// matches one field at a time and the key carries the folded spelling of each field.
#[test]
fn the_search_key_holds_every_searched_field_once() {
    use crate::material_reference::rows::search_fold;
    let rows = built_in_rows();
    let sapphire = row(&rows, "Sapphire");
    let expected = [
        search_fold(&sapphire.name),
        search_fold(&sapphire.species),
        search_fold(&sapphire.crystal_system),
        search_fold(&sapphire.optic_character),
        search_fold(sapphire.gem.cleavage.as_deref().unwrap_or("")),
    ]
    .join("\u{0}");
    assert_eq!(sapphire.search_key, expected);
    for row in &rows {
        assert_eq!(row.search_key.matches('\u{0}').count(), 4, "{}", row.name);
    }
    // "Corundum" ends the species field and "Trigonal" starts the crystal system: no row
    // matches across the field boundary, with or without a space.
    assert!(
        filter_rows(&rows, Filter::All, "corundumtrigonal").is_empty(),
        "no row joins two fields"
    );
    assert!(
        filter_rows(&rows, Filter::All, "rundum t").is_empty(),
        "a query spanning two fields finds no row"
    );
    assert!(sapphire.search_key.contains("ire\0cor"));
    for query in ["ire\0cor", "rundum\0t", "\0"] {
        assert!(
            filter_rows(&rows, Filter::All, query).is_empty(),
            "{query:?}"
        );
    }
    for query in ["ire", "cor", "rundum", "trigonal"] {
        assert!(
            filter_rows(&rows, Filter::All, query).contains(&sapphire),
            "{query}"
        );
    }
    // The key is folded: lowercase, and an ASCII hyphen read as the minus sign.
    let glass = row(&rows, "Glass (N-BK7)");
    assert!(
        glass.search_key.contains("glass (n\u{2212}bk7)"),
        "{}",
        glass.search_key
    );
    let topaz = row(&rows, "Topaz");
    assert!(
        topaz.search_key.starts_with("topaz\u{0}"),
        "{}",
        topaz.search_key
    );
}

/// Case-insensitive text order compares the lowercase mapping of each character: two spellings
/// of one word compare equal and the order does not allocate a lowercase string.
#[test]
fn case_insensitive_order_ignores_case() {
    use crate::material_reference::rows::cmp_ignore_case;
    use std::cmp::Ordering;
    assert_eq!(cmp_ignore_case("Sapphire", "sapphire"), Ordering::Equal);
    assert_eq!(cmp_ignore_case("Alexandrite", "beryl"), Ordering::Less);
    assert_eq!(cmp_ignore_case("beryl", "ALEXANDRIte"), Ordering::Greater);
    assert_eq!(cmp_ignore_case("", ""), Ordering::Equal);
    assert_eq!(cmp_ignore_case("a", ""), Ordering::Greater);
    assert_eq!(cmp_ignore_case("", "a"), Ordering::Less);
    // A character whose lowercase is two characters expands in place.
    assert_eq!(cmp_ignore_case("\u{130}", "i\u{307}"), Ordering::Equal);
}
