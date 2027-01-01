//! Saving over another material: what it has of its own stays, and takes the new optics and
//! color.

use super::{
    super::{
        save::{SaveStep, commit_material, save_with_draft},
        transaction::{DraftRevision, EditorSource, Revision},
    },
    transaction_save::{SOURCE, connection, seed, side, variants_of},
    *,
};
use crate::gui::optics::color_variant_store::save_user_color_variant;
use pleochroma::optics::materials::variants::ColorVariant;
use pleochroma_cut_core::{
    material::pattern::{
        ColorPattern, PatternAxis, PatternColor, TemplateId, ZoneColor, decode_pattern,
        encode_pattern, template,
    },
    rough_plan::zoned_plan::{ZONING_FORMAT_VERSION, base_zone_bands, decode_zoned, encode_zoned},
};
use pleochroma_editor::material_editor::{zone_colors::swatch_rows, zoned_built_in};
use pleochroma_vault::model::zoning::{MaterialPatternRow, MaterialZoningRow};
use rusqlite::Connection;

/// The material the dialog is opened on in the cases that open one.
const OTHER: &str = "Draft Other";

/// A pattern whose shaped zones take `center` nanometers.
fn pattern_of(id: TemplateId, center: f32) -> ColorPattern {
    let mut pattern = template(id, PatternAxis::TABLE_NORMAL);
    pattern.base.color = PatternColor::Single(ZoneColor::solved(
        [60.0, 30.0, 110.0],
        vec![[515.0, 42.0, 0.2]],
    ));
    for zone in &mut pattern.zones {
        zone.color = PatternColor::Single(ZoneColor::solved(
            [50.0, 32.0, 60.0],
            vec![[center, 35.0, 0.1]],
        ));
    }
    pattern
}

fn give_pattern(db: &Arc<Mutex<Database>>, name: &str, pattern: &ColorPattern) {
    db.lock()
        .unwrap()
        .save_material_pattern(&MaterialPatternRow {
            material_name: name.to_owned(),
            version: pattern.format_version(),
            pattern_json: encode_pattern(pattern).unwrap(),
        })
        .unwrap();
}

fn give_zoning(db: &Arc<Mutex<Database>>, name: &str, zoned_json: String) {
    db.lock()
        .unwrap()
        .save_material_zoning(&MaterialZoningRow {
            material_name: name.to_owned(),
            relative_to_stone: false,
            version: ZONING_FORMAT_VERSION,
            zoned_json,
        })
        .unwrap();
}

fn zones_json(pattern: &ColorPattern) -> String {
    encode_zoned(&pattern.to_zoned().unwrap().expect("zoned")).unwrap()
}

fn give_variant(db: &Arc<Mutex<Database>>, name: &str, label: &str) {
    let variant = ColorVariant {
        material: name.to_owned(),
        ..side(label, 0.12)
    };
    save_user_color_variant(&db.lock().unwrap(), &variant).unwrap();
}

/// `(label, key)` of every saved color of `name`, by label.
fn colors(sql: &Connection, name: &str) -> Vec<(String, String)> {
    let mut colors: Vec<_> = variants_of(sql, name)
        .into_iter()
        .map(|row| (row.label, row.key))
        .collect();
    colors.sort();
    colors
}

/// The dialog's save of `form` over [`SOURCE`], opened on `source`.
fn overwrite(
    db: &Arc<Mutex<Database>>,
    ctx: &Arc<Mutex<RenderContext>>,
    form: CustomMaterialForm,
    mut source: EditorSource,
) -> Result<bool, String> {
    let destination = DraftRevision::capture(&db.lock().unwrap(), SOURCE).unwrap();
    save_with_draft(db, ctx, form, &mut source, destination).map(|saved| saved.overwrote_existing)
}

fn saved_on(db: &Arc<Mutex<Database>>, name: &str) -> EditorSource {
    EditorSource::Saved(DraftRevision::capture(&db.lock().unwrap(), name).unwrap())
}

/// Whether the save asked, with the destination it asked about.
fn asked_about(step: Result<SaveStep, String>) -> DraftRevision {
    match step {
        Ok(SaveStep::AsksOverwrite { form, destination }) => {
            assert_eq!(form.name.as_str(), "Y");
            destination
        }
        Ok(SaveStep::Stored(_)) => panic!("the save wrote without asking"),
        Err(error) => panic!("the save was refused: {error}"),
    }
}

#[test]
fn a_taken_name_is_asked_about_and_nothing_is_written() {
    let (dir, db, ctx) = setup();
    let sql = connection(&dir);
    apply_custom_material_save(&db, &ctx, form("Y", 0, "")).unwrap();
    let commit = |name: &str, mut source: EditorSource, approved: Option<DraftRevision>| {
        let guard = db.lock().unwrap();
        commit_material(&guard, form(name, 0, ""), &mut source, approved, 7.0)
    };
    let before = Revision::read(&sql, "Y").unwrap();

    let destination = asked_about(commit("Y", EditorSource::Blank, None));
    assert!(before == Revision::read(&sql, "Y").unwrap());

    let stored = commit("Y", EditorSource::Blank, Some(destination))
        .expect("approved")
        .stored();
    assert!(stored.publish(&ctx).overwrote_existing);

    let destination = asked_about(commit("Y", EditorSource::Blank, None));
    sql.execute(
        "UPDATE custom_gem_materials SET refractive_index = 1.9 WHERE name = 'Y'",
        [],
    )
    .unwrap();
    let error = commit("Y", EditorSource::Blank, Some(destination))
        .map(drop)
        .unwrap_err();
    assert!(error.contains("changed. Review the name and try saving again"), "{error}");

    let destination = asked_about(commit("Y", EditorSource::Blank, None));
    commit("Y", EditorSource::Blank, Some(destination))
        .expect("approved")
        .stored();
    commit("Z", EditorSource::Blank, None)
        .expect("a free name")
        .stored();

    // The name exists and was not approved: the material the dialog was opened on asks too.
    drop(asked_about(commit("Y", saved_on(&db, "Y"), None)));
}

#[test]
fn overwriting_keeps_the_colors_zones_and_pattern_of_the_replaced_material() {
    for from_saved in [false, true] {
        let (dir, db, ctx) = setup();
        let sql = connection(&dir);
        seed(&db, &ctx, &sql, TemplateId::Bicolor);
        apply_custom_material_save(&db, &ctx, form(OTHER, 0, "")).unwrap();
        give_pattern(&db, OTHER, &pattern_of(TemplateId::Uniform, 600.0));
        give_variant(&db, OTHER, "Of Other");
        let before = Revision::read(&sql, SOURCE).unwrap().side;
        let kept_colors = colors(&sql, SOURCE);

        let edit = CustomMaterialForm {
            ri: 1.80,
            // The opposite of the replaced zones: the check box is not about them.
            relative_to_stone: Some(false),
            ..form(SOURCE, 2, "")
        };
        let source = if from_saved {
            saved_on(&db, OTHER)
        } else {
            EditorSource::Blank
        };
        assert_eq!(overwrite(&db, &ctx, edit, source), Ok(true), "{from_saved}");

        assert_eq!(colors(&sql, SOURCE), kept_colors, "{from_saved}");
        let row = stored(&db, SOURCE);
        assert!((row.refractive_index - 1.80).abs() < 1e-6);
        let after = Revision::read(&sql, SOURCE).unwrap().side;
        let zoning = after.zoning.expect("zones");
        assert!(zoning.relative_to_stone);
        let zones = decode_zoned(&zoning.zoned_json).unwrap();
        let old = decode_zoned(&before.zoning.expect("zones").zoned_json).unwrap();
        assert_eq!(zones.zones, old.zones);
        let rows = swatch_rows(row.absorption_rgb);
        assert_eq!(base_zone_bands(&zones.base), rows);
        let pattern = decode_pattern(&after.pattern.expect("pattern").pattern_json).unwrap();
        let solved = pattern.to_stored_zoned().unwrap().expect("zoned");
        assert_eq!(base_zone_bands(&solved.base), rows);
    }
}

#[test]
fn overwriting_a_plain_material_brings_the_sources_side_rows() {
    #[derive(Debug, Clone, Copy, PartialEq)]
    enum Own {
        Nothing,
        Colors,
        Zones,
    }
    for own in [Own::Nothing, Own::Colors, Own::Zones] {
        let (dir, db, ctx) = setup();
        let sql = connection(&dir);
        let theirs = pattern_of(TemplateId::Bicolor, 580.0);
        apply_custom_material_save(&db, &ctx, form(OTHER, 0, "")).unwrap();
        give_pattern(&db, OTHER, &theirs);
        give_zoning(&db, OTHER, zones_json(&theirs));
        give_variant(&db, OTHER, "Of Other");
        apply_custom_material_save(&db, &ctx, form(SOURCE, 0, "")).unwrap();
        let mine = pattern_of(TemplateId::Bicolor, 620.0);
        match own {
            Own::Nothing => {}
            Own::Colors => give_variant(&db, SOURCE, "Mine"),
            Own::Zones => give_zoning(&db, SOURCE, zones_json(&mine)),
        }
        let own_colors = colors(&sql, SOURCE);

        let edit = form(SOURCE, CUSTOM_KEEP_COLOR_INDEX, "");
        let source = saved_on(&db, OTHER);
        assert_eq!(overwrite(&db, &ctx, edit, source), Ok(true), "{own:?}");

        let after = Revision::read(&sql, SOURCE).unwrap().side;
        let zoning = after.zoning.expect("zones");
        let zones = decode_zoned(&zoning.zoned_json).unwrap().zones;
        let expected = if own == Own::Zones { &mine } else { &theirs };
        let expected = expected.to_zoned().unwrap().expect("zoned").zones;
        assert_eq!(zones, expected, "{own:?}");
        if own == Own::Zones {
            assert_eq!(after.pattern, None);
        } else {
            assert_eq!(
                after.pattern.expect("pattern").pattern_json,
                encode_pattern(&theirs).unwrap(),
                "{own:?}"
            );
        }
        let copied = colors(&sql, SOURCE);
        if own == Own::Colors {
            assert_eq!(copied, own_colors);
        } else {
            assert_eq!(copied.len(), 1, "{own:?}");
            assert_eq!(copied[0].0, "Of Other");
            assert_ne!(copied[0].1, colors(&sql, OTHER)[0].1);
        }
    }
}

#[test]
fn kept_colors_that_do_not_fit_refuse_the_overwrite() {
    let ametrine = zoned_built_in("Ametrine")
        .expect("the zones encode")
        .expect("Ametrine is zoned")
        .zoning_json;
    for (zoned, expected) in [
        (None, "does not fit"),
        (
            Some(ametrine),
            "The color zones of this material have different colors by direction",
        ),
    ] {
        let (dir, db, ctx) = setup();
        let sql = connection(&dir);
        apply_custom_material_save(&db, &ctx, form(SOURCE, 0, "")).unwrap();
        if let Some(json) = zoned {
            give_zoning(&db, SOURCE, json);
        } else {
            give_variant(&db, SOURCE, "Side A");
            give_variant(&db, SOURCE, "Side B");
        }
        let before = Revision::read(&sql, SOURCE).unwrap();
        let kept_colors = colors(&sql, SOURCE);

        let isotropic = CustomMaterialForm {
            biref: 0.0,
            crystal_system_idx: 0,
            optical_character_idx: 0,
            ..form(SOURCE, 0, "")
        };
        let error = overwrite(&db, &ctx, isotropic, EditorSource::Blank).unwrap_err();
        assert!(error.contains(expected), "{error}");
        assert!(before == Revision::read(&sql, SOURCE).unwrap(), "{expected}");
        assert_eq!(colors(&sql, SOURCE), kept_colors, "{expected}");
    }
}
