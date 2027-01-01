//! The finished pictures and the preview: made off the window thread, landed on it.

use super::super::{
    super::{
        display_frame::{DisplayDone, land_picture, submit_display_frame},
        state::lock,
        testing::Rig,
    },
    RemoteRedraw, land,
};
use crate::{
    bridge::{
        remote::{
            handoff::HandoffState,
            remote_render::{RemoteUpdate, SentCommand},
        },
        render_thread::RenderContext,
    },
    gui::messages::MessageKind,
    settings::{LiveComputeTarget, LiveTransfer},
};
use glam::Vec3;
use pleochroma_net::{
    client::Accumulator,
    messages::{DisplayEncoding, DisplayFrameHeader, PreviewHeader, StreamEvent},
    radiance,
};
use std::sync::{Arc, Mutex, PoisonError};

const COULD_NOT: &str =
    "Studio PC could not render the live picture. This computer renders it.";

/// The request the rig's coordinator accepted: its id and its accumulator.
struct Accepted {
    rig: Rig,
    request_id: u32,
    accumulator: Arc<Mutex<Accumulator>>,
}

fn accepted(transfer: LiveTransfer) -> Accepted {
    let mut rig = Rig::new(LiveComputeTarget::RemoteOnly, transfer);
    rig.move_camera();
    rig.settle();
    let (request_id, accumulator) = newest(&mut rig);
    rig.connected();
    Accepted {
        rig,
        request_id,
        accumulator,
    }
}

/// The one render command sent since the last call.
fn newest(rig: &mut Rig) -> (u32, Arc<Mutex<Accumulator>>) {
    let sent = rig.sent();
    let [SentCommand::Render(render)] = sent.as_slice() else {
        panic!("one render, not {} commands", sent.len());
    };
    (render.request.request_id, Arc::clone(&render.accumulator))
}

/// Gives the accumulator a PNG cut in half as its latest display frame.
fn damaged_picture(accumulator: &Mutex<Accumulator>, request_id: u32) {
    let png = pleochroma_net::display::encode_rgba8(DisplayEncoding::Png, 4, 4, &[9_u8; 64])
        .expect("encodes");
    let half = &png[..png.len() / 2];
    let header = DisplayFrameHeader {
        request_id,
        samples_done: 64,
        width: 4,
        height: 4,
        encoding: DisplayEncoding::Png,
        payload_len: u32::try_from(half.len()).expect("a small PNG"),
        lost: pleochroma_net::messages::LostLight::NONE,
    };
    accumulator
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .apply(&StreamEvent::DisplayFrame(header), Some(half))
        .expect("the accumulator stores the bytes");
}

#[test]
fn a_final_picture_is_accepted_when_its_decode_lands() {
    let mut accepted = accepted(LiveTransfer::FinalPicture);
    let rig = &mut accepted.rig;
    rig.picture(64);
    rig.done();
    assert!(!rig.lane_finished());
    assert_eq!(rig.machine(), HandoffState::RemoteRendering);
    assert!(rig.ui.pictures.borrow().is_empty());
    assert_eq!(
        rig.ui.display.borrow().as_ref().map(|job| job.last),
        Some(Some(accepted.request_id))
    );

    rig.run_jobs();
    let shown: Vec<Vec<u8>> = rig
        .ui
        .pictures
        .borrow()
        .iter()
        .map(|(_, pixels)| pixels.as_bytes().to_vec())
        .collect();
    assert_eq!(shown, [vec![9_u8; 64]]);
    assert!(rig.lane_finished());
    assert_eq!(rig.machine(), HandoffState::Idle);
    assert!(rig.sent().is_empty());
}

#[test]
fn a_refused_decode_keeps_the_last_picture() {
    let mut accepted = accepted(LiveTransfer::FinalPicture);
    let rig = &mut accepted.rig;
    rig.picture(64);
    rig.run_jobs();
    rig.ui.refuse("decode");
    rig.done();
    assert_eq!(
        lock(&rig.state).owed_decode.as_ref().map(|job| job.last),
        Some(Some(1))
    );
    assert!(!rig.lane_finished());

    rig.tick();
    rig.run_jobs();
    assert!(rig.lane_finished());
    assert_eq!(rig.machine(), HandoffState::Idle);
    assert_eq!(rig.ui.messages.borrow().len(), 1);
}

/// How the last picture of a request fails.
#[derive(Debug, Clone, Copy)]
enum Bad {
    Damaged,
    Missing,
    Panicked,
}

/// Ends the request of `request_id` with a last picture that fails as `bad` says.
fn fail_last(rig: &Rig, request_id: u32, accumulator: &Mutex<Accumulator>, bad: Bad) {
    if matches!(bad, Bad::Damaged) {
        damaged_picture(accumulator, request_id);
    }
    rig.done();
    if matches!(bad, Bad::Panicked) {
        let job = rig.ui.display.borrow_mut().take().expect("a decode job");
        let outcome = DisplayDone::Failed("the decoder panicked".to_owned());
        land_picture(rig.tick_parts(), job.into_decoded(outcome), rig.now);
    } else {
        rig.run_jobs();
    }
}

#[test]
fn a_last_picture_that_cannot_be_read_is_asked_for_again() {
    for bad in [Bad::Damaged, Bad::Missing, Bad::Panicked] {
        let mut accepted = accepted(LiveTransfer::FinalPicture);
        fail_last(
            &accepted.rig,
            accepted.request_id,
            &accepted.accumulator,
            bad,
        );
        let sent = accepted.rig.sent();
        let [SentCommand::Render(render)] = sent.as_slice() else {
            panic!("{bad:?}: one render, not {}", sent.len());
        };
        assert_eq!(
            (render.request.first_sample, render.request.samples),
            (0, 64),
            "{bad:?}"
        );
        assert!(accepted.rig.ui.pictures.borrow().is_empty(), "{bad:?}");

        let request_id = render.request.request_id;
        let accumulator = Arc::clone(&render.accumulator);
        accepted.rig.connected();
        fail_last(&accepted.rig, request_id, &accumulator, bad);
        assert!(accepted.rig.sent().is_empty(), "{bad:?}");
        assert!(
            RenderContext::lock(&accepted.rig.ctx).live_epoch.is_none(),
            "{bad:?}"
        );
        assert_eq!(
            *accepted.rig.ui.messages.borrow(),
            [(COULD_NOT.to_owned(), MessageKind::Warning)],
            "{bad:?}"
        );
    }
}

#[test]
fn a_verdict_for_a_lane_that_is_gone_changes_nothing() {
    let mut gone = accepted(LiveTransfer::FinalPicture);
    gone.rig.picture(64);
    gone.rig.done();
    gone.rig.move_camera();
    gone.rig.tick();
    gone.rig.run_jobs();
    assert!(gone.rig.ui.pictures.borrow().is_empty());
    assert!(
        gone.rig
            .sent()
            .iter()
            .all(|command| matches!(command, SentCommand::Cancel(_)))
    );
    assert_eq!(gone.rig.machine(), HandoffState::Cancelled);

    let unfinished = accepted(LiveTransfer::FinalPicture);
    unfinished.rig.picture(8);
    unfinished.rig.run_jobs();
    assert_eq!(unfinished.rig.ui.pictures.borrow().len(), 1);
    assert!(unfinished.rig.has_lane() && !unfinished.rig.lane_finished());

    let mut damaged = accepted(LiveTransfer::FinalPicture);
    damaged_picture(&damaged.accumulator, damaged.request_id);
    submit_display_frame(damaged.rig.tick_parts(), &damaged.accumulator, (4, 4), None);
    damaged.rig.run_jobs();
    assert!(damaged.rig.ui.pictures.borrow().is_empty());
    assert!(damaged.rig.sent().is_empty());
    assert!(damaged.rig.has_lane() && !damaged.rig.lane_finished());
}

#[test]
fn a_preview_is_drawn_on_the_worker() {
    let accepted = accepted(LiveTransfer::FullData);
    let rig = &accepted.rig;
    let bytes = radiance::encode(&[Vec3::splat(4.0); 4]);
    let header = PreviewHeader::for_payload(accepted.request_id, 2, 2, 4, &bytes);
    accepted
        .accumulator
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .apply(&StreamEvent::Preview(header), Some(&bytes))
        .expect("the preview applies");
    let stages = rig.ui.stages.borrow().len();
    let revision = lock(&rig.state).endpoint_revision;
    land(
        rig.tick_parts(),
        RemoteRedraw {
            revision,
            update: RemoteUpdate::Preview {
                request_id: accepted.request_id,
            },
            width: 4,
            height: 4,
            chunk_accumulator: Arc::clone(&accepted.accumulator),
        },
        rig.now,
    );
    assert!(rig.ui.pictures.borrow().is_empty());
    rig.run_jobs();
    let shown: Vec<(u32, u32)> = rig
        .ui
        .pictures
        .borrow()
        .iter()
        .map(|(_, pixels)| (pixels.width(), pixels.height()))
        .collect();
    assert_eq!(shown, [(4, 4)]);
    assert_eq!(rig.ui.stages.borrow().len(), stages);
}
