//! Tests of the Color Pattern storage API against an in-memory vault.

use super::store::{load_pattern, preset_lists, remove_pattern, save_pattern, save_preset};
use crate::gui::rough_colour::{
    material_zones::with_base_bands, store::load_material_zoning, test_store::store_zones,
};
use pleochroma::optics::{
    absorption::{AbsorptionBand, AbsorptionTensor, BandShape},
    zoning::{ZoneAbsorption, ZonedAbsorption},
};
use pleochroma_cut_core::material::pattern::{
    ColorPattern, PatternAxis, TemplateId, bands_from_rows, template,
};
use pleochroma_vault::db::sqlite::{CustomMaterialParams, Database};

const WIDTH_MM: f64 = 6.5;

/// The presets the gallery offers.
fn readable(db: &Database) -> Vec<(String, ColorPattern)> {
    preset_lists(db).expect("the presets").0
}

pub(super) fn db() -> Database {
    Database::new(Some(":memory:")).expect("in-memory vault")
}

pub(super) fn add_material(db: &Database, name: &str) {
    db.save_custom_material(&CustomMaterialParams {
        name,
        refractive_index: 1.55,
        dispersion: 0.01,
        birefringence: 0.0,
        absorption_rgb: [0.1, 0.2, 0.3],
        crystal_system: None,
        optical_character: None,
        biaxial_delta_beta_alpha: None,
        per_axis_dispersion_json: None,
        specific_gravity: None,
        color_recipe_json: Some("{}"),
        dispersion_model_json: None,
        absorption_bands_json: None,
        c_axis_tilt_deg: None,
        c_axis_azimuth_deg: None,
        c_axis_second_azimuth_deg: None,
        inclusion_families_json: None,
        structure_json: None,
        gem_data_json: None,
    })
    .expect("material saved");
}

/// A template pattern with every color solved by a distinct band row.
pub(super) fn solved(id: TemplateId) -> ColorPattern {
    let mut pattern = template(id, PatternAxis::TABLE_NORMAL);
    for (n, at) in pattern.unsolved_colors().into_iter().enumerate() {
        // A handful of zone indices, exact in f32.
        let centre = 40.0_f32.mul_add(f32::from(u8::try_from(n).unwrap_or(u8::MAX)), 450.0);
        assert!(pattern.set_color_bands(at, vec![[centre, 30.0, 0.5]]));
    }
    pattern
}

fn material_bands_json(db: &Database, name: &str) -> Option<String> {
    db.get_custom_materials()
        .unwrap()
        .into_iter()
        .find(|row| row.name == name)
        .and_then(|row| row.absorption_bands_json)
}

#[test]
fn a_saved_pattern_round_trips_with_its_zones_and_the_base_color() {
    let db = db();
    add_material(&db, "Melon");
    let pattern = solved(TemplateId::Watermelon);
    save_pattern(&db, "melon", &pattern, WIDTH_MM).unwrap();

    assert_eq!(load_pattern(&db, "Melon").unwrap(), Some(pattern.clone()));
    let zoning = load_material_zoning(&db, "Melon").unwrap().unwrap();
    assert_eq!(zoning.relative_to_stone, pattern.relative_to_stone);
    assert_eq!(zoning.zoning.zones.len(), pattern.zones.len());

    // The material row carries the base color; its recipe and color triple are cleared.
    let row = db
        .get_custom_materials()
        .unwrap()
        .into_iter()
        .find(|row| row.name == "Melon")
        .unwrap();
    let base_rows = match &pattern.base.color {
        pleochroma_cut_core::material::pattern::PatternColor::Single(c) => c.bands.clone(),
        pleochroma_cut_core::material::pattern::PatternColor::Dichroic { along, .. } => {
            along.bands.clone()
        }
        other => panic!("the pattern of this test has a picked base color: {other:?}"),
    };
    let stored: Vec<[f32; 3]> =
        serde_json::from_str(row.absorption_bands_json.as_deref().unwrap()).unwrap();
    assert_eq!(stored, base_rows);
    assert_eq!(row.absorption_rgb, [0.0; 3]);
    assert_eq!(row.color_recipe_json, None);
}

#[test]
fn a_uniform_pattern_removes_the_zones_and_an_unsolved_one_is_refused() {
    let db = db();
    add_material(&db, "Melon");
    save_pattern(&db, "Melon", &solved(TemplateId::Watermelon), WIDTH_MM).unwrap();
    assert!(load_material_zoning(&db, "Melon").unwrap().is_some());
    save_pattern(&db, "Melon", &solved(TemplateId::Uniform), WIDTH_MM).unwrap();
    assert!(load_material_zoning(&db, "Melon").unwrap().is_none());
    assert!(load_pattern(&db, "Melon").unwrap().is_some());

    let unsolved = template(TemplateId::Bicolor, PatternAxis::TABLE_NORMAL);
    let error = save_pattern(&db, "Melon", &unsolved, WIDTH_MM).unwrap_err();
    assert!(format!("{error:#}").contains("Pick a color"), "{error:#}");
}

/// A save with an unsolved color writes nothing; a solved one
/// writes the written-down band row, drops the color recipe and stores zones that do not
/// depend on the width of the save. Fails when the desktop converts records on its own or
/// writes part of a refused save.
#[test]
fn a_refused_save_writes_nothing_and_a_saved_one_holds_the_written_rows() {
    let db = db();
    add_material(&db, "Melon");
    let mut pattern = template(TemplateId::Watermelon, PatternAxis::TABLE_NORMAL);
    assert!(save_pattern(&db, "Melon", &pattern, 9.0).is_err());
    assert_eq!(load_pattern(&db, "Melon").unwrap(), None);
    assert!(load_material_zoning(&db, "Melon").unwrap().is_none());
    assert_eq!(material_bands_json(&db, "Melon"), None);

    for (at, row) in pattern
        .unsolved_colors()
        .into_iter()
        .zip([[610.0_f32, 45.0, 0.25], [520.0, 35.0, 0.75]])
    {
        assert!(pattern.set_color_bands(at, vec![row]));
    }
    save_pattern(&db, "Melon", &pattern, 9.0).unwrap();
    let rows: Vec<[f32; 3]> =
        serde_json::from_str(&material_bands_json(&db, "Melon").expect("bands")).unwrap();
    assert_eq!(rows, [[610.0, 45.0, 0.25]]);
    let at_nine = load_material_zoning(&db, "Melon").unwrap().unwrap();
    save_pattern(&db, "Melon", &pattern, 2.0).unwrap();
    let at_two = load_material_zoning(&db, "Melon").unwrap().unwrap();
    assert!(at_nine.relative_to_stone);
    assert_eq!(at_nine.zoning, at_two.zoning);
    assert_eq!(load_pattern(&db, "Melon").unwrap(), Some(pattern));

    // Reopened on a stone of another width the material is zoned, in per-millimeter units.
    let mut material = pleochroma::optics::materials::GemMaterial::diamond();
    material.name = "Melon".to_owned();
    let material = crate::gui::rough_colour::store::with_stored_zoning(&db, material, 4.0);
    assert_eq!(
        material.absorption_unit,
        pleochroma::optics::materials::AbsorptionUnit::PerMm
    );
    assert_eq!(material.zoning.expect("zoned").zones.len(), 1);
}

#[test]
fn a_pattern_needs_a_saved_material() {
    let db = db();
    let error = save_pattern(&db, "Nowhere", &solved(TemplateId::Bicolor), WIDTH_MM).unwrap_err();
    assert!(format!("{error:#}").contains("Nowhere"), "{error:#}");
    assert_eq!(load_pattern(&db, "Nowhere").unwrap(), None);
}

#[test]
fn removing_drops_pattern_and_zones_but_keeps_the_material() {
    let db = db();
    add_material(&db, "Melon");
    save_pattern(&db, "Melon", &solved(TemplateId::Bicolor), WIDTH_MM).unwrap();
    remove_pattern(&db, "melon").unwrap();
    assert_eq!(load_pattern(&db, "Melon").unwrap(), None);
    assert!(load_material_zoning(&db, "Melon").unwrap().is_none());
    assert!(
        material_bands_json(&db, "Melon").is_some(),
        "the base color stays"
    );
    remove_pattern(&db, "Melon").unwrap();
}

#[test]
fn a_saved_preset_is_listed_by_its_trimmed_name_with_its_pattern() {
    let db = db();
    assert_eq!(readable(&db).len(), 0);
    let pattern = solved(TemplateId::Tricolor);
    save_preset(&db, "  Bravo ", &pattern).unwrap();
    save_preset(&db, "Alpha", &solved(TemplateId::Bicolor)).unwrap();
    assert!(save_preset(&db, "  ", &pattern).is_err());

    let presets = readable(&db);
    assert_eq!(
        presets
            .iter()
            .map(|(name, _)| name.as_str())
            .collect::<Vec<_>>(),
        ["Alpha", "Bravo"]
    );
    assert_eq!(presets[1].1, pattern);
}

#[test]
fn a_delete_takes_the_exact_row_and_tells_when_there_is_none() {
    use super::store::delete_and_reload;
    use pleochroma_vault::model::zoning::ColorPatternPresetRow;
    let db = db();
    let pattern = solved(TemplateId::Tricolor);
    db.save_color_pattern_preset(&ColorPatternPresetRow {
        name: " Drop ".to_owned(),
        pattern_json: pleochroma_cut_core::material::pattern::encode_pattern(&pattern).unwrap(),
        version: pattern.format_version(),
    })
    .unwrap();
    save_preset(&db, "Drop", &pattern).unwrap();
    save_preset(&db, "Keep", &solved(TemplateId::Bicolor)).unwrap();
    for (name, expected) in [(" Drop ", true), (" Drop ", false), ("drop", false)] {
        let (deleted, (saved, unreadable)) = delete_and_reload(&db, name).unwrap();
        assert_eq!(deleted, expected, "{name:?}");
        let names: Vec<&str> = saved.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(names, ["Drop", "Keep"]);
        assert_eq!(unreadable, [] as [(std::string::String, pleochroma_editor::color_pattern::presets::PresetState); 0]);
    }
}

#[test]
fn a_row_of_a_newer_version_is_listed_once_and_never_replaced() {
    use super::store::{delete_preset, replace_preset};
    use pleochroma_cut_core::material::pattern::{PATTERN_FORMAT_VERSION, encode_pattern};
    use pleochroma_editor::color_pattern::presets::{PresetState, newer_preset_sentence};
    use pleochroma_vault::model::zoning::ColorPatternPresetRow;
    let db = db();
    let text = encode_pattern(&solved(TemplateId::Bicolor)).unwrap();
    db.save_color_pattern_preset(&ColorPatternPresetRow {
        name: "Next".to_owned(),
        pattern_json: text.clone(),
        version: PATTERN_FORMAT_VERSION + 1,
    })
    .unwrap();
    save_preset(&db, "Keep", &solved(TemplateId::Bicolor)).unwrap();

    let (saved, unreadable) = preset_lists(&db).unwrap();
    let names: Vec<&str> = saved.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, ["Keep"]);
    assert_eq!(unreadable, [("Next".to_owned(), PresetState::Newer)]);

    assert!(replace_preset(&db, "next", &solved(TemplateId::Tricolor)).is_err());
    let error = delete_preset(&db, "Next").unwrap_err();
    assert_eq!(format!("{error:#}"), newer_preset_sentence("Next"));
    let row = db
        .load_color_pattern_presets()
        .unwrap()
        .into_iter()
        .find(|row| row.name == "Next")
        .expect("the row is kept");
    assert_eq!(row.pattern_json, text);
    assert_eq!(row.version, PATTERN_FORMAT_VERSION + 1);
}

#[test]
fn each_row_has_one_state() {
    use super::store::read_preset;
    use pleochroma_cut_core::material::pattern::{PATTERN_FORMAT_VERSION, encode_pattern};
    use pleochroma_editor::color_pattern::presets::PresetState;
    use pleochroma_vault::model::zoning::ColorPatternPresetRow;
    let pattern = solved(TemplateId::Bicolor);
    let good = encode_pattern(&pattern).unwrap();
    let row = |pattern_json: &str, version: u32| ColorPatternPresetRow {
        name: "Row".to_owned(),
        pattern_json: pattern_json.to_owned(),
        version,
    };
    let now = pattern.format_version();
    assert_eq!(read_preset(&row(&good, now)), Ok(pattern));
    assert_eq!(
        read_preset(&row(&good, PATTERN_FORMAT_VERSION + 1)),
        Err(PresetState::Newer)
    );
    assert_eq!(
        read_preset(&row(r#"{"version":99}"#, now)),
        Err(PresetState::Newer)
    );
    assert_eq!(
        read_preset(&row("not a pattern", now)),
        Err(PresetState::Damaged)
    );

    let (saved, unreadable) = preset_lists(&db()).unwrap();
    assert!(saved.is_empty() && unreadable.is_empty());
}

#[test]
fn a_preset_that_cannot_be_read_is_skipped() {
    let db = db();
    save_preset(&db, "Good", &solved(TemplateId::Bicolor)).unwrap();
    db.save_color_pattern_preset(&pleochroma_vault::model::zoning::ColorPatternPresetRow {
        name: "Broken".to_string(),
        pattern_json: "{ not json".to_string(),
        version: 1,
    })
    .unwrap();
    let presets = readable(&db);
    assert_eq!(presets.len(), 1);
    assert_eq!(presets[0].0, "Good");
}

/// A taken preset name (also by case only, also a row this build cannot read) is never
/// overwritten by a plain save. Replacement is explicit and refuses a row that cannot be read.
#[test]
fn a_preset_name_that_is_taken_is_replaced_only_explicitly() {
    use super::store::{preset_conflict, replace_preset};
    let db = db();
    let first = solved(TemplateId::Bicolor);
    save_preset(&db, "Warm", &first).unwrap();
    assert!(preset_conflict(&db, " warm ").unwrap().is_some());
    assert!(preset_conflict(&db, "Cool").unwrap().is_none());

    let other = solved(TemplateId::Tricolor);
    let error = save_preset(&db, "WARM", &other).unwrap_err();
    assert!(format!("{error:#}").contains("Warm"), "{error:#}");
    assert_eq!(readable(&db), vec![("Warm".to_owned(), first)]);

    replace_preset(&db, "WARM", &other).unwrap();
    assert_eq!(readable(&db), vec![("Warm".to_owned(), other.clone())]);

    // A row a newer build wrote is not in the gallery, but it is a conflict and stays intact.
    db.save_color_pattern_preset(&pleochroma_vault::model::zoning::ColorPatternPresetRow {
        name: "Future".to_string(),
        pattern_json: r#"{"version":99}"#.to_string(),
        version: 99,
    })
    .unwrap();
    assert!(preset_conflict(&db, "future").unwrap().is_some());
    assert!(save_preset(&db, "FUTURE", &other).is_err());
    assert!(replace_preset(&db, "FUTURE", &other).is_err());
    let kept = db.load_color_pattern_presets().unwrap();
    assert!(
        kept.iter()
            .any(|row| row.name == "Future" && row.version == 99)
    );
}

#[test]
fn a_pattern_with_a_variant_and_three_colors_is_stored_as_version_two_and_a_plain_one_as_one() {
    use pleochroma::optics::materials::variants::built_in_variants;
    use pleochroma_cut_core::material::pattern::{
        PATTERN_BASE_FORMAT_VERSION, PATTERN_FORMAT_VERSION, PatternColor, ZoneColor,
    };
    let db = db();
    add_material(&db, "Melon");

    // A pattern without a variant or three-color zone stays a version 1 row.
    save_pattern(&db, "Melon", &solved(TemplateId::Bicolor), WIDTH_MM).unwrap();
    let row = db.load_material_pattern("Melon").unwrap().unwrap();
    assert_eq!(row.version, PATTERN_BASE_FORMAT_VERSION);
    assert!(row.pattern_json.starts_with(r#"{"version":1,"#));

    // A variant zone and a three-color base need version 2, in the row and in the text.
    let yellow = built_in_variants("Sapphire")
        .into_iter()
        .find(|variant| variant.key == "sapphire.yellow")
        .unwrap();
    let mut rich = solved(TemplateId::Bicolor);
    let color = |centre: f32| ZoneColor::solved([50.0, 30.0, 100.0], vec![[centre, 40.0, 0.3]]);
    rich.base.color = PatternColor::Trichroic {
        alpha: color(450.0),
        beta: color(520.0),
        gamma: color(600.0),
    };
    rich.zones[0].color = PatternColor::from_variant(&yellow);
    let rich = rich.with_required_version();
    save_pattern(&db, "Melon", &rich, WIDTH_MM).unwrap();
    let row = db.load_material_pattern("Melon").unwrap().unwrap();
    assert_eq!(row.version, PATTERN_FORMAT_VERSION);
    assert!(row.pattern_json.starts_with(r#"{"version":2,"#));
    assert_eq!(load_pattern(&db, "Melon").unwrap(), Some(rich));

    // The material row shows the alpha color of the base zone.
    let material = db
        .get_custom_materials()
        .unwrap()
        .into_iter()
        .find(|row| row.name == "Melon")
        .unwrap();
    let stored: Vec<[f32; 3]> =
        serde_json::from_str(material.absorption_bands_json.as_deref().unwrap()).unwrap();
    assert_eq!(stored, vec![[450.0, 40.0, 0.3]]);
}

/// A Uniform pattern with a two-color, three-color or variant base keeps every ray when it
/// is saved and the material is rebuilt from the vault. The old save wrote the Along (or alpha)
/// rows only and deleted the zoning, so the reopened material lost the other rays.
#[test]
fn a_uniform_directional_pattern_keeps_every_ray_through_save_and_reload() {
    use pleochroma::optics::materials::{GemMaterial, variants::built_in_variants};
    use pleochroma_cut_core::material::pattern::{PatternColor, ZoneColor};

    let color = |centre: f32| ZoneColor::solved([50.0, 30.0, 100.0], vec![[centre, 40.0, 0.3]]);
    let rows = |centre: f32| bands_from_rows(&[[centre, 40.0, 0.3]]);
    let yellow = built_in_variants("Sapphire")
        .into_iter()
        .find(|variant| variant.key == "sapphire.yellow")
        .unwrap();
    let cases = [
        (
            PatternColor::Dichroic {
                along: color(450.0),
                across: color(610.0),
            },
            AbsorptionTensor::uniaxial(rows(450.0), rows(610.0)),
        ),
        (
            PatternColor::Trichroic {
                alpha: color(450.0),
                beta: color(520.0),
                gamma: color(600.0),
            },
            AbsorptionTensor::biaxial(rows(450.0), rows(520.0), rows(600.0)),
        ),
        // Narrow bands (a few nanometers wide) keep their width, not just their centre.
        (
            PatternColor::Dichroic {
                along: ZoneColor::solved([50.0, 30.0, 100.0], vec![[450.0, 2.0, 0.3]]),
                across: ZoneColor::solved([50.0, 30.0, 100.0], vec![[610.0, 3.0, 0.3]]),
            },
            AbsorptionTensor::uniaxial(
                bands_from_rows(&[[450.0, 2.0, 0.3]]),
                bands_from_rows(&[[610.0, 3.0, 0.3]]),
            ),
        ),
        (PatternColor::from_variant(&yellow), {
            let PatternColor::Variant { absorption, .. } = PatternColor::from_variant(&yellow)
            else {
                unreachable!("from_variant builds a variant")
            };
            absorption.to_tensor()
        }),
    ];
    for (base, expected) in cases {
        let db = db();
        add_material(&db, "Melon");
        let mut pattern = solved(TemplateId::Uniform);
        pattern.base.color = base;
        let pattern = pattern.with_required_version();
        save_pattern(&db, "Melon", &pattern, WIDTH_MM).unwrap();

        let stored = load_material_zoning(&db, "Melon")
            .unwrap()
            .expect("the base zone is stored");
        assert_eq!(stored.zoning.zones.len(), 0);
        assert_eq!(stored.zoning.base.tensor, expected);

        let mut material = GemMaterial::diamond();
        material.name = "Melon".to_owned();
        let material = crate::gui::rough_colour::store::with_stored_zoning(&db, material, WIDTH_MM);
        assert_eq!(material.absorption, expected);
        assert_eq!(load_pattern(&db, "Melon").unwrap(), Some(pattern));
    }
}

/// A host that cannot show the pattern's colors refuses the save with a sentence naming the
/// host and the zone; a host of the right rank accepts it.
#[test]
fn an_optically_incompatible_host_refuses_the_pattern() {
    use super::store::ensure_host_accepts;
    use pleochroma::optics::materials::{GemMaterial, variants::TensorRank};
    use pleochroma_cut_core::material::pattern::{PatternColor, ZoneColor};

    let color = |centre: f32| ZoneColor::solved([50.0, 30.0, 100.0], vec![[centre, 40.0, 0.3]]);
    let mut dichroic = solved(TemplateId::Uniform);
    dichroic.base.color = PatternColor::Dichroic {
        along: color(450.0),
        across: color(610.0),
    };
    let mut trichroic = solved(TemplateId::Uniform);
    trichroic.base.color = PatternColor::Trichroic {
        alpha: color(450.0),
        beta: color(520.0),
        gamma: color(600.0),
    };

    let diamond = GemMaterial::diamond();
    let error =
        ensure_host_accepts("Melon", &dichroic, &diamond, TensorRank::Isotropic).unwrap_err();
    let sentence = format!("{error:#}");
    assert!(
        sentence.contains(&diamond.name) && sentence.contains("Melon"),
        "{sentence}"
    );

    let sapphire = GemMaterial::sapphire();
    ensure_host_accepts("Melon", &dichroic, &sapphire, TensorRank::Uniaxial).unwrap();
    assert!(ensure_host_accepts("Melon", &trichroic, &sapphire, TensorRank::Uniaxial).is_err());
    // A one-color pattern is a legacy color on any host and is accepted.
    ensure_host_accepts(
        "Melon",
        &solved(TemplateId::Uniform),
        &diamond,
        TensorRank::Isotropic,
    )
    .unwrap();
}

/// A preset row a newer Pleochroma wrote is refused with a sentence to use the newer one;
/// a damaged row is listed, offered with its own sentence and deleted by its exact name.
#[test]
fn the_unreadable_presets_are_listed_and_a_delete_reloads_both_lists() {
    use super::store::delete_and_reload;
    use pleochroma_editor::color_pattern::presets::PresetState;
    use pleochroma_vault::model::zoning::ColorPatternPresetRow;
    let db = db();
    for (name, json, version) in [
        ("Future", r#"{"version":99}"#, 99),
        ("Broken", "{ not json", 1),
    ] {
        db.save_color_pattern_preset(&ColorPatternPresetRow {
            name: name.to_string(),
            pattern_json: json.to_string(),
            version,
        })
        .unwrap();
    }
    save_preset(&db, "Keep", &solved(TemplateId::Bicolor)).unwrap();
    let mut listed = preset_lists(&db).unwrap().1;
    listed.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(
        listed,
        [
            ("Broken".to_owned(), PresetState::Damaged),
            ("Future".to_owned(), PresetState::Newer)
        ]
    );
    // The newer row is refused and nothing changes; the damaged one goes.
    assert!(delete_and_reload(&db, "Future").is_err());
    let (deleted, (saved, unreadable)) = delete_and_reload(&db, "Broken").unwrap();
    assert!(deleted);
    assert_eq!(saved.len(), 1);
    assert_eq!(unreadable, [("Future".to_owned(), PresetState::Newer)]);
}

#[test]
fn a_newer_preset_is_refused_and_a_damaged_one_can_be_deleted() {
    use super::store::delete_preset;
    use pleochroma_editor::color_pattern::presets::damaged_preset_sentence;
    use pleochroma_vault::model::zoning::ColorPatternPresetRow;
    let db = db();
    for (name, json, version) in [
        ("Future", r#"{"version":99}"#, 99),
        ("Broken", "{ not json", 1),
    ] {
        db.save_color_pattern_preset(&ColorPatternPresetRow {
            name: name.to_string(),
            pattern_json: json.to_string(),
            version,
        })
        .unwrap();
    }
    let error = delete_preset(&db, "Future").unwrap_err();
    assert!(
        format!("{error:#}").contains("newer Pleochroma"),
        "{error:#}"
    );
    let names = || -> Vec<String> {
        db.load_color_pattern_presets()
            .unwrap()
            .into_iter()
            .map(|row| row.name)
            .collect()
    };
    assert!(names().contains(&"Future".to_owned()));

    assert!(damaged_preset_sentence("Broken").contains("unreadable"));
    assert!(delete_preset(&db, "Broken").unwrap());
    assert!(!names().contains(&"Broken".to_owned()));
    assert!(
        names().contains(&"Future".to_owned()),
        "the newer row is untouched"
    );

    save_preset(&db, "Keep", &solved(TemplateId::Bicolor)).unwrap();
    assert!(delete_preset(&db, "Keep").unwrap());
}

#[test]
fn energy_rows_stay_energy_bands_in_the_edited_base_zone() {
    let wavelength =
        ZoneAbsorption::per_mm(AbsorptionTensor::isotropic(vec![AbsorptionBand::new(
            480.0, 40.0, 0.05,
        )]));
    let zoning = ZonedAbsorption::new(wavelength);
    let rows = [[560.0_f32, 1800.0, 0.3], [450.0, 40.0, 0.1]];
    let updated = with_base_bands(&zoning, &rows).expect("a new base color");
    assert_eq!(updated.base.tensor.o_ray, bands_from_rows(&rows));
    assert_eq!(
        updated.base.tensor.o_ray[0].shape,
        BandShape::GaussianEnergy
    );
    assert_eq!(
        updated.base.tensor.o_ray[1].shape,
        BandShape::GaussianWavelength
    );

    // Saved and read back, the same rows give the same base zone.
    let db = db();
    store_zones(&db, "Energy", &updated);
    let stored = load_material_zoning(&db, "Energy").unwrap().unwrap();
    assert_eq!(stored.zoning.base.tensor.o_ray, bands_from_rows(&rows));
}
