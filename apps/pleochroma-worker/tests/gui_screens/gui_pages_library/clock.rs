//! The Devices, Jobs and Overview pages measure their relative times from the coordinator's
//! own clock (`status.now`), not from this computer's. The status here carries a time years
//! before this computer's clock: a page that falls back to this computer's clock reads days.

use crate::gui_parts::{expect, window};
use pleochroma_net::{
    admin::status::{DeviceStatus, JobId, JobState, JobStatus},
    messages::PeerRole,
};
use pleochroma_worker::{
    control::backend::{CoordinatorState, CoordinatorStatus},
    gui::{
        app::{ActiveBackend, DevicesState, JobsState, OverviewState},
        pages::{devices, jobs, overview},
    },
    test_support::gui::FakeBackend,
};
use slint::{ComponentHandle, Model};
use std::sync::Arc;
use uiprobe::prelude::*;

/// The coordinator's clock, far from this computer's.
const THEIR_NOW: u64 = 5_000_000;

/// A running fake coordinator on the far clock, its status edited by `edit`.
fn coordinator(edit: impl FnOnce(&mut CoordinatorStatus)) -> ActiveBackend {
    let backend = Arc::new(FakeBackend::new(CoordinatorState::Running));
    let mut status = CoordinatorStatus::minimal("Test", "0", 45, CoordinatorState::Running);
    status.now = THEIR_NOW;
    edit(&mut status);
    backend.set_status(status);
    ActiveBackend::new(backend)
}

/// A device that is online since 12 minutes, and one last seen 3 hours ago.
pub(super) fn devices_use_the_coordinators_clock() -> Result<(), Finding> {
    let active = coordinator(|status| {
        let mut here = DeviceStatus::new("Phone 1".to_owned(), "01".repeat(32), PeerRole::Viewer);
        here.online = true;
        here.connected_since = Some(THEIR_NOW - 12 * 60);
        let mut away = DeviceStatus::new("Phone 2".to_owned(), "02".repeat(32), PeerRole::Viewer);
        away.last_seen = Some(THEIR_NOW - 3 * 3600);
        status.devices = vec![here, away];
    });
    let window = window(1)?;
    devices::wire(&window, &active);
    let rows = window.global::<DevicesState>().get_devices();
    let since: Vec<String> = (0..rows.row_count())
        .filter_map(|i| rows.row_data(i))
        .map(|row| row.since.to_string())
        .collect();
    expect(
        since == ["Connected for 12 min", "Last seen 3 h ago"],
        &format!("the Devices rows read {since:?} on the coordinator's clock"),
    )
}

/// A job created two minutes ago and one that finished 3 hours ago.
pub(super) fn jobs_use_the_coordinators_clock() -> Result<(), Finding> {
    let job = |n: u8, state: JobState, created: u64, finished: Option<u64>| JobStatus {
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
        created,
        finished,
        result_len: None,
        note: String::new(),
    };
    let active = coordinator(|status| {
        status.jobs = vec![
            job(1, JobState::Running, THEIR_NOW - 125, None),
            job(
                2,
                JobState::Done,
                THEIR_NOW - 4 * 3600,
                Some(THEIR_NOW - 3 * 3600),
            ),
        ];
    });
    let window = window(3)?;
    jobs::wire(&window, &active);
    let rows = window.global::<JobsState>().get_jobs();
    let texts: Vec<(String, String)> = (0..rows.row_count())
        .filter_map(|i| rows.row_data(i))
        .map(|row| (row.created.to_string(), row.finished.to_string()))
        .collect();
    expect(
        texts
            == [
                ("2 min ago".to_owned(), String::new()),
                ("4 h ago".to_owned(), "Finished 3 h ago".to_owned()),
            ],
        &format!("the Jobs rows read {texts:?} on the coordinator's clock"),
    )
}

/// A coordinator that started 3 hours ago on its own clock.
pub(super) fn overview_uses_the_coordinators_clock() -> Result<(), Finding> {
    let active = coordinator(|status| status.started = Some(THEIR_NOW - 3 * 3600));
    let window = window(0)?;
    overview::wire(&window, &active);
    let uptime = window.global::<OverviewState>().get_uptime();
    expect(
        uptime.as_str() == "3 h",
        &format!("the Overview uptime reads {uptime:?} on the coordinator's clock"),
    )
}
