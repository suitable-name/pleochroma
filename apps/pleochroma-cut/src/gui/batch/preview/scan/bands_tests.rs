use super::*;
use crate::gui::batch::{
    frosting_scan::RenderInputs,
    preview::engine::{BatchContext, preview_fingerprint, resolve_design},
    stored_materials::StoredMaterials,
    test_records::{
        OPTICS_EDITS, OPTICS_MATERIAL, assert_optics_key, design_file_text, save_optics_material,
        store_design_file,
    },
};
use pleochroma_cut_core::material::MaterialSelection;
use pleochroma_vault::db::sqlite::CustomMaterialParams;
use std::{collections::BTreeSet, sync::atomic::AtomicBool};

const SIZE: u32 = 160;
const SPP: u32 = 4;

/// Without the optics stamp a picture of a material with physics color data is outdated.
#[test]
fn a_picture_cached_without_the_physics_color_data_is_listed_again() {
    use pleochroma::optics::chromophore::{
        ChromophoreCatalogue, ColorRecipe, ResolvedBands, resolve,
    };
    use pleochroma_cut_core::material::ColorMode;
    let catalogue = ChromophoreCatalogue::global();
    let mut recipe = ColorRecipe::new("corundum", catalogue.data_version);
    recipe.set_amount("Cr", 0.3);
    let (tensor, _) = resolve(&recipe, catalogue).expect("ruby resolves");
    recipe.resolved_bands = ResolvedBands::from_tensor(&tensor);
    let json = ColorMode::physics(recipe, [0.0; 3])
        .try_to_json()
        .expect("the recipe serializes");
    let db = Mutex::new(Database::new(Some(":memory:")).expect("in-memory database opens"));
    db.lock()
        .expect("the database lock is not poisoned")
        .save_custom_material(&CustomMaterialParams {
            name: OPTICS_MATERIAL,
            refractive_index: 1.768,
            dispersion: 0.018,
            birefringence: -0.008,
            absorption_rgb: [0.1, 1.2, 0.9],
            crystal_system: None,
            optical_character: None,
            biaxial_delta_beta_alpha: None,
            per_axis_dispersion_json: None,
            specific_gravity: None,
            color_recipe_json: Some(&json),
            dispersion_model_json: None,
            absorption_bands_json: None,
            c_axis_tilt_deg: None,
            c_axis_azimuth_deg: None,
            c_axis_second_azimuth_deg: None,
            inclusion_families_json: None,
            structure_json: None,
            gem_data_json: None,
        })
        .expect("the material saves");
    let selection = MaterialSelection {
        name: Some(OPTICS_MATERIAL.to_string()),
        ..MaterialSelection::none()
    };
    let entry_id = {
        let text = design_file_text(selection, Some(9.0), None);
        let guard = db.lock().expect("the database lock is not poisoned");
        store_design_file(&guard, "glow.psdd", text.into_bytes())
    };
    let materials = StoredMaterials::read(&db).expect("the custom materials load");
    let angle_table_entries = Mutex::new(BTreeSet::new());
    let ctx = BatchContext {
        preview_size: SIZE,
        preview_spp: SPP,
        materials: &materials,
        ..BatchContext::for_tests(&db, &angle_table_entries)
    };
    resolve_design(&ctx, entry_id, &AtomicBool::new(false)).expect("the design resolves");
    let guard = db.lock().expect("the database lock is not poisoned");
    let state = guard
        .get_preview_material_state(entry_id)
        .expect("the state reads");
    let design_override = guard
        .ensure_material_override_hash(entry_id)
        .expect("the overrides settle");
    let updated_at = guard.entry_updated_at(entry_id).expect("the stamp reads");
    let inputs =
        RenderInputs::read(&guard, entry_id, state.name.as_deref(), &ctx.machine).expect("reads");
    drop(guard);
    assert!(materials.physics_color(OPTICS_MATERIAL).is_some());
    let store = |inputs: &RenderInputs| {
        let fingerprint = preview_fingerprint(&ctx, &state, inputs, design_override);
        let saved = db
            .lock()
            .expect("the database lock is not poisoned")
            .save_preview_images(
                entry_id,
                Some(b"front".as_slice()),
                Some(b"top".as_slice()),
                1,
                &fingerprint,
                updated_at,
            )
            .expect("the images save");
        assert!(saved);
    };
    let mut without_optics = inputs.clone();
    without_optics.curves.optics = None;
    store(&without_optics);
    assert_eq!(scan_missing_preview_ids(&db, SIZE, SPP), vec![entry_id]);
    store(&inputs);
    assert_eq!(scan_missing_preview_ids(&db, SIZE, SPP), Vec::<i64>::new());
}

#[test]
fn every_optics_edit_of_a_custom_material_lists_its_pictures_again() {
    for case in OPTICS_EDITS {
        let db = Mutex::new(Database::new(Some(":memory:")).expect("in-memory database"));
        save_optics_material(&db, |_| {});
        (case.before_render)(&db);
        let id = store_named_design(&db);
        store_current_preview(&db, id);
        assert!(
            scan_missing_preview_ids(&db, SIZE, SPP).is_empty(),
            "{}",
            case.label
        );
        (case.after_render)(&db);
        let expected = case.stale.then_some(id).into_iter().collect::<Vec<_>>();
        assert_eq!(
            scan_missing_preview_ids(&db, SIZE, SPP),
            expected,
            "{}",
            case.label
        );
    }
}

fn store_named_design(db: &Mutex<Database>) -> i64 {
    let selection = MaterialSelection {
        name: Some(OPTICS_MATERIAL.to_owned()),
        ..MaterialSelection::none()
    };
    let text = design_file_text(selection, Some(9.0), None);
    store_design_file(
        &db.lock().expect("database"),
        "garnet.psdd",
        text.into_bytes(),
    )
}

fn store_current_preview(db: &Mutex<Database>, entry_id: i64) {
    let materials = StoredMaterials::read(db).expect("material snapshot");
    let entries = Mutex::new(BTreeSet::new());
    let ctx = BatchContext {
        materials: &materials,
        preview_size: SIZE,
        preview_spp: SPP,
        ..BatchContext::for_tests(db, &entries)
    };
    resolve_design(&ctx, entry_id, &AtomicBool::new(false)).expect("design resolves");
    let guard = db.lock().expect("database");
    let state = guard
        .get_preview_material_state(entry_id)
        .expect("material state");
    let overrides = guard
        .ensure_material_override_hash(entry_id)
        .expect("overrides");
    let stamp = guard.entry_updated_at(entry_id).expect("entry stamp");
    let inputs = RenderInputs::of_design(
        &guard,
        entry_id,
        materials.stamp(state.name.as_deref()).map(str::to_owned),
        &ctx.machine,
    )
    .expect("render inputs");
    let fingerprint = preview_fingerprint(&ctx, &state, &inputs, overrides);
    assert_optics_key(&fingerprint);
    let saved = guard
        .save_preview_images(
            entry_id,
            Some(b"front"),
            Some(b"top"),
            1,
            &fingerprint,
            stamp,
        )
        .expect("store previews");
    drop(guard);
    assert!(saved);
}

/// A Ray-Traced batch context over `materials`, as [`BatchContext::for_tests`] otherwise.
fn ray_context<'a>(
    db: &'a Mutex<Database>,
    angle_table_entries: &'a Mutex<BTreeSet<i64>>,
    materials: &'a StoredMaterials,
) -> BatchContext<'a> {
    BatchContext {
        preview_size: SIZE,
        preview_spp: SPP,
        engine: pleochroma::renderer::engine::EngineSpec {
            engine: pleochroma::renderer::engine::RenderEngine::RayTraced,
            ..Default::default()
        },
        materials,
        ..BatchContext::for_tests(db, angle_table_entries)
    }
}

/// The writer of a Ray-Traced batch and the scan of the Ray-Traced engine build the same key
/// for a design in a library material, and an edit of the refractive index alone moves it.
#[test]
fn a_ray_traced_picture_is_listed_again_after_an_index_edit_of_its_material() {
    let db = Mutex::new(Database::new(Some(":memory:")).expect("in-memory database opens"));
    save_optics_material(&db, |_| {});
    let selection = MaterialSelection {
        name: Some(OPTICS_MATERIAL.to_owned()),
        ..MaterialSelection::none()
    };
    let entry_id = {
        let text = design_file_text(selection, Some(9.0), None);
        let guard = db.lock().expect("the database lock is not poisoned");
        store_design_file(&guard, "garnet.psdd", text.into_bytes())
    };
    let materials = StoredMaterials::read(&db).expect("the library reads");
    let angle_table_entries = Mutex::new(BTreeSet::new());
    let ctx = ray_context(&db, &angle_table_entries, &materials);
    let ray = ctx.engine;
    resolve_design(&ctx, entry_id, &AtomicBool::new(false)).expect("the design resolves");
    let guard = db.lock().expect("the database lock is not poisoned");
    let state = guard
        .get_preview_material_state(entry_id)
        .expect("the state reads");
    let design_override = guard
        .ensure_material_override_hash(entry_id)
        .expect("the overrides settle");
    let updated_at = guard.entry_updated_at(entry_id).expect("the stamp reads");
    let inputs =
        RenderInputs::read(&guard, entry_id, state.name.as_deref(), &ctx.machine).expect("reads");
    drop(guard);
    let key = preview_fingerprint(&ctx, &state, &inputs, design_override);
    let stored = db
        .lock()
        .expect("the database lock is not poisoned")
        .save_preview_images(
            entry_id,
            Some(b"front".as_slice()),
            Some(b"top".as_slice()),
            1,
            &key,
            updated_at,
        )
        .expect("the images save");
    let first = scan_missing_preview_ids_for_engine(&db, SIZE, SPP, ray);
    save_optics_material(&db, |m| m.refractive_index = 1.89);
    let second = scan_missing_preview_ids_for_engine(&db, SIZE, SPP, ray);

    let stamp = materials
        .stamp(Some(OPTICS_MATERIAL))
        .expect("the material is stored");
    assert_eq!(stamp.len(), 16, "{stamp}");
    let material = format!("material=My Garnet;size=9.00;source=design;optics={stamp}");
    assert!(key.starts_with("ray-preview;"), "{key}");
    assert!(key.contains(&material), "{key}");
    assert!(stored);
    assert_eq!(first, Vec::<i64>::new());
    assert_eq!(second, vec![entry_id]);

    let draft_context = BatchContext {
        ray_draft: true,
        ..ray_context(&db, &angle_table_entries, &materials)
    };
    let draft = preview_fingerprint(&draft_context, &state, &inputs, design_override);
    assert!(draft.starts_with("ray-draft;"), "{draft}");
    assert!(draft.contains(&material), "{draft}");
    let solid_context = BatchContext {
        solid: true,
        ..ray_context(&db, &angle_table_entries, &materials)
    };
    assert_eq!(
        preview_fingerprint(&solid_context, &state, &inputs, design_override),
        "solid-draft;size=160;framing=fit"
    );
}

/// A design is compared with the data of its own material, also when another material's name
/// differs only in the case of a non-ASCII letter.
#[test]
fn two_materials_that_differ_in_the_case_of_an_umlaut_do_not_share_a_key() {
    let db = Mutex::new(Database::new(Some(":memory:")).expect("in-memory database opens"));
    save_optics_material(&db, |m| {
        m.name = "Ägirin";
        m.absorption_rgb = [0.1, 0.4, 0.8];
    });
    save_optics_material(&db, |m| {
        m.name = "ägirin";
        m.absorption_rgb = [0.8, 0.4, 0.1];
    });
    assert_eq!(
        db.lock()
            .expect("the database lock is not poisoned")
            .get_custom_materials()
            .expect("the materials list")
            .len(),
        2
    );
    let store_design = |material: &str, file: &str| {
        let selection = MaterialSelection {
            name: Some(material.to_string()),
            ..MaterialSelection::none()
        };
        let text = design_file_text(selection, Some(9.0), None);
        let guard = db.lock().expect("the database lock is not poisoned");
        store_design_file(&guard, file, text.into_bytes())
    };
    let upper = store_design("Ägirin", "upper.psdd");
    let lower = store_design("ägirin", "lower.psdd");

    let materials = StoredMaterials::read(&db).expect("the library reads");
    let angle_table_entries = Mutex::new(BTreeSet::new());
    let ctx = BatchContext {
        preview_size: SIZE,
        preview_spp: SPP,
        materials: &materials,
        ..BatchContext::for_tests(&db, &angle_table_entries)
    };
    for entry_id in [upper, lower] {
        resolve_design(&ctx, entry_id, &AtomicBool::new(false)).expect("the design resolves");
        let guard = db.lock().expect("the database lock is not poisoned");
        let state = guard
            .get_preview_material_state(entry_id)
            .expect("the state reads");
        let design_override = guard
            .ensure_material_override_hash(entry_id)
            .expect("the overrides settle");
        let updated_at = guard.entry_updated_at(entry_id).expect("the stamp reads");
        let inputs = RenderInputs::read(&guard, entry_id, state.name.as_deref(), &ctx.machine)
            .expect("reads");
        let key = preview_fingerprint(&ctx, &state, &inputs, design_override);
        let saved = guard
            .save_preview_images(
                entry_id,
                Some(b"front".as_slice()),
                Some(b"top".as_slice()),
                1,
                &key,
                updated_at,
            )
            .expect("the images save");
        drop(guard);
        assert!(saved);
    }
    assert_eq!(scan_missing_preview_ids(&db, SIZE, SPP), Vec::<i64>::new());

    save_optics_material(&db, |m| {
        m.name = "ägirin";
        m.absorption_rgb = [0.8, 0.4, 0.1];
        m.refractive_index = 1.89;
    });
    assert_eq!(scan_missing_preview_ids(&db, SIZE, SPP), vec![lower]);

    save_optics_material(&db, |m| {
        m.name = "Ägirin";
        m.absorption_rgb = [0.1, 0.4, 0.8];
        m.refractive_index = 1.89;
    });
    let mut listed = scan_missing_preview_ids(&db, SIZE, SPP);
    listed.sort_unstable();
    assert_eq!(listed, vec![upper, lower]);
}

#[test]
fn a_skipped_design_is_offered_again_only_when_something_changed() {
    crate::gui::batch::test_records::assert_material_marks_follow_changes(|db| {
        let wanted = WantedPictures {
            size: SIZE,
            spp: SPP,
            engine: pleochroma::renderer::engine::EngineSpec::default(),
            machine: pleochroma::optics::raytracer::surface::FacetingMachine::DEFAULT,
        };
        scan_missing_preview_ids_with(db, &wanted)
    });
}
