//! The Render Material header follows the design until a real catalog choice takes over.

use pleochroma_web::{
    AppModel, PreferencesModel, StoneModel,
    harness::{Browser, Page},
};
use pleochroma_web_core::{
    custom_material_store::encode,
    scene::resolve_scene_material,
    settings::{SessionPayload, material_options, render_material},
};
use slint::{ComponentHandle, Model};

use super::{plain_sapphire, show_stone_tab, undo_steps};
use crate::{
    designs::{design_text, file_text, open},
    material_editor::{material, put_raw},
    still_queue::{
        FIRST_EDGE, SECOND_EDGE, add_job, jobs, metas, open_jobs, scene, scene_text, states,
    },
};

const HEADER: &str = "Render Material";
const TYPED: &str = "Custom RI 1.7600";
const INDEX: f64 = 1.76;

fn type_index(page: &Page) {
    show_stone_tab(page);
    let stone = page.ui().global::<StoneModel>();
    let row = i32::try_from(stone.get_material_options().row_count() - 1).expect("a short list");
    stone.invoke_material_picked(row);
    page.settle();
    page.type_text("1.76");
    page.press("Return");
}

fn header(page: &Page, name: &str, typed: Option<f64>) {
    assert_eq!(page.control_value(HEADER), name);
    let app = page.app();
    let design = app.design.as_ref().map(|design| &design.session.design);
    let material = render_material(&app.settings, design, &app.custom_materials).expect("resolves");
    assert_eq!(material.name, name);
    assert_eq!(
        material.typed_index.map(f64::to_bits),
        typed.map(f64::to_bits),
    );
}

fn choices(page: &Page) -> Vec<String> {
    page.ui()
        .global::<AppModel>()
        .get_material_options()
        .iter()
        .map(|entry| entry.to_string())
        .collect()
}

fn typed_design() -> String {
    let mut design = plain_sapphire();
    design.material.name = None;
    design.material.refractive_index_override = Some(INDEX);
    file_text(&design)
}

fn stored_material(page: &Page) -> (String, bool) {
    let text = page
        .storage()
        .local("pleochroma.settings.v1")
        .expect("render settings were saved");
    let payload = SessionPayload::from_json(&text).expect("saved settings decode");
    (payload.render.material, payload.render.link_material)
}

#[test]
fn the_linked_header_follows_typed_edit_undo_and_redo_while_a_still_holds_the_pool() {
    Browser::new().page(|page| {
        let own = page.app().settings.material.clone();
        header(page, &own, None);
        open(page, &file_text(&plain_sapphire()));
        page.resize(1240, 1800);
        page.ui().global::<PreferencesModel>().set_simple_mode(false);
        page.settle();
        header(page, "Sapphire", None);

        add_job(page, FIRST_EDGE);
        let id = metas(page)[0].id;
        let frozen = scene_text(page, id);
        open_jobs(page);
        page.click_control("Start Queue");
        assert_eq!(states(page), ["Running"]);
        assert!(page.render_pool_leased());
        jobs(page).invoke_close_window();
        page.settle();

        type_index(page);
        assert_eq!(undo_steps(page), 1);
        assert!(page.render_pool_leased());
        header(page, TYPED, Some(INDEX));
        page.click("Undo");
        page.wait_ms(300);
        header(page, "Sapphire", None);
        page.click("Redo");
        page.wait_ms(300);
        header(page, TYPED, Some(INDEX));
        assert!(page.render_pool_leased());
        assert_eq!(scene_text(page, id), frozen);
        assert_eq!(page.app().settings.material, own);
    });
}

#[test]
fn a_loaded_typed_material_can_be_unlinked_relinked_and_overridden_with_the_keyboard() {
    let mut browser = Browser::new();
    let picked = browser.page(|page| {
        let own = page.app().settings.material.clone();
        open(page, &typed_design());
        header(page, TYPED, Some(INDEX));

        page.resize(1280, 1800);
        page.click("Settings");
        page.scroll_into_view("Linked to Design");
        page.click_control("Linked to Design");
        assert!(!page.app().settings.link_material);
        header(page, &own, None);
        page.click_control("Linked to Design");
        assert!(page.app().settings.link_material);
        header(page, TYPED, Some(INDEX));
        page.click("Settings");

        page.resize(608, 1600);
        header(page, TYPED, Some(INDEX));
        let before = design_text(page);
        let actual = material_options(&page.app().custom_materials);
        let picked = actual.last().expect("a catalog choice").clone();
        assert_eq!(choices(page)[..actual.len()], actual);
        page.click_control(HEADER);
        page.press("Up");
        page.press("Escape");
        header(page, &picked, None);
        assert_eq!(choices(page), actual);
        assert!(!page.app().settings.link_material);
        assert_eq!(design_text(page), before);
        page.wait_ms(3_000);
        assert_eq!(stored_material(page), (picked.clone(), false));
        picked
    });
    browser.page(|page| {
        header(page, &picked, None);
        assert!(!page.app().settings.link_material);
    });
}

#[test]
fn a_saved_material_with_the_typed_label_is_a_separate_render_choice() {
    const SAVED_INDEX: f32 = 1.91;
    let mut browser = Browser::new();
    let saved = encode(&material(TYPED, SAVED_INDEX));
    browser.before_next_load(move || put_raw(TYPED, &saved));
    browser.page(|page| {
        open(page, &typed_design());
        let own = page.app().settings.material.clone();
        let actual = material_options(&page.app().custom_materials);
        let saved_row = actual
            .iter()
            .position(|label| label == TYPED)
            .expect("saved row");
        let labels = choices(page);
        let design_label = labels.last().expect("the linked row");
        assert_eq!(labels[..actual.len()], actual);
        assert_eq!(design_label, "Custom RI 1.7600 (Design)");
        assert_eq!(page.control_value(HEADER), design_label.as_str());

        let model = page.ui().global::<AppModel>();
        let picked = i32::try_from(saved_row).expect("a short list");
        let display = i32::try_from(actual.len()).expect("a short list");
        model.invoke_material_changed(display, design_label.as_str().into());
        model.invoke_material_changed(picked, "Sapphire".into());
        model.invoke_material_changed(-1, TYPED.into());
        page.wait_ms(3_000);
        assert!(page.app().settings.link_material);
        assert_eq!(stored_material(page), (own, true));
        assert_eq!(page.control_value(HEADER), design_label.as_str());

        add_job(page, FIRST_EDGE);
        let first = metas(page)[0].id;
        let frozen = scene(page, first);
        assert_eq!(frozen.spec.material.name, TYPED);
        assert_eq!(
            frozen
                .spec
                .material
                .linked_design
                .as_ref()
                .and_then(|linked| linked.refractive_index_override)
                .map(f64::to_bits),
            Some(INDEX.to_bits()),
        );
        let typed = resolve_scene_material(&frozen.spec.material, &[]).expect("typed material");
        assert_eq!(typed.dispersion.n_d().to_bits(), 1.76_f32.to_bits());

        model.invoke_material_changed(picked, TYPED.into());
        page.settle();
        header(page, TYPED, None);
        assert!(!page.app().settings.link_material);
        assert_eq!(choices(page), actual);
        add_job(page, SECOND_EDGE);
        let second = metas(page)[1].id;
        let queued = scene(page, second);
        assert!(queued.spec.material.linked_design.is_none());
        let stored = resolve_scene_material(&queued.spec.material, &[]).expect("saved material");
        assert_eq!(stored.dispersion.n_d().to_bits(), SAVED_INDEX.to_bits());
        assert_eq!(scene(page, first), frozen);
    });
}

#[test]
fn replacing_a_linked_design_clears_the_typed_row_even_when_the_new_material_is_missing() {
    Browser::new().page(|page| {
        open(page, &typed_design());
        header(page, TYPED, Some(INDEX));
        let mut missing = plain_sapphire();
        missing.material.name = Some("Unobtainium".to_owned());
        open(page, &file_text(&missing));
        assert_eq!(page.control_value(HEADER), "");
        assert_eq!(choices(page), material_options(&page.app().custom_materials));
        assert!(page.app().settings.link_material);

        open(page, &file_text(&plain_sapphire()));
        header(page, "Sapphire", None);
        assert_eq!(choices(page), material_options(&page.app().custom_materials));

        open(page, &file_text(&missing));
        assert_eq!(page.control_value(HEADER), "");
        let model = page.ui().global::<AppModel>();
        let catalog = choices(page);
        let own = page.app().settings.material.clone();
        let row = catalog.iter().position(|name| name == &own).expect("saved pick");
        model.invoke_material_changed(i32::try_from(row).expect("a short list"), own.as_str().into());
        page.settle();
        assert!(!page.app().settings.link_material);
        header(page, &own, None);
    });
}
