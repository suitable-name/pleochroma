//! The saved still queue: Add to Queue, the Jobs window, the run through the render Workers,
//! reloads, a second tab and what goes wrong.

use pleochroma_render_jobs::state::{INTERRUPTED_NOTE, JobState};
use pleochroma_web::{
    AppModel, OpticalModel, RenderModel, StillJobsModel,
    harness::{
        Browser, Page,
        database::{Fault, Hold, Key, Value, remove, seed},
    },
};
use pleochroma_web_core::{
    protocol::ToWorker,
    still_queue::record::{
        Delivery, STORE_STILL_JOBS, STORE_STILL_MAPS, STORE_STILL_SCENES, StillMeta, StillScene,
    },
    storage_keys::sha256_hex,
};
use slint::{ComponentHandle, Model};

use crate::designs::{center_points, open};
pub use crate::still_queue_farm::{Farm, hold_reply};

/// The queue's tab lock.
const LOCK: &str = "pleochroma-still-queue";
/// The long edges of the two jobs and of an export, so their scenes are told apart.
pub const FIRST_EDGE: u32 = 200;
pub const SECOND_EDGE: u32 = 240;
pub const EXPORT_EDGE: u32 = 320;

pub fn jobs(page: &Page) -> StillJobsModel<'_> {
    page.ui().global::<StillJobsModel>()
}

/// The state words of the listed rows.
pub fn states(page: &Page) -> Vec<String> {
    jobs(page)
        .get_rows()
        .iter()
        .map(|row| row.state.to_string())
        .collect()
}

/// The stored job records in list order.
pub fn metas(page: &Page) -> Vec<StillMeta> {
    let mut metas: Vec<StillMeta> = page
        .storage()
        .records(STORE_STILL_JOBS)
        .iter()
        .map(|(_, value)| {
            StillMeta::decode(value.as_text().expect("a text record")).expect("a job record")
        })
        .collect();
    metas.sort_by_key(|meta| meta.position);
    metas
}

fn key(id: i64) -> Key {
    Key::Number(f64::from(u32::try_from(id).expect("a small id")))
}

/// The stored text of the scene of job `id`.
pub fn scene_text(page: &Page, id: i64) -> String {
    page.storage()
        .records(STORE_STILL_SCENES)
        .iter()
        .find(|(stored, _)| *stored == key(id))
        .and_then(|(_, value)| value.as_text())
        .expect("a scene record")
        .to_owned()
}

pub fn scene(page: &Page, id: i64) -> StillScene {
    StillScene::decode(&scene_text(page, id)).expect("a scene")
}

/// Fills the export dialog for a picture of `edge` pixels, 16 samples.
pub fn fill_export(page: &Page, edge: u32) {
    page.ui().global::<AppModel>().invoke_export_png();
    page.settle();
    let render = page.ui().global::<RenderModel>();
    render.set_export_long_edge(i32::try_from(edge).expect("a small edge"));
    render.set_export_spp(16);
    render.set_export_denoise(false);
    render.set_export_color_space(0);
    render.invoke_export_edited();
    page.settle();
}

/// Adds the view as a job through the dialog's button.
pub fn add_job(page: &Page, edge: u32) {
    fill_export(page, edge);
    page.click_control("Add to Queue");
    page.workers().finish_solves();
    page.settle();
    assert!(
        !page.ui().global::<RenderModel>().get_export_open(),
        "{}",
        page.ui().global::<RenderModel>().get_export_status()
    );
}

pub fn set_yaw(page: &Page, yaw: f32) {
    let app = page.ui().global::<AppModel>();
    let (pitch, distance) = (page.app().view.pitch, page.app().view.distance);
    app.set_yaw(yaw);
    app.invoke_camera_changed(yaw, pitch, distance);
    page.settle();
}

pub fn open_jobs(page: &Page) {
    jobs(page).invoke_open_window();
    page.settle();
}

pub fn downloaded(count: usize) -> impl Fn(&Page) -> bool {
    move |page| page.downloads().len() >= count
}

pub fn said(page: &Page, part: &str) -> bool {
    page.toasts()
        .iter()
        .any(|toast| toast.message.contains(part))
}

pub fn picture(bytes: &[u8]) -> (u32, u32, Vec<u8>) {
    let image = image::load_from_memory(bytes).expect("a PNG").into_rgba8();
    (image.width(), image.height(), image.into_raw())
}

/// Two jobs keep their own camera, lighting and size
/// while the view changes and the page reloads; they render one at a time, in order, and each
/// downloads a picture of its size from its own scene.
#[test]
fn two_queued_stills_keep_their_own_scenes_and_render_one_after_another() {
    let mut browser = Browser::new();
    let stored = browser.page(|page| {
        open(page, &center_points(41.0));
        assert!(!jobs(page).get_chip_visible(), "an empty queue has no chip");
        set_yaw(page, 0.2);
        add_job(page, FIRST_EDGE);
        assert_eq!(jobs(page).get_chip_text(), "Jobs: 1 waiting");
        assert!(said(page, "Added 1 render job to the queue."));
        set_yaw(page, 1.1);
        page.ui().global::<AppModel>().invoke_lighting_changed(2);
        add_job(page, SECOND_EDGE);
        set_yaw(page, -0.7);
        assert!(page.downloads().is_empty(), "adding renders nothing");

        let metas = metas(page);
        assert_eq!(metas.len(), 2);
        let (first, second) = (scene(page, metas[0].id), scene(page, metas[1].id));
        assert!((first.spec.camera.yaw - 0.2).abs() < 1e-6);
        assert!((second.spec.camera.yaw - 1.1).abs() < 1e-6);
        assert_ne!(
            first.spec.lighting.preset_index,
            second.spec.lighting.preset_index
        );
        assert_eq!(first.spec.width.max(first.spec.height), FIRST_EDGE);
        assert_eq!(second.spec.width.max(second.spec.height), SECOND_EDGE);
        assert_ne!(metas[0].file_name, metas[1].file_name);
        assert_ne!(metas[0].label, metas[1].label);
        (metas, first, second)
    });

    browser.page(|page| {
        let (stored, first, second) = stored;
        set_yaw(page, 2.0);
        page.click_control("Jobs: 2 waiting");
        assert_eq!(states(page), ["Queued", "Queued"]);
        let mut farm = Farm::default();
        page.click_control("Start Queue");
        farm.until(page, "the first picture", downloaded(1));
        assert_ne!(states(page)[1], "Done", "one job at a time");
        farm.until(page, "both pictures", downloaded(2));
        page.wait_ms(100);

        let downloads = page.downloads();
        assert_eq!(downloads.len(), 2);
        let mut pixels = Vec::new();
        for ((download, meta), want) in downloads.iter().zip(&stored).zip([&first, &second]) {
            assert_eq!(download.name, meta.file_name);
            let (width, height, rgba) = picture(&download.bytes);
            assert_eq!((width, height), (meta.width, meta.height));
            pixels.push(rgba[..4].to_vec());
            let (_, given) = farm
                .scene_of_edge(width.max(height))
                .expect("the Workers got the job's scene");
            assert_eq!(given.camera, want.spec.camera);
            assert_eq!(given.lighting, want.spec.lighting);
        }
        assert_ne!(pixels[0], pixels[1], "each picture is of its own scene");
        assert_eq!(states(page), ["Done", "Done"]);
        for meta in metas(page) {
            assert_eq!(meta.job_state(), JobState::Done);
            assert_eq!(meta.delivery, Delivery::Sent);
        }
        assert!(!page.render_pool_leased(), "the view renders again");
        assert!(!jobs(page).get_queue_running());

        page.click_control("Clear Finished");
        assert_eq!(metas(page).len(), 0);
        assert_eq!(page.storage().records(STORE_STILL_SCENES).len(), 0);
    });

    browser.page(|page| {
        page.wait_ms(500);
        assert_eq!(
            page.downloads().len(),
            2,
            "no download again after a reload"
        );
    });
}

/// A job found running after a reload waits as Paused, nothing is
/// downloaded, and Resume and Start render it.
#[test]
fn a_reload_during_a_run_pauses_the_job_and_downloads_nothing() {
    let mut browser = Browser::new();
    browser.page(|page| {
        open(page, &center_points(41.0));
        add_job(page, FIRST_EDGE);
        open_jobs(page);
        page.click_control("Start Queue");
        assert_eq!(states(page), ["Running"]);
        assert!(page.render_pool_leased());
    });
    browser.page(|page| {
        open_jobs(page);
        assert_eq!(states(page), ["Paused"]);
        let meta = &metas(page)[0];
        assert_eq!(meta.job_state(), JobState::Paused);
        assert_eq!(meta.error_text.as_deref(), Some(INTERRUPTED_NOTE));
        assert!(!jobs(page).get_queue_running());
        assert_eq!(page.downloads().len(), 0);

        page.click_control("Resume job 1");
        assert_eq!(states(page), ["Queued"]);
        page.click_control("Start Queue");
        Farm::default().until(page, "the picture", downloaded(1));
    });
}

/// Cancel while the job renders gives
/// its pool back, the queue goes on, and the cancelled run's late reply changes nothing.
#[test]
fn cancelling_the_rendering_job_goes_on_and_ignores_its_late_reply() {
    Browser::new().page(|page| {
        open(page, &center_points(41.0));
        add_job(page, FIRST_EDGE);
        add_job(page, SECOND_EDGE);
        open_jobs(page);
        let mut farm = Farm::default();
        page.click_control("Start Queue");
        // The first chunk of the first job is computed and its reply kept back.
        let late = hold_reply(&mut farm, page, |farm, message| {
            let job_scene = farm.scene_of_edge(FIRST_EDGE).map(|(id, _)| id);
            matches!(
                message,
                ToWorker::TraceChunk { scene_id, .. } if Some(*scene_id) == job_scene
            )
        });

        page.click_control("Cancel job 1");
        assert_eq!(states(page)[0], "Cancelled");
        page.workers().deliver(late);
        farm.until(page, "the second picture", downloaded(1));
        page.wait_ms(100);

        let metas = metas(page);
        assert_eq!(page.downloads().len(), 1);
        assert_eq!(page.downloads()[0].name, metas[1].file_name);
        assert_eq!(metas[0].job_state(), JobState::Cancelled);
        assert_eq!(metas[1].job_state(), JobState::Done);
        assert!(!page.render_pool_leased());
    });
}

/// A saved still waits while Export PNG holds the pool and starts
/// by itself afterwards. Fails on a queue that writes its scene into another borrower's pool.
#[test]
fn a_saved_still_waits_for_the_export_and_starts_by_itself() {
    Browser::new().page(|page| {
        open(page, &center_points(41.0));
        add_job(page, FIRST_EDGE);
        fill_export(page, EXPORT_EDGE);
        page.ui().global::<RenderModel>().invoke_export_start();
        page.settle();
        open_jobs(page);
        let mut farm = Farm::default();
        farm.look(page);
        page.click_control("Start Queue");
        farm.look(page);
        assert_eq!(states(page), ["Running"], "it waits for the pool");
        assert!(farm.scene_of_edge(FIRST_EDGE).is_none());
        assert!(farm.scene_of_edge(EXPORT_EDGE).is_some());

        farm.until(page, "the export", downloaded(1));
        farm.until(page, "the queued still", downloaded(2));
        let (export, _) = farm.scene_of_edge(EXPORT_EDGE).expect("the export");
        let (queued, _) = farm.scene_of_edge(FIRST_EDGE).expect("the job");
        assert!(queued > export, "the job's scene came after the export's");
        assert_eq!(page.downloads()[1].name, metas(page)[0].file_name);
        assert!(!page.render_pool_leased());
    });
}

/// A job cancelled while it waits for the pool never gets it.
#[test]
fn cancelling_a_waiting_job_withdraws_its_request() {
    Browser::new().page(|page| {
        open(page, &center_points(41.0));
        add_job(page, FIRST_EDGE);
        fill_export(page, EXPORT_EDGE);
        page.ui().global::<RenderModel>().invoke_export_start();
        page.settle();
        open_jobs(page);
        page.click_control("Start Queue");
        page.click_control("Cancel job 1");
        assert_eq!(states(page), ["Cancelled"]);

        let mut farm = Farm::default();
        farm.until(page, "the export", downloaded(1));
        page.wait_ms(300);
        farm.look(page);
        assert!(farm.scene_of_edge(FIRST_EDGE).is_none());
        assert_eq!(page.downloads().len(), 1);
        assert!(!page.render_pool_leased());
    });
}

/// Export PNG is refused while a job renders,
/// and Pause Queue stops the job and keeps it for later.
#[test]
fn export_is_refused_while_a_job_renders_and_pause_queue_stops_it() {
    Browser::new().page(|page| {
        open(page, &center_points(41.0));
        add_job(page, FIRST_EDGE);
        open_jobs(page);
        page.click_control("Start Queue");
        fill_export(page, EXPORT_EDGE);
        let render = page.ui().global::<RenderModel>();
        render.invoke_export_start();
        page.settle();
        assert_eq!(
            render.get_export_status(),
            "A render job is rendering; pause the queue first."
        );
        assert!(!render.get_export_running());
        render.invoke_export_close();
        page.settle();

        page.click_control("Pause Queue");
        assert_eq!(states(page), ["Paused"]);
        assert!(!page.render_pool_leased());
        assert!(!jobs(page).get_queue_running());
        assert_eq!(metas(page)[0].job_state(), JobState::Paused);
        assert_eq!(page.downloads().len(), 0);
    });
}

/// A one-texel Radiance image of brightness `level`.
fn hdr(level: u8) -> Vec<u8> {
    let mut bytes = b"#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y 1 +X 1\n".to_vec();
    bytes.extend_from_slice(&[level, level, level, 129]);
    bytes
}

/// The job renders under the map it was added
/// with after the view loaded another one; with the stored map gone it fails and downloads
/// nothing.
#[test]
fn a_job_renders_under_its_own_hdr_map_and_fails_without_it() {
    let mut browser = Browser::new();
    browser.page(|page| {
        open(page, &center_points(41.0));
        page.drop_file("first.hdr", hdr(128));
        add_job(page, FIRST_EDGE);
        add_job(page, SECOND_EDGE);
        page.drop_file("other.hdr", hdr(40));
        page.settle();
        let meta = &metas(page)[0];
        assert_eq!(
            meta.map_sha256.as_deref(),
            Some(sha256_hex(&hdr(128)).as_str())
        );
        assert_eq!(page.storage().records(STORE_STILL_MAPS).len(), 1);

        open_jobs(page);
        let mut farm = Farm::default();
        page.click_control("Start Queue");
        farm.until(page, "the first picture", downloaded(1));
        let (_, spec) = farm.scene_of_edge(FIRST_EDGE).expect("the job's scene");
        let id = spec.hdr_id.expect("lit by a map");
        assert_eq!(farm.maps.get(&id), Some(&hdr(128)));

        page.click_control("Pause Queue");
        remove(STORE_STILL_MAPS, &Key::Text(sha256_hex(&hdr(128)))).expect("removed");
        page.click_control("Resume job 2");
        page.click_control("Start Queue");
        farm.until(page, "the failure", |page| states(page)[1] == "Failed");
        assert_eq!(page.downloads().len(), 1);
        assert_eq!(
            metas(page)[1].error_text.as_deref(),
            Some("The HDR map of this job is missing.")
        );
        assert!(!page.render_pool_leased());
    });
}

/// A job that was not stored is not
/// shown or announced, and the dialog stays open with the reason; nothing is said before the
/// commit has landed.
#[test]
fn a_refused_or_held_commit_announces_nothing() {
    Browser::new().page(|page| {
        open(page, &center_points(41.0));
        page.storage().fail_next(
            Fault::Commit(STORE_STILL_JOBS.to_owned()),
            "QuotaExceededError",
        );
        fill_export(page, FIRST_EDGE);
        page.click_control("Add to Queue");
        let render = page.ui().global::<RenderModel>();
        assert!(render.get_export_open());
        assert_eq!(
            render.get_export_status(),
            "The job was not added: QuotaExceededError"
        );
        assert_eq!(metas(page).len(), 0);
        assert_eq!(page.storage().records(STORE_STILL_SCENES).len(), 0);
        assert!(!jobs(page).get_chip_visible());
        assert!(!said(page, "Added 1 render job"));

        page.storage()
            .hold(Hold::Commits(STORE_STILL_JOBS.to_owned()));
        page.click_control("Add to Queue");
        assert!(render.get_export_open());
        assert!(!jobs(page).get_chip_visible());
        assert!(!said(page, "Added 1 render job"));
        page.storage().release_all();
        assert!(!render.get_export_open());
        assert_eq!(jobs(page).get_chip_text(), "Jobs: 1 waiting");
        assert!(said(page, "Added 1 render job"));
    });
}

/// A result whose Done record cannot be stored is not downloaded
/// and frees the pool; a picture that cannot be encoded fails the job.
#[test]
fn a_failed_finish_or_encoding_downloads_nothing() {
    Browser::new().page(|page| {
        open(page, &center_points(41.0));
        add_job(page, FIRST_EDGE);
        add_job(page, SECOND_EDGE);
        open_jobs(page);
        let mut farm = Farm::default();
        page.click_control("Start Queue");
        page.storage()
            .fail_next(Fault::Commit(STORE_STILL_JOBS.to_owned()), "UnknownError");
        farm.until(page, "the refused finish", |page| {
            said(page, "so nothing was downloaded")
        });
        assert_eq!(page.downloads().len(), 0);
        assert!(!page.render_pool_leased());
        assert_eq!(states(page)[0], "Paused");
        assert!(!jobs(page).get_queue_running());

        farm.fail_pictures = true;
        page.click_control("Start Queue");
        farm.until(page, "the failed encoding", |page| {
            states(page)[1] == "Failed"
        });
        assert_eq!(page.downloads().len(), 0);
        assert_eq!(
            metas(page)[1].error_text.as_deref(),
            Some("the test's encoder fails")
        );
        assert!(!page.render_pool_leased());
    });
}

/// A picture the browser does not take fails the job with the
/// reason, claims no success and is not offered again by itself after a reload.
#[test]
fn a_refused_download_fails_the_job_and_is_not_repeated() {
    let mut browser = Browser::new();
    browser.page(|page| {
        open(page, &center_points(41.0));
        add_job(page, FIRST_EDGE);
        open_jobs(page);
        page.refuse_next_download("blocked");
        page.click_control("Start Queue");
        Farm::default().until(page, "the failure", |page| states(page) == ["Failed"]);
        assert_eq!(page.downloads().len(), 0);
        assert!(!said(page, "and downloaded"));
        let meta = &metas(page)[0];
        assert_eq!(meta.delivery, Delivery::None);
        assert_eq!(
            meta.error_text.as_deref(),
            Some("The download failed: blocked")
        );
        assert!(!page.render_pool_leased());
    });
    browser.page(|page| {
        open_jobs(page);
        page.wait_ms(500);
        assert_eq!(states(page), ["Failed"]);
        assert_eq!(page.downloads().len(), 0);
    });
}

/// A record of a newer version is listed, never
/// run, left byte for byte, and its number is not used again; the design's own record stays.
#[test]
fn an_unknown_record_is_kept_and_never_run() {
    const FUTURE: &str = r#"{"version":99,"something":"new"}"#;
    let plan = || (Key::Number(1.0), Value::Text("a saved plan".to_owned()));
    let mut browser = Browser::new();
    browser.before_next_load(move || {
        seed(STORE_STILL_JOBS, &key(7), Value::Text(FUTURE.to_owned())).expect("seeded");
        let (number, text) = plan();
        seed("rough_plans", &number, text).expect("seeded");
    });
    browser.page(move |page| {
        open_jobs(page);
        let rows = jobs(page).get_rows();
        assert_eq!(rows.row_count(), 1);
        let row = rows.row_data(0).expect("a row");
        assert!(row.can_delete && !row.can_duplicate && !row.can_edit);
        assert!(!jobs(page).get_can_start());
        jobs(page).invoke_close_window();

        open(page, &center_points(41.0));
        // Past the autosave of the opened design.
        page.wait_ms(3_000);
        let designs = page.storage().records("designs");
        add_job(page, FIRST_EDGE);
        let records = page.storage().records(STORE_STILL_JOBS);
        assert!(records.contains(&(key(7), Value::Text(FUTURE.to_owned()))));
        assert!(records.iter().any(|(stored, _)| *stored == key(8)));
        assert_ne!(designs.len(), 0);
        assert_eq!(page.storage().records("designs"), designs);
        assert_eq!(page.storage().records("rough_plans"), [plan()]);
    });
}

/// While another tab renders the queue this one lists it and
/// starts nothing; when the lock is free it reads the list again.
#[test]
fn another_tab_renders_the_queue() {
    let mut browser = Browser::new();
    browser.page(|page| {
        open(page, &center_points(41.0));
        add_job(page, FIRST_EDGE);
    });
    browser.page(|page| {
        page.hold_lock_elsewhere(LOCK);
        open_jobs(page);
        assert_eq!(
            jobs(page).get_notice(),
            "Another tab is rendering the queue."
        );
        assert!(!jobs(page).get_can_start());
        jobs(page).invoke_start_queue();
        page.settle();
        assert!(!jobs(page).get_queue_running());
        assert!(!page.render_pool_leased());

        page.release_lock_elsewhere(LOCK);
        assert_eq!(jobs(page).get_notice(), "");
        assert!(jobs(page).get_can_start());
    });
}

/// A diagnostic job whose picture cannot hold the legend is not added; a larger one is.
///
/// Fails when the job is stored and only its picture is cut.
#[test]
fn a_diagnostic_job_too_small_for_its_legend_is_not_added() {
    Browser::new().page(|page| {
        open(page, &center_points(41.0));
        page.ui().global::<OpticalModel>().set_include_still(true);
        fill_export(page, 5);
        page.click_control("Add to Queue");
        page.settle();
        let render = page.ui().global::<RenderModel>();
        let status = render.get_export_status();
        assert!(
            status.starts_with("Cannot add to queue: ") && status.contains("too small"),
            "{status}"
        );
        assert!(render.get_export_open());
        assert_eq!(metas(page).len(), 0);
        assert_eq!(page.storage().records(STORE_STILL_SCENES).len(), 0);

        add_job(page, 320);
        assert_eq!(metas(page).len(), 1);
    });
}

/// A queued still carries the optical diagnostics it was added with,
/// with legend and companion text, and the dialog refuses a choice with no layer before
/// anything is rendered or stored.
#[test]
fn a_queued_still_keeps_its_optical_diagnostics() {
    Browser::new().page(|page| {
        open(page, &center_points(41.0));
        let optical = page.ui().global::<OpticalModel>();
        optical.set_windowing(false);
        optical.set_extinction(false);
        optical.set_brilliance(false);
        optical.set_fire(false);
        optical.set_scintillation(false);
        optical.set_include_still(true);
        fill_export(page, FIRST_EDGE);
        let render = page.ui().global::<RenderModel>();
        page.click_control("Add to Queue");
        assert!(
            render
                .get_export_status()
                .starts_with("Cannot add to queue: "),
            "{}",
            render.get_export_status()
        );
        assert_eq!(metas(page).len(), 0);
        render.invoke_export_start();
        page.settle();
        assert!(render.get_export_status().starts_with("Cannot export: "));
        assert!(!page.render_pool_leased());

        optical.set_windowing(true);
        page.click_control("Add to Queue");
        page.settle();
        assert!(scene(page, metas(page)[0].id).optical.is_some());
        optical.set_include_still(false);
        open_jobs(page);
        page.click_control("Start Queue");
        Farm::default().until(page, "picture and text", downloaded(2));
        let names: Vec<String> = page.downloads().into_iter().map(|file| file.name).collect();
        let picture = &metas(page)[0].file_name;
        assert_eq!(names[0], *picture);
        assert_eq!(names[1], picture.replace(".png", ".optical.txt"));
        assert!(!page.render_pool_leased());
    });
}
