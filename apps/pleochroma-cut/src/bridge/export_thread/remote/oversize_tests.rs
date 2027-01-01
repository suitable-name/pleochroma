//! The remote paths of an export at the largest size the dialog accepts (8192 x 8192, 768 MiB
//! of radiance, more than one wire message holds): each ends in its failure outcome instead of
//! a panic, and nothing is sent. The helper they share is `remote_accumulator`.

use super::{
    FinalPictureOutcome, RemoteCalibration, RemoteCapability, RemoteLaneJob, RemoteProgress,
    calibrate_remote_rate, run_final_image_request, run_remote_lane, scene_state_from_snapshot,
};
use crate::bridge::export_thread::batch::LocalRate;
use crate::{
    bridge::{
        export_thread::{
            batch::{LaneStop, SharedLanes},
            sample_cursor::SampleCursor,
            scene_snapshot::SceneSnapshot,
        },
        render_thread::RenderContext,
    },
    settings::WorkerSettings,
};
use pleochroma::color::ColorSpace;
use pleochroma_dispatch::SampleRange;
use pleochroma_net::SceneState;
use std::sync::{
    Mutex,
    atomic::{AtomicBool, Ordering},
};

/// The oversized export's side, from the export dialog's own limit.
const SIDE: u32 = crate::bridge::export_thread::params::MAX_EXPORT_DIM;

fn capability() -> RemoteCapability {
    RemoteCapability {
        worker: WorkerSettings::default(),
        max_pixels: u32::MAX,
        hdr: false,
        coordinator: false,
        zoning: false,
    }
}

/// The scene a remote worker would be sent for the largest export.
fn oversized_scene() -> SceneState {
    let snapshot =
        SceneSnapshot::capture(&Mutex::new(RenderContext::default())).expect("the scene captures");
    scene_state_from_snapshot(&snapshot, SIDE, SIDE, snapshot.yaw, snapshot.pitch)
}

/// What one oversized lane left behind.
struct Oversized {
    fatal: Option<String>,
    cursor: SampleCursor,
    done: bool,
    notes: Vec<String>,
}

/// Runs the remote lane over a cursor of 10 000 samples at the oversized size.
fn run_lane(fallback_to_local: bool) -> Oversized {
    let capability = capability();
    let scene = oversized_scene();
    // One pixel of merge buffer: the lane fails before it merges anything.
    let progress = RemoteProgress::new(1);
    let cursor = SampleCursor::new(0, 10_000);
    let cancel = AtomicBool::new(false);
    let done = AtomicBool::new(false);
    let abandoned = AtomicBool::new(false);
    let local_rate = LocalRate::default();
    let outcome = run_remote_lane(
        SharedLanes {
            cursor: &cursor,
            stop: LaneStop {
                cancel: &cancel,
                abandoned: &abandoned,
            },
            remote_lane_done: &done,
            local_rate: &local_rate,
        },
        &RemoteLaneJob {
            capability: &capability,
            scene_state: &scene,
            progress: &progress,
            width: SIDE,
            height: SIDE,
            initial_rate: 100.0,
            fallback_to_local,
        },
    );
    Oversized {
        fatal: outcome.fatal,
        cursor,
        done: done.load(Ordering::Acquire),
        notes: std::iter::from_fn(|| progress.take_note()).collect(),
    }
}

/// The calibration probe of an 8192 x 8192 export is `Failed`, names the
/// size, advances no sample and does not panic in `Accumulator::new`.
#[test]
fn calibrating_an_oversized_export_fails_without_a_panic() {
    let mut samples_done = 0;
    let outcome = calibrate_remote_rate(
        &capability(),
        &oversized_scene(),
        SIDE,
        SIDE,
        &mut samples_done,
        (
            &mut [],
            &mut pleochroma::optics::raytracer::FrameSolveReport::default(),
        ),
        &AtomicBool::new(false),
    );
    let RemoteCalibration::Failed(message) = outcome else {
        panic!("expected a failed calibration");
    };
    assert!(message.contains("8192x8192"), "{message}");
    assert_eq!(samples_done, 0);
}

/// A final-picture request of an 8192 x 8192 export is `Refused` before any connection is
/// tried: asking again cannot change its size.
#[test]
fn a_final_picture_request_of_an_oversized_export_fails_without_a_panic() {
    let outcome = run_final_image_request(
        &WorkerSettings::default(),
        oversized_scene(),
        4,
        ColorSpace::Srgb,
        &AtomicBool::new(false),
        None,
        |_, _, _| {},
    );
    let FinalPictureOutcome::Refused(message) = outcome else {
        panic!("expected a refused final picture, got {outcome:?}");
    };
    assert!(message.contains("8192x8192"), "{message}");
}

/// Under `Both` the remote lane of an 8192 x 8192 export takes nothing from the pool, so nothing
/// is lost: it ends quietly, stores its done flag and leaves a note.
#[test]
fn the_remote_lane_of_an_oversized_export_takes_nothing_from_the_pool() {
    let ran = run_lane(true);
    assert_eq!(ran.fatal, None);
    assert!(ran.done, "the lane stored its done flag");
    let [note] = ran.notes.as_slice() else {
        panic!("one note, got {:?}", ran.notes);
    };
    assert!(note.contains("8192x8192"), "{note}");
    assert_eq!(ran.cursor.unclaimed(), 10_000);
    assert_eq!(
        ran.cursor.claim_local_bounded(10_000),
        SampleRange::new(0, 10_000)
    );
}

/// Under `RemoteOnly` there is no local lane, so the same lane fails the export with the
/// reason instead of panicking.
#[test]
fn the_remote_lane_of_an_oversized_export_is_fatal_under_remote_only() {
    let ran = run_lane(false);
    let message = ran.fatal.expect("the export fails");
    assert!(message.contains("8192x8192"), "{message}");
    assert_eq!(ran.cursor.unclaimed(), 10_000);
    assert!(ran.done, "the lane stored its done flag");
    assert!(ran.notes.is_empty(), "{:?}", ran.notes);
}
