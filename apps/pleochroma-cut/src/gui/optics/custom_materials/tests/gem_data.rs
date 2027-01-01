use super::{
    super::{
        record_of,
        save::save_with_draft,
        transaction::{DraftRevision, EditorSource},
    },
    *,
};
use crate::gui::custom_material_startup::initial_custom_gem_data;
use pleochroma::optics::materials::CrystalSystem;
use pleochroma_editor::{
    material_editor::{form::SYSTEM_NOT_RECORDED, prefill},
    material_reference::CustomGemData,
};

// ---- The Gem Data section's save ----------------------------------------------------

/// The entries of a cutter's own stone: a Mohs range, a toughness range and the three texts.
fn entered_gem_data() -> GemDataForm {
    GemDataForm {
        mohs_from: "7.5".into(),
        mohs_to: "8".into(),
        toughness_from: 4,
        toughness_to: 4,
        cleavage: "Imperfect basal".into(),
        fracture: "Conchoidal".into(),
        care: "Avoid sudden temperature changes while dopping.".into(),
        source: "My notes, 2026".into(),
    }
}

/// The text a save stores for `name`'s gem data.
fn stored_gem_json(db: &Arc<Mutex<Database>>, name: &str) -> Option<String> {
    stored(db, name).gem_data_json
}

#[test]
fn a_save_with_gem_data_stores_it_and_feeds_the_side_channel() {
    let (_directory, db, ctx) = setup();
    let with_data = CustomMaterialForm {
        gem_data: entered_gem_data(),
        ..form("Gem Data Probe", 3, "")
    };
    apply_custom_material_save(&db, &ctx, with_data).expect("saves");

    // The row holds the file's table as JSON: the toughness as its word, the texts trimmed.
    let json = stored_gem_json(&db, "Gem Data Probe").expect("gem data stored");
    let table: pleochroma_formats::native::CustomGemDataTable =
        serde_json::from_str(&json).expect("the stored text is a gem data table");
    assert_eq!(table.mohs, Some([7.5, 8.0]));
    assert_eq!(
        table.toughness,
        Some(["good".to_owned(), "good".to_owned()])
    );
    assert_eq!(table.cleavage.as_deref(), Some("Imperfect basal"));
    assert_eq!(table.source.as_deref(), Some("My notes, 2026"));

    // The render context's side channel serves the card and the Material Reference.
    let c = ctx.lock().unwrap();
    let data = c
        .custom_gem_data("gem data probe")
        .expect("side channel entry");
    assert_eq!(data.crystal_system, Some(CrystalSystem::Trigonal));
    assert_eq!(data.mohs, Some((7.5, 8.0)));
    assert_eq!(data.fracture.as_deref(), Some("Conchoidal"));
    let facts = pleochroma_editor::material_reference::GemFacts::for_material(
        "Gem Data Probe",
        true,
        Some(data),
    );
    assert!(facts.user_entered);
    assert_eq!(facts.hardness.as_deref(), Some("7.5\u{2013}8"));
    assert_eq!(facts.toughness.as_deref(), Some("Good"));
    assert_eq!(facts.cleavage.as_deref(), Some("Imperfect basal"));
    drop(c);
}

#[test]
fn a_material_saved_without_gem_data_has_none() {
    let (_directory, db, ctx) = setup();
    let plain = CustomMaterialForm {
        crystal_system_idx: SYSTEM_NOT_RECORDED,
        ..form("Plain Probe", 3, "")
    };
    apply_custom_material_save(&db, &ctx, plain).expect("saves");
    assert_eq!(stored_gem_json(&db, "Plain Probe"), None);
    assert!(ctx.lock().unwrap().custom_gem_data("Plain Probe").is_none());
}

/// Save, re-open and clear a system with no gem table. Rendering always needs a system,
/// while the reference must distinguish the fallback from an explicitly chosen Trigonal.
#[test]
fn the_saved_system_reaches_the_live_and_startup_lists_without_gem_json() {
    let (_directory, db, ctx) = setup();
    let name = "System Probe";
    for (index, column, expected) in [
        (7, None, None),
        (4, Some("Orthorhombic"), Some(CrystalSystem::Orthorhombic)),
        (3, Some("Trigonal"), Some(CrystalSystem::Trigonal)),
        (7, None, None),
    ] {
        let input = CustomMaterialForm {
            crystal_system_idx: index,
            ..form(name, 3, "")
        };
        apply_custom_material_save(&db, &ctx, input).expect("save");
        let row = stored(&db, name);
        assert_eq!(row.crystal_system.as_deref(), column);
        assert_eq!(row.gem_data_json, None);
        assert_eq!(
            prefill(Some(&record_of(&row))).form.crystal_system_index,
            index
        );
        assert_eq!(
            live(&ctx, name).crystal_system,
            expected.unwrap_or(CrystalSystem::Trigonal)
        );
        let startup = initial_custom_gem_data(&[row]);
        let ctx = ctx.lock().unwrap();
        assert_eq!(*ctx.custom_material_gem_data, startup);
        let data = expected.map(|system| CustomGemData {
            crystal_system: Some(system),
            ..CustomGemData::default()
        });
        assert_eq!(ctx.custom_gem_data(name), data.as_ref());
    }
}

#[test]
fn an_invalid_system_index_cannot_erase_a_saved_choice() {
    let (_directory, db, ctx) = setup();
    let name = "System Choice";
    apply_custom_material_save(&db, &ctx, form(name, 3, "")).expect("save");
    let invalid = CustomMaterialForm {
        crystal_system_idx: -1,
        ..form(name, 3, "")
    };
    assert!(apply_custom_material_save(&db, &ctx, invalid).is_err());
    assert_eq!(
        stored(&db, name).crystal_system.as_deref(),
        Some("Trigonal")
    );
    let ctx = ctx.lock().unwrap();
    let data = ctx.custom_gem_data(name).expect("previous choice");
    assert_eq!(data.crystal_system, Some(CrystalSystem::Trigonal));
    drop(ctx);
}

#[test]
fn clearing_the_system_keeps_authored_gem_data() {
    let (_directory, db, ctx) = setup();
    let name = "Notes Probe";
    let entry = CustomMaterialForm {
        crystal_system_idx: 4,
        gem_data: entered_gem_data(),
        ..form(name, 3, "")
    };
    apply_custom_material_save(&db, &ctx, entry).expect("save");
    let before = stored_gem_json(&db, name).expect("stored gem table");
    let clear = CustomMaterialForm {
        crystal_system_idx: SYSTEM_NOT_RECORDED,
        ..reopened(&db, name)
    };
    apply_custom_material_save(&db, &ctx, clear).expect("clear system");
    let row = stored(&db, name);
    assert_eq!(row.crystal_system, None);
    assert_eq!(row.gem_data_json, Some(before));
    let ctx = ctx.lock().unwrap();
    let data = ctx.custom_gem_data(name).expect("retained gem data");
    assert_eq!(data.crystal_system, None);
    assert_eq!(data.cleavage.as_deref(), Some("Imperfect basal"));
    assert_eq!(
        *ctx.custom_material_gem_data,
        initial_custom_gem_data(&[row])
    );
}

#[test]
fn blank_gem_data_fields_clear_what_was_stored() {
    let (_directory, db, ctx) = setup();
    apply_custom_material_save(
        &db,
        &ctx,
        CustomMaterialForm {
            gem_data: entered_gem_data(),
            ..form("Gem Clear Probe", 3, "")
        },
    )
    .expect("first save");

    // A reopened form keeps every section byte for byte.
    let before = stored(&db, "Gem Clear Probe");
    let mut again = reopened(&db, "Gem Clear Probe");
    again.ri = 1.77;
    apply_custom_material_save(&db, &ctx, again).expect("saves the reopened form");
    let after = stored(&db, "Gem Clear Probe");
    assert_eq!(after.gem_data_json, before.gem_data_json);
    assert_eq!(after.inclusion_families_json, before.inclusion_families_json);
    assert_eq!(after.structure_json, before.structure_json);
    assert_eq!(
        after.per_axis_dispersion_json,
        before.per_axis_dispersion_json
    );

    apply_custom_material_save(&db, &ctx, form("Gem Clear Probe", 3, "")).expect("clearing save");
    let cleared = stored(&db, "Gem Clear Probe");
    assert_eq!(cleared.gem_data_json, None);
    assert_eq!(cleared.inclusion_families_json, None);
    assert_eq!(cleared.structure_json, None);
    assert_eq!(cleared.per_axis_dispersion_json, None);
    let ctx = ctx.lock().unwrap();
    assert_eq!(
        ctx.custom_gem_data("Gem Clear Probe"),
        Some(&CustomGemData {
            crystal_system: Some(CrystalSystem::Trigonal),
            ..CustomGemData::default()
        })
    );
}

/// Stores `name` with the gem data text `gem_data` as a newer build would have written it.
fn store_with_gem_data(db: &Arc<Mutex<Database>>, name: &str, gem_data: &str) {
    db.lock()
        .unwrap()
        .save_custom_material(&pleochroma_vault::db::sqlite::CustomMaterialParams {
            name,
            refractive_index: 1.5,
            dispersion: 0.01,
            birefringence: 0.0,
            absorption_rgb: [0.0, 0.0, 0.0],
            crystal_system: None,
            optical_character: None,
            biaxial_delta_beta_alpha: None,
            per_axis_dispersion_json: None,
            specific_gravity: None,
            color_recipe_json: None,
            dispersion_model_json: None,
            absorption_bands_json: None,
            c_axis_tilt_deg: None,
            c_axis_azimuth_deg: None,
            c_axis_second_azimuth_deg: None,
            inclusion_families_json: None,
            structure_json: None,
            gem_data_json: Some(gem_data),
        })
        .expect("the row is stored");
}

#[test]
fn a_save_under_a_new_name_carries_the_keys_of_the_material_the_dialog_was_filled_from() {
    let (_directory, db, ctx) = setup();
    store_with_gem_data(
        &db,
        "Origin Probe",
        r#"{"mohs":[7.0,8.0],"future_key":"kept"}"#,
    );
    let copy = |name: &str| CustomMaterialForm {
        gem_data: GemDataForm {
            care: "Dry with a cloth".into(),
            ..GemDataForm::default()
        },
        ..form(name, 3, "")
    };
    let capture = |name: &str| DraftRevision::capture(&db.lock().unwrap(), name).unwrap();
    let save = |name: &str, mut source: EditorSource| {
        save_with_draft(&db, &ctx, copy(name), &mut source, capture(name)).map(drop)
    };

    save("Origin Copy", EditorSource::Saved(capture("Origin Probe"))).expect("saves");
    let json = stored_gem_json(&db, "Origin Copy").expect("gem data stored");
    assert!(json.contains("future_key"), "{json}");
    let table: pleochroma_formats::native::CustomGemDataTable =
        serde_json::from_str(&json).expect("the stored text is a gem data table");
    assert_eq!(table.care.as_deref(), Some("Dry with a cloth"));
    assert_eq!(table.mohs, None, "only the unread keys come over");

    // A dialog filled empty has no source and keeps nothing.
    save("Empty Copy", EditorSource::Blank).expect("saves");
    let json = stored_gem_json(&db, "Empty Copy").expect("gem data stored");
    assert!(!json.contains("future_key"), "{json}");
}

#[test]
fn a_mohs_figure_off_the_scale_refuses_the_save_and_writes_nothing() {
    let (_directory, db, ctx) = setup();
    let bad = CustomMaterialForm {
        gem_data: GemDataForm {
            mohs_from: "11".into(),
            ..GemDataForm::default()
        },
        ..form("Gem Bad Probe", 3, "")
    };
    let error = apply_custom_material_save(&db, &ctx, bad)
        .err()
        .expect("refused");
    assert!(error.contains("Mohs"), "{error}");
    assert_eq!(
        db.lock().unwrap().get_custom_materials().unwrap(),
        [] as [pleochroma_vault::model::material::CustomMaterialRow; 0]
    );
}

#[test]
fn an_edit_of_the_index_keeps_unknown_gem_figures() {
    use pleochroma_cut_core::material::LibraryMaterial;

    let (_directory, db, ctx) = setup();
    for (name, text) in [
        ("Odd Mohs", r#"{"mohs":[0.5,3.0]}"#),
        ("Odd Word", r#"{"toughness":["superb","superb"]}"#),
    ] {
        store_with_gem_data(&db, name, text);
        let mut again = reopened(&db, name);
        again.ri = 1.6;
        apply_custom_material_save(&db, &ctx, again).expect("saves");
        let json = stored_gem_json(&db, name).expect("gem data stored");
        let kept = LibraryMaterial::decode_gem_data(&json).expect("a table");
        let before = LibraryMaterial::decode_gem_data(text).expect("a table");
        assert_eq!(kept.mohs, before.mohs, "{name}");
        assert_eq!(kept.toughness, before.toughness, "{name}");
    }
}

#[test]
fn an_empty_gem_table_does_not_block_an_edit() {
    use super::super::validation::validate_stored_material;

    let (_directory, db, ctx) = setup();
    for (name, text) in [
        ("Empty Table", "{}"),
        ("Spaced Table", "{ }"),
        ("Empty Text", ""),
        ("Blank Text", "  "),
    ] {
        store_with_gem_data(&db, name, text);
        assert_eq!(validate_stored_material(&stored(&db, name)), Ok(()), "{text:?}");
        let mut again = reopened(&db, name);
        again.ri = 1.6;
        apply_custom_material_save(&db, &ctx, again).expect("saves");
        assert_eq!(stored_gem_json(&db, name), None, "{text:?}");
    }
}

#[test]
fn deleting_a_material_drops_its_gem_data_entry() {
    let (_directory, db, ctx) = setup();
    apply_custom_material_save(
        &db,
        &ctx,
        CustomMaterialForm {
            gem_data: entered_gem_data(),
            ..form("Gem Delete Probe", 3, "")
        },
    )
    .expect("saves");
    apply_custom_material_delete(&db, &ctx, "Gem Delete Probe").expect("deletes");
    assert!(ctx.lock().unwrap().custom_material_gem_data.is_empty());
}
