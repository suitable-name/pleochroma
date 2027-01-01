//! The row menu's "Edit..." of a saved still: size, samples or taps, color space, denoise,
//! material and file name.

use pleochroma_web::{
    RenderModel, StillEditModel,
    harness::{
        Browser, Page,
        database::{Fault, Key, remove},
    },
};
use pleochroma_web_core::{
    custom_material_store::{encode, store_key},
    still_queue::record::{STORE_STILL_JOBS, StillScene},
};
use slint::{ComponentHandle, Model};

use crate::{
    designs::{center_points, center_points_design, file_text, open},
    material_editor::{MATERIALS, material, put_raw},
    still_queue::{
        FIRST_EDGE, Farm, add_job, downloaded, fill_export, jobs, metas, open_jobs, picture, said,
        scene, scene_text, set_yaw, states,
    },
    still_queue_menu::menu,
};

fn model(page: &Page) -> StillEditModel<'_> {
    page.ui().global::<StillEditModel>()
}

fn one_job(page: &Page) {
    open(page, &center_points(41.0));
    set_yaw(page, 0.2);
    add_job(page, FIRST_EDGE);
    open_jobs(page);
}

fn open_edit(page: &Page, number: usize) {
    menu(page, number, &format!("Edit job {number}"));
    assert_eq!(jobs(page).get_menu_mode(), 2);
}

fn save(page: &Page, number: usize) {
    let label = format!("Save job {number}");
    page.scroll_into_view(&label);
    page.click_control(&label);
}

/// The places of `name` in the dialog's material list.
fn listed(page: &Page, name: &str) -> Vec<i32> {
    model(page)
        .get_materials()
        .iter()
        .zip(0..)
        .filter(|(option, _)| option.as_str() == name)
        .map(|(_, at)| at)
        .collect()
}

fn choose(page: &Page, name: &str) {
    let at = *listed(page, name).last().expect("a listed material");
    model(page).set_material_index(at);
}

/// Types `text` over the File Name field.
fn type_name(page: &Page, text: &str) {
    page.scroll_into_view("Job File Name");
    page.click_control("Job File Name");
    page.press("Ctrl+A");
    page.type_text(text);
    page.settle();
}

/// The only job's scene and records.
fn stored(
    page: &Page,
) -> (
    String,
    Vec<pleochroma_web_core::still_queue::record::StillMeta>,
) {
    let metas = metas(page);
    (scene_text(page, metas[0].id), metas)
}

/// Each field alone changes exactly that part of the
/// stored scene. Fails when a field is not saved, or a save rewrites anything else.
#[test]
fn each_field_alone_changes_exactly_that_field() {
    type Set = fn(&Page);
    type Expect = fn(&mut StillScene, &StillScene);
    let cases: [(&str, Set, Expect); 6] = [
        (
            "width",
            |page| model(page).set_width(320),
            |want, _| want.spec.width = 320,
        ),
        (
            "height",
            |page| model(page).set_height(100),
            |want, _| want.spec.height = 100,
        ),
        (
            "samples",
            |page| model(page).set_samples(64),
            |want, _| want.samples = 64,
        ),
        (
            "color space",
            |page| model(page).set_color_space(1),
            |want, _| want.color_space = 1,
        ),
        (
            "denoise",
            |page| model(page).set_denoise(true),
            |want, _| want.denoise = true,
        ),
        (
            "material",
            |page| choose(page, "Sapphire"),
            |want, got| {
                assert_eq!(got.spec.material.name, "Sapphire");
                assert!(got.spec.material.linked_design.is_none());
                want.spec.material = got.spec.material.clone();
            },
        ),
    ];
    Browser::new().page(|page| {
        one_job(page);
        let id = metas(page)[0].id;
        for (revision, (field, set, expect)) in (1..).zip(cases) {
            let before = scene(page, id);
            open_edit(page, 1);
            assert_eq!(model(page).get_width(), before.spec.width.cast_signed());
            assert_eq!(model(page).get_samples(), before.samples.cast_signed());
            set(page);
            page.settle();
            save(page, 1);
            assert_eq!(jobs(page).get_menu_mode(), 0, "{field}");
            let got = scene(page, id);
            let mut want = before;
            expect(&mut want, &got);
            assert_eq!(got, want, "{field}");
            assert_eq!(metas(page)[0].scene_revision, revision, "{field}");
        }
        // The file name alone: typed into the field, the scene keeps every byte.
        let before = stored(page);
        open_edit(page, 1);
        type_name(page, "ruby");
        save(page, 1);
        let after = stored(page);
        assert_eq!(after.0, before.0);
        assert_eq!(after.1[0].file_name, "ruby.png");
        assert_eq!(after.1[0].scene_revision, before.1[0].scene_revision);
    });
}

/// Every field of one save lands in one commit. Fails when a save writes the
/// scene once per field, or drops one of them.
#[test]
fn one_save_with_every_field_is_one_commit() {
    Browser::new().page(|page| {
        one_job(page);
        open_edit(page, 1);
        model(page).set_width(120);
        model(page).set_height(90);
        model(page).set_samples(32);
        model(page).set_color_space(2);
        model(page).set_denoise(true);
        choose(page, "Sapphire");
        type_name(page, "all");
        save(page, 1);
        let meta = metas(page)[0].clone();
        let got = scene(page, meta.id);
        assert_eq!((got.spec.width, got.spec.height), (120, 90));
        assert_eq!((got.samples, got.color_space, got.denoise), (32, 2, true));
        assert_eq!(got.spec.material.name, "Sapphire");
        assert_eq!(meta.file_name, "all.png");
        assert_eq!(meta.scene_revision, 1);
    });
}

/// The choices are those of the JOB's engine. Fails when a Ray-Traced job is
/// offered samples or saved with them because the live view is Path-Traced.
#[test]
fn a_ray_job_has_taps_although_the_view_is_path_traced() {
    Browser::new().page(|page| {
        open(page, &center_points(41.0));
        let render = page.ui().global::<RenderModel>();
        render.set_engine(1);
        render.invoke_settings_edited();
        page.settle();
        // A still has its own taps, chosen in the export dialog (16 unless changed), not the
        // view's.
        fill_export(page, FIRST_EDGE);
        let render = page.ui().global::<RenderModel>();
        render.set_export_ray_taps(8);
        render.invoke_export_edited();
        page.settle();
        page.click_control("Add to Queue");
        page.workers().finish_solves();
        page.settle();
        assert!(!render.get_export_open(), "{}", render.get_export_status());
        render.set_engine(0);
        render.invoke_settings_edited();
        page.settle();
        open_jobs(page);
        let id = metas(page)[0].id;
        assert!(scene(page, id).engine.is_ray(), "the job is Ray-Traced");

        open_edit(page, 1);
        assert!(model(page).get_ray());
        assert_eq!(model(page).get_ray_taps(), 8);
        assert!(!page.has("Job Samples per Pixel"));
        page.click_control("4\u{d7}");
        save(page, 1);
        let got = scene(page, id);
        assert!(got.engine.is_ray());
        assert_eq!((got.engine.ray.aa_taps, got.samples), (4, 4));
        assert_eq!(page.app().settings.engine, 0, "the view is not touched");

        // Control: a Path-Traced job is offered samples.
        jobs(page).invoke_close_window();
        add_job(page, FIRST_EDGE);
        open_jobs(page);
        open_edit(page, 2);
        assert!(!model(page).get_ray());
        assert!(page.has("Job Samples per Pixel"));
    });
}

/// A frozen material the library holds with other data, or no longer, is
/// listed first and stays bit for bit while something else changes; choosing another one brings
/// that material's own look and drops the old. Fails when a size change takes the library's
/// data, or a new material keeps the old one's.
#[test]
fn a_frozen_material_stays_until_another_is_chosen() {
    let garnet = |index: f32| encode(&material("My Garnet", index));
    let mut browser = Browser::new();
    let first = garnet(1.76);
    browser.before_next_load(move || put_raw("My Garnet", &first));
    browser.page(|page| {
        let mut design = center_points_design(41.0);
        design.material.name = Some("My Garnet".to_owned());
        open(page, &file_text(&design));
        add_job(page, FIRST_EDGE);
    });
    let second = garnet(1.9);
    browser.before_next_load(move || put_raw("My Garnet", &second));
    browser.page(|page| {
        page.workers().finish_solves();
        open_jobs(page);
        let id = metas(page)[0].id;
        let frozen = scene(page, id).spec.material;
        open_edit(page, 1);
        assert_eq!(model(page).get_material_index(), 0);
        assert_eq!(listed(page, "My Garnet").len(), 2, "frozen and library");
        model(page).set_width(120);
        save(page, 1);
        assert_eq!(scene(page, id).spec.material, frozen);

        // The library's entry of the same name is a different material.
        open_edit(page, 1);
        choose(page, "My Garnet");
        save(page, 1);
        let fresh = scene(page, id).spec.material;
        assert_eq!(fresh.name, "My Garnet");
        assert_ne!(fresh, frozen);
    });
    browser.before_next_load(|| {
        remove(MATERIALS, &Key::Text(store_key("My Garnet"))).expect("removed");
    });
    browser.page(|page| {
        page.workers().finish_solves();
        open_jobs(page);
        let id = metas(page)[0].id;
        let frozen = scene(page, id).spec.material;
        open_edit(page, 1);
        assert_eq!(listed(page, "My Garnet"), [0]);
        model(page).set_width(96);
        save(page, 1);
        assert_eq!(scene(page, id).spec.material, frozen);

        open_edit(page, 1);
        choose(page, "Diamond");
        save(page, 1);
        let fresh = scene(page, id).spec.material;
        assert_eq!(fresh.name, "Diamond");
        assert!(
            fresh
                .custom_materials
                .iter()
                .all(|held| held.name != "My Garnet")
        );
    });
}

/// A new file name on a finished job asks nothing and renders nothing. Fails
/// when a rename is treated as a change of the picture.
#[test]
fn a_file_name_alone_leaves_a_finished_job_done() {
    Browser::new().page(|page| {
        one_job(page);
        page.click_control("Start Queue");
        Farm::default().until(page, "the picture", downloaded(1));
        page.wait_ms(300);
        let before = stored(page);

        open_edit(page, 1);
        type_name(page, "renamed");
        save(page, 1);
        assert_eq!(jobs(page).get_menu_mode(), 0, "nothing is asked");
        page.wait_ms(500);
        let after = stored(page);
        assert_eq!(after.0, before.0);
        assert_eq!(states(page), ["Done"]);
        assert_eq!(after.1[0].delivery, before.1[0].delivery);
        assert_eq!(page.downloads().len(), 1);
        assert!(!page.render_pool_leased());
        let row = jobs(page).get_rows().row_data(0).expect("a row");
        assert_eq!(row.progress_text, "Downloaded: renamed.png");
    });
}

/// An empty name is refused in the dialog and a taken one is made unique.
/// Fails when a job gets an empty name or two jobs one name.
#[test]
fn a_file_name_is_not_empty_and_not_taken() {
    Browser::new().page(|page| {
        one_job(page);
        jobs(page).invoke_close_window();
        add_job(page, FIRST_EDGE);
        open_jobs(page);
        let before = metas(page);

        open_edit(page, 2);
        model(page).set_file_name("  .png".into());
        save(page, 2);
        assert_eq!(jobs(page).get_menu_mode(), 2);
        assert!(page.has("Enter a file name."));
        assert_eq!(metas(page), before);
        type_name(page, "ruby");
        save(page, 2);
        assert_eq!(metas(page)[1].file_name, "ruby.png");

        open_edit(page, 1);
        type_name(page, "ruby");
        save(page, 1);
        assert_eq!(metas(page)[0].file_name, "ruby (2).png");
    });
}

/// A value the job cannot take leaves it byte for byte and keeps the dialog
/// with what was typed; "Keep Job" and a failed commit change nothing either. Fails when part
/// of a refused save lands, or the dialog closes and loses the input.
#[test]
fn a_refused_cancelled_or_failed_save_changes_nothing() {
    Browser::new().page(|page| {
        one_job(page);
        let before = stored(page);
        open_edit(page, 1);
        model(page).set_width(4096);
        model(page).set_height(4096);
        model(page).set_denoise(true);
        model(page).set_file_name("kept".into());
        save(page, 1);
        assert_eq!(jobs(page).get_menu_mode(), 2);
        assert!(page.has("Denoise is available up to 2048 x 2048 pixels: choose a smaller size."));
        assert_eq!(model(page).get_width(), 4096);
        assert_eq!(model(page).get_file_name(), "kept");
        assert_eq!(stored(page), before);

        model(page).set_width(96);
        model(page).set_height(72);
        page.storage().fail_next(
            Fault::Commit(STORE_STILL_JOBS.to_owned()),
            "QuotaExceededError",
        );
        save(page, 1);
        assert!(said(
            page,
            "The change could not be saved: QuotaExceededError"
        ));
        assert_eq!(jobs(page).get_menu_mode(), 2);
        assert_eq!(stored(page), before);
        page.click_control("Back");

        page.click_control("Start Queue");
        Farm::default().until(page, "the picture", downloaded(1));
        page.wait_ms(300);
        let done = stored(page);
        open_edit(page, 1);
        model(page).set_color_space(1);
        save(page, 1);
        assert_eq!(jobs(page).get_menu_mode(), 4, "it asks first");
        page.click_control("Keep Job");
        assert_eq!(stored(page), done);
    });
}

/// A job that renders refuses a new name too; a waiting one takes it.
#[test]
fn a_running_job_refuses_a_new_name() {
    Browser::new().page(|page| {
        one_job(page);
        open_edit(page, 1);
        jobs(page).invoke_start_queue();
        page.settle();
        assert_eq!(states(page), ["Running"]);
        let before = stored(page);
        model(page).set_file_name("late".into());
        save(page, 1);
        assert!(said(page, "This job is rendering. Pause it first."));
        assert_eq!(stored(page), before);

        page.click_control("Pause Queue");
        open_edit(page, 1);
        model(page).set_file_name("late".into());
        save(page, 1);
        assert_eq!(metas(page)[0].file_name, "late.png");
    });
}

/// In a small window every field and Save are reached by scrolling and
/// used by clicks and keys. Fails when the page cannot be scrolled, or a control does not
/// reach the saved job.
#[test]
fn a_small_window_reaches_and_uses_every_field() {
    Browser::new().page(|page| {
        one_job(page);
        page.resize(900, 500);
        page.settle();
        let id = metas(page)[0].id;
        let before = scene(page, id);
        open_edit(page, 1);
        let next = usize::try_from(model(page).get_material_index()).expect("a row") + 1;
        let material = model(page)
            .get_materials()
            .row_data(next)
            .expect("a material after the job's")
            .to_string();
        let used = |label: &str| {
            page.scroll_into_view(label);
            page.click_control(label);
        };
        for spin in ["Job Width", "Job Height", "Job Samples per Pixel"] {
            used(spin);
            page.press("Up");
        }
        used("Job Color Space");
        page.press("Down");
        page.press("Escape");
        used("Denoise (the live view's filter)");
        used("Job Material");
        page.press("Down");
        page.press("Escape");
        type_name(page, "small");
        save(page, 1);

        assert_eq!(jobs(page).get_menu_mode(), 0);
        let got = scene(page, id);
        assert_eq!(got.spec.width, before.spec.width + 1);
        assert_eq!(got.spec.height, before.spec.height + 1);
        assert_eq!(got.samples, 32, "one step of 16");
        assert_eq!((got.color_space, got.denoise), (1, true));
        assert_eq!(got.spec.material.name, material);
        assert_eq!(metas(page)[0].file_name, "small.png");
    });
}

/// The edited job renders with its new values. Fails when the run uses the
/// old scene or the old name.
#[test]
fn an_edited_job_renders_with_its_new_values() {
    Browser::new().page(|page| {
        one_job(page);
        open_edit(page, 1);
        model(page).set_width(96);
        model(page).set_height(72);
        choose(page, "Sapphire");
        model(page).set_file_name("edited".into());
        save(page, 1);
        let id = metas(page)[0].id;
        let want = scene(page, id).spec;

        let mut farm = Farm::default();
        page.click_control("Start Queue");
        farm.until(page, "the picture", downloaded(1));
        let download = page.downloads().remove(0);
        assert_eq!(download.name, "edited.png");
        let (width, height, _) = picture(&download.bytes);
        assert_eq!((width, height), (96, 72));
        let (_, given) = farm.scene_of_edge(96).expect("the job's scene");
        assert_eq!(given.material.name, "Sapphire");
        assert_eq!(given.camera, want.camera);
    });
}
