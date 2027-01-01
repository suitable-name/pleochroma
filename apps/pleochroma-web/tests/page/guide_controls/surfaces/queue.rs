//! The Render Jobs window and the header's chip, filled for the render jobs lessons: one
//! waiting job, a paused one, and a finished, a running and a waiting one with the row menu.
//! The export dialog with Add to Queue is `DIALOGS`' picture export.

use pleochroma_web::{StillJobsModel, harness::Page};
use slint::ComponentHandle;

use super::{
    Group, Surface,
    data::{press, shows},
    group, nothing, prepare, surface, unfolded,
};
use crate::still_queue::{FIRST_EDGE, Farm, SECOND_EDGE, add_job, open_jobs};

fn close_jobs(page: &Page) {
    page.ui().global::<StillJobsModel>().invoke_close_window();
}

/// One job waits and the queue is stopped: the chip reads "Jobs: 1 waiting".
fn waiting(page: &Page) {
    prepare(page);
    add_job(page, FIRST_EDGE);
    shows(page, "Jobs: 1 waiting");
}

const CHIP: &[Surface] = &[surface("Header: Jobs chip", nothing, nothing)];

const WAITING: &[Surface] = &[surface("Render Jobs: a waiting job", open_jobs, close_jobs)];

/// The one job was started and the queue paused again.
fn paused(page: &Page) {
    prepare(page);
    add_job(page, FIRST_EDGE);
    open_jobs(page);
    page.click_control("Start Queue");
    page.click_control("Pause Queue");
    shows(page, "Resume job 1");
    close_jobs(page);
}

const PAUSED: &[Surface] = &[surface("Render Jobs: a paused job", open_jobs, close_jobs)];

/// Job 1 is finished, job 2 renders and job 3 waits.
fn running(page: &Page) {
    prepare(page);
    add_job(page, FIRST_EDGE);
    add_job(page, SECOND_EDGE);
    add_job(page, FIRST_EDGE);
    open_jobs(page);
    page.click_control("Start Queue");
    Farm::default().until(page, "the first picture", |page| {
        page.downloads().len() == 1
    });
    page.wait_ms(300);
    shows(page, "Stop After This Job");
    shows(page, "Restart job 1");
    close_jobs(page);
}

const RUNNING: &[Surface] = &[
    surface(
        "Render Jobs: finished, running and waiting",
        open_jobs,
        close_jobs,
    ),
    unfolded(
        "Render Jobs: row menu",
        |page| {
            open_jobs(page);
            press(page, "More actions for job 1");
            shows(page, "Duplicate job 1");
        },
        close_jobs,
    ),
];

pub(super) const GROUPS: &[Group] = &[
    group(waiting, false, CHIP),
    group(waiting, true, WAITING),
    group(paused, true, PAUSED),
    group(running, true, RUNNING),
];
