//! A still's frozen material host and the open design's material source.

use pleochroma::{geometry::GpuFacetPlane, optics::dispersion::DispersionModel};
use pleochroma_cut_core::MaterialSelection;
use pleochroma_web::{
    AppModel, StillEditModel,
    harness::{
        Browser, Page,
        database::{self, Key, Value},
    },
};
use pleochroma_web_core::{
    custom_material_store::encode,
    scene::resolve_scene_material,
    settings::{RenderMaterial, material_options, render_material},
    still_queue::record::{STORE_STILL_SCENES, StillScene},
};
use slint::{ComponentHandle, Model};

use super::{BACK, banner, load, look};
use crate::{
    designs::{center_points_design, design_text, file_text, open},
    material_editor::{material, put_raw},
    still_queue::{FIRST_EDGE, add_job, jobs, metas, open_jobs, scene, scene_text, set_yaw},
    still_queue_menu::menu,
};

const NAME: &str = "Custom RI 1.7600";
const STORED_LABEL: &str = "Custom RI 1.7600 (stored in this job)";

fn with_namesakes() -> Browser {
    let mut browser = Browser::new();
    browser.before_next_load(|| {
        for name in [NAME, STORED_LABEL] {
            put_raw(name, &encode(&material(name, 1.9)));
        }
    });
    browser
}

fn open_selection(page: &Page, name: Option<&str>, index: Option<f64>) {
    let mut design = center_points_design(41.0);
    design.material = MaterialSelection {
        name: name.map(str::to_owned),
        refractive_index_override: index,
        ..MaterialSelection::default()
    };
    open(page, &file_text(&design));
}

fn dispersion(record: &StillScene) -> DispersionModel {
    let planes: Vec<_> = record
        .spec
        .planes
        .iter()
        .copied()
        .map(GpuFacetPlane::from)
        .collect();
    resolve_scene_material(&record.spec.material, &planes)
        .expect("the stored material resolves")
        .dispersion
}

fn choose_catalog_material(page: &Page, name: &str) {
    let options = material_options(&page.app().custom_materials);
    let at = options.iter().position(|option| option == name).expect("listed");
    page.ui()
        .global::<AppModel>()
        .invoke_material_changed(i32::try_from(at).expect("a short list"), name.into());
    page.settle();
    assert!(!page.app().settings.link_material);
    assert_eq!(page.app().settings.material, name);
}

fn save_edit(page: &Page) {
    page.scroll_into_view("Save job 1");
    page.click_control("Save job 1");
    assert_eq!(jobs(page).get_menu_mode(), 0);
}

#[test]
fn the_linked_typed_view_restores_exact_look_and_edit_keeps_both_choices() {
    with_namesakes().page(|page| {
        open_selection(page, None, Some(1.76));
        set_yaw(page, 0.2);
        add_job(page, FIRST_EDGE);
        let id = metas(page)[0].id;
        let frozen = scene(page, id);
        let held = &frozen.spec.material;
        assert_eq!(held.name, NAME);
        assert!(held.custom_materials.iter().all(|gem| gem.name != NAME));
        assert!(held.custom_materials.iter().any(|gem| gem.name == STORED_LABEL));
        let linked = held.linked_design.as_ref().expect("linked overrides");
        assert_eq!(linked.refractive_index_override.map(f64::to_bits), Some(1.76_f64.to_bits()));
        assert_eq!(
            dispersion(&frozen),
            DispersionModel::Cauchy {
                a: 1.76,
                b: 0.0,
                c: 0.0,
            }
        );
        let frozen_text = scene_text(page, id);
        let design = design_text(page);
        choose_catalog_material(page, "Sapphire");
        set_yaw(page, -0.4);
        let mine = look(page);

        load(page, 1);
        assert_eq!(i64::from(banner(page)), id);
        assert!(page.app().settings.link_material);
        assert_eq!(page.app().view.yaw.to_bits(), frozen.spec.camera.yaw.to_bits());
        assert_eq!(design_text(page), design);
        assert_eq!(scene_text(page, id), frozen_text);
        page.click_control(BACK);
        assert_eq!(look(page), mine);
        assert_eq!(design_text(page), design);
        assert_eq!(scene_text(page, id), frozen_text);

        open_jobs(page);
        menu(page, 1, "Edit job 1");
        let edit = page.ui().global::<StillEditModel>();
        assert_eq!(edit.get_material_index(), 0);
        let choices = edit.get_materials();
        let labels: Vec<_> = choices.iter().map(|label| label.to_string()).collect();
        assert_eq!(labels[0], format!("{STORED_LABEL} 2"));
        assert_eq!(labels.iter().filter(|label| *label == STORED_LABEL).count(), 1);
        edit.set_width(120);
        save_edit(page);
        assert_eq!(&scene(page, id).spec.material, held);

        menu(page, 1, "Edit job 1");
        let at = labels.iter().position(|label| label == NAME).expect("library namesake");
        edit.set_material_index(i32::try_from(at).expect("a short list"));
        save_edit(page);
        let replacement = scene(page, id);
        assert_eq!(replacement.spec.material.name, NAME);
        assert!(replacement.spec.material.linked_design.is_none());
        assert_ne!(dispersion(&replacement), dispersion(&frozen));
        let expected = page.app().custom_materials.iter()
            .find(|gem| gem.name == NAME)
            .expect("the actual library entry")
            .dispersion;
        assert_eq!(dispersion(&replacement), expected);
    });
}

#[test]
fn a_linked_named_override_keeps_its_catalog_host_and_fallback() {
    with_namesakes().page(|page| {
        open_selection(page, Some(NAME), Some(1.76));
        add_job(page, FIRST_EDGE);
        let id = metas(page)[0].id;
        let frozen = scene(page, id);
        assert!(frozen.spec.material.custom_materials.iter().any(|gem| gem.name == NAME));
        let DispersionModel::Cauchy { b, .. } = dispersion(&frozen) else {
            panic!("the named material keeps its dispersion");
        };
        assert!(b > 0.0);
        assert!((dispersion(&frozen).n_d() - 1.76).abs() < 1e-6);
        let saved = scene_text(page, id);

        load(page, 1);
        assert_eq!(i64::from(banner(page)), id);
        assert!(page.app().settings.link_material);
        page.click_control(BACK);

        open_selection(page, Some("Diamond"), None);
        let own = look(page);
        load(page, 1);
        assert_eq!(i64::from(banner(page)), id);
        assert!(!page.app().settings.link_material);
        assert_eq!(page.app().settings.material, NAME);
        page.click_control(BACK);
        assert_eq!(look(page), own);
        assert_eq!(scene_text(page, id), saved);
    });
}

fn seed_scene(id: i64, record: &StillScene) {
    let key = Key::Number(f64::from(u32::try_from(id).expect("a small id")));
    let value = Value::Text(record.encode().expect("a well-formed record"));
    database::seed(STORE_STILL_SCENES, &key, value).expect("seeded");
}

fn refuses_whole(page: &Page, id: i64, reason: &str) {
    set_yaw(page, -0.4);
    let own = look(page);
    let design = design_text(page);
    let saved = scene_text(page, id);
    let rows = metas(page);
    let toast_count = page.toasts().len();
    load(page, 1);
    let toasts = page.toasts();
    let expected = format!("Cannot load the view: {reason}");
    assert!(
        toasts[toast_count..]
            .iter()
            .any(|toast| toast.kind == "error" && toast.message == expected),
        "{toasts:?}"
    );
    assert_eq!(banner(page), -1);
    assert_eq!(look(page), own);
    assert_eq!(design_text(page), design);
    assert_eq!(scene_text(page, id), saved);
    assert_eq!(metas(page), rows);
    jobs(page).invoke_close_window();
    page.settle();
}

const TYPED_REFUSAL: &str =
    "the typed material 'Custom RI 1.7600' of this job differs from the open design or cannot be restored";

fn typed_job(page: &Page) -> (i64, StillScene) {
    open_selection(page, None, Some(1.76));
    add_job(page, FIRST_EDGE);
    let id = metas(page)[0].id;
    let frozen = scene(page, id);
    let current = current_render_material(page);
    assert_eq!(current.name, NAME);
    assert_eq!(frozen.spec.material.name, current.name);
    assert_eq!(
        current.typed_index.map(f64::to_bits),
        Some(1.76_f64.to_bits())
    );
    assert_eq!(frozen.spec.material.linked_design, current.linked_design);
    assert!(frozen.map.is_none());
    (id, frozen)
}

fn current_render_material(page: &Page) -> RenderMaterial {
    let app = page.app();
    let design = &app.design.as_ref().expect("an open design").session.design;
    render_material(&app.settings, Some(design), &app.custom_materials).expect("a material")
}

#[test]
fn typed_load_refuses_exact_index_drift_with_the_same_label() {
    with_namesakes().page(|page| {
        let (id, frozen) = typed_job(page);
        open_selection(page, None, Some(1.76001));
        let current = current_render_material(page);
        assert_eq!(current.name, frozen.spec.material.name);
        assert_eq!(
            current.typed_index.map(f64::to_bits),
            Some(1.76001_f64.to_bits())
        );
        refuses_whole(page, id, TYPED_REFUSAL);
    });
}

#[test]
fn typed_load_refuses_a_named_design_with_the_same_label_and_index() {
    with_namesakes().page(|page| {
        let (id, frozen) = typed_job(page);
        open_selection(page, Some(NAME), Some(1.76));
        let current = current_render_material(page);
        assert_eq!(current.name, frozen.spec.material.name);
        assert_eq!(current.typed_index, None);
        assert_eq!(current.linked_design, frozen.spec.material.linked_design);
        refuses_whole(page, id, TYPED_REFUSAL);
    });
}

#[test]
fn typed_load_refuses_a_missing_saved_index_for_the_matching_design() {
    with_namesakes().page(|page| {
        let (id, mut frozen) = typed_job(page);
        frozen
            .spec
            .material
            .linked_design
            .as_mut()
            .expect("a linked design")
            .refractive_index_override = None;
        seed_scene(id, &frozen);

        // A missing override is valid to decode. The Load View material check refuses it.
        assert_eq!(
            scene(page, id).spec.material.linked_design,
            frozen.spec.material.linked_design
        );
        refuses_whole(page, id, TYPED_REFUSAL);
    });
}

#[test]
fn typed_load_refuses_an_older_alias_for_the_matching_design() {
    with_namesakes().page(|page| {
        let (id, mut frozen) = typed_job(page);
        let typed_dispersion = dispersion(&frozen);
        let alias = page
            .app()
            .custom_materials
            .iter()
            .find(|gem| gem.name == NAME)
            .expect("a library namesake")
            .clone();
        frozen.spec.material.custom_materials.push(alias);
        seed_scene(id, &frozen);
        assert_ne!(dispersion(&scene(page, id)), typed_dispersion);
        refuses_whole(
            page,
            id,
            "the material 'Custom RI 1.7600' of this job is ambiguous for the open typed design",
        );
    });
}
