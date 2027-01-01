use super::*;
use crate::bridge::render_thread::PlanesOwner;

/// Publishing a "Save & Apply" switches nothing; the switch waits
/// for the design. Fails when the publication selects the material, clears the refusal or the
/// override before the design was asked.
#[test]
fn publishing_an_apply_save_switches_nothing() {
    let (_directory, db, ctx) = setup();
    let design_copy = GemMaterial::sapphire();
    {
        let mut c = ctx.lock().unwrap();
        c.material_name = "Diamond".to_owned();
        c.material_override = Some(design_copy.clone());
        c.material_unresolved = Some("Mystery".to_owned());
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
    assert!(outcome.apply_requested);
    assert_eq!(live(&ctx, "Restore Probe").name, "Restore Probe");
    let mut c = ctx.lock().unwrap();
    assert_eq!(c.material_name, "Diamond");
    assert_eq!(c.material_override, Some(design_copy));
    assert_eq!(c.material_unresolved.as_deref(), Some("Mystery"));
    // Control: the switch a library view makes once the apply went through.
    select_in_library_view(&mut c, "Restore Probe");
    assert_eq!(c.material_name, "Restore Probe");
    assert!(c.material_override.is_none());
    assert!(c.material_unresolved.is_none());
    drop(c);
}

/// A save the vault refuses publishes nothing to the live render, also with "apply" ticked.
#[test]
fn a_refused_save_publishes_nothing_to_the_live_render() {
    let (directory, db, ctx) = setup();
    let sql = super::transaction_save::connection(&directory);
    apply_custom_material_save(&db, &ctx, form("First Probe", 3, "")).expect("saves");
    let published = || {
        ctx.lock()
            .unwrap()
            .custom_materials
            .iter()
            .map(|material| material.name.clone())
            .collect::<Vec<_>>()
    };
    let before = published();
    sql.execute(
        "CREATE UNIQUE INDEX refusal ON custom_gem_materials(refractive_index)",
        [],
    )
    .expect("the index is made");
    let apply = || CustomMaterialForm {
        apply_to_live_render: true,
        ..form("Second Probe", 3, "")
    };
    assert!(apply_custom_material_save(&db, &ctx, apply()).is_err());
    assert_eq!(published(), before);
    // Control: the same save is published once the vault takes it.
    sql.execute("DROP INDEX refusal", [])
        .expect("the index is dropped");
    apply_custom_material_save(&db, &ctx, apply()).expect("saves");
    assert_eq!(published().len(), before.len() + 1);
}

/// Only the loss of the traced material restarts the picture.
#[test]
fn deleting_an_unused_material_leaves_the_picture_alone() {
    use crate::gui::optics::custom_materials::save::publish_deleted_material;
    let context = |material_name: &str| {
        Arc::new(Mutex::new(RenderContext {
            custom_materials: Arc::new(vec![GemMaterial::new_custom(
                "B", 1.7, 0.013, 0.0, [0.0; 3],
            )]),
            material_name: material_name.to_owned(),
            dirty: false,
            ..RenderContext::default()
        }))
    };

    let ctx = context("Sapphire");
    let before = ctx.lock().unwrap().scene_generation();
    let deleted = publish_deleted_material(&ctx, "B", true);
    assert!(deleted.existed);
    {
        let mut held = ctx.lock().unwrap();
        assert!(held.custom_materials.is_empty());
        assert!(!held.dirty);
        assert_eq!(held.scene_generation(), before);
    }

    let ctx = context("B");
    let before = ctx.lock().unwrap().scene_generation();
    publish_deleted_material(&ctx, "B", true);
    let mut held = ctx.lock().unwrap();
    assert!(held.dirty);
    assert_ne!(held.scene_generation(), before);
    drop(held);
}

/// A re-save leaves the open design's own override (its color and
/// index choices) for the editor to derive, and refreshes the one of a library design. Fails
/// when the bare definition replaces the design's override.
#[test]
fn a_re_save_replaces_only_a_foreign_stones_override() {
    let (_directory, db, ctx) = setup();
    apply_custom_material_save(&db, &ctx, form("Restore Probe", 3, "")).expect("first save");
    let mut own_copy = live(&ctx, "Restore Probe");
    own_copy.c_axis = [1.0, 0.0, 0.0].into();
    let resave = |owner: PlanesOwner| {
        {
            let mut c = ctx.lock().unwrap();
            c.planes_owner = owner;
            c.catalogue_row = Some(Arc::new(crate::bridge::render_thread::RowMaterial {
                preview_material: Some("Restore Probe".into()),
                ..crate::bridge::render_thread::RowMaterial::default()
            }));
            c.material_override = Some(own_copy.clone());
        }
        let changed = CustomMaterialForm {
            ri: 1.9,
            ..form("Restore Probe", 3, "")
        };
        apply_custom_material_save(&db, &ctx, changed).expect("the re-save succeeds");
        ctx.lock().unwrap().material_override.clone().expect("kept")
    };
    assert_eq!(resave(PlanesOwner::Editor { generation: 1 }), own_copy);
    let foreign = resave(PlanesOwner::Catalogue { entry_id: 1 });
    assert_eq!(foreign, live(&ctx, "Restore Probe"));
    assert_ne!(foreign.dispersion, own_copy.dispersion);
}

#[test]
fn a_physics_save_stores_both_payloads_and_flags_the_material() {
    let (_directory, db, ctx) = setup();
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
    let (_directory, db, ctx) = setup();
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
    let (_directory, db, ctx) = setup();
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
    let (_directory, db, ctx) = setup();
    apply_custom_material_save(&db, &ctx, form("Plain", 3, "")).expect("saves");
    let row = stored(&db, "Plain");
    assert_eq!(row.color_recipe_json, None);
    assert_eq!(row.absorption_rgb, super::absorption_rgb_for_color_index(3));
}

/// The swatch the dialog preselects for a stored material
/// (`push_selected_custom_material_fields`).
fn preselected_swatch(stored_mode: &ColorMode) -> i32 {
    color_index_for_absorption_rgb(stored_mode.fantasy_rgb).unwrap_or(CUSTOM_KEEP_COLOR_INDEX)
}

/// The stored mode is built through `set_fantasy_rgb`, as the save stores it, so its color counts
/// as chosen.
///
/// Without the physics editor the dialog still opens a stored physics material (Fantasy
/// controls shown) and Save hands the state's JSON and the preselected swatch back: nothing the
/// user did not touch may change -- not the mode, not the recipe, not one byte of the JSON.
#[test]
fn opening_and_saving_a_physics_material_untouched_keeps_it_byte_identical() {
    let cat = ChromophoreCatalogue::global();
    let preset_two = super::absorption_rgb_for_color_index(2);
    for fantasy_rgb in [[0.1, 0.2, 0.3], preset_two] {
        let (_directory, db, ctx) = setup();
        let mut mode = ruby_mode();
        // A stored color is a chosen one: the swatch save below marks it chosen too, so an
        // untouched save finds the payload unchanged.
        mode.set_fantasy_rgb(fantasy_rgb);
        assert!(mode.fantasy_chosen);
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
    let (_directory, db, ctx) = setup();
    let mode = ruby_mode();
    let pretty = serde_json::to_string_pretty(&mode).expect("serializes");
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

/// The save stores the dialog's swatch as a chosen color. The all-zero Clear swatch is read back
/// as chosen, so switching the mode to Fantasy keeps it colorless.
#[test]
fn an_all_zero_swatch_is_saved_as_a_chosen_fantasy_color() {
    let (_directory, db, ctx) = setup();
    let mode = ruby_mode();
    assert!(
        !mode.fantasy_chosen,
        "the recipe starts without a chosen color"
    );
    assert_eq!(super::absorption_rgb_for_color_index(0), [0.0; 3]);
    apply_custom_material_save(&db, &ctx, form("Clear Pick", 0, &json_of(&mode))).expect("saves");
    let row = stored(&db, "Clear Pick");
    let back = ColorMode::from_json(row.color_recipe_json.as_deref().unwrap()).unwrap();
    assert_eq!(back.fantasy_rgb, [0.0; 3]);
    assert!(
        back.fantasy_chosen,
        "the Clear swatch is a pick, not a default"
    );
}

/// Picking a color over a stored recipe (editor hidden) saves a fixed color, keeps the recipe in
/// the JSON, and the material stops rendering from it.
#[test]
fn picking_a_color_over_a_stored_recipe_saves_a_fixed_color_and_keeps_the_recipe() {
    let cat = ChromophoreCatalogue::global();
    let (_directory, db, ctx) = setup();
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
    state.choose_fixed_color(super::absorption_rgb_for_color_index(0));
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
