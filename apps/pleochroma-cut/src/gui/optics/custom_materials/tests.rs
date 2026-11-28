//! The material editor's save path: both color payloads reach the vault row and the render
//! context, whichever mode is active, and saving in fantasy mode never deletes the recipe.

use super::{
    CUSTOM_KEEP_COLOR_INDEX, CustomMaterialForm, absorption_rgb_for_color_index,
    apply_custom_material_delete, apply_custom_material_save, crystal_axis::DefaultAxisForm,
    gem_data_form::GemDataForm, restore_trace,
};
use crate::{bridge::render_thread::RenderContext, gui::optics::physics_state::PhysicsState};
use pleochroma::optics::{
    chromophore::{ChromophoreCatalogue, ColorRecipe, ResolvedBands, resolve},
    dispersion::DispersionModel,
    materials::GemMaterial,
};
use pleochroma_cut_core::{
    material::{ActiveColor, ColorMode},
    native::dispersion_model_to_json,
};
use pleochroma_vault::db::sqlite::Database;
use slint::SharedString;
use std::sync::{Arc, Mutex};

fn ruby_mode() -> ColorMode {
    let cat = ChromophoreCatalogue::global();
    let mut recipe = ColorRecipe::new("corundum", cat.data_version);
    recipe.set_amount("Cr", 0.3);
    let (tensor, _) = resolve(&recipe, cat).expect("ruby resolves");
    recipe.resolved_bands = ResolvedBands::from_tensor(&tensor);
    ColorMode::physics(recipe, [0.1, 0.2, 0.3])
}

/// `mode` as the JSON the vault row keeps.
fn json_of(mode: &ColorMode) -> String {
    mode.try_to_json().expect("the mode serialises")
}

fn form(name: &str, color_idx: i32, json: &str) -> CustomMaterialForm {
    CustomMaterialForm {
        name: SharedString::from(name),
        ri: 1.768,
        disp: 0.018,
        biref: -0.008,
        color_idx,
        crystal_system_idx: 3,
        optical_character_idx: 2,
        biaxial_delta_beta_alpha: 0.0,
        specific_gravity: 0.0,
        apply_to_live_render: false,
        color_recipe_json: SharedString::from(json),
        dispersion_model_json: SharedString::default(),
        body_bands: None,
        body_rays: None,
        default_axis: DefaultAxisForm::default(),
        physics: None,
        gem_data: None,
    }
}

/// A plain-swatch form carrying the Dispersion section's model text.
fn form_with_model(name: &str, model_json: &str) -> CustomMaterialForm {
    CustomMaterialForm {
        dispersion_model_json: SharedString::from(model_json),
        ..form(name, 3, "")
    }
}

/// The live copy of the saved material called `name`, taken so the render context's lock is
/// released at once.
fn live(ctx: &Arc<Mutex<RenderContext>>, name: &str) -> GemMaterial {
    ctx.lock()
        .unwrap()
        .custom_materials
        .iter()
        .find(|m| m.name == name)
        .cloned()
        .expect("the material is in the live list")
}

/// The N-BK7 glass curve: a three-term Sellmeier that no refractive index and dispersion pair
/// can describe.
fn bk7() -> DispersionModel {
    GemMaterial::by_name("Glass (N-BK7)")
        .expect("N-BK7 is a built-in")
        .dispersion
}

fn setup() -> (Arc<Mutex<Database>>, Arc<Mutex<RenderContext>>) {
    let db = Database::new(Some(":memory:")).expect("in-memory database");
    (
        Arc::new(Mutex::new(db)),
        Arc::new(Mutex::new(RenderContext::default())),
    )
}

fn stored(
    db: &Arc<Mutex<Database>>,
    name: &str,
) -> pleochroma_vault::model::material::CustomMaterialRow {
    db.lock()
        .unwrap()
        .get_custom_materials()
        .unwrap()
        .into_iter()
        .find(|r| r.name == name)
        .expect("row saved")
}

#[test]
fn a_refused_apply_puts_the_previous_trace_back() {
    let (db, ctx) = setup();
    {
        let mut c = ctx.lock().unwrap();
        c.material_name = "Diamond".to_owned();
        c.material_unresolved = Some("Mystery".to_owned());
        c.dirty = false;
    }
    let outcome = apply_custom_material_save(
        &db,
        &ctx,
        CustomMaterialForm {
            apply_to_live_render: true,
            ..form("Restore Probe", 3, "")
        },
    )
    .expect("the save succeeds");
    assert_eq!(ctx.lock().unwrap().material_name, "Restore Probe");
    let previous = outcome.previous_trace.expect("an apply records the trace");
    let mut c = ctx.lock().unwrap();
    restore_trace(&mut c, previous);
    assert_eq!(c.material_name, "Diamond");
    assert!(c.material_override.is_none());
    assert_eq!(c.material_unresolved.as_deref(), Some("Mystery"));
    assert!(c.dirty);
    drop(c);
}

#[test]
fn a_refused_re_save_restores_the_fresh_copy_of_a_same_named_override() {
    let (db, ctx) = setup();
    apply_custom_material_save(&db, &ctx, form("Restore Probe", 3, "")).expect("first save");
    let old_copy = live(&ctx, "Restore Probe");
    {
        let mut c = ctx.lock().unwrap();
        c.material_override = Some(old_copy.clone());
        drop(c);
    }
    let outcome = apply_custom_material_save(
        &db,
        &ctx,
        CustomMaterialForm {
            apply_to_live_render: true,
            ri: 1.9,
            ..form("Restore Probe", 3, "")
        },
    )
    .expect("the re-save succeeds");
    let fresh_copy = live(&ctx, "Restore Probe");
    assert_ne!(
        fresh_copy.dispersion, old_copy.dispersion,
        "the second save changed the optics"
    );
    let previous = outcome.previous_trace.expect("an apply records the trace");
    let mut c = ctx.lock().unwrap();
    restore_trace(&mut c, previous);
    let restored = c.material_override.clone().expect("the override is back");
    drop(c);
    assert_eq!(
        restored.dispersion, fresh_copy.dispersion,
        "the restored override carries the NEW optics"
    );
}

#[test]
fn a_physics_save_stores_both_payloads_and_flags_the_material() {
    let (db, ctx) = setup();
    let mode = ruby_mode();
    apply_custom_material_save(
        &db,
        &ctx,
        form("Physics Ruby", CUSTOM_KEEP_COLOR_INDEX, &json_of(&mode)),
    )
    .expect("saves");
    let row = stored(&db, "Physics Ruby");
    let back = ColorMode::from_json(row.color_recipe_json.as_deref().unwrap()).unwrap();
    assert_eq!(back.active, ActiveColor::Physics);
    assert_eq!(
        back.fantasy_rgb,
        [0.1, 0.2, 0.3],
        "the fantasy payload survives"
    );
    assert_eq!(back.last_recipe, mode.last_recipe);
    assert_eq!(
        row.absorption_rgb,
        mode.fallback_rgb(),
        "older builds read the fallback"
    );

    let material = live(&ctx, "Physics Ruby");
    assert_eq!(
        material.absorption,
        mode.resolve_tensor(),
        "rendered from the stored bands"
    );
    assert!(
        ctx.lock()
            .unwrap()
            .custom_material_physics
            .iter()
            .any(|n| n == "Physics Ruby")
    );
}

#[test]
fn saving_in_fantasy_mode_keeps_the_recipe_and_unflags_the_material() {
    let (db, ctx) = setup();
    let mut mode = ruby_mode();
    apply_custom_material_save(
        &db,
        &ctx,
        form("Parked", CUSTOM_KEEP_COLOR_INDEX, &json_of(&mode)),
    )
    .expect("saves");
    // Physics -> fantasy -> save: the preset (2 = Red) is the fantasy payload now.
    mode.switch_to_fantasy();
    apply_custom_material_save(&db, &ctx, form("Parked", 2, &json_of(&mode))).expect("saves");
    let row = stored(&db, "Parked");
    let back = ColorMode::from_json(row.color_recipe_json.as_deref().unwrap()).unwrap();
    assert_eq!(back.active, ActiveColor::Fantasy);
    assert!(back.last_recipe.is_some(), "the recipe was NOT deleted");
    assert_eq!(back.fantasy_rgb, row.absorption_rgb);
    assert_eq!(row.absorption_rgb, super::absorption_rgb_for_color_index(2));
    assert!(
        ctx.lock().unwrap().custom_material_physics.is_empty(),
        "fantasy-active: no physics default width"
    );
}

#[test]
fn custom_keep_uses_the_stored_fantasy_payload_not_the_old_row() {
    let (db, ctx) = setup();
    let mut mode = ColorMode::fantasy([0.4, 0.5, 0.6]);
    mode.last_recipe = ruby_mode().last_recipe;
    apply_custom_material_save(
        &db,
        &ctx,
        form("Keep", CUSTOM_KEEP_COLOR_INDEX, &json_of(&mode)),
    )
    .expect("saves");
    assert_eq!(stored(&db, "Keep").absorption_rgb, [0.4, 0.5, 0.6]);
}

#[test]
fn a_plain_fantasy_save_has_no_recipe_column() {
    let (db, ctx) = setup();
    apply_custom_material_save(&db, &ctx, form("Plain", 3, "")).expect("saves");
    let row = stored(&db, "Plain");
    assert_eq!(row.color_recipe_json, None);
    assert_eq!(row.absorption_rgb, super::absorption_rgb_for_color_index(3));
}

/// The swatch the dialog preselects for a stored material
/// (`push_selected_custom_material_fields`).
fn preselected_swatch(stored_mode: &ColorMode) -> i32 {
    super::color_index_for_absorption_rgb(stored_mode.fantasy_rgb)
        .unwrap_or(CUSTOM_KEEP_COLOR_INDEX)
}

/// Without the physics editor the dialog still opens a stored physics material (Fantasy
/// controls shown) and Save hands the state's JSON and the preselected swatch back: nothing the
/// user did not touch may change -- not the mode, not the recipe, not one byte of the JSON.
#[test]
fn opening_and_saving_a_physics_material_untouched_keeps_it_byte_identical() {
    let cat = ChromophoreCatalogue::global();
    let preset_two = super::absorption_rgb_for_color_index(2);
    for fantasy_rgb in [[0.1, 0.2, 0.3], preset_two] {
        let (db, ctx) = setup();
        let mut mode = ruby_mode();
        mode.fantasy_rgb = fantasy_rgb;
        apply_custom_material_save(
            &db,
            &ctx,
            form("Hidden Editor", CUSTOM_KEEP_COLOR_INDEX, &json_of(&mode)),
        )
        .expect("saves");
        let before = stored(&db, "Hidden Editor");
        let before_json = before
            .color_recipe_json
            .clone()
            .expect("a recipe is stored");

        // Open exactly as the dialog does, then save without touching the color.
        let state = PhysicsState::open(
            &before_json,
            before.absorption_rgb,
            "Hidden Editor",
            0.0,
            cat,
            0,
        );
        assert!(state.is_physics() && !state.is_dirty());
        let idx = preselected_swatch(&mode);
        apply_custom_material_save(&db, &ctx, form("Hidden Editor", idx, &state.mode_json()))
            .expect("saves");

        let after = stored(&db, "Hidden Editor");
        assert_eq!(after.color_recipe_json, before.color_recipe_json);
        assert_eq!(after.absorption_rgb, before.absorption_rgb);
        assert!(
            ctx.lock()
                .unwrap()
                .custom_material_physics
                .iter()
                .any(|n| n == "Hidden Editor"),
            "it still renders from its recipe"
        );
    }
}

/// A color text the swatch row leaves alone is stored exactly as it came -- even when it is not
/// the canonical serialisation -- and a changed swatch re-serialises it.
#[test]
fn a_color_text_nobody_changed_is_written_back_verbatim() {
    let (db, ctx) = setup();
    let mode = ruby_mode();
    let pretty = serde_json::to_string_pretty(&mode).expect("serialises");
    assert_ne!(
        pretty,
        json_of(&mode),
        "the test needs a non-canonical text"
    );
    apply_custom_material_save(
        &db,
        &ctx,
        form("Verbatim", CUSTOM_KEEP_COLOR_INDEX, &pretty),
    )
    .expect("saves");
    assert_eq!(
        stored(&db, "Verbatim").color_recipe_json.as_deref(),
        Some(pretty.as_str())
    );

    // The same text with a different swatch is a change: it is re-serialised.
    apply_custom_material_save(&db, &ctx, form("Verbatim", 2, &pretty)).expect("saves");
    let row = stored(&db, "Verbatim");
    let back = ColorMode::from_json(row.color_recipe_json.as_deref().unwrap()).unwrap();
    assert_eq!(back.fantasy_rgb, super::absorption_rgb_for_color_index(2));
    assert_eq!(row.color_recipe_json, Some(json_of(&back)));
}

/// Picking a color over a stored recipe (editor hidden) saves a fixed color, keeps the recipe in
/// the JSON, and the material stops rendering from it.
#[test]
fn picking_a_color_over_a_stored_recipe_saves_a_fixed_color_and_keeps_the_recipe() {
    let cat = ChromophoreCatalogue::global();
    let (db, ctx) = setup();
    let mode = ruby_mode();
    apply_custom_material_save(
        &db,
        &ctx,
        form("Picked Over", CUSTOM_KEEP_COLOR_INDEX, &json_of(&mode)),
    )
    .expect("saves");
    let stored_json = stored(&db, "Picked Over")
        .color_recipe_json
        .expect("a recipe is stored");

    let mut state = PhysicsState::open(&stored_json, mode.fantasy_rgb, "Picked Over", 0.0, cat, 0);
    // The "Clear" swatch (index 0) is an explicit pick: all-zero, never re-seeded.
    state.choose_fixed_color(Some(super::absorption_rgb_for_color_index(0)));
    assert!(state.is_dirty());
    apply_custom_material_save(&db, &ctx, form("Picked Over", 0, &state.mode_json()))
        .expect("saves");

    let row = stored(&db, "Picked Over");
    let back = ColorMode::from_json(row.color_recipe_json.as_deref().unwrap()).unwrap();
    assert_eq!(back.active, ActiveColor::Fantasy);
    assert_eq!(back.fantasy_rgb, super::absorption_rgb_for_color_index(0));
    assert_eq!(back.last_recipe, mode.last_recipe, "the recipe stays saved");
    assert_eq!(row.absorption_rgb, super::absorption_rgb_for_color_index(0));
    assert_eq!(
        ctx.lock().unwrap().custom_material_physics.as_slice(),
        [] as [String; 0]
    );
}

/// A coefficient model in the form is the curve the stone is traced with: the row keeps the
/// model text and its own `n_d` / `n_F - n_C` (not the numbers the sliders still held), and
/// the live material carries the identical curve.
#[test]
fn a_coefficient_model_is_stored_and_becomes_the_materials_curve() {
    let (db, ctx) = setup();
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

/// The text is re-serialised on the way in, so the column always holds the canonical form.
#[test]
fn the_stored_model_text_is_canonical_whatever_the_dialog_sent() {
    let (db, ctx) = setup();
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
        let (db, ctx) = setup();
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
    let (db, ctx) = setup();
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
    let (db, ctx) = setup();
    apply_custom_material_save(&db, &ctx, form("Numbers", 3, "")).expect("saves");
    assert_eq!(stored(&db, "Numbers").dispersion_model_json, None);
}

#[test]
fn deleting_a_material_clears_its_physics_flag() {
    let (db, ctx) = setup();
    apply_custom_material_save(
        &db,
        &ctx,
        form("Gone", CUSTOM_KEEP_COLOR_INDEX, &json_of(&ruby_mode())),
    )
    .expect("saves");
    super::apply_custom_material_delete(&db, &ctx, "Gone").expect("deletes");
    assert_eq!(
        ctx.lock().unwrap().custom_material_physics.as_slice(),
        [] as [String; 0]
    );
}

const BANDS: [[f32; 3]; 2] = [[460.0, 45.0, 0.25], [540.0, 45.0, 0.1]];

#[test]
fn the_lch_editors_bands_are_stored_beside_the_triple_and_colour_the_live_material() {
    let (db, ctx) = setup();
    let banded = CustomMaterialForm {
        body_bands: Some(BANDS.to_vec()),
        default_axis: DefaultAxisForm::default(),
        ..form("Banded Sapphire", 3, "")
    };
    apply_custom_material_save(&db, &ctx, banded).expect("saves");
    let row = stored(&db, "Banded Sapphire");
    let json = row.absorption_bands_json.as_deref().expect("bands stored");
    assert_eq!(
        pleochroma_cut_core::material::absorption_bands_from_json(json),
        Some(BANDS.to_vec())
    );
    assert_eq!(
        row.absorption_rgb,
        absorption_rgb_for_color_index(3),
        "the legacy triple is still written"
    );
    let plain = live(&ctx, "Banded Sapphire");
    assert!(
        plain.absorption_path_scale > 1.0,
        "the live copy renders from the bands"
    );

    // Saving again without bands (a preset was picked) clears the column.
    apply_custom_material_save(&db, &ctx, form("Banded Sapphire", 3, "")).expect("saves");
    assert_eq!(stored(&db, "Banded Sapphire").absorption_bands_json, None);
}

#[test]
fn a_physics_recipe_wins_over_bands() {
    let (db, ctx) = setup();
    let form = CustomMaterialForm {
        body_bands: Some(BANDS.to_vec()),
        default_axis: DefaultAxisForm::default(),
        ..form(
            "Physics Banded",
            CUSTOM_KEEP_COLOR_INDEX,
            &json_of(&ruby_mode()),
        )
    };
    apply_custom_material_save(&db, &ctx, form).expect("saves");
    assert_eq!(stored(&db, "Physics Banded").absorption_bands_json, None);
}

fn uniaxial_rays() -> pleochroma_cut_core::material::RayBandRows {
    pleochroma_cut_core::material::RayBandRows {
        o: vec![[460.0, 2500.0, 0.25]],
        e: vec![[540.0, 2500.0, 0.1]],
        beta: None,
    }
}

/// The colour editor's per-direction rows of a uniaxial material are stored per ray in the band
/// column beside the triple and colour the live material with a pleochroic tensor; the stored row
/// builds the same material when it is loaded again.
#[test]
fn per_direction_rows_of_a_uniaxial_material_are_stored_per_ray() {
    let (db, ctx) = setup();
    let rays = CustomMaterialForm {
        body_rays: Some(uniaxial_rays()),
        ..form("Pleochroic Own", 3, "")
    };
    apply_custom_material_save(&db, &ctx, rays).expect("saves");
    let row = stored(&db, "Pleochroic Own");
    let json = row.absorption_bands_json.as_deref().expect("rows stored");
    assert_eq!(
        pleochroma_cut_core::material::absorption_ray_bands_from_json(json),
        Some(uniaxial_rays())
    );
    assert_eq!(
        pleochroma_cut_core::material::absorption_bands_from_json(json),
        None,
        "an older reader finds no isotropic rows and uses the triple"
    );
    assert_eq!(row.absorption_rgb, absorption_rgb_for_color_index(3));
    let live = live(&ctx, "Pleochroic Own");
    assert!(live.absorption.is_pleochroic);
    assert_eq!(live.absorption, uniaxial_rays().to_tensor());
    assert_eq!(
        crate::gui::optics::crystal_optics::gem_material_from_row(&row).absorption,
        live.absorption
    );
}

/// Rows of another rank than the optical character, and a physics recipe, never reach the row.
#[test]
fn per_direction_rows_that_do_not_fit_are_not_stored() {
    let (db, ctx) = setup();
    let three = pleochroma_cut_core::material::RayBandRows {
        beta: Some(vec![[500.0, 2500.0, 0.2]]),
        ..uniaxial_rays()
    };
    let wrong_rank = CustomMaterialForm {
        body_rays: Some(three),
        ..form("Wrong Rank", 3, "")
    };
    apply_custom_material_save(&db, &ctx, wrong_rank).expect("saves");
    assert_eq!(stored(&db, "Wrong Rank").absorption_bands_json, None);
    let physics = CustomMaterialForm {
        body_rays: Some(uniaxial_rays()),
        ..form(
            "Physics Rays",
            CUSTOM_KEEP_COLOR_INDEX,
            &json_of(&ruby_mode()),
        )
    };
    apply_custom_material_save(&db, &ctx, physics).expect("saves");
    assert_eq!(stored(&db, "Physics Rays").absorption_bands_json, None);
}

#[test]
fn the_default_crystal_axis_is_stored_and_cleared_with_the_material() {
    let (db, ctx) = setup();
    let axis = DefaultAxisForm {
        tilt_deg: Some(30.0),
        azimuth_deg: Some(45.5),
        second_deg: Some(10.0),
    };
    // The form is uniaxial (negative): the Second Axis never reaches the row.
    let with_axis = CustomMaterialForm {
        default_axis: axis,
        ..form("Axis Probe", 3, "")
    };
    apply_custom_material_save(&db, &ctx, with_axis).expect("saves");
    let row = stored(&db, "Axis Probe");
    assert_eq!(row.c_axis_tilt_deg, Some(30.0));
    assert_eq!(row.c_axis_azimuth_deg, Some(45.5));
    assert_eq!(row.c_axis_second_azimuth_deg, None);

    // Saving again with "Not Set" clears the columns.
    apply_custom_material_save(&db, &ctx, form("Axis Probe", 3, "")).expect("saves");
    let row = stored(&db, "Axis Probe");
    assert_eq!(row.c_axis_tilt_deg, None);
    assert_eq!(row.c_axis_azimuth_deg, None);
}

#[test]
fn an_isotropic_material_never_stores_a_default_axis() {
    let (db, ctx) = setup();
    let isotropic = CustomMaterialForm {
        crystal_system_idx: 0,
        optical_character_idx: 0,
        biref: 0.0,
        default_axis: DefaultAxisForm {
            tilt_deg: Some(30.0),
            azimuth_deg: Some(45.0),
            second_deg: None,
        },
        ..form("Iso Axis Probe", 3, "")
    };
    apply_custom_material_save(&db, &ctx, isotropic).expect("saves");
    assert_eq!(stored(&db, "Iso Axis Probe").c_axis_tilt_deg, None);
}

// ---- T-G4: the Gem Data section's save ----------------------------------------------------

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
        origin: String::new(),
    }
}

/// The text a save stores for `name`'s gem data.
fn stored_gem_json(db: &Arc<Mutex<Database>>, name: &str) -> Option<String> {
    stored(db, name).gem_data_json
}

#[test]
fn a_save_with_gem_data_stores_it_and_feeds_the_side_channel() {
    let (db, ctx) = setup();
    let with_data = CustomMaterialForm {
        gem_data: Some(entered_gem_data()),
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
fn a_save_without_gem_data_keeps_what_the_row_holds() {
    let (db, ctx) = setup();
    apply_custom_material_save(
        &db,
        &ctx,
        CustomMaterialForm {
            gem_data: Some(entered_gem_data()),
            ..form("Gem Keep Probe", 3, "")
        },
    )
    .expect("first save");
    let before = stored_gem_json(&db, "Gem Keep Probe");
    assert!(before.is_some());

    // A save that authored no gem data (no window) leaves it, and the live list follows the row.
    apply_custom_material_save(&db, &ctx, form("Gem Keep Probe", 3, "")).expect("second save");
    assert_eq!(stored_gem_json(&db, "Gem Keep Probe"), before);
    assert!(
        ctx.lock()
            .unwrap()
            .custom_gem_data("Gem Keep Probe")
            .is_some()
    );
}

#[test]
fn a_material_saved_without_gem_data_has_none() {
    let (db, ctx) = setup();
    apply_custom_material_save(&db, &ctx, form("Plain Probe", 3, "")).expect("saves");
    assert_eq!(stored_gem_json(&db, "Plain Probe"), None);
    assert!(ctx.lock().unwrap().custom_gem_data("Plain Probe").is_none());
}

#[test]
fn blank_gem_data_fields_clear_what_was_stored() {
    let (db, ctx) = setup();
    apply_custom_material_save(
        &db,
        &ctx,
        CustomMaterialForm {
            gem_data: Some(entered_gem_data()),
            ..form("Gem Clear Probe", 3, "")
        },
    )
    .expect("first save");
    apply_custom_material_save(
        &db,
        &ctx,
        CustomMaterialForm {
            gem_data: Some(GemDataForm::default()),
            ..form("Gem Clear Probe", 3, "")
        },
    )
    .expect("clearing save");
    assert_eq!(stored_gem_json(&db, "Gem Clear Probe"), None);
    assert!(
        ctx.lock()
            .unwrap()
            .custom_gem_data("Gem Clear Probe")
            .is_none()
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
    let (db, ctx) = setup();
    store_with_gem_data(
        &db,
        "Origin Probe",
        r#"{"mohs":[7.0,8.0],"future_key":"kept"}"#,
    );
    let copy = |name: &str, origin: &str| CustomMaterialForm {
        gem_data: Some(GemDataForm {
            care: "Dry with a cloth".into(),
            origin: origin.into(),
            ..GemDataForm::default()
        }),
        ..form(name, 3, "")
    };

    apply_custom_material_save(&db, &ctx, copy("Origin Copy", "origin probe")).expect("saves");
    let json = stored_gem_json(&db, "Origin Copy").expect("gem data stored");
    assert!(json.contains("future_key"), "{json}");
    let table: pleochroma_formats::native::CustomGemDataTable =
        serde_json::from_str(&json).expect("the stored text is a gem data table");
    assert_eq!(table.care.as_deref(), Some("Dry with a cloth"));
    assert_eq!(table.mohs, None, "only the unread keys come over");

    // A dialog filled empty has no source and keeps nothing.
    apply_custom_material_save(&db, &ctx, copy("Empty Copy", "")).expect("saves");
    let json = stored_gem_json(&db, "Empty Copy").expect("gem data stored");
    assert!(!json.contains("future_key"), "{json}");
}

#[test]
fn a_mohs_figure_off_the_scale_refuses_the_save_and_writes_nothing() {
    let (db, ctx) = setup();
    let bad = CustomMaterialForm {
        gem_data: Some(GemDataForm {
            mohs_from: "11".into(),
            ..GemDataForm::default()
        }),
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
fn deleting_a_material_drops_its_gem_data_entry() {
    let (db, ctx) = setup();
    apply_custom_material_save(
        &db,
        &ctx,
        CustomMaterialForm {
            gem_data: Some(entered_gem_data()),
            ..form("Gem Delete Probe", 3, "")
        },
    )
    .expect("saves");
    apply_custom_material_delete(&db, &ctx, "Gem Delete Probe").expect("deletes");
    assert!(ctx.lock().unwrap().custom_material_gem_data.is_empty());
}
