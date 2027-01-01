//! The saved stills against what they are saved from and into: an older database, Export PNG's
//! own picture and scene, a run restarted while its first picture is still coming, and a
//! download the browser takes only half of.

use pleochroma_cut_core::design::{ConcaveTier, ConcaveTool, ToolMotion};
use pleochroma_web::{
    AppModel, OpticalModel, RenderModel,
    harness::{
        Browser, Page,
        database::{Fault, Hold, Key, Value, make_old, records, store_names, version},
    },
};
use pleochroma_web_core::{
    custom_material_store::{DB_VERSION, encode, store_key},
    protocol::ToWorker,
    render::clamp_export_spp,
    still_queue::record::{
        STORE_STILL_IDS, STORE_STILL_JOBS, STORE_STILL_MAPS, STORE_STILL_SCENES,
    },
};
use slint::ComponentHandle;

use crate::{
    designs::{center_points, center_points_design, file_text, open, type_pavilion_angle},
    material_editor::material,
    still_queue::{
        EXPORT_EDGE, FIRST_EDGE, Farm, SECOND_EDGE, add_job, downloaded, fill_export, hold_reply,
        jobs, metas, open_jobs, picture, said, scene, set_yaw, states,
    },
};

/// The long edge of the pictures that are really traced.
const TRACED_EDGE: u32 = 128;

const STILL_STORES: [&str; 4] = [
    STORE_STILL_JOBS,
    STORE_STILL_SCENES,
    STORE_STILL_MAPS,
    STORE_STILL_IDS,
];

fn text(value: &str) -> Value {
    Value::Text(value.to_owned())
}

fn name(value: &str) -> Key {
    Key::Text(value.to_owned())
}

/// One record of every kind a version 6 database holds.
fn released_records() -> Vec<(&'static str, Key, Value)> {
    let meta =
        r#"{"title":"Kept","saved_at_ms":1.0,"generation":1,"design_name":null,"unsaved":false}"#;
    let design = Value::Record(vec![
        (
            "bytes".to_owned(),
            Value::Bytes(center_points(41.0).into_bytes()),
        ),
        ("meta".to_owned(), text(meta)),
    ]);
    let entry = Value::Record(vec![
        ("design_id".to_owned(), text("kept")),
        ("url".to_owned(), text("")),
        ("updated_ms".to_owned(), Value::Number(1.0)),
        ("summary".to_owned(), text("{}")),
    ]);
    let garnet = encode(&material("My Garnet", 1.76));
    vec![
        ("designs", name("current"), design),
        ("entries", name("kept"), entry),
        ("rough_plans", Key::Number(1.0), text("a saved plan")),
        (
            "custom_materials",
            name(&store_key("My Garnet")),
            text(&garnet),
        ),
        ("pattern_presets", name("moss"), text("a saved pattern")),
    ]
}

fn assert_kept() {
    for (store, key, value) in released_records() {
        assert_eq!(records(store), [(key, value)], "{store}");
    }
}

/// A version 6 database opens with every record as it was, gains
/// the queue's four stores and takes a job. Fails when the upgrade does not create the stores
/// of the versions after the database's own, or rewrites a record.
#[test]
fn a_version_6_database_is_upgraded_and_keeps_its_records() {
    let mut browser = Browser::new();
    browser.before_next_load(|| make_old(6, &released_records()).expect("a version 6 database"));
    browser.page(|page| {
        assert_eq!(version(), DB_VERSION);
        for store in STILL_STORES {
            assert!(store_names().iter().any(|held| held == store), "{store}");
            assert_eq!(records(store).len(), 0);
        }
        assert!(page.app().design.is_some(), "the kept design is restored");
        assert_kept();
        page.workers().finish_solves();
        add_job(page, FIRST_EDGE);
        assert_eq!(metas(page).len(), 1);
        for (store, key, value) in released_records().into_iter().skip(1) {
            assert_eq!(records(store), [(key, value)], "{store}");
        }
    });
}

/// A new database gets every store at once.
#[test]
fn a_fresh_database_has_every_store_and_takes_a_job() {
    Browser::new().page(|page| {
        assert_eq!(version(), DB_VERSION);
        for store in STILL_STORES.into_iter().chain(["designs", "rough_plans"]) {
            assert!(store_names().iter().any(|held| held == store), "{store}");
        }
        open(page, &center_points(41.0));
        add_job(page, FIRST_EDGE);
        assert_eq!(metas(page).len(), 1);
    });
}

/// A design with a cutting tool, a frosted girdle and abraded edges.
pub fn worked_design() -> String {
    let mut design = center_points_design(41.0);
    design.concave_tiers.push(ConcaveTier {
        name: "Dimple".to_owned(),
        angle_deg: 45.0,
        indices: vec![0.0],
        instructions: String::new(),
        tool: ConcaveTool::Sphere,
        tool_azimuth_deg: 0.0,
        displacement: [0.0; 3],
        diameter_ratio: 0.6,
        tool_angle_deg: None,
        motion: ToolMotion::Plunge,
    });
    design.ensure_concave_tier_ids();
    design.render_effects.girdle_frosted = true;
    design.render_effects.edge_abrasion.width = 0.02;
    design.render_effects.edge_abrasion.alpha = 0.5;
    file_text(&design)
}

/// Fills the export dialog for a denoised picture in the second color space.
fn fill_other_choices(page: &pleochroma_web::harness::Page) {
    fill_export(page, FIRST_EDGE);
    let render = page.ui().global::<RenderModel>();
    render.set_export_color_space(1);
    render.set_export_denoise(true);
    render.invoke_export_edited();
    page.settle();
}

/// The stored scene is, field by field, what the
/// page showed when the job was added and what Export PNG gave the Workers then, although the
/// view changed afterwards.
#[test]
fn the_stored_scene_is_the_one_captured() {
    Browser::new().page(|page| {
        open(page, &worked_design());
        set_yaw(page, 0.3);
        page.ui().global::<AppModel>().invoke_lighting_changed(2);
        fill_other_choices(page);
        let view = (
            page.app().view.yaw,
            page.app().view.pitch,
            page.app().view.distance,
        );
        let settings = page.app().settings.clone();
        let engine = settings.export_engine_spec();

        let mut farm = Farm::default();
        page.ui().global::<RenderModel>().invoke_export_start();
        page.settle();
        farm.until(page, "the export", downloaded(1));
        let (id, exported) = farm.scene_of_edge(FIRST_EDGE).expect("the export's scene");
        let exported = exported.clone();

        fill_other_choices(page);
        page.click_control("Add to Queue");
        page.workers().finish_solves();
        page.settle();
        set_yaw(page, 2.0);
        page.ui().global::<AppModel>().invoke_lighting_changed(5);

        let stored = scene(page, metas(page)[0].id);
        let mut spec = exported;
        spec.hdr_id = None;
        assert_eq!(
            stored.spec, spec,
            "planes, material, camera, lighting, size, finishes"
        );
        assert_ne!(stored.spec.planes.len(), 0);
        assert_ne!(stored.tools.len(), 0);
        assert_eq!(Some(&stored.tools), farm.tools.get(&id));
        assert!(!stored.effects.is_none());
        assert_eq!(Some(&stored.effects), farm.effects.get(&id));

        let camera = stored.spec.camera;
        assert_eq!((camera.yaw, camera.pitch, camera.distance), view);
        let lighting = stored.spec.lighting;
        assert_eq!(lighting.preset_index, settings.lighting_preset().index());
        assert_eq!(lighting.exposure.to_bits(), settings.exposure.to_bits());
        assert!((lighting.light_yaw - settings.light_yaw_deg.to_radians()).abs() < 1e-6);
        assert!((lighting.light_pitch - settings.light_pitch_deg.to_radians()).abs() < 1e-6);
        assert_eq!(lighting.backdrop_index, settings.backdrop_index);
        assert_eq!(
            lighting.head_shadow_deg.to_bits(),
            settings.head_shadow_deg.to_bits()
        );
        assert_eq!(
            lighting.surface_glare.to_bits(),
            settings.surface_glare.to_bits()
        );
        assert_eq!(stored.spec.max_bounces, settings.max_bounces);
        assert_eq!(stored.engine, engine);
        assert_eq!(stored.samples, engine.target_samples(clamp_export_spp(16)));
        assert_eq!(stored.spec.width.max(stored.spec.height), FIRST_EDGE);
        assert_eq!(stored.color_space, 1);
        assert!(stored.denoise);
        assert!(stored.optical.is_none() && stored.map.is_none());
    });
}

/// Opens a design, edits it so that its solve is still to come, and fills the export dialog.
fn unsolved_dialog(page: &Page) {
    open(page, &center_points(41.0));
    set_yaw(page, 0.3);
    type_pavilion_angle(page, "40.00");
    fill_export(page, FIRST_EDGE);
}

/// Closes the dialog, opens another design and opens the dialog anew.
fn switch_to_another_design(page: &Page) {
    page.ui().global::<RenderModel>().invoke_export_close();
    page.settle();
    page.open_design(&center_points(38.0));
    if page.has("Discard") {
        page.click("Discard");
    }
    page.wait_ms(300);
    fill_export(page, SECOND_EDGE);
}

/// Add to Queue pressed on one design whose solve is out, then another design: no job is
/// stored, the other design's dialog stays as it is and the refusal is said.
///
/// Fails when the waiting press captures whatever is open when the solve answers.
#[test]
fn a_waiting_add_never_takes_the_next_design() {
    Browser::new().page(|page| {
        unsolved_dialog(page);
        page.click_control("Add to Queue");
        set_yaw(page, 2.0);
        page.ui().global::<AppModel>().invoke_lighting_changed(5);
        switch_to_another_design(page);

        page.workers().finish_solves();
        page.settle();

        let render = page.ui().global::<RenderModel>();
        assert_eq!(metas(page).len(), 0);
        assert!(render.get_export_open());
        assert_eq!(render.get_export_status(), "");
        assert!(said(
            page,
            "Cannot add to queue: the design changed while it was being solved."
        ));
    });
}

/// A job whose store answers after another design's dialog was opened is kept and leaves that
/// dialog as it is.
///
/// Fails when the stored job closes whatever export dialog is open by then.
#[test]
fn a_late_store_leaves_the_next_dialog_open() {
    Browser::new().page(|page| {
        unsolved_dialog(page);
        page.storage()
            .hold(Hold::Commits(STORE_STILL_JOBS.to_owned()));
        page.click_control("Add to Queue");
        page.workers().finish_solves();
        page.settle();
        assert_eq!(metas(page).len(), 0, "the store is held");
        switch_to_another_design(page);

        page.storage().release_all();

        let render = page.ui().global::<RenderModel>();
        assert!(render.get_export_open());
        assert_eq!(render.get_export_status(), "");
        let stored = metas(page);
        assert_eq!(stored.len(), 1);
        let record = scene(page, stored[0].id);
        assert_eq!(record.spec.width.max(record.spec.height), FIRST_EDGE);
    });
}

/// A camera turned while the solve is out refuses the press in its dialog; pressed again, the
/// job has the new view.
///
/// Fails when the job mixes the press with the later view.
#[test]
fn a_view_turned_while_solving_refuses_the_add() {
    Browser::new().page(|page| {
        unsolved_dialog(page);
        page.click_control("Add to Queue");
        set_yaw(page, 2.0);
        page.workers().finish_solves();
        page.settle();

        let render = page.ui().global::<RenderModel>();
        assert_eq!(metas(page).len(), 0);
        assert!(render.get_export_open());
        assert_eq!(
            render.get_export_status(),
            "Cannot add to queue: the view or its settings changed while the design was \
             being solved. Add it again."
        );
        page.click_control("Add to Queue");
        page.settle();
        let stored = scene(page, metas(page)[0].id);
        assert!((stored.spec.camera.yaw - 2.0).abs() < 1e-6);
    });
}

/// The press whose design only finishes solving gives one job that a reload still lists; a
/// refused store gives none.
///
/// Fails when a press that waited is dropped, stored twice or announced without its record.
#[test]
fn a_waiting_add_of_the_same_design_stores_one_job() {
    for refused in [false, true] {
        let mut browser = Browser::new();
        browser.page(|page| {
            unsolved_dialog(page);
            if refused {
                page.storage().fail_next(
                    Fault::Commit(STORE_STILL_JOBS.to_owned()),
                    "QuotaExceededError",
                );
            }
            page.click_control("Add to Queue");
            assert_eq!(metas(page).len(), 0, "it waits for the solve");
            page.workers().finish_solves();
            page.settle();
            assert_eq!(said(page, "Added 1 render job"), !refused);
        });
        browser.page(|page| {
            open_jobs(page);
            let stored = metas(page);
            assert_eq!(stored.len(), usize::from(!refused));
            for meta in stored {
                let record = scene(page, meta.id);
                assert!((record.spec.camera.yaw - 0.3).abs() < 1e-6);
                assert_eq!(record.spec.width.max(record.spec.height), FIRST_EDGE);
                assert_ne!(record.spec.planes.len(), 0);
            }
        });
    }
}

/// An Export PNG that waits for its solve is dropped with its dialog.
///
/// Fails when the closed dialog's export renders the view that is open by then.
#[test]
fn a_waiting_export_is_cancelled_with_its_dialog() {
    Browser::new().page(|page| {
        unsolved_dialog(page);
        page.ui().global::<RenderModel>().invoke_export_start();
        page.settle();
        switch_to_another_design(page);
        page.workers().finish_solves();
        page.settle();

        assert!(!page.render_pool_leased(), "nothing renders");
        assert_eq!(
            page.ui().global::<RenderModel>().get_export_status(),
            ""
        );
        assert!(said(page, "The export was cancelled: its dialog was closed."));
    });
}

/// An Export PNG right after Add to Queue uses
/// its own size and samples, and the queued picture is pixel for pixel the one Export PNG
/// makes of the same view and choices, really traced both times.
#[test]
fn a_queued_picture_is_the_exported_one_pixel_for_pixel() {
    Browser::new().page(|page| {
        open(page, &center_points(41.0));
        set_yaw(page, 0.3);
        add_job(page, TRACED_EDGE);
        let job = metas(page)[0].clone();
        let mut farm = Farm {
            real_edge: Some(TRACED_EDGE),
            ..Farm::default()
        };
        let render = page.ui().global::<RenderModel>();

        fill_export(page, EXPORT_EDGE);
        render.set_export_spp(32);
        render.invoke_export_edited();
        render.invoke_export_start();
        page.settle();
        farm.until(page, "the other export", downloaded(1));
        let (width, height, _) = picture(&page.downloads()[0].bytes);
        assert_eq!(width.max(height), EXPORT_EDGE);
        assert!(said(page, "32 spp"));
        assert_eq!(
            metas(page),
            std::slice::from_ref(&job),
            "the job keeps its own settings"
        );

        fill_export(page, TRACED_EDGE);
        render.invoke_export_start();
        page.settle();
        farm.until(page, "the export", downloaded(2));
        open_jobs(page);
        page.click_control("Start Queue");
        farm.until(page, "the queued picture", downloaded(3));

        let downloads = page.downloads();
        let exported = picture(&downloads[1].bytes);
        let queued = picture(&downloads[2].bytes);
        assert_eq!((queued.0, queued.1), (job.width, job.height));
        assert!(queued == exported, "the same pixels");
    });
}

/// The picture of a cancelled run arrives while the same job's
/// next run renders: nothing is downloaded from it, and the new run keeps the pool and
/// finishes.
#[test]
fn the_late_picture_of_an_earlier_run_does_not_end_the_restarted_one() {
    Browser::new().page(|page| {
        open(page, &center_points(41.0));
        add_job(page, FIRST_EDGE);
        open_jobs(page);
        let mut farm = Farm::default();
        page.click_control("Start Queue");
        let late = hold_reply(&mut farm, page, |farm, message| {
            let job_scene = farm.scene_of_edge(FIRST_EDGE).map(|(id, _)| id);
            matches!(
                message,
                ToWorker::Picture { scene_id, .. } if Some(*scene_id) == job_scene
            )
        });
        page.click_control("Cancel job 1");
        assert_eq!(states(page), ["Cancelled"]);
        page.click_control("Restart job 1");
        page.click_control("Start Queue");
        assert_eq!(states(page), ["Running"]);
        assert_eq!(metas(page)[0].attempt, 2);

        page.workers().deliver(late);
        assert_eq!(page.downloads().len(), 0);
        assert!(page.render_pool_leased());
        assert_eq!(states(page), ["Running"]);

        farm.until(page, "the second run", downloaded(1));
        page.wait_ms(100);
        assert_eq!(states(page), ["Done"]);
        assert_eq!(metas(page)[0].attempt, 2);
        assert_eq!(page.downloads().len(), 1);
        assert!(!page.render_pool_leased());
    });
}

/// When the picture is taken and its text file is not, the job and
/// Export PNG say exactly that. Fails on "The download failed" while the picture is there.
#[test]
fn a_refused_companion_text_says_the_picture_was_downloaded() {
    const SENTENCE: &str = "The picture was downloaded, but its text file was not: blocked";
    Browser::new().page(|page| {
        open(page, &center_points(41.0));
        page.ui().global::<OpticalModel>().set_include_still(true);
        add_job(page, FIRST_EDGE);
        open_jobs(page);
        let mut farm = Farm::default();
        page.refuse_second_download("blocked");
        page.click_control("Start Queue");
        farm.until(page, "the failure", |page| states(page) == ["Failed"]);
        assert_eq!(page.downloads().len(), 1);
        assert_eq!(metas(page)[0].error_text.as_deref(), Some(SENTENCE));
        assert!(!said(page, "The download failed"));
        jobs(page).invoke_close_window();

        fill_export(page, FIRST_EDGE);
        page.refuse_second_download("blocked");
        let render = page.ui().global::<RenderModel>();
        render.invoke_export_start();
        page.settle();
        farm.until(page, "the export's refusal", |page| {
            page.ui().global::<RenderModel>().get_export_status() == SENTENCE
        });
        assert_eq!(page.downloads().len(), 2);
        assert!(render.get_export_open());
    });
}
