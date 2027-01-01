//! What a save in the Material Editor does to the stored color zones of a material.

use super::*;
use crate::gui::{
    optics::custom_materials::{
        save::commit_material,
        transaction::{DraftRevision, EditorSource},
    },
    rough_colour::test_store::{store_relative_zones, store_zones, watermelon},
};
use pleochroma::optics::zoning::{ZoneShape, ZonedAbsorption};
use pleochroma_cut_core::rough_plan::zoned_plan::{
    ZONING_FORMAT_VERSION, base_zone_bands, decode_zoned, encode_zoned, make_relative,
};
use pleochroma_vault::model::zoning::MaterialZoningRow;

/// The saved material whose zones the tests edit.
const MELON: &str = "Melon";

type Vault = (
    tempfile::TempDir,
    Arc<Mutex<Database>>,
    Arc<Mutex<RenderContext>>,
);

/// A library that holds the saved material [`MELON`], without zones.
fn melon() -> Vault {
    let (directory, db, ctx) = setup();
    apply_custom_material_save(&db, &ctx, form(MELON, 3, "")).expect("saves");
    (directory, db, ctx)
}

/// Saves `entry` from the dialog opened on the saved material [`MELON`], at a stone `width` wide.
fn save_from_melon(
    db: &Arc<Mutex<Database>>,
    entry: CustomMaterialForm,
    width: f32,
) -> Result<(), String> {
    let name = entry.name.to_string();
    let guard = db.lock().unwrap();
    let capture = |name: &str| DraftRevision::capture(&guard, name).expect("a revision");
    let mut source = EditorSource::Saved(capture(MELON));
    let destination = capture(&name);
    commit_material(&guard, entry, &mut source, Some(destination), width).map(drop)
}

/// [`MELON`] saved again with its stored color.
fn resave(relative_to_stone: Option<bool>) -> CustomMaterialForm {
    CustomMaterialForm {
        relative_to_stone,
        ..form(MELON, CUSTOM_KEEP_COLOR_INDEX, "")
    }
}

fn zone_row(db: &Arc<Mutex<Database>>, name: &str) -> MaterialZoningRow {
    db.lock()
        .unwrap()
        .load_material_zoning(name)
        .unwrap()
        .expect("a zone row")
}

fn zones_of(db: &Arc<Mutex<Database>>, name: &str) -> (ZonedAbsorption, bool) {
    let row = zone_row(db, name);
    let zoned = decode_zoned(&row.zoned_json).expect("readable zones");
    (zoned, row.relative_to_stone)
}

fn rod_radius(zoning: &ZonedAbsorption) -> f64 {
    let ZoneShape::CoaxialCylinder { r_out, .. } = zoning.zones[0].shape else {
        panic!("the rod is a cylinder");
    };
    r_out
}

#[test]
fn a_copy_keeps_the_zones_and_their_size_rule() {
    for relative in [false, true] {
        let (_directory, db, _ctx) = melon();
        if relative {
            store_relative_zones(&db.lock().unwrap(), MELON, &watermelon(), 6.0);
        } else {
            store_zones(&db.lock().unwrap(), MELON, &watermelon());
        }
        let original = zone_row(&db, MELON);

        let copy = form("Melon copy", CUSTOM_KEEP_COLOR_INDEX, "");
        save_from_melon(&db, copy, 7.0).expect("saves");

        assert_eq!(zones_of(&db, "Melon copy"), zones_of(&db, MELON));
        assert_eq!(zones_of(&db, "Melon copy").1, relative);
        assert_eq!(zone_row(&db, MELON), original, "{relative}");
    }
}

#[test]
fn the_check_box_converts_between_mm_and_the_stone() {
    let (_directory, db, _ctx) = melon();
    store_zones(&db.lock().unwrap(), MELON, &watermelon());
    let converted = |relative: bool, radius: f64| {
        let (zoned, stored_relative) = zones_of(&db, MELON);
        assert_eq!(stored_relative, relative);
        let found = rod_radius(&zoned);
        assert!((found - radius).abs() < 1e-6, "{found} instead of {radius}");
    };

    save_from_melon(&db, resave(Some(true)), 6.0).expect("saves");
    converted(true, 0.5);
    save_from_melon(&db, resave(Some(false)), 12.0).expect("saves");
    converted(false, 6.0);
    let row = zone_row(&db, MELON);
    save_from_melon(&db, resave(Some(false)), 12.0).expect("saves");
    assert_eq!(zone_row(&db, MELON), row);
    // A width of 0 is the default width.
    save_from_melon(&db, resave(Some(true)), 0.0).expect("saves");
    converted(true, 6.0 / 7.0);
}

#[test]
fn a_new_body_color_replaces_the_base_zone_only() {
    const EDITED: [[f32; 3]; 1] = [[520.0, 35.0, 0.4]];
    let recolored = |bands: [f32; 3]| CustomMaterialForm {
        body_bands: Some(vec![bands]),
        ..resave(None)
    };
    for relative in [false, true] {
        let (_directory, db, _ctx) = melon();
        let shaped = if relative {
            store_relative_zones(&db.lock().unwrap(), MELON, &watermelon(), 6.0);
            make_relative(&watermelon(), 6.0).expect("a unit rod").zones
        } else {
            store_zones(&db.lock().unwrap(), MELON, &watermelon());
            watermelon().zones
        };

        save_from_melon(&db, recolored(EDITED[0]), 7.0).expect("saves");
        let (zoned, stored_relative) = zones_of(&db, MELON);
        assert_eq!(base_zone_bands(&zoned.base), EDITED);
        assert_eq!(zoned.zones, shaped);
        assert_eq!(stored_relative, relative);

        let row = zone_row(&db, MELON);
        save_from_melon(&db, recolored(EDITED[0]), 7.0).expect("saves");
        assert_eq!(zone_row(&db, MELON), row);

        let material = record_of(&stored(&db, MELON));
        let refused = save_from_melon(&db, recolored([520.0, 0.0, 0.4]), 7.0)
            .expect_err("a band without a width");
        assert!(
            refused.contains("The material's absorption bands cannot be stored."),
            "{refused}"
        );
        assert_eq!(record_of(&stored(&db, MELON)), material);
        assert_eq!(zone_row(&db, MELON), row);
    }
}

#[test]
fn a_save_without_a_change_leaves_the_zone_text_alone() {
    let (_directory, db, _ctx) = melon();
    store_zones(&db.lock().unwrap(), MELON, &watermelon());
    let row = zone_row(&db, MELON);
    for choice in [None, Some(false)] {
        save_from_melon(&db, resave(choice), 7.0).expect("saves");
        let after = zone_row(&db, MELON);
        assert_eq!(after.zoned_json, row.zoned_json, "{choice:?}");
        assert_eq!(after.version, row.version, "{choice:?}");
    }
}

#[test]
fn a_damaged_zone_row_refuses_the_save() {
    let text = encode_zoned(&watermelon()).expect("valid zones");
    let with_unknown_key = text.replacen('{', "{\"added_later\":1,", 1);
    for (zoned_json, version, sentence) in [
        ("{ not json".to_owned(), ZONING_FORMAT_VERSION, ""),
        (
            text,
            ZONING_FORMAT_VERSION + 1,
            "Unsupported color zones",
        ),
        (
            with_unknown_key,
            ZONING_FORMAT_VERSION,
            "The stored color zones contain data this version cannot edit",
        ),
    ] {
        let (_directory, db, _ctx) = melon();
        db.lock()
            .unwrap()
            .save_material_zoning(&MaterialZoningRow {
                material_name: MELON.to_owned(),
                relative_to_stone: false,
                version,
                zoned_json,
            })
            .expect("stored");
        let row = zone_row(&db, MELON);
        let material = record_of(&stored(&db, MELON));

        let refused = save_from_melon(&db, form(MELON, 5, ""), 7.0).expect_err("refused");

        let start = format!("Could not save '{MELON}': {sentence}");
        assert!(refused.starts_with(&start), "{refused}");
        assert_eq!(record_of(&stored(&db, MELON)), material);
        assert_eq!(zone_row(&db, MELON), row);
    }
}
