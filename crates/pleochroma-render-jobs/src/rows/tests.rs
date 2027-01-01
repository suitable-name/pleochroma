//! The browser's row states, written out by hand: a downloaded still offers Restart and never
//! Show, has no compute label, and only a waiting job counts as waiting.

use super::*;

/// A still of the browser app: no compute choice, the result handed to the browser.
fn job(id: i64, state: JobState) -> RowJob<'static> {
    RowJob {
        id,
        label: "Gem",
        summary: "A summary",
        kind: RowKind::Still,
        is_ray: false,
        state,
        frames_done: u32::from(state == JobState::Done),
        frames_total: 1,
        result_name: Some("gem.png".to_string()),
        error_text: None,
        result_access: ResultAccess::Download,
        compute_label: "",
    }
}

fn buttons(row: &RowView) -> Vec<&'static str> {
    [
        (RowFlag::CanRunNext, "run_next"),
        (RowFlag::CanMoveUp, "up"),
        (RowFlag::CanMoveDown, "down"),
        (RowFlag::CanPause, "pause"),
        (RowFlag::CanResume, "resume"),
        (RowFlag::CanRestart, "restart"),
        (RowFlag::CanCancel, "cancel"),
        (RowFlag::CanShow, "show"),
        (RowFlag::CanDelete, "delete"),
    ]
    .into_iter()
    .filter_map(|(flag, word)| row.has(flag).then_some(word))
    .collect()
}

/// a finished download must not offer Show, and its big button is Restart. Fails if the
/// rows treat a download like a file the app can show.
#[test]
fn a_downloaded_still_offers_restart_and_no_show() {
    let row = row_view(&job(1, JobState::Done), 0, 1, None);
    assert_eq!(row.progress_text, "Downloaded: gem.png");
    assert_eq!(row.progress, 1.0);
    assert_eq!(buttons(&row), ["restart", "delete"]);
    assert_eq!(row.primary_action, 4);
    assert_eq!(row.compute_label, "");

    // Control: the same job written to a file the app can show.
    let mut shown = job(1, JobState::Done);
    shown.result_access = ResultAccess::Show { written: true };
    let row = row_view(&shown, 0, 1, None);
    assert_eq!(row.progress_text, "Saved: gem.png");
    assert_eq!(buttons(&row), ["restart", "show", "delete"]);
    assert_eq!(row.primary_action, 3);

    let mut unconfirmed = job(1, JobState::Done);
    unconfirmed.result_access = ResultAccess::DownloadUnconfirmed;
    let row = row_view(&unconfirmed, 0, 1, None);
    assert_eq!(
        row.progress_text,
        "Finished, but the download was not confirmed. Use Restart to render it again."
    );
    assert_eq!(row.primary_action, 4);
}

/// The encoding after the last frame is named in the row, with its percent once above 0.
#[test]
fn the_row_of_an_encoding_job_says_so() {
    let video = RowJob {
        kind: RowKind::TiltVideo,
        frames_done: 181,
        frames_total: 181,
        ..job(1, JobState::Running)
    };
    let label = "Encoding the video...";
    assert_eq!(JobStage::Encoding { fraction: 0.37 }.label(), label);
    for (fraction, stage) in [
        (0.0, label.to_string()),
        (0.004, label.to_string()),
        (0.37, format!("{label} 37%")),
        (1.0, format!("{label} 100%")),
    ] {
        let live = JobProgress {
            frames_done: 181,
            frames_total: 181,
            fraction: 1.0,
            eta_secs: None,
            stage: Some(JobStage::Encoding { fraction }),
            note: None,
        };
        let row = row_view(&video, 0, 1, Some(&live));
        assert_eq!(
            row.progress_text,
            format!("Frame 181 of 181 \u{b7} {stage}"),
            "{fraction}"
        );
    }
}

/// A running row shows the stage in place of the percent, a video after its frame.
#[test]
fn a_running_row_names_the_stage() {
    let live = |done, total, fraction, eta, stage| JobProgress {
        frames_done: done,
        frames_total: total,
        fraction,
        eta_secs: eta,
        stage,
        note: None,
    };
    let shadow = Some(JobStage::StoneShadow { fraction: 0.45 });
    let still = job(1, JobState::Running);
    let video = RowJob {
        kind: RowKind::TiltVideo,
        frames_done: 2,
        frames_total: 10,
        ..job(1, JobState::Running)
    };
    let rows = [
        (
            &still,
            Some(live(0, 1, 0.0, None, shadow)),
            "Computing the stone shadow... 45%",
            0.0,
        ),
        (
            &still,
            Some(live(0, 1, 0.75, Some(40.0), Some(JobStage::Diagnostics))),
            "Tracing Optical Diagnostics \u{b7} about 40 s left",
            0.75,
        ),
        (
            &video,
            Some(live(2, 10, 0.2, Some(720.0), shadow)),
            "Frame 3 of 10 \u{b7} Computing the stone shadow... 45% \u{b7} about 12 min left",
            0.2,
        ),
        (&still, Some(live(0, 1, 0.25, None, None)), "25%", 0.25),
        (&video, Some(live(2, 10, 0.2, None, None)), "Frame 3 of 10", 0.2),
        (&still, None, "Starting", 0.0),
    ];
    for (job, progress, text, bar) in rows {
        let row = row_view(job, 0, 1, progress.as_ref());
        assert_eq!(row.progress_text, text);
        assert_eq!(row.progress, bar);
    }
}

/// queued, running, paused, failed and cancelled rows of a browser still.
#[test]
fn the_other_browser_rows_read_by_hand() {
    let queued = row_view(&job(1, JobState::Queued), 0, 1, None);
    assert_eq!(queued.progress_text, "Waiting");
    assert_eq!(queued.primary_action, 1);
    assert_eq!(buttons(&queued), ["run_next", "pause", "cancel", "delete"]);

    let live = JobProgress {
        frames_done: 0,
        frames_total: 1,
        fraction: 0.25,
        eta_secs: Some(40.0),
        stage: None,
        note: None,
    };
    let running = row_view(&job(1, JobState::Running), 0, 1, Some(&live));
    assert_eq!(running.progress_text, "25% \u{b7} about 40 s left");
    assert_eq!(running.progress, 0.25);
    assert_eq!(buttons(&running), ["pause", "cancel"]);

    let paused = row_view(&job(1, JobState::Paused), 0, 1, None);
    assert_eq!(
        paused.progress_text,
        "Paused \u{b7} starts again from the beginning"
    );
    assert_eq!(paused.primary_action, 2);

    let mut failed = job(1, JobState::Failed);
    failed.error_text = Some("The render worker stopped.");
    let failed = row_view(&failed, 0, 1, None);
    assert_eq!(failed.error_text, "The render worker stopped.");
    assert_eq!(failed.primary_action, 2);

    let cancelled = row_view(&job(1, JobState::Cancelled), 0, 1, None);
    assert_eq!(cancelled.progress_text, "Cancelled");
    assert_eq!(cancelled.primary_action, 4);
    assert_eq!(buttons(&cancelled), ["restart", "delete"]);
}

/// one waiting job gives one waiting badge; an empty list has no badge; finished jobs
/// are never counted as waiting. Fails if a finished row counts.
/// The header chip has four reasons to show, and ended jobs are none of them.
#[test]
fn the_chip_shows_for_a_paused_job_and_a_started_queue() {
    let visible = |states: &[JobState], queue_running: bool| {
        let jobs: Vec<_> = (1..)
            .zip(states)
            .map(|(id, &state)| job(id, state))
            .collect();
        queue_view(&jobs, queue_running, None).chip_visible
    };
    assert!(!visible(&[], false));
    assert!(visible(&[], true), "a started queue");
    let ended = [JobState::Done, JobState::Cancelled, JobState::Failed];
    assert!(!visible(&ended, false));
    assert!(visible(&[JobState::Queued], false));
    assert!(visible(&[JobState::Paused], false));
    assert!(visible(&[JobState::Running], false));
}

#[test]
fn the_badge_counts_only_waiting_jobs() {
    let empty = queue_view(&[], false, None);
    assert!(!empty.chip_visible);
    assert!(!empty.has_jobs());
    assert_eq!(empty.queue_status, "");

    let one = [
        job(1, JobState::Done),
        job(2, JobState::Queued),
        job(3, JobState::Cancelled),
    ];
    let view = queue_view(&one, false, None);
    assert!(view.chip_visible);
    assert_eq!(view.chip_text, "Jobs: 1 waiting");
    assert_eq!(view.queue_status, "1 waiting \u{b7} 1 done");

    let finished = queue_view(&one[..1], false, None);
    assert!(!finished.chip_visible);
    assert!(!finished.can_start_queue);

    // Control: a paused job keeps the badge.
    let paused = queue_view(&[job(1, JobState::Paused)], false, None);
    assert_eq!(paused.chip_text, "Jobs: 1 paused");
}

#[test]
fn a_job_held_elsewhere_says_who_holds_it() {
    let jobs = [
        job(1, JobState::Running),
        job(2, JobState::Running),
        job(3, JobState::Queued),
    ];
    let mut view = queue_view(&jobs, false, None);
    mark_held_elsewhere(&mut view.rows, &[3], Some(1), "Elsewhere");
    let texts: Vec<&str> = view
        .rows
        .iter()
        .map(|row| row.progress_text.as_str())
        .collect();
    assert_eq!(texts, ["Starting", "Elsewhere", "Elsewhere"]);
}
