use super::*;

/// A coefficient model in the form is the curve the stone is traced with: the row keeps the
/// model text and its own `n_d` / `n_F - n_C` (not the numbers the sliders still held), and
/// the live material carries the identical curve.
#[test]
fn a_coefficient_model_is_stored_and_becomes_the_materials_curve() {
    let (_directory, db, ctx) = setup();
    let model = bk7();
    let json = dispersion_model_to_json(&model);
    apply_custom_material_save(&db, &ctx, form_with_model("Coefficients", &json)).expect("saves");

    let row = stored(&db, "Coefficients");
    assert_eq!(row.dispersion_model_json.as_deref(), Some(json.as_str()));
    assert_eq!(row.refractive_index.to_bits(), model.n_d().to_bits());
    assert_eq!(row.dispersion.to_bits(), model.delta_f_c().to_bits());

    let material = live(&ctx, "Coefficients");
    assert_eq!(material.dispersion, model);
    assert_eq!(
        material.birefringence_delta, -0.008,
        "the other crystal-optics numbers are the form's"
    );
}

#[test]
fn an_unusable_index_writes_nothing() {
    use super::super::transaction::write_material;

    let (directory, db, ctx) = setup();
    let mut low = form("Low", 3, "");
    low.ri = 0.9;
    let refusal = apply_custom_material_save(&db, &ctx, low)
        .err()
        .expect("refused");
    assert!(
        refusal.contains("The refractive index must be above 1."),
        "{refusal}"
    );
    assert_eq!(db.lock().unwrap().get_custom_materials().unwrap().len(), 0);
    assert_eq!(
        ctx.lock().unwrap().custom_materials.as_slice(),
        [] as [GemMaterial; 0]
    );

    let sql = rusqlite::Connection::open(directory.path().join("vault.sqlite")).unwrap();
    let conn = sql.unchecked_transaction().unwrap();
    for index in [1.0, f32::NAN] {
        let params = pleochroma_vault::db::sqlite::CustomMaterialParams {
            name: "Low",
            refractive_index: index,
            dispersion: 0.01,
            birefringence: 0.0,
            absorption_rgb: [0.0; 3],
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
            gem_data_json: None,
        };
        let error = write_material(&conn, &params).unwrap_err().to_string();
        assert!(error.contains("must be a finite number above 1"), "{error}");
    }
}

/// The text is re-serialised on the way in, so the column always holds the canonical form.
#[test]
fn the_stored_model_text_is_canonical_whatever_the_dialog_sent() {
    let (_directory, db, ctx) = setup();
    let model = bk7();
    let canonical = dispersion_model_to_json(&model);
    let spaced = format!("  {}  ", canonical.replace(',', ", "));
    apply_custom_material_save(&db, &ctx, form_with_model("Spaced", &spaced)).expect("saves");
    assert_eq!(
        stored(&db, "Spaced").dispersion_model_json.as_deref(),
        Some(canonical.as_str())
    );
}

/// A model the engine would refuse is never written, whoever sent it: the toast says why and the
/// vault and the live list stay as they were.
#[test]
fn an_unusable_model_is_refused_and_nothing_is_written() {
    for bad in [
        "not json at all",
        r#"{"kind":"sellmeier1","b1":1.0,"c1":0.36}"#,
        r#"{"kind":"cauchy","a":0.9,"b":0.0,"c":0.0}"#,
    ] {
        let (_directory, db, ctx) = setup();
        let refusal = apply_custom_material_save(&db, &ctx, form_with_model("Refused", bad))
            .err()
            .unwrap_or_else(|| panic!("{bad} should be refused"));
        assert!(refusal.contains("cannot be used"), "{refusal}");
        let rows = db.lock().unwrap().get_custom_materials().unwrap();
        assert_eq!(rows.len(), 0, "nothing reached the vault");
        assert_eq!(
            ctx.lock().unwrap().custom_materials.as_slice(),
            [] as [GemMaterial; 0]
        );
    }
}

/// Saving in the Simple mode (blank model text) over a material that had a model drops the
/// model: the row is the plain numbers again and the curve the Cauchy fit of them.
#[test]
fn saving_without_a_model_over_a_modelled_material_returns_to_the_plain_path() {
    let (_directory, db, ctx) = setup();
    let json = dispersion_model_to_json(&bk7());
    apply_custom_material_save(&db, &ctx, form_with_model("Switch", &json)).expect("saves");
    assert!(stored(&db, "Switch").dispersion_model_json.is_some());

    apply_custom_material_save(&db, &ctx, form("Switch", 3, "")).expect("saves");
    let row = stored(&db, "Switch");
    assert_eq!(row.dispersion_model_json, None);
    assert_eq!(row.refractive_index, 1.768);
    assert_eq!(row.dispersion, 0.018);
    let plain = GemMaterial::new_custom("Switch", 1.768, 0.018, -0.008, [0.0; 3]);
    assert_eq!(live(&ctx, "Switch").dispersion, plain.dispersion);
}

/// A plain save (the existing path) never writes a model column.
#[test]
fn a_plain_save_has_no_dispersion_model_column() {
    let (_directory, db, ctx) = setup();
    apply_custom_material_save(&db, &ctx, form("Numbers", 3, "")).expect("saves");
    assert_eq!(stored(&db, "Numbers").dispersion_model_json, None);
}
