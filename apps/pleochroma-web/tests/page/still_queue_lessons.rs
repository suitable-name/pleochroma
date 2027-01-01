//! The two render jobs lessons played through the real controls on the browser's queue.
//! They fail when the lessons are not offered.

use pleochroma_web::{
    GuideModel, RenderModel,
    harness::{
        Browser, Page,
        database::{Fault, Hold},
    },
};
use pleochroma_web_core::still_queue::record::STORE_STILL_JOBS;
use slint::ComponentHandle;

use crate::{
    designs::{center_points, open},
    still_queue::{FIRST_EDGE, Farm, add_job, jobs, metas, open_jobs, states},
};

/// The queue's tab lock.
const LOCK: &str = "pleochroma-still-queue";

fn start(page: &Page, lesson: &str) {
    page.ui()
        .global::<GuideModel>()
        .invoke_start_guide(lesson.into());
    page.settle();
    page.wait_ms(500);
    page.workers().finish_solves();
    assert!(page.ui().global::<GuideModel>().get_open(), "{lesson}");
}

/// Past the panel's "Done" moment, the open step is `title`.
fn reaches(page: &Page, title: &str) {
    page.wait_ms(1_500);
    assert_eq!(page.ui().global::<GuideModel>().get_current().title, title);
}

/// Past the time an advance would take, the open step is still `title` and not met.
fn stays(page: &Page, title: &str) {
    reaches(page, title);
    assert!(
        !page.ui().global::<GuideModel>().get_step_done(),
        "{title} is done"
    );
}

/// File > Export PNG... with a small picture chosen.
fn open_export(page: &Page) {
    page.click("File");
    page.click("Export PNG...");
    let render = page.ui().global::<RenderModel>();
    assert!(render.get_export_open());
    render.set_export_long_edge(200);
    render.set_export_spp(16);
    render.set_export_denoise(false);
    render.invoke_export_edited();
    page.settle();
}

fn add_to_queue(page: &Page) {
    page.click_control("Add to Queue");
    page.workers().finish_solves();
    page.settle();
}

fn refuse_next_commit(page: &Page) {
    page.storage().fail_next(
        Fault::Commit(STORE_STILL_JOBS.to_owned()),
        "QuotaExceededError",
    );
}

fn finish(page: &Page) {
    page.click("Finish");
    assert!(!page.ui().global::<GuideModel>().get_open(), "completed");
}

/// Plays the second lesson up to its "Start the queue" step.
fn to_the_start_step(page: &Page) {
    start(page, "output-render-jobs-queue");
    reaches(page, "Queue a picture");
    open_export(page);
    add_to_queue(page);
    reaches(page, "Open the Render Jobs window");
    page.click_control("Jobs: 1 waiting");
    reaches(page, "Start the queue");
}

/// Starts `lesson` again while a design is open, answering the unsaved-changes question, and
/// goes on to the step `title`, `skipped` steps further.
fn restart_at(page: &Page, lesson: &str, skipped: usize, title: &str) {
    let guide = page.ui().global::<GuideModel>();
    guide.invoke_start_guide(lesson.into());
    page.settle();
    if page.has("Discard") {
        page.click("Discard");
    }
    page.wait_ms(500);
    page.workers().finish_solves();
    for _ in 0..skipped {
        page.ui().global::<GuideModel>().invoke_next();
        page.settle();
    }
    reaches(page, title);
}

/// The first lesson from start to end. Fails when
/// the export dialog raises no event, when a refused enqueue or a closed dialog advances the
/// step, or when the panel cannot be used over the Jobs window.
#[test]
fn the_render_jobs_lesson_is_completed_through_the_real_controls() {
    Browser::new().page(|page| {
        start(page, "output-render-jobs");
        reaches(page, "Render now or render later");
        page.click("Next");

        reaches(page, "Open the export dialog");
        page.click("File");
        page.press("Escape");
        stays(page, "Open the export dialog");
        open_export(page);

        reaches(page, "Add it to the queue");
        page.click_control("Close");
        stays(page, "Add it to the queue");
        // Opening the dialog again is the step before, not this one.
        open_export(page);
        stays(page, "Add it to the queue");
        refuse_next_commit(page);
        add_to_queue(page);
        stays(page, "Add it to the queue");
        assert_eq!(metas(page).len(), 0);
        assert!(!jobs(page).get_chip_visible());
        add_to_queue(page);

        reaches(page, "Open the Render Jobs window");
        assert_eq!(metas(page).len(), 1);
        page.click("File");
        page.press("Escape");
        stays(page, "Open the Render Jobs window");
        page.click_control("Jobs: 1 waiting");

        reaches(page, "Read the queue");
        assert!(jobs(page).get_open());
        assert_eq!(states(page), ["Queued"]);
        finish(page);
    });
}

/// The second lesson
/// from start to end with a job that really renders. Fails when a refused or held-elsewhere
/// start, a Pause Queue with nothing rendering, a refused Resume or a command on another job
/// advances a step.
#[test]
fn the_queue_lesson_is_completed_only_by_accepted_transitions() {
    Browser::new().page(|page| {
        to_the_start_step(page);

        page.hold_lock_elsewhere(LOCK);
        page.click_control("Start Queue");
        stays(page, "Start the queue");
        page.release_lock_elsewhere(LOCK);
        refuse_next_commit(page);
        page.click_control("Start Queue");
        stays(page, "Start the queue");
        assert_eq!(states(page), ["Queued"]);
        page.click_control("Start Queue");

        reaches(page, "Pause the queue");
        assert_eq!(states(page), ["Running"]);
        // The picture finishes first: Pause Queue then pauses nothing.
        Farm::default().until(page, "the picture", |page| page.downloads().len() == 1);
        jobs(page).invoke_pause_queue();
        page.settle();
        stays(page, "Pause the queue");
        // The step's own way back.
        page.click_control("Restart job 1");
        page.click_control("Start Queue");
        stays(page, "Pause the queue");
        page.click_control("Pause Queue");

        reaches(page, "Resume the job");
        assert_eq!(states(page), ["Paused"]);
        refuse_next_commit(page);
        page.click_control("Resume job 1");
        stays(page, "Resume the job");
        assert_eq!(states(page), ["Paused"]);
        page.click_control("More actions for job 1");
        page.scroll_into_view("Duplicate job 1");
        page.click_control("Duplicate job 1");
        page.click_control("Pause job 2");
        stays(page, "Resume the job");
        assert_eq!(states(page), ["Paused", "Paused"]);
        // The other job goes back in line first: the lesson's job is still paused.
        page.click_control("Resume job 2");
        stays(page, "Resume the job");
        assert_eq!(states(page), ["Paused", "Queued"]);
        page.click_control("Resume job 1");

        reaches(page, "What pausing keeps");
        assert_eq!(states(page), ["Queued", "Queued"]);
        finish(page);
    });
}

/// After a reload the lesson no longer knows which job it paused: the only paused job counts,
/// and with two paused neither does until one is left.
///
/// Fails when any accepted Resume counts, or when none does after a reload.
#[test]
fn a_reload_at_the_resume_step_asks_for_an_unambiguous_job() {
    for second_paused in [false, true] {
        let mut browser = Browser::new();
        browser.page(|page| {
            to_the_start_step(page);
            page.click_control("Start Queue");
            reaches(page, "Pause the queue");
            page.click_control("Pause Queue");
            reaches(page, "Resume the job");
        });
        browser.page(|page| {
            page.wait_ms(500);
            page.workers().finish_solves();
            stays(page, "Resume the job");
            open_jobs(page);
            assert_eq!(states(page), ["Paused"]);
            if second_paused {
                page.click_control("More actions for job 1");
                page.scroll_into_view("Duplicate job 1");
                page.click_control("Duplicate job 1");
                page.click_control("Pause job 2");
                page.click_control("Resume job 2");
                stays(page, "Resume the job");
                assert_eq!(states(page), ["Paused", "Queued"]);
            }
            page.click_control("Resume job 1");
            reaches(page, "What pausing keeps");
        });
    }
}

/// In both lessons, an Add to Queue that is stored after its lesson was closed and started
/// again counts for nothing; the next one does.
///
/// Fails when the stored job credits whatever step is open by then.
#[test]
fn a_late_add_earns_nothing_in_the_restarted_lesson() {
    for (lesson, skipped, title) in [
        ("output-render-jobs", 2, "Add it to the queue"),
        ("output-render-jobs-queue", 0, "Queue a picture"),
    ] {
        Browser::new().page(|page| {
            start(page, lesson);
            if skipped > 0 {
                reaches(page, "Render now or render later");
                page.click("Next");
                reaches(page, "Open the export dialog");
                open_export(page);
                reaches(page, title);
            } else {
                reaches(page, title);
                open_export(page);
            }
            page.storage()
                .hold(Hold::Commits(STORE_STILL_JOBS.to_owned()));
            add_to_queue(page);
            assert_eq!(metas(page).len(), 0);
            page.ui().global::<RenderModel>().invoke_export_close();
            page.ui().global::<GuideModel>().invoke_close();
            page.settle();
            restart_at(page, lesson, skipped, title);

            page.storage().release_all();
            assert_eq!(metas(page).len(), 1);
            stays(page, title);

            open_export(page);
            add_to_queue(page);
            reaches(page, "Open the Render Jobs window");
            assert_eq!(metas(page).len(), 2);
        });
    }
}

/// A Start Queue that is stored after its lesson was closed and started again counts for
/// neither.
///
/// Fails when the started job credits the same step of the new run.
#[test]
fn a_late_start_earns_nothing_in_the_restarted_lesson() {
    Browser::new().page(|page| {
        to_the_start_step(page);
        page.storage()
            .hold(Hold::Commits(STORE_STILL_JOBS.to_owned()));
        page.click_control("Start Queue");
        page.ui().global::<GuideModel>().invoke_close();
        page.settle();
        restart_at(page, "output-render-jobs-queue", 2, "Start the queue");

        page.storage().release_all();
        assert_eq!(states(page), ["Running"]);
        stays(page, "Start the queue");
    });
}

/// The job the queue goes on with by itself is nobody's Start Queue.
///
/// Fails when every committed run reports a start.
#[test]
fn the_next_job_of_a_running_queue_earns_no_start() {
    Browser::new().page(|page| {
        open(page, &center_points(41.0));
        add_job(page, FIRST_EDGE);
        add_job(page, FIRST_EDGE);
        open_jobs(page);
        page.click_control("Start Queue");
        jobs(page).invoke_close_window();
        restart_at(page, "output-render-jobs-queue", 2, "Start the queue");

        Farm::default().until(page, "the first picture", |page| {
            states(page) == ["Done", "Running"]
        });
        stays(page, "Start the queue");
    });
}

/// A reload while the lesson's job renders. Fails when the lesson
/// is not restored at its step or the step can no longer be completed.
#[test]
fn a_reload_in_the_middle_keeps_the_queue_lesson_usable() {
    let mut browser = Browser::new();
    browser.page(|page| {
        to_the_start_step(page);
        page.click_control("Start Queue");
        reaches(page, "Pause the queue");
    });
    browser.page(|page| {
        page.wait_ms(500);
        page.workers().finish_solves();
        assert!(page.ui().global::<GuideModel>().get_open());
        stays(page, "Pause the queue");
        page.click_control("Jobs: 1 paused");
        assert_eq!(states(page), ["Paused"]);
        page.click_control("Resume job 1");
        page.click_control("Start Queue");
        stays(page, "Pause the queue");
        page.click_control("Pause Queue");
        reaches(page, "Resume the job");
        page.click_control("Resume job 1");
        reaches(page, "What pausing keeps");
        finish(page);
    });
}
