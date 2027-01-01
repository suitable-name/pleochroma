use super::{CustomCatalog, damaged_sentence, publish_custom_catalog, read_custom_catalog};
use crate::gui::main_window::state::apply_custom_materials;
use crate::{
    MainWindow, MaterialReferenceModel, MaterialReferenceWindow, ViewportModel,
    bridge::render_thread::RenderContext,
    gui::{material_reference, rough_colour::test_store::watermelon},
};
use pleochroma::optics::materials::GemMaterial;
use pleochroma_cut_core::rough_plan::zoned_plan::{ZONING_FORMAT_VERSION, encode_zoned};
use pleochroma_cut_ui_units::on_ui_thread;
use pleochroma_vault::{
    db::sqlite::{CustomMaterialParams, Database},
    model::zoning::MaterialZoningRow,
};
use slint::{ComponentHandle, Model};
use std::sync::{Arc, Mutex};

const EMBEDDED: &str = "X (from design file)";

fn save_material(db: &Database, name: &str) {
    save_material_with_index(db, name, 1.7);
}

fn save_material_with_index(db: &Database, name: &str, refractive_index: f32) {
    db.save_custom_material(&CustomMaterialParams {
        name,
        refractive_index,
        dispersion: 0.02,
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
    })
    .expect("the material is stored");
}

fn save_zones(db: &Database, name: &str, zoned_json: String) {
    db.save_material_zoning(&MaterialZoningRow {
        material_name: name.to_owned(),
        zoned_json,
        relative_to_stone: false,
        version: ZONING_FORMAT_VERSION,
    })
    .expect("the zones are stored");
}

fn named(name: &str) -> GemMaterial {
    let mut material = GemMaterial::diamond();
    material.name = name.to_owned();
    material
}

fn context_names(render_ctx: &Arc<Mutex<RenderContext>>) -> Vec<String> {
    RenderContext::lock(render_ctx)
        .custom_materials
        .iter()
        .map(|gem| gem.name.clone())
        .collect()
}

fn options(ui: &MainWindow) -> Vec<String> {
    ui.global::<ViewportModel>()
        .get_material_options()
        .iter()
        .map(|name| name.to_string())
        .collect()
}

fn message(ui: &MainWindow) -> (String, String) {
    (
        ui.get_toast_message().to_string(),
        ui.get_toast_type().to_string(),
    )
}

#[test]
fn published_zones_take_the_width_of_the_stone_and_say_when_they_do_not_fit() {
    use crate::gui::rough_colour::test_store::watermelon as rod;
    use pleochroma::optics::zoning::ZoneShape;
    use pleochroma_cut_core::rough_plan::zoned_plan::make_relative;
    use std::collections::BTreeMap;

    on_ui_thread(|| {
        let db = Database::new(Some(":memory:")).expect("a vault");
        let unit = make_relative(&rod(), 6.0).expect("a unit rod");
        let mut soft = unit.clone();
        soft.boundary_softness_mm = 100.0;
        for (name, zoned) in [("Layered", &unit), ("Soft", &soft)] {
            save_material(&db, name);
            db.save_material_zoning(&MaterialZoningRow {
                material_name: name.to_owned(),
                zoned_json: encode_zoned(zoned).expect("valid zones"),
                relative_to_stone: true,
                version: ZONING_FORMAT_VERSION,
            })
            .expect("the zones are stored");
        }

        let ui = MainWindow::new().expect("the window is built");
        let render_ctx = Arc::new(Mutex::new(RenderContext::default()));
        {
            let mut ctx = RenderContext::lock(&render_ctx);
            ctx.stone_width_mm = 13.0;
            ctx.custom_materials = Arc::new(vec![named(EMBEDDED)]);
            ctx.relative_zones.replace_all(BTreeMap::from([
                ("x (from design file)".to_owned(), unit.clone()),
                ("old".to_owned(), unit),
            ]));
        }
        let catalog = read_custom_catalog(&db, 13.0).expect("the catalog is read");
        publish_custom_catalog(&ui, &render_ctx, &[EMBEDDED.to_owned()], catalog);

        assert!(render_ctx.try_lock().is_ok(), "no lock is left held");
        let ctx = RenderContext::lock(&render_ctx);
        let names: Vec<_> = ctx.relative_zones.iter().map(|(name, _)| name).collect();
        assert_eq!(names, ["layered", "soft", "x (from design file)"]);
        let gem = |name: &str| {
            ctx.custom_materials
                .iter()
                .find(|gem| gem.name == name)
                .expect("the material is listed")
        };
        let zoning = gem("Layered").zoning.as_ref().expect("zones");
        let ZoneShape::CoaxialCylinder { r_out, .. } = zoning.zones[0].shape else {
            panic!("the rod is a cylinder");
        };
        assert!((r_out - 6.5).abs() < 1e-6, "{r_out}");
        assert!(gem("Soft").zoning.is_none());
        drop(ctx);
        assert_eq!(
            message(&ui),
            (
                "The zones of 'Soft' could not be used; it renders in its base color. (The zones of \
                 'Soft' cannot be scaled to a stone 13 mm wide)"
                    .to_owned(),
                "warning".to_owned()
            )
        );
    });
}

/// Drops the table of the own materials through a connection of its own.
fn drop_materials_table(path: &std::path::Path) {
    rusqlite::Connection::open(path)
        .expect("a second connection opens")
        .execute_batch("DROP TABLE custom_gem_materials;")
        .expect("the table is dropped");
}

#[test]
fn a_failed_read_is_an_error_and_never_an_empty_list() {
    let folder = tempfile::tempdir().expect("a folder");
    let path = folder.path().join("library.sqlite");
    let db = Database::new(path.to_str()).expect("a vault");
    drop_materials_table(&path);
    assert!(read_custom_catalog(&db, 7.0).is_err());

    let fresh = folder.path().join("fresh.sqlite");
    let db = Database::new(fresh.to_str()).expect("a vault");
    let catalog = read_custom_catalog(&db, 7.0).expect("an empty library is read");
    assert_eq!(catalog.materials, [] as [pleochroma::optics::GemMaterial; 0]);
    assert_eq!(catalog.damaged, [] as [Option<String>; 0]);
    assert_eq!(catalog.warning, None);
}

#[test]
fn the_damaged_materials_are_counted_and_named() {
    let rows: [(&[Option<&str>], Option<&str>); 8] = [
        (&[], None),
        (
            &[Some("My Garnet")],
            Some("The material 'My Garnet' in your library is damaged and was left out."),
        ),
        (
            &[None],
            Some("A material in your library is damaged and was left out."),
        ),
        (
            &[Some("A"), Some("B")],
            Some("2 materials in your library are damaged and were left out: A, B."),
        ),
        (
            &[Some("A"), None],
            Some("2 materials in your library are damaged and were left out: A, and 1 more."),
        ),
        (
            &[Some("A"), Some("B"), Some("C"), Some("D"), Some("E")],
            Some("5 materials in your library are damaged and were left out: A, B, C, D, E."),
        ),
        (
            &[
                Some("A"),
                Some("B"),
                Some("C"),
                Some("D"),
                Some("E"),
                Some("F"),
            ],
            Some(
                "6 materials in your library are damaged and were left out: A, B, C, D, E, and 1 \
                 more.",
            ),
        ),
        (
            &[None, None],
            Some("2 materials in your library are damaged and were left out."),
        ),
    ];
    for (names, expected) in rows {
        let damaged: Vec<Option<String>> = names
            .iter()
            .map(|name| name.map(str::to_owned))
            .collect();
        assert_eq!(damaged_sentence(&damaged).as_deref(), expected, "{names:?}");
    }
}

#[test]
fn the_start_tells_a_failed_read_and_lists_the_built_in_materials() {
    on_ui_thread(|| {
        let folder = tempfile::tempdir().expect("a folder");
        let window = || {
            let ui = MainWindow::new().expect("the window is built");
            crate::gui::messages::install(&ui);
            ui
        };

        let path = folder.path().join("failed.sqlite");
        let db = Database::new(path.to_str()).expect("a vault");
        drop_materials_table(&path);
        let ui = window();
        let render_ctx = Arc::new(Mutex::new(RenderContext::default()));
        let own = apply_custom_materials(&ui, &Arc::new(Mutex::new(db)), &render_ctx);
        assert!(own.read_failed);
        assert_eq!(context_names(&render_ctx), [] as [String; 0]);
        let built_in = pleochroma_editor::material::render_material_options(&[]);
        assert!(built_in.len() > 10, "more than the placeholder names");
        assert_eq!(options(&ui), built_in);
        let (text, kind) = message(&ui);
        assert!(
            text.starts_with("Your own materials could not be read: "),
            "{text}"
        );
        assert!(
            text.ends_with("They are missing from the lists until the next start."),
            "{text}"
        );
        assert_eq!(kind, "error");

        let path = folder.path().join("damaged.sqlite");
        let db = Database::new(path.to_str()).expect("a vault");
        save_material(&db, "My Garnet");
        save_material(&db, "Mine");
        save_zones(&db, "Gone", encode_zoned(&watermelon()).expect("valid zones"));
        rusqlite::Connection::open(&path)
            .expect("a second connection opens")
            .execute_batch(
                "UPDATE custom_gem_materials SET refractive_index = 'broken' \
                 WHERE name = 'My Garnet';",
            )
            .expect("the row is damaged");
        let db = Arc::new(Mutex::new(db));
        let ui = window();
        let render_ctx = Arc::new(Mutex::new(RenderContext::default()));
        let own = apply_custom_materials(&ui, &db, &render_ctx);
        assert!(!own.read_failed);
        assert_eq!(own.damaged, [Some("My Garnet".to_owned())]);
        assert_eq!(context_names(&render_ctx), ["Mine"]);
        let (text, kind) = message(&ui);
        assert!(
            text.starts_with(
                "The material 'My Garnet' in your library is damaged and was left out."
            ),
            "{text}"
        );
        assert_eq!(kind, "warning");
        let zones = db
            .lock()
            .expect("the library")
            .all_material_zonings()
            .expect("the zone rows");
        assert!(zones.is_empty(), "the start drops the orphaned row");
        crate::gui::window_local::release_all();
    });
}

/// Publishes the whole list of a library that holds the materials `names`, with index 1.76.
fn publish_library(ui: &MainWindow, render_ctx: &Arc<Mutex<RenderContext>>, names: &[&str]) {
    let folder = tempfile::tempdir().expect("a folder");
    let path = folder.path().join("library.sqlite");
    let db = Database::new(path.to_str()).expect("a vault");
    for name in names {
        save_material_with_index(&db, name, 1.76);
    }
    let catalog = read_custom_catalog(&db, 7.0).expect("the catalog is read");
    publish_custom_catalog(ui, render_ctx, &[], catalog);
}

/// The count on the chip "My Materials".
fn own_count(window: &MaterialReferenceWindow) -> i32 {
    window
        .global::<MaterialReferenceModel>()
        .get_filter_counts()
        .row_data(4)
        .expect("the chip My Materials")
}

fn listed(window: &MaterialReferenceWindow, name: &str) -> bool {
    window
        .global::<MaterialReferenceModel>()
        .get_rows()
        .iter()
        .any(|row| row.name == name)
}

fn selected_name(window: &MaterialReferenceWindow) -> String {
    let model = window.global::<MaterialReferenceModel>();
    let index = usize::try_from(model.get_selected()).expect("a row is chosen");
    model
        .get_rows()
        .row_data(index)
        .expect("the row")
        .name
        .to_string()
}

#[test]
fn a_new_catalog_reaches_the_open_reference() {
    on_ui_thread(|| {
        crate::gui::window_local::release_all();
        let ui = MainWindow::new().expect("the window is built");
        let render_ctx = Arc::new(Mutex::new(RenderContext::default()));
        material_reference::setup(&ui, &render_ctx);
        material_reference::open("Diamond");
        let window = material_reference::harness_window().expect("the reference is open");
        assert_eq!(own_count(&window), 0);

        publish_library(&ui, &render_ctx, &["Planner Blue"]);

        assert_eq!(own_count(&window), 1);
        assert!(listed(&window, "Planner Blue"));
        assert_eq!(selected_name(&window), "Diamond");
        crate::gui::window_local::release_all();
    });
}

#[test]
fn a_catalog_published_before_the_window_exists_does_nothing_more() {
    on_ui_thread(|| {
        crate::gui::window_local::release_all();
        let ui = MainWindow::new().expect("the window is built");
        let render_ctx = Arc::new(Mutex::new(RenderContext::default()));
        publish_library(&ui, &render_ctx, &["Planner Blue"]);
        assert!(material_reference::harness_window().is_none());

        material_reference::setup(&ui, &render_ctx);
        material_reference::open("Diamond");
        let window = material_reference::harness_window().expect("the reference is open");
        window.hide().expect("the reference hides");
        publish_library(&ui, &render_ctx, &["Planner Blue", "Planner Green"]);
        assert_eq!(own_count(&window), 1, "a hidden window is left as it was");
        assert!(!listed(&window, "Planner Green"));

        material_reference::open("Diamond");
        assert_eq!(own_count(&window), 2);
        assert!(listed(&window, "Planner Blue") && listed(&window, "Planner Green"));
        crate::gui::window_local::release_all();
    });
}

#[test]
fn a_catalog_is_read_on_a_worker_and_published_with_the_embedded_materials() {
    on_ui_thread(|| {
        let folder = tempfile::tempdir().expect("a folder");
        let path = folder.path().join("library.sqlite");
        let db = Database::new(path.to_str()).expect("a vault");
        save_material(&db, "A");
        save_material(&db, "B");
        let zones = encode_zoned(&watermelon()).expect("valid zones");
        save_zones(&db, "A", zones.clone());
        save_zones(&db, "Gone", zones);

        let (db, catalog) = std::thread::spawn(move || {
            let catalog = read_custom_catalog(&db, 6.5).expect("the catalog is read");
            (db, catalog)
        })
        .join()
        .expect("the worker ends");
        let zoned_names: Vec<_> = catalog
            .materials
            .iter()
            .filter(|gem| gem.zoning.is_some())
            .map(|gem| gem.name.as_str())
            .collect();
        assert_eq!(zoned_names, ["A"]);
        let rows = db.all_material_zonings().expect("the zone rows");
        assert_eq!(rows.len(), 2, "reading writes nothing");

        let ui = MainWindow::new().expect("the window is built");
        let render_ctx = Arc::new(Mutex::new(RenderContext::default()));
        RenderContext::lock(&render_ctx).custom_materials =
            Arc::new(vec![named(EMBEDDED), named("Old")]);
        publish_custom_catalog(&ui, &render_ctx, &[EMBEDDED.to_owned()], catalog);
        assert_eq!(context_names(&render_ctx), ["A", "B", EMBEDDED]);
        for name in ["A", "B", EMBEDDED] {
            assert!(options(&ui).iter().any(|option| option == name), "{name}");
        }

        let again = read_custom_catalog(&db, 6.5).expect("the catalog is read");
        publish_custom_catalog(&ui, &render_ctx, &[], again);
        assert_eq!(context_names(&render_ctx), ["A", "B"]);

        save_zones(&db, "A", "damaged".to_owned());
        let damaged = read_custom_catalog(&db, 6.5).expect("the catalog is read");
        let warning = damaged.warning.clone().expect("a warning");
        publish_custom_catalog(&ui, &render_ctx, &[], damaged);
        assert_eq!(message(&ui), (warning, "warning".to_owned()));

        let before = message(&ui);
        publish_custom_catalog(&ui, &render_ctx, &[], CustomCatalog::default());
        assert_eq!(context_names(&render_ctx), [] as [String; 0]);
        assert_eq!(message(&ui), before, "an empty list says nothing");

        rusqlite::Connection::open(&path)
            .expect("a second connection opens")
            .execute_batch(
                "DROP TABLE custom_gem_materials; CREATE TABLE custom_gem_materials (name TEXT);",
            )
            .expect("the table is replaced");
        assert!(read_custom_catalog(&db, 6.5).is_err());
    });
}
