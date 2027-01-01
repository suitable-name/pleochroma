//! Window checks of the dialogs that live inside a page: Cancel render on Jobs, Rename and
//! Remove access on Devices. They wire the real page to a `FakeBackend` and assert properties,
//! texts and the calls the backend received, never pixels. They run in the `gui_screens`
//! harness (`cargo test -p pleochroma-worker --test gui_screens -- pages_`).

mod wizard_finish;

use super::{
    click,
    gui_parts::{Check, expect, labelled, until, window},
};
use pleochroma_net::{
    admin::status::{DeviceStatus, JobId, JobState, JobStatus},
    messages::PeerRole,
};
use pleochroma_worker::{
    control::backend::{CoordinatorState, CoordinatorStatus},
    gui::{
        app::{ActiveBackend, AppWindow, DevicesState, JobsState, ShellState},
        pages::{self, devices, jobs},
        util::timer,
    },
    test_support::gui::FakeBackend,
};
use slint::{ComponentHandle, SharedString};
use std::{sync::Arc, time::Duration};
use uiprobe::prelude::*;

/// Every check, in the order it runs.
pub const CHECKS: [Check; 11] = [
    (
        "pages_wizard_monitor_choice_finishes_into_add_a_coordinator",
        wizard_finish::monitor_opens_the_add_dialog,
    ),
    (
        "pages_wizard_coordinator_here_finishes_into_the_pairing_dialog",
        wizard_finish::here_opens_the_pairing_dialog,
    ),
    (
        "pages_wizard_this_computer_only_finishes_into_nothing",
        wizard_finish::this_computer_only_opens_nothing,
    ),
    (
        "pages_wizard_a_failed_write_keeps_the_wizard_open",
        wizard_finish::a_failed_write_opens_nothing,
    ),
    (
        "pages_jobs_confirm_cancels_exactly_that_job",
        confirm_cancels_that_job,
    ),
    (
        "pages_jobs_keep_rendering_cancels_nothing",
        keep_rendering_cancels_nothing,
    ),
    (
        "pages_jobs_question_closes_when_the_job_finishes",
        question_closes_when_the_job_finishes,
    ),
    (
        "pages_jobs_a_waiting_job_is_cancelled_without_a_question",
        waiting_job_needs_no_question,
    ),
    (
        "pages_jobs_switching_coordinator_closes_the_question_and_drops_answers",
        jobs_switch_closes_and_drops,
    ),
    (
        "pages_devices_dialog_closes_when_its_device_leaves",
        devices_dialog_closes_when_device_leaves,
    ),
    (
        "pages_devices_switching_coordinator_closes_dialogs_and_drops_answers",
        devices_switch_closes_and_drops,
    ),
];

/// A job with the id `[n; 16]`.
fn job(n: u8, state: JobState) -> JobStatus {
    JobStatus {
        id: JobId([n; 16]),
        owner: "Anna".to_owned(),
        owner_fingerprint: String::new(),
        state,
        progress: 0.4,
        samples_done: 4,
        samples_total: 10,
        width: 64,
        height: 64,
        label: format!("Render {n}"),
        design_name: String::new(),
        route: String::new(),
        created: 1,
        finished: None,
        result_len: None,
        note: String::new(),
    }
}

/// The hex fingerprint of device `n`.
fn fingerprint(n: u8) -> String {
    format!("{n:02x}").repeat(32)
}

/// A device listed on the Devices page.
fn device(n: u8) -> DeviceStatus {
    DeviceStatus::new(format!("Phone {n}"), fingerprint(n), PeerRole::Viewer)
}

/// A running fake coordinator with these jobs and devices.
fn coordinator(jobs: Vec<JobStatus>, devices: Vec<DeviceStatus>) -> Arc<FakeBackend> {
    let backend = Arc::new(FakeBackend::new(CoordinatorState::Running));
    set_lists(&backend, jobs, devices);
    backend
}

/// Replaces the jobs and devices `backend` reports.
fn set_lists(backend: &FakeBackend, jobs: Vec<JobStatus>, devices: Vec<DeviceStatus>) {
    let mut status = CoordinatorStatus::minimal("Test", "0", 45, CoordinatorState::Running);
    status.jobs = jobs;
    status.devices = devices;
    backend.set_status(status);
}

/// The Jobs page of a fresh window, wired to `backend` and showing it.
fn jobs_page(backend: &Arc<FakeBackend>) -> Result<(AppWindow, ActiveBackend), Finding> {
    let window = window(3)?;
    let active = ActiveBackend::new(backend.clone());
    jobs::wire(&window, &active);
    pump(100);
    Ok((window, active))
}

/// Makes the Jobs page read the backend now.
fn refresh_jobs(window: &AppWindow) {
    window.global::<JobsState>().invoke_filter_changed(0);
    pump(100);
}

fn hex(n: u8) -> SharedString {
    SharedString::from(JobId([n; 16]).to_hex())
}

/// Confirming the question cancels exactly the job it was asked about.
fn confirm_cancels_that_job() -> Result<(), Finding> {
    let backend = coordinator(
        vec![job(1, JobState::Running), job(2, JobState::Running)],
        vec![],
    );
    let (window, _active) = jobs_page(&backend)?;
    let state = window.global::<JobsState>();
    state.invoke_cancel(hex(1));
    expect(
        state.get_cancel_id() == hex(1),
        "Cancel on a running job did not ask first",
    )?;
    expect(
        backend.calls().is_empty(),
        "the job was cancelled before the owner confirmed",
    )?;
    state.invoke_cancel_confirmed(hex(1));
    until("the cancel reaches the coordinator", || {
        !backend.calls().is_empty()
    })?;
    expect(
        backend.calls() == [format!("cancel_job:{}", JobId([1; 16]))],
        "the confirmation cancelled another job or more than one",
    )?;
    expect(
        state.get_cancel_id().is_empty(),
        "the question stayed open after the confirmation",
    )
}

/// "Keep rendering" closes the question and cancels nothing.
fn keep_rendering_cancels_nothing() -> Result<(), Finding> {
    let backend = coordinator(vec![job(1, JobState::Running)], vec![]);
    let (window, _active) = jobs_page(&backend)?;
    let state = window.global::<JobsState>();
    state.invoke_cancel(hex(1));
    pump(300);
    let found = labelled(&window, "Keep rendering");
    let Some(button) = found.first() else {
        return Err(Finding::simple(
            "pages",
            "the question has no Keep rendering button".to_owned(),
        ));
    };
    let at = button.absolute_position();
    let size = button.size();
    click(&window, at.x + size.width / 2.0, at.y + size.height / 2.0);
    pump(300);
    expect(
        state.get_cancel_id().is_empty(),
        "Keep rendering left the question open",
    )?;
    expect(
        backend.calls().is_empty(),
        "Keep rendering cancelled the job",
    )
}

/// A question about a job that finished meanwhile closes by itself, and a late confirmation
/// cancels nothing.
fn question_closes_when_the_job_finishes() -> Result<(), Finding> {
    let backend = coordinator(vec![job(1, JobState::Running)], vec![]);
    let (window, _active) = jobs_page(&backend)?;
    let state = window.global::<JobsState>();
    state.invoke_cancel(hex(1));
    expect(state.get_cancel_id() == hex(1), "the question did not open")?;
    set_lists(&backend, vec![job(1, JobState::Done)], vec![]);
    refresh_jobs(&window);
    expect(
        state.get_cancel_id().is_empty(),
        "the question stayed open for a job that finished",
    )?;
    state.invoke_cancel_confirmed(hex(1));
    pump(300);
    expect(
        backend.calls().is_empty(),
        "a late confirmation cancelled a finished job",
    )
}

/// A waiting job holds no rendered work: Cancel acts at once, with no question.
fn waiting_job_needs_no_question() -> Result<(), Finding> {
    let backend = coordinator(
        vec![job(1, JobState::Running), job(3, JobState::Queued)],
        vec![],
    );
    let (window, _active) = jobs_page(&backend)?;
    let state = window.global::<JobsState>();
    state.invoke_cancel(hex(3));
    expect(
        state.get_cancel_id().is_empty(),
        "a waiting job asked before it was cancelled",
    )?;
    until("the cancel reaches the coordinator", || {
        !backend.calls().is_empty()
    })?;
    expect(
        backend.calls() == [format!("cancel_job:{}", JobId([3; 16]))],
        "another job was cancelled",
    )
}

/// Another coordinator closes the question and clears the shown error, and
/// an answer that arrives from the old coordinator is dropped.
fn jobs_switch_closes_and_drops() -> Result<(), Finding> {
    let old = coordinator(
        vec![job(1, JobState::Running), job(3, JobState::Queued)],
        vec![],
    );
    let other = coordinator(vec![job(1, JobState::Running)], vec![]);
    let (window, active) = jobs_page(&old)?;
    let state = window.global::<JobsState>();
    let shell = window.global::<ShellState>();

    state.invoke_cancel(hex(1));
    expect(state.get_cancel_id() == hex(1), "the question did not open")?;
    state.set_error(SharedString::from("An old problem."));
    active.set(other.clone());
    shell.set_coordinator_epoch(shell.get_coordinator_epoch() + 1);
    refresh_jobs(&window);
    expect(
        state.get_cancel_id().is_empty(),
        "the question stayed open after the coordinator changed",
    )?;
    expect(
        state.get_error().is_empty(),
        "the old coordinator's error stayed on the page",
    )?;

    // An action started on the old coordinator whose answer arrives after the switch. The
    // answer comes through the event loop, which does not run before `set` below.
    active.set(old.clone());
    refresh_jobs(&window);
    old.refuse_with(Some("The old coordinator refused."));
    state.invoke_cancel(hex(3));
    active.set(other);
    until("the cancel reaches the old coordinator", || {
        !old.calls().is_empty()
    })?;
    pump(300);
    expect(
        state.get_error().is_empty(),
        "an answer of the old coordinator was shown on the new one",
    )
}

/// The Devices page of a fresh window, wired to `backend`, the feed running: the page has no
/// timer of its own, every refresh after the first comes from the one status feed.
fn devices_page(backend: &Arc<FakeBackend>) -> Result<(AppWindow, ActiveBackend), Finding> {
    let window = window(1)?;
    let active = ActiveBackend::new(backend.clone());
    devices::wire(&window, &active);
    pages::wire_page_source(&window);
    timer::start_feed(Duration::from_millis(200), &active);
    pump(100);
    Ok((window, active))
}

/// A Rename or Remove access dialog is about one device; when that device leaves the
/// list the dialog closes, and while it stays listed the dialog stays open as rows move.
fn devices_dialog_closes_when_device_leaves() -> Result<(), Finding> {
    let backend = coordinator(vec![], vec![device(1), device(2)]);
    let (window, _active) = devices_page(&backend)?;
    let state = window.global::<DevicesState>();
    state.set_remove_fp(SharedString::from(fingerprint(2)));
    state.set_rename_fp(SharedString::from(fingerprint(2)));
    // The first device leaves: the rows move up, the dialogs of device 2 stay.
    set_lists(&backend, vec![], vec![device(2)]);
    pump(1500);
    expect(
        state.get_remove_fp() == fingerprint(2).as_str()
            && state.get_rename_fp() == fingerprint(2).as_str(),
        "a dialog closed or moved to another device when the rows moved",
    )?;
    set_lists(&backend, vec![], vec![device(1)]);
    until("the dialogs of the departed device close", || {
        state.get_remove_fp().is_empty() && state.get_rename_fp().is_empty()
    })?;
    expect(
        state.get_remove_fp().is_empty() && state.get_rename_fp().is_empty(),
        "a dialog about a departed device stayed open",
    )
}

/// Another coordinator closes the dialogs and clears the error even when it
/// lists the same device, and an answer from the old coordinator is dropped.
fn devices_switch_closes_and_drops() -> Result<(), Finding> {
    let old = coordinator(vec![], vec![device(1), device(2)]);
    let other = coordinator(vec![], vec![device(1), device(2)]);
    let (window, active) = devices_page(&old)?;
    let state = window.global::<DevicesState>();
    state.set_remove_fp(SharedString::from(fingerprint(2)));
    state.set_error(SharedString::from("An old problem."));
    active.set(other.clone());
    until(
        "the dialog and the error of the old coordinator are cleared",
        || state.get_remove_fp().is_empty() && state.get_error().is_empty(),
    )?;
    expect(
        state.get_remove_fp().is_empty(),
        "a dialog of the old coordinator stayed open",
    )?;

    // An answer of the old coordinator that arrives after the switch is dropped.
    active.set(old.clone());
    pump(1500);
    old.refuse_with(Some("The old coordinator refused."));
    state.invoke_remove(SharedString::from(fingerprint(1)));
    active.set(other);
    until("the removal reaches the old coordinator", || {
        !old.calls().is_empty()
    })?;
    pump(300);
    expect(
        old.calls() == [format!("revoke:{}", fingerprint(1))],
        "another device was removed",
    )?;
    expect(
        state.get_error().is_empty(),
        "an answer of the old coordinator was shown on the new one",
    )
}
