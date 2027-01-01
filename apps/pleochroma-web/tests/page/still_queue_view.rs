//! Load View and its banner: the way back, what ends the view, and Update Job from This View.
//! These are the cases of the list's Load View, which
//! overwrote the view and stored it, with no way back.

use pleochroma_web::{
    AppModel, GuideModel, JobViewModel, RenderModel,
    harness::{
        Browser, Page,
        database::{self, Key, Value},
    },
};
use pleochroma_web_core::{
    settings::RenderSettings,
    still_queue::record::{STORE_STILL_SCENES, StillScene},
};
use slint::ComponentHandle;

use crate::{
    design_lighting::{map, open_file, press_button, save_own, show_panel},
    designs::{center_points, open, type_pavilion_angle},
    still_queue::{
        FIRST_EDGE, Farm, SECOND_EDGE, add_job, downloaded, jobs, metas, open_jobs, said, scene,
        scene_text, set_yaw, states,
    },
    still_queue_menu::menu,
};

mod material;

const BACK: &str = "Back to My View";
const UPDATE: &str = "Update Job from This View";

/// Everything a job view replaces, floats by their bits.
#[derive(Debug, PartialEq)]
struct Look {
    camera: [u32; 3],
    settings: RenderSettings,
    hdr: Option<Vec<u8>>,
}

fn look(page: &Page) -> Look {
    let app = page.app();
    Look {
        camera: [app.view.yaw, app.view.pitch, app.view.distance].map(f32::to_bits),
        settings: app.settings.clone(),
        hdr: app.hdr.as_ref().map(|upload| upload.bytes.clone()),
    }
}

fn banner(page: &Page) -> i32 {
    page.ui().global::<JobViewModel>().get_job_id()
}

fn set_engine(page: &Page, engine: i32, taps: i32) {
    let render = page.ui().global::<RenderModel>();
    render.set_engine(engine);
    render.set_ray_taps(taps);
    render.invoke_settings_edited();
    page.settle();
}

fn light(page: &Page, rig: i32) {
    page.ui().global::<AppModel>().invoke_lighting_changed(rig);
    page.settle();
}

/// Two jobs with their own camera, lighting, engine and map, then the person's own look.
fn two_jobs_and_my_view(page: &Page) {
    open(page, &center_points(41.0));
    page.drop_file("first.hdr", map(1));
    set_yaw(page, 0.2);
    set_engine(page, 1, 4);
    add_job(page, FIRST_EDGE);
    set_engine(page, 0, 8);
    light(page, 2);
    page.drop_file("second.hdr", map(2));
    set_yaw(page, 1.1);
    add_job(page, SECOND_EDGE);
    light(page, 1);
    page.drop_file("mine.hdr", map(3));
    set_yaw(page, -0.4);
    page.settle();
}

/// Opens the list and loads the view of job `number` (its id).
fn load(page: &Page, number: usize) {
    open_jobs(page);
    menu(page, number, &format!("Load view of job {number}"));
}

/// Back to My View restores camera, lighting, engine,
/// material, link and map bit for bit, also after two Loads of different jobs. Fails when a
/// second Load forgets the person's own look, or anything the job set stays.
#[test]
fn back_restores_the_own_view_after_two_loads() {
    Browser::new().page(|page| {
        two_jobs_and_my_view(page);
        let mine = look(page);
        load(page, 1);
        assert!(page.has("Showing the view of job 1"));
        assert!(!jobs(page).get_open(), "the picture shows");
        assert_ne!(look(page), mine);
        assert_eq!(page.app().settings.engine, 1);
        assert!(!said(page, "Loaded the view"), "the banner says it");
        load(page, 2);
        assert!(page.has("Showing the view of job 2"));
        assert_eq!(page.app().view.yaw.to_bits(), 1.1_f32.to_bits());

        page.click_control(BACK);
        assert_eq!(look(page), mine);
        assert_eq!(banner(page), -1);
        assert!(!page.has(BACK));

        load(page, 2);
        page.drop_file("during.hdr", map(4));
        page.settle();
        page.click_control(BACK);
        assert_eq!(look(page), mine, "a map of the view goes with it");
    });
}

/// Nothing of a job view is stored, so a reload during it starts with the
/// person's own look; so does the next design without a saved lighting. Fails when the job's
/// camera, lighting or engine are stored, or its rig became the normal one.
#[test]
fn a_reload_during_a_job_view_starts_with_the_own_look() {
    let mut browser = Browser::new();
    let mine = browser.page(|page| {
        two_jobs_and_my_view(page);
        let mine = look(page).settings;
        load(page, 1);
        assert_ne!(page.app().settings.camera_yaw, mine.camera_yaw);
        // Past the autosave.
        page.wait_ms(3_000);
        mine
    });
    browser.page(|page| {
        page.workers().finish_solves();
        let got = page.app().settings.clone();
        assert_eq!(got.camera_yaw.to_bits(), mine.camera_yaw.to_bits());
        assert_eq!(got.lighting, mine.lighting);
        assert_eq!(got.engine, mine.engine);
        assert_eq!(got.exposure.to_bits(), mine.exposure.to_bits());
        assert_eq!(banner(page), -1);
    });
}

/// On a design that opens with its own lighting, a job's rig does not become
/// the normal lighting. Fails when Load View records the job's rig as chosen by the person.
#[test]
fn a_job_view_does_not_change_the_normal_lighting() {
    let (own, plain) = (center_points(41.0), center_points(43.0));
    Browser::new().page(|page| {
        open_file(page, "a.psdd", &own);
        show_panel(page);
        save_own(page, 1, 1);
        open_file(page, "c.psdd", &plain);
        light(page, 4);
        add_job(page, FIRST_EDGE);
        light(page, 3);
        let normal = page.app().settings.lighting.clone();
        open_file(page, "a.psdd", &own);
        assert_ne!(page.app().settings.lighting, normal, "its own lighting");

        load(page, 1);
        assert_ne!(banner(page), -1);
        open_file(page, "c.psdd", &plain);
        assert_eq!(page.app().settings.lighting, normal);
    });
}

/// Another design and an edit of the design end the view; a camera move, a
/// panel change and leaving Render and coming back do not. Fails when an ending is missing, or
/// anything else ends it.
#[test]
fn a_new_design_or_an_edit_ends_the_view_and_nothing_else_here_does() {
    Browser::new().page(|page| {
        two_jobs_and_my_view(page);
        let mine = look(page);
        load(page, 1);
        let id = banner(page);

        set_yaw(page, 0.9);
        set_engine(page, 0, 8);
        let app = page.ui().global::<AppModel>();
        app.set_view_tab(1);
        app.invoke_view_tab_changed(1);
        page.settle();
        app.set_view_tab(0);
        app.invoke_view_tab_changed(0);
        page.settle();
        assert_eq!(banner(page), id);
        assert!(page.has(BACK));

        open(page, &center_points(43.0));
        assert_eq!(banner(page), -1);
        assert_eq!(page.app().settings.lighting, mine.settings.lighting);
        assert_eq!(page.app().settings.engine, mine.settings.engine);
        assert_eq!(look(page).hdr, mine.hdr);

        load(page, 1);
        assert_ne!(banner(page), -1);
        type_pavilion_angle(page, "42");
        page.workers().finish_solves();
        page.settle();
        assert_eq!(banner(page), -1);
        assert_eq!(page.app().settings.lighting, mine.settings.lighting);
    });
}

/// A chosen lighting ends the view, keeps the choice and brings back the
/// rest; a forgotten saved lighting ends it too. Fails when the job's values stay under the
/// new lighting.
#[test]
fn a_chosen_or_forgotten_lighting_ends_the_view() {
    Browser::new().page(|page| {
        two_jobs_and_my_view(page);
        let mine = look(page);
        load(page, 1);
        light(page, 3);
        assert_eq!(banner(page), -1);
        assert_ne!(page.app().settings.lighting, mine.settings.lighting);
        assert_eq!(look(page).camera, mine.camera);
        assert_eq!(page.app().settings.engine, mine.settings.engine);
        assert_eq!(look(page).hdr, mine.hdr);
    });
    Browser::new().page(|page| {
        open(page, &center_points(41.0));
        show_panel(page);
        add_job(page, FIRST_EDGE);
        save_own(page, 1, 1);
        set_yaw(page, -0.4);
        load(page, 1);
        assert_ne!(banner(page), -1);
        press_button(page, "Forget for This Design");
        assert_eq!(banner(page), -1);
        assert!((page.app().view.yaw + 0.4).abs() < 1e-6);
    });
}

/// The row, its menu, the banner and the message name a job by its id after another job was
/// deleted. Fails when the number follows the place in the list.
#[test]
fn a_job_keeps_its_number_when_another_job_goes() {
    Browser::new().page(|page| {
        two_jobs_and_my_view(page);
        open_jobs(page);
        menu(page, 1, "Delete job 1");
        assert_eq!(metas(page).len(), 1);
        assert_eq!(metas(page)[0].id, 2);
        assert!(page.has("More actions for job 2"));
        assert!(!page.has("More actions for job 1"));

        page.click_control("More actions for job 2");
        assert!(page.has("Edit job 2"));
        assert!(page.has("Load view of job 2"));
        assert!(page.has("Delete job 2"));
        page.click_control("Close Menu");
        jobs(page).invoke_close_window();
        page.settle();

        load(page, 2);
        assert!(page.has("Showing the view of job 2"));

        set_yaw(page, 0.9);
        page.click_control(UPDATE);
        page.workers().finish_solves();
        page.settle();
        assert!(said(page, "Job 2 now shows this view."));
    });
}

/// The banner carries the job's own number, and deleting the job ends the view while deleting
/// another one does not. Fails when the number follows the place in the list, or the view
/// outlives its job.
#[test]
fn the_banner_keeps_the_jobs_number_and_ends_with_its_job() {
    Browser::new().page(|page| {
        two_jobs_and_my_view(page);
        let mine = look(page);
        load(page, 2);
        let id = banner(page);
        open_jobs(page);
        jobs(page).invoke_command(id, 6);
        page.settle();
        assert!(page.has("Showing the view of job 2"));
        assert!(!page.has("Showing the view of job 1"));

        // Command 4 is Delete: the other job, then the shown one.
        let other = metas(page)
            .iter()
            .map(|meta| i32::try_from(meta.id).expect("small"))
            .find(|other| *other != id)
            .expect("the other job");
        jobs(page).invoke_command(other, 4);
        page.settle();
        assert_eq!(banner(page), id);
        jobs(page).invoke_command(id, 4);
        page.settle();
        assert_eq!(banner(page), -1);
        assert_eq!(look(page), mine);
    });
}

/// The banner's Update Job from This View replaces the shown job's scene
/// alone and the banner stays; it is off while that job renders. Fails when it changes another
/// job, closes the view or is offered for a running job.
#[test]
fn update_from_the_banner_changes_the_shown_job_only() {
    Browser::new().page(|page| {
        two_jobs_and_my_view(page);
        let (a, b) = (metas(page)[0].id, metas(page)[1].id);
        let original_b = scene_text(page, b);
        load(page, 1);
        set_yaw(page, 0.9);
        page.click_control(UPDATE);
        page.workers().finish_solves();
        page.settle();
        assert!((scene(page, a).spec.camera.yaw - 0.9).abs() < 1e-6);
        assert_eq!(scene_text(page, b), original_b);
        assert!(said(page, "Job 1 now shows this view."));
        assert_ne!(banner(page), -1);
        assert_eq!(page.control_enabled(UPDATE), Some(true));

        open_jobs(page);
        page.click_control("Start Queue");
        jobs(page).invoke_close_window();
        page.settle();
        assert_eq!(page.control_enabled(UPDATE), Some(false));
        assert!(page.has("This job is rendering. Pause it first."));
    });
}

/// A map dropped while the view shows belongs to the view, also over a job
/// without a map and after a second Load; Back brings the person's own map and switches back,
/// or none. Fails when the dropped or a job's map stays.
#[test]
fn a_map_of_the_view_goes_with_back() {
    for own in [Some(3_u8), None] {
        let mut browser = Browser::new();
        browser.page(|page| {
            open(page, &center_points(41.0));
            add_job(page, FIRST_EDGE);
            page.drop_file("job.hdr", map(1));
            add_job(page, SECOND_EDGE);
            page.wait_ms(3_000);
        });
        // A reload starts without a map: the person then has one of their own, or none.
        browser.page(move |page| {
            page.workers().finish_solves();
            assert!(page.app().hdr.is_none());
            if let Some(level) = own {
                page.drop_file("mine.hdr", map(level));
            }
            page.settle();
            let mine = look(page);

            // Over the job without a map.
            load(page, 1);
            assert!(!page.app().settings.light.use_hdr);
            page.drop_file("other.hdr", map(2));
            page.settle();
            assert_eq!(look(page).hdr, Some(map(2)));
            page.click_control(BACK);
            assert_eq!(look(page), mine);

            // A second Load of the job with a map, after such a drop.
            load(page, 1);
            page.drop_file("other.hdr", map(2));
            load(page, 2);
            assert_eq!(look(page).hdr, Some(map(1)));
            page.drop_file("last.hdr", map(4));
            page.settle();
            page.click_control(BACK);
            assert_eq!(look(page), mine);
        });
    }
}

/// A design and a map dropped together while the view shows: the design ends
/// the view and the map lights it. Fails when the map goes with the view.
#[test]
fn a_map_dropped_with_a_design_outlives_the_view() {
    Browser::new().page(|page| {
        two_jobs_and_my_view(page);
        let mine = look(page);
        load(page, 1);
        assert_ne!(banner(page), -1);
        page.drop_files(vec![
            ("other.hdr", map(4)),
            ("other.psdd", center_points(43.0).into_bytes()),
        ]);
        page.workers().finish_solves();
        page.settle();
        assert_eq!(banner(page), -1);
        assert_eq!(look(page).hdr, Some(map(4)));
        assert!(page.app().settings.light.use_hdr);
        assert_eq!(page.app().settings.engine, mine.settings.engine);
        assert_eq!(page.app().settings.lighting, mine.settings.lighting);
    });
}

/// New Design ends the view. Fails when the job's values stay on the new
/// design.
#[test]
fn new_design_ends_the_view() {
    Browser::new().page(|page| {
        two_jobs_and_my_view(page);
        let mine = look(page);
        load(page, 1);
        assert_ne!(banner(page), -1);
        page.click("File");
        page.click("New Design... (Alt+N)");
        page.scroll_into_view("Create");
        page.click_control("Create");
        page.wait_ms(300);
        page.workers().finish_solves();
        page.settle();
        assert_eq!(banner(page), -1);
        assert_eq!(page.app().settings.lighting, mine.settings.lighting);
        assert_eq!(page.app().settings.engine, mine.settings.engine);
        assert_eq!(look(page).hdr, mine.hdr);
    });
}

/// Clear Finished ends the view when it removes the shown job and not when
/// it removes another one. Fails when either is the other way round.
#[test]
fn clear_finished_ends_the_view_only_with_its_own_job() {
    Browser::new().page(|page| {
        two_jobs_and_my_view(page);
        let mine = look(page);
        open_jobs(page);
        let mut farm = Farm::default();
        page.click_control("Start Queue");
        page.click_control("Stop After This Job");
        farm.until(page, "one picture", downloaded(1));
        page.wait_ms(300);
        assert_eq!(states(page), ["Done", "Queued"]);
        jobs(page).invoke_close_window();

        load(page, 2);
        let id = banner(page);
        open_jobs(page);
        page.click_control("Clear Finished");
        assert_eq!(banner(page), id, "another job was cleared");
        assert!(page.has("Showing the view of job 2"));

        page.click_control("Start Queue");
        farm.until(page, "the other picture", downloaded(2));
        page.wait_ms(300);
        page.click_control("Clear Finished");
        assert_eq!(metas(page).len(), 0);
        assert_eq!(banner(page), -1);
        assert_eq!(look(page), mine);
    });
}

/// Values the controls cannot show are shown as the nearest ones, and the
/// banner says so. Fails when a value is applied out of range or without its note.
#[test]
fn a_value_outside_its_control_is_clamped_and_said() {
    const EXPOSURE: &str = "Note: The exposure of this job is outside the range of the \
                            Exposure slider, so the view shows the nearest value.";
    const OTHER: &str = "Note: A value of this job is outside the range of its control, so the \
                         view shows the nearest value.";
    Browser::new().page(|page| {
        open(page, &center_points(41.0));
        add_job(page, FIRST_EDGE);
        load(page, 1);
        assert!(!page.has(EXPOSURE) && !page.has(OTHER), "nothing to say");
        page.click_control(BACK);

        let id = metas(page)[0].id;
        let mut wild: StillScene = scene(page, id);
        wild.spec.lighting.exposure = 7.0;
        wild.spec.max_bounces = 40;
        let key = Key::Number(f64::from(u32::try_from(id).expect("a small id")));
        let text = wild.encode().expect("a record");
        database::seed(STORE_STILL_SCENES, &key, Value::Text(text)).expect("seeded");

        load(page, 1);
        assert!(page.has(EXPOSURE), "{:?}", page.labels());
        assert!(page.has(OTHER), "{:?}", page.labels());
        assert_eq!(page.app().settings.exposure.to_bits(), 5.0_f32.to_bits());
        assert_eq!(page.app().settings.max_bounces, 24);
    });
}

/// Update Job from This View of a finished job asks, with the list opened
/// for the question. Fails when it renders again unasked, Keep Job changes something or ends
/// the view, or Render Again does not update.
#[test]
fn update_from_the_banner_of_a_finished_job_asks_first() {
    Browser::new().page(|page| {
        open(page, &center_points(41.0));
        set_yaw(page, 0.2);
        add_job(page, FIRST_EDGE);
        open_jobs(page);
        page.click_control("Start Queue");
        Farm::default().until(page, "the picture", downloaded(1));
        page.wait_ms(300);
        jobs(page).invoke_close_window();
        let id = metas(page)[0].id;
        let before = scene_text(page, id);

        load(page, 1);
        set_yaw(page, 0.9);
        assert!(!jobs(page).get_open());
        page.click_control(UPDATE);
        page.workers().finish_solves();
        page.settle();
        assert!(jobs(page).get_open());
        assert_eq!(jobs(page).get_menu_mode(), 4);
        page.click_control("Keep Job");
        assert_eq!(scene_text(page, id), before);
        assert_eq!(states(page), ["Done"]);
        assert_eq!(i64::from(banner(page)), id);

        jobs(page).invoke_close_window();
        page.settle();
        page.click_control(UPDATE);
        page.workers().finish_solves();
        page.settle();
        page.click_control("Render Again");
        assert!((scene(page, id).spec.camera.yaw - 0.9).abs() < 1e-6);
        assert_eq!(states(page), ["Queued"]);
        assert_eq!(i64::from(banner(page)), id);
    });
}

/// Without a design Load View is refused with a sentence and changes
/// nothing. Fails when the view is loaded where nothing shows it.
#[test]
fn load_view_without_a_design_is_refused_whole() {
    let mut browser = Browser::new();
    browser.page(|page| {
        open(page, &center_points(41.0));
        set_yaw(page, 0.2);
        add_job(page, FIRST_EDGE);
        set_yaw(page, -0.4);
        page.wait_ms(3_000);
    });
    browser.close_tab();
    browser.before_next_load(|| {
        database::remove("designs", &Key::Text("current".to_owned())).expect("removed");
    });
    browser.page(|page| {
        assert!(page.app().design.is_none());
        let mine = look(page);
        let records = metas(page);
        load(page, 1);
        assert!(said(
            page,
            "Cannot load the view: open or create a design first"
        ));
        assert_eq!(banner(page), -1);
        assert_eq!(look(page), mine);
        assert_eq!(metas(page), records);

        // Control: with a design open it loads.
        jobs(page).invoke_close_window();
        open(page, &center_points(41.0));
        load(page, 1);
        assert_ne!(banner(page), -1);
    });
}

/// A setting Load View does not touch, changed while the view shows, is
/// stored and survives a reload, beside the person's own camera. Fails when the stored
/// settings are frozen at the first Load.
#[test]
fn another_setting_changed_during_a_view_is_stored() {
    let mut browser = Browser::new();
    browser.page(|page| {
        open(page, &center_points(41.0));
        set_yaw(page, 0.2);
        add_job(page, FIRST_EDGE);
        set_yaw(page, -0.4);
        load(page, 1);
        assert_ne!(banner(page), -1);
        assert!(page.app().settings.denoise);
        show_panel(page);
        page.scroll_into_view("Denoise When Settled");
        page.click_control("Denoise When Settled");
        page.click_control("Auto:");
        page.press("Down");
        page.press("Escape");
        assert!(!page.app().settings.denoise);
        assert_eq!(page.app().auto_solve_budget_ms, 1_000);
        assert_ne!(banner(page), -1, "neither ends the view");
        page.wait_ms(3_000);
    });
    browser.page(|page| {
        page.workers().finish_solves();
        assert!(!page.app().settings.denoise);
        assert_eq!(page.app().auto_solve_budget_ms, 1_000);
        assert!((page.app().settings.camera_yaw + 0.4).abs() < 1e-6);
    });
}

/// A lesson step that locks file work refuses Load View with the desktop's
/// sentence. Fails when the view is replaced under the lesson.
#[test]
fn a_locking_lesson_step_refuses_load_view() {
    const LOCKED: &str = "Load Job View is not available right now. Locked by the guide.";
    Browser::new().page(|page| {
        two_jobs_and_my_view(page);
        let id = i32::try_from(metas(page)[0].id).expect("small");
        page.enter_lesson_step("output-render-jobs-queue", "Resume the job");
        let mine = look(page);
        assert!(
            !page.ui().global::<GuideModel>().invoke_allows_file_ops(),
            "the step locks file work"
        );
        jobs(page).invoke_open_menu(id);
        jobs(page).invoke_load_view();
        page.settle();
        assert!(said(page, LOCKED));
        assert_eq!(banner(page), -1);
        assert_eq!(look(page), mine);

        // Control: without the lesson the same calls load the view.
        page.ui().global::<GuideModel>().set_open(false);
        jobs(page).invoke_open_menu(id);
        jobs(page).invoke_load_view();
        page.settle();
        assert_eq!(banner(page), id);
    });
}
