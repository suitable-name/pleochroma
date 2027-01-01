//! Tests of the Jobs chip and the queue line: when the chip shows, what it says, and how a
//! running job held by another window reads.
//!
//! Beside `ui_tests.rs`, so that the parent file stays within 800 lines.

use super::{
    super::rows::{FactsMap, queue_view},
    progress, still,
};
use pleochroma_render_jobs::rows::{LiveProgress, RowView, mark_held_elsewhere};
use pleochroma_vault::db::sqlite::RenderJobState;

/// The controller's sentence for a job another window renders.
const ELSEWHERE: &str = "Another Pleochroma window is rendering this job";

#[test]
fn the_chip_is_hidden_with_no_jobs_and_when_only_finished_jobs_remain() {
    let empty = queue_view(&[], false, None, &FactsMap::new());
    assert_eq!(empty.rows, Vec::<RowView>::new());
    assert!(!empty.chip_visible);
    assert!(!empty.can_start_queue);
    assert_eq!(empty.queue_status, "");
    assert_eq!(empty.chip_progress, -1.0);

    let finished = queue_view(
        &[
            still(1, RenderJobState::Done),
            still(2, RenderJobState::Cancelled),
        ],
        false,
        None,
        &FactsMap::new(),
    );
    assert!(!finished.chip_visible);
    assert!(!finished.can_start_queue);
    assert_eq!(finished.queue_status, "1 done");

    // A started queue shows the chip even when the last job just finished.
    let started = queue_view(
        &[still(1, RenderJobState::Done)],
        true,
        None,
        &FactsMap::new(),
    );
    assert!(started.chip_visible);
    assert!(started.queue_running);
    assert_eq!(started.chip_text, "Jobs");
}

#[test]
fn a_paused_job_keeps_the_chip_on_screen() {
    let view = queue_view(
        &[still(1, RenderJobState::Paused)],
        false,
        None,
        &FactsMap::new(),
    );
    assert!(view.chip_visible);
    assert!(!view.can_start_queue);
    assert_eq!(view.chip_text, "Jobs: 1 paused");
}

#[test]
fn waiting_jobs_show_the_chip_and_the_queue_line() {
    let metas = [
        still(1, RenderJobState::Done),
        still(2, RenderJobState::Queued),
        still(3, RenderJobState::Queued),
    ];
    let view = queue_view(&metas, false, None, &FactsMap::new());
    assert!(view.chip_visible);
    assert!(view.can_start_queue);
    assert_eq!(view.chip_text, "Jobs: 2 waiting");
    assert_eq!(view.chip_progress, -1.0);
    assert_eq!(view.queue_status, "2 waiting \u{b7} 1 done");
    assert_eq!(view.rows.len(), 3);
}

#[test]
fn a_running_job_gives_the_chip_its_place_and_percent() {
    let metas = [
        still(1, RenderJobState::Done),
        still(2, RenderJobState::Running),
        still(3, RenderJobState::Queued),
        still(4, RenderJobState::Queued),
        still(5, RenderJobState::Paused),
    ];
    let live = LiveProgress {
        job_id: 2,
        progress: progress(0, 1, 0.42, Some(60.0)),
    };
    let view = queue_view(&metas, true, Some(&live), &FactsMap::new());
    assert!(view.chip_visible);
    assert_eq!(view.chip_text, "Rendering 2 of 4 \u{b7} 42%");
    assert_eq!(view.chip_progress, 0.42);
    assert_eq!(
        view.queue_status,
        "1 running \u{b7} 2 waiting \u{b7} 1 paused \u{b7} 1 done"
    );
    assert_eq!(view.rows[1].progress_text, "42% \u{b7} about 1 min left");

    // Progress of another job is ignored, and a running job without progress shows 0%.
    let other = LiveProgress {
        job_id: 9,
        progress: progress(0, 1, 0.9, None),
    };
    let view = queue_view(&metas, true, Some(&other), &FactsMap::new());
    assert_eq!(view.chip_text, "Rendering 2 of 4 \u{b7} 0%");
    assert_eq!(view.chip_progress, 0.0);
    assert_eq!(view.rows[1].progress_text, "Starting");
}

/// A job the database says is Running but this window does not render
/// says another window holds it, not the generic "Starting"; this window's own run keeps
/// "Starting" until its first progress.
#[test]
fn a_running_job_held_by_another_window_says_so_instead_of_starting() {
    let metas = [
        still(1, RenderJobState::Running),
        still(2, RenderJobState::Running),
    ];
    let mut view = queue_view(&metas, false, None, &FactsMap::new());
    mark_held_elsewhere(&mut view.rows, &[], Some(1), ELSEWHERE);
    assert_eq!(view.rows[0].progress_text, "Starting", "our own run");
    assert_eq!(
        view.rows[1].progress_text,
        "Another Pleochroma window is rendering this job"
    );
    let mut none_here = queue_view(&metas, false, None, &FactsMap::new());
    mark_held_elsewhere(&mut none_here.rows, &[], None, ELSEWHERE);
    assert!(
        none_here
            .rows
            .iter()
            .all(|row| row.progress_text.starts_with("Another"))
    );
}
