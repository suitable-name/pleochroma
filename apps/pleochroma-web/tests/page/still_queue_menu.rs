//! The saved stills' row menu and the reordering of the list.

use pleochroma_render_jobs::state::JobState;
use pleochroma_web::{
    StillEditModel,
    harness::{
        Browser, Page,
        database::{Fault, Hold, Key, remove},
    },
};
use pleochroma_web_core::{
    custom_material_store::encode,
    settings::material_options,
    still_queue::record::{STORE_STILL_JOBS, STORE_STILL_MAPS, STORE_STILL_SCENES, StillMeta},
    storage_keys::sha256_hex,
};
use slint::{ComponentHandle, Model};

use crate::{
    designs::{center_points, center_points_design, file_text, open, type_pavilion_angle},
    material_editor::{material, put_raw},
    still_queue::{
        FIRST_EDGE, Farm, SECOND_EDGE, add_job, jobs, metas, open_jobs, scene, scene_text, set_yaw,
        states,
    },
    trials::waiting_solve,
};

/// The list's job ids in order.
fn ids(page: &Page) -> Vec<i32> {
    jobs(page).get_rows().iter().map(|row| row.id).collect()
}

/// Opens the menu of job `number` (its id) and clicks `item`.
pub fn menu(page: &Page, number: usize, item: &str) {
    page.click_control(&format!("More actions for job {number}"));
    page.scroll_into_view(item);
    page.click_control(item);
}

/// Sets the size in the open Edit... dialog and saves it.
fn save_size(page: &Page, number: usize, width: i32, height: i32) {
    let model = page.ui().global::<StillEditModel>();
    model.set_width(width);
    model.set_height(height);
    let save = format!("Save job {number}");
    page.scroll_into_view(&save);
    page.click_control(&save);
}

fn resize(page: &Page, number: usize, width: i32, height: i32) {
    menu(page, number, &format!("Edit job {number}"));
    save_size(page, number, width, height);
}

/// Two jobs with cameras 0.2 and 1.1, listed.
fn two_jobs(page: &Page) {
    open(page, &center_points(41.0));
    set_yaw(page, 0.2);
    add_job(page, FIRST_EDGE);
    set_yaw(page, 1.1);
    add_job(page, SECOND_EDGE);
    open_jobs(page);
}

/// A menu acts on the job it was opened on although the list was
/// reordered meanwhile; a duplicate is an independent copy; resize and material copies change
/// only what they name; the order and the records survive a reload.
#[test]
fn the_menu_changes_exactly_the_job_it_was_opened_on() {
    let mut browser = Browser::new();
    let expected = browser.page(|page| {
        two_jobs(page);
        let original = metas(page);
        let (a, b) = (original[0].id, original[1].id);
        let original_b = scene_text(page, b);

        // The list is reordered under the open menu of the second job: the first one moves
        // below it (the callback a row command raises; the menu covers the rows).
        page.click_control("More actions for job 2");
        jobs(page).invoke_command(i32::try_from(a).expect("small"), 7);
        page.settle();
        assert_eq!(
            ids(page),
            [b, a].map(|id| i32::try_from(id).expect("small"))
        );
        assert_eq!(
            jobs(page).get_menu_row().id,
            i32::try_from(b).expect("small")
        );
        page.scroll_into_view("Duplicate job 2");
        page.click_control("Duplicate job 2");

        let all = metas(page);
        assert_eq!(all.len(), 3);
        let copy = all
            .iter()
            .find(|meta| meta.id != a && meta.id != b)
            .expect("the copy");
        assert_eq!(scene_text(page, copy.id), original_b, "of the menu's job");
        let source = all.iter().find(|meta| meta.id == b).expect("the source");
        assert_ne!(copy.label, source.label);
        assert_ne!(copy.file_name, source.file_name);
        assert_eq!(scene_text(page, b), original_b);

        resize_twice(page, b);
        copy_to_two_materials(page, a, copy.id)
    });
    browser.page(|page| {
        open_jobs(page);
        assert_eq!(metas(page), expected);
        assert_eq!(
            ids(page),
            expected
                .iter()
                .map(|meta| i32::try_from(meta.id).expect("small"))
                .collect::<Vec<_>>()
        );
    });
}

/// Resizes job `id` to 800 x 600, then 1600 x 1200; its camera stays.
fn resize_twice(page: &Page, id: i64) {
    let number = usize::try_from(id).expect("a small id");
    for (width, height) in [(800, 600), (1600, 1200)] {
        resize(page, number, width, height);
        let meta = metas(page)
            .into_iter()
            .find(|meta| meta.id == id)
            .expect("the job");
        assert_eq!(
            (meta.width, meta.height),
            (width.cast_unsigned(), height.cast_unsigned())
        );
        let stored = scene(page, id);
        assert_eq!(
            (stored.spec.width, stored.spec.height),
            (meta.width, meta.height)
        );
        assert!((stored.spec.camera.yaw - 1.1).abs() < 1e-6);
    }
}

/// Copies job `id` to the first two materials; `newest` is the highest id before.
fn copy_to_two_materials(page: &Page, id: i64, newest: i64) -> Vec<StillMeta> {
    let materials = material_options(&page.app().custom_materials);
    let number = usize::try_from(id).expect("a small id");
    let before = scene_text(page, id);
    menu(page, number, &format!("Copy job {number} to materials"));
    jobs(page).invoke_toggle_material(0);
    jobs(page).invoke_toggle_material(1);
    page.settle();
    page.click_control("Copy to Selected Materials");
    let all = metas(page);
    assert_eq!(all.len(), 5);
    assert_eq!(scene_text(page, id), before, "the source stays");
    for material in &materials[..2] {
        let made = all
            .iter()
            .filter(|meta| meta.id > newest)
            .find(|meta| scene(page, meta.id).spec.material.name == *material);
        assert!(made.is_some(), "a copy in {material}");
    }
    let mut labels: Vec<&str> = all.iter().map(|meta| meta.label.as_str()).collect();
    labels.sort_unstable();
    labels.dedup();
    assert_eq!(labels.len(), 5, "unique names");
    all
}

/// Run Next, Stop After This
/// Job, Clear Finished, Pause, Resume, Delete and Restart each change the job they name and
/// the stored list with it; a command for a job that is gone is refused; Escape closes the
/// window and hands the keys back.
#[test]
fn the_queue_and_row_controls_change_the_stored_jobs() {
    Browser::new().page(|page| {
        two_jobs(page);
        jobs(page).invoke_close_window();
        add_job(page, FIRST_EDGE);
        open_jobs(page);
        let third = metas(page)[2].id;
        menu(page, 3, "Run job 3 next");
        assert_eq!(metas(page)[0].id, third);

        page.click_control("Start Queue");
        page.click_control("Stop After This Job");
        assert!(jobs(page).get_stop_after());
        Farm::default().until(page, "one picture", |page| page.downloads().len() == 1);
        page.wait_ms(300);
        assert_eq!(states(page), ["Done", "Queued", "Queued"]);
        assert!(!jobs(page).get_queue_running());

        page.click_control("Clear Finished");
        assert_eq!(states(page), ["Queued", "Queued"]);
        assert_eq!(metas(page).len(), 2);
        let gone = metas(page)[1].id;

        page.click_control("Pause job 1");
        assert_eq!(states(page), ["Paused", "Queued"]);
        assert_eq!(metas(page)[0].job_state(), JobState::Paused);
        page.click_control("Resume job 1");
        assert_eq!(metas(page)[0].job_state(), JobState::Queued);

        menu(page, 2, "Delete job 2");
        assert_eq!(metas(page).len(), 1);
        jobs(page).invoke_command(i32::try_from(gone).expect("small"), 4);
        page.settle();
        assert!(
            page.toasts()
                .iter()
                .any(|toast| toast.message == "This job is no longer in the list.")
        );

        page.click_control("Start Queue");
        Farm::default().until(page, "the last picture", |page| page.downloads().len() == 2);
        page.wait_ms(300);
        page.click_control("Restart job 1");
        assert_eq!(metas(page)[0].job_state(), JobState::Queued);
        assert_eq!(page.downloads().len(), 2);

        jobs(page).invoke_close_window();
        open_jobs(page);
        page.press("Escape");
        assert!(!jobs(page).get_open());
        let pickers = page.picker_requests().len();
        page.press("Ctrl+O");
        assert_eq!(
            page.picker_requests().len(),
            pickers + 1,
            "the keys are back"
        );
    });
}

/// A Load View whose job is still being read when another design
/// is opened changes nothing.
#[test]
fn load_view_is_dropped_when_the_design_changed_during_the_read() {
    Browser::new().page(|page| {
        two_jobs(page);
        jobs(page).invoke_close_window();
        set_yaw(page, -0.4);
        open_jobs(page);
        page.storage().hold(Hold::Everything);
        menu(page, 1, "Load view of job 1");
        jobs(page).invoke_close_window();
        open(page, &center_points(43.0));
        let yaw = page.app().view.yaw;
        page.storage().release_all();
        assert_eq!(page.app().view.yaw.to_bits(), yaw.to_bits());
        assert!(page.toasts().iter().any(|toast| {
            toast.message == "Cannot load the view: the design changed; try again"
        }));
    });
}

/// The stored job and scene of the first job.
fn first_job(page: &Page) -> (StillMeta, String) {
    let meta = metas(page)[0].clone();
    let text = scene_text(page, meta.id);
    (meta, text)
}

fn told(page: &Page, start: &str) -> bool {
    page.toasts()
        .iter()
        .any(|toast| toast.message.starts_with(start))
}

/// One job of the center-point design, listed.
fn one_job(page: &Page) {
    open(page, &center_points(41.0));
    set_yaw(page, 0.2);
    add_job(page, FIRST_EDGE);
    open_jobs(page);
}

/// The view changes behind the closed list, which then opens again.
fn turn_view(page: &Page) {
    jobs(page).invoke_close_window();
    set_yaw(page, -0.4);
    open_jobs(page);
}

fn update_from_view(page: &Page) {
    menu(page, 1, "Update job 1 from view");
    page.workers().finish_solves();
    page.settle();
}

/// Update from View of a design whose solve fails, or of a view
/// that cannot be rendered, leaves the job byte for byte.
#[test]
fn update_from_view_of_an_unrenderable_view_changes_nothing() {
    Browser::new().page(|page| {
        one_job(page);
        let before = first_job(page);
        jobs(page).invoke_close_window();
        type_pavilion_angle(page, "43");
        open_jobs(page);
        menu(page, 1, "Update job 1 from view");
        let (worker, _) = waiting_solve(page);
        page.workers().crash(worker, "boom");
        page.settle();
        assert!(told(page, "Cannot update the job: "), "{:?}", page.toasts());
        assert_eq!(first_job(page), before);
    });
    Browser::new().page(|page| {
        one_job(page);
        let before = first_job(page);
        jobs(page).invoke_close_window();
        let mut blocked = center_points_design(41.0);
        blocked.material.name = Some("Unobtainium".to_owned());
        open(page, &file_text(&blocked));
        open_jobs(page);
        update_from_view(page);
        assert!(told(page, "Cannot update the job: "), "{:?}", page.toasts());
        assert_eq!(first_job(page), before);
    });
}

/// A refused commit, "Keep Job" at "Render this job again?" and
/// a design changed while the job was read all leave the job byte for byte.
#[test]
fn update_from_view_that_is_refused_or_cancelled_changes_nothing() {
    Browser::new().page(|page| {
        one_job(page);
        let before = first_job(page);
        turn_view(page);
        page.storage().fail_next(
            Fault::Commit(STORE_STILL_JOBS.to_owned()),
            "QuotaExceededError",
        );
        update_from_view(page);
        assert!(told(page, "The change could not be saved: "));
        assert_eq!(first_job(page), before);

        page.click_control("Start Queue");
        Farm::default().until(page, "the picture", |page| page.downloads().len() == 1);
        page.wait_ms(300);
        let done = first_job(page);
        turn_view(page);
        update_from_view(page);
        assert_eq!(jobs(page).get_menu_mode(), 4);
        page.click_control("Keep Job");
        assert_eq!(first_job(page), done);
    });
    Browser::new().page(|page| {
        one_job(page);
        let before = first_job(page);
        turn_view(page);
        page.storage().hold(Hold::Everything);
        menu(page, 1, "Update job 1 from view");
        jobs(page).invoke_close_window();
        open(page, &center_points(43.0));
        page.storage().release_all();
        assert!(told(
            page,
            "Cannot update the job: the design changed; try again"
        ));
        assert_eq!(first_job(page), before);
    });
}

/// A menu that outlives its job refuses
/// Duplicate, Copy, Edit... and Load View and stores nothing. The job leaves through the
/// callbacks of the list, which the menu covers.
#[test]
fn a_menu_whose_job_was_removed_refuses_every_action() {
    // What is clicked before the job goes, and after.
    let cases: [(Option<&str>, &str); 6] = [
        (None, "Duplicate job 1"),
        (None, "Copy job 1 to materials"),
        (None, "Edit job 1"),
        (None, "Load view of job 1"),
        (
            Some("Copy job 1 to materials"),
            "Copy to Selected Materials",
        ),
        (Some("Edit job 1"), "Save job 1"),
    ];
    for (before, after) in cases {
        Browser::new().page(|page| {
            one_job(page);
            let id = i32::try_from(metas(page)[0].id).expect("small");
            jobs(page).invoke_command(id, 3);
            page.settle();
            page.click_control("More actions for job 1");
            if let Some(item) = before {
                page.scroll_into_view(item);
                page.click_control(item);
                if item.starts_with("Copy") {
                    jobs(page).invoke_toggle_material(0);
                }
            }
            jobs(page).invoke_clear_finished();
            page.settle();
            assert_eq!(metas(page).len(), 0);
            page.scroll_into_view(after);
            page.click_control(after);
            assert!(
                told(page, "This job is no longer in the list."),
                "{after}: {:?}",
                page.toasts()
            );
            assert!(metas(page).is_empty(), "{after}");
            assert!(
                page.storage().records(STORE_STILL_SCENES).is_empty(),
                "{after}"
            );
            assert_eq!(jobs(page).get_menu_mode(), 0, "{after}");
        });
    }
}

/// Load View of a job whose library material has other data
/// since says so in the banner.
#[test]
fn load_view_names_a_material_that_changed_since() {
    const CHANGED: &str = "Note: The material 'My Garnet' has changed since this job was added.";
    let garnet = |index: f32| encode(&material("My Garnet", index));
    let mut browser = Browser::new();
    let first = garnet(1.76);
    browser.before_next_load(move || put_raw("My Garnet", &first));
    let mut design = center_points_design(41.0);
    design.material.name = Some("My Garnet".to_owned());
    let file = file_text(&design);
    browser.page(|page| {
        open(page, &file);
        add_job(page, FIRST_EDGE);
        open_jobs(page);
        menu(page, 1, "Load view of job 1");
        assert!(page.has("Showing the view of job 1"));
        assert!(!page.has(CHANGED), "an unchanged material has no note");
    });
    let second = garnet(1.9);
    browser.before_next_load(move || put_raw("My Garnet", &second));
    browser.page(|page| {
        // Load View needs an open design: the same file again, now under the changed record.
        open(page, &file);
        open_jobs(page);
        menu(page, 1, "Load view of job 1");
        assert!(page.has(CHANGED), "{:?}", page.labels());
    });
}

/// Load View with another design open shows the job's material,
/// not that design's.
#[test]
fn load_view_over_another_design_keeps_the_jobs_material() {
    let in_material = |material: &str| {
        let mut design = center_points_design(41.0);
        design.material.name = Some(material.to_owned());
        file_text(&design)
    };
    Browser::new().page(|page| {
        open(page, &in_material("Sapphire"));
        add_job(page, FIRST_EDGE);
        open(page, &in_material("Diamond"));
        open_jobs(page);
        menu(page, 1, "Load view of job 1");
        assert!(!page.app().settings.link_material);
        assert_eq!(page.app().settings.material, "Sapphire");
    });
}

/// With the job's map gone, Load View says so and changes neither
/// the view nor the job.
#[test]
fn load_view_without_its_map_changes_nothing() {
    Browser::new().page(|page| {
        open(page, &center_points(41.0));
        let mut map = b"#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y 1 +X 1\n".to_vec();
        map.extend_from_slice(&[128, 128, 128, 129]);
        let sha = sha256_hex(&map);
        page.drop_file("studio.hdr", map);
        set_yaw(page, 0.2);
        add_job(page, FIRST_EDGE);
        set_yaw(page, -0.4);
        remove(STORE_STILL_MAPS, &Key::Text(sha)).expect("removed");
        open_jobs(page);
        let records = metas(page);

        menu(page, 1, "Load view of job 1");
        assert!((page.app().view.yaw + 0.4).abs() < 1e-6);
        assert_eq!(metas(page), records);
        assert!(page.toasts().iter().any(|toast| {
            toast.message == "Cannot load the view: The HDR map of this job is missing."
        }));
    });
}

/// Update from View replaces only the chosen job's scene, Load
/// View puts a job's camera back and changes no record.
#[test]
fn update_from_view_and_load_view_run_in_their_own_direction() {
    Browser::new().page(|page| {
        two_jobs(page);
        let original = metas(page);
        let (a, b) = (original[0].id, original[1].id);
        let original_a = scene_text(page, a);
        jobs(page).invoke_close_window();
        set_yaw(page, -0.4);
        open_jobs(page);

        menu(page, 2, "Update job 2 from view");
        page.workers().finish_solves();
        page.settle();
        assert!((scene(page, b).spec.camera.yaw + 0.4).abs() < 1e-6);
        assert_eq!(metas(page)[1].scene_revision, 1);
        assert_eq!(scene_text(page, a), original_a);
        let records = metas(page);

        menu(page, 1, "Load view of job 1");
        assert!((page.app().view.yaw - 0.2).abs() < 1e-6);
        assert!((page.app().settings.camera_yaw - 0.2).abs() < 1e-6);
        assert_eq!(metas(page), records, "loading changes no job");
    });
}

/// A running job refuses an edit, also one
/// begun while it still waited; a finished one asks before it renders again.
#[test]
fn a_running_job_refuses_an_edit_and_a_finished_one_asks() {
    Browser::new().page(|page| {
        two_jobs(page);
        let first = metas(page)[0].clone();
        let stored = scene_text(page, first.id);

        menu(page, 1, "Edit job 1");
        jobs(page).invoke_start_queue();
        page.settle();
        assert_eq!(states(page)[0], "Running");
        save_size(page, 1, 64, 64);
        assert_eq!(scene_text(page, first.id), stored);
        assert_eq!(metas(page)[0].width, first.width);
        page.click_control("More actions for job 1");
        assert!(!jobs(page).get_menu_row().can_edit);
        page.click_control("Close Menu");

        Farm::default().until(page, "both pictures", |page| page.downloads().len() == 2);
        resize(page, 1, 120, 90);
        assert_eq!(jobs(page).get_menu_mode(), 4, "it asks first");
        assert_eq!(metas(page)[0].width, first.width);
        page.click_control("Render Again");
        let edited = &metas(page)[0];
        assert_eq!((edited.width, edited.height), (120, 90));
        assert_eq!(edited.job_state(), JobState::Queued);
        assert_eq!(page.downloads().len(), 2);
    });
}
