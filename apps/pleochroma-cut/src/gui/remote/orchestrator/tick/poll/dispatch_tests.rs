//! The tick from a moved camera to the remote's picture, without a window.

use super::{super::testing::Rig, *};
use crate::{
    bridge::remote::remote_render::{Down, FailureCause, SentCommand, SentRender},
    gui::messages::MessageKind,
    settings::LiveTransfer,
};

const COORDINATOR: &str = "coordinator (2 workers)";

/// The one render request among `sent`.
fn only_render(sent: &[SentCommand]) -> &SentRender {
    match sent {
        [SentCommand::Render(render)] => render,
        _ => panic!("one render, not {} commands", sent.len()),
    }
}

/// `(first_sample, samples)` of the one render request among `sent`.
fn only_range(sent: &[SentCommand]) -> (u32, u32) {
    let render = only_render(sent);
    (render.request.first_sample, render.request.samples)
}

fn settled(target: LiveComputeTarget) -> Rig {
    let mut rig = Rig::new(target, LiveTransfer::FullData);
    rig.move_camera();
    rig.settle();
    rig
}

#[test]
fn a_settled_view_is_dispatched_and_its_samples_reach_the_picture() {
    let mut rig = Rig::new(LiveComputeTarget::RemoteOnly, LiveTransfer::FullData);
    rig.move_camera();
    for _ in 0..3 {
        rig.tick();
    }
    assert_eq!(rig.machine(), HandoffState::Previewing);
    assert!(rig.sent().is_empty(), "not settled yet");

    rig.tick();
    assert_eq!(only_range(&rig.sent()), (0, 8));
    assert_eq!(rig.machine(), HandoffState::Settling);

    rig.connected();
    rig.frame(4);
    rig.done();
    assert_eq!(only_range(&rig.sent()), (4, 4), "the untraced rest");

    rig.connected();
    rig.finish();
    assert_eq!(rig.epoch().remote_done(), 64);
    assert!(rig.lane_finished());
    assert_eq!(rig.machine(), HandoffState::Idle);
    assert_eq!(
        rig.ui.labels.borrow().last(),
        Some(&Some(COORDINATOR.to_owned()))
    );
    rig.sent();
    rig.run(Duration::from_secs(1));
    assert!(rig.sent().is_empty(), "a finished picture asks for nothing");
}

#[test]
fn a_scene_edit_drops_the_lane_and_starts_a_new_epoch_after_the_debounce() {
    let mut rig = settled(LiveComputeTarget::Both);
    assert_eq!(rig.sent().len(), 1);
    let restarts = rig.restarts;

    rig.edit_scene();
    rig.tick();
    assert_eq!(rig.restarts, restarts + 1, "the loop releases the epoch");
    rig.tick();
    let sent = rig.sent();
    assert!(matches!(sent.as_slice(), [SentCommand::Cancel(1)]));
    assert!(!rig.has_lane());
    assert_eq!(rig.machine(), HandoffState::Idle);
    assert_eq!(rig.flags(), (false, false));

    for _ in 0..4 {
        rig.tick();
    }
    assert!(rig.sent().is_empty(), "500 ms since the edit was seen");
    rig.tick();
    only_render(&rig.sent());
    let generation = RenderContext::lock(&rig.ctx).scene_generation();
    assert_eq!(rig.epoch().scene_generation(), generation);
}

#[test]
fn a_released_button_restarts_the_settle_and_a_lost_release_ends_after_the_watchdog() {
    let mut rig = Rig::new(LiveComputeTarget::RemoteOnly, LiveTransfer::FullData);
    RenderContext::lock(&rig.ctx).holds.camera_drag_held = true;
    rig.move_camera();
    rig.run(Duration::from_secs(2));
    assert!(rig.sent().is_empty(), "nothing while held");
    RenderContext::lock(&rig.ctx).holds.camera_drag_held = false;
    for _ in 0..3 {
        rig.tick();
    }
    assert!(rig.sent().is_empty(), "the wait starts at the release");
    rig.tick();
    only_render(&rig.sent());

    let mut lost = Rig::new(LiveComputeTarget::RemoteOnly, LiveTransfer::FullData);
    RenderContext::lock(&lost.ctx).holds.camera_drag_held = true;
    lost.move_camera();
    lost.tick();
    for _ in 0..199 {
        lost.tick();
    }
    assert!(lost.sent().is_empty(), "19.9 s without a move");
    lost.tick();
    only_render(&lost.sent());
}

#[test]
fn a_refused_connection_gives_the_scene_up_with_a_message() {
    let mut rig = Rig::new(LiveComputeTarget::RemoteOnly, LiveTransfer::FullData);
    rig.ui.refuse("connect");
    rig.move_camera();
    rig.settle();
    assert!(rig.sent().is_empty());
    assert!(!rig.has_lane());
    assert_eq!(rig.machine(), HandoffState::Idle);
    assert_eq!(rig.flags(), (false, false));
    assert_eq!(
        rig.ui.messages.borrow().as_slice(),
        [(
            crate::gui::thread_start::refusal_sentence(
                super::super::wording::NOT_SENT,
                &std::io::Error::other("refused"),
            ),
            MessageKind::Error
        )]
    );
    rig.run(Duration::from_secs(1));
    assert!(rig.sent().is_empty(), "the scene is given up");
}

#[test]
fn an_update_of_an_old_endpoint_is_dropped() {
    let mut rig = settled(LiveComputeTarget::RemoteOnly);
    rig.sent();
    rig.connected();
    let (ack, result) = std::sync::mpsc::channel();
    rig.settings
        .commit_remote(0, None, move |answer| ack.send(answer).unwrap());
    result.recv().unwrap().unwrap();
    rig.done();
    assert!(rig.sent().is_empty(), "no further chunk is requested");
    assert!(!rig.lane_finished());
}

#[test]
fn a_paused_chunk_is_cancelled_and_its_rest_is_asked_again() {
    let mut rig = settled(LiveComputeTarget::RemoteOnly);
    rig.sent();
    rig.connected();
    rig.frame(4);
    RenderContext::lock(&rig.ctx).suspend.tab_visible = false;
    rig.tick();
    assert!(matches!(rig.sent().as_slice(), [SentCommand::Cancel(1)]));
    rig.cancelled();
    assert!(rig.sent().is_empty(), "nothing while hidden");
    RenderContext::lock(&rig.ctx).suspend.tab_visible = true;
    rig.tick();
    assert_eq!(only_range(&rig.sent()), (4, 4));
}

#[test]
fn a_chunk_that_fails_twice_releases_the_remote_only_picture() {
    let mut rig = settled(LiveComputeTarget::RemoteOnly);
    rig.sent();
    let off = FailureCause::Down(Down::NoAnswer);
    rig.connected();
    rig.fail(off);
    only_render(&rig.sent());
    rig.connected();
    rig.fail(off);
    assert!(!rig.has_lane());
    assert_eq!(rig.flags(), (false, false));
    assert_eq!(rig.machine(), HandoffState::Idle);
    assert_eq!(
        rig.ui.messages.borrow().last(),
        Some(&(
            "Studio PC cannot be reached. This computer renders the live picture. Test \
             Connection in File > Remote Rendering... says why."
                .to_owned(),
            MessageKind::Warning
        ))
    );
}

#[test]
fn a_finished_picture_of_the_remote_reaches_the_viewport() {
    let mut rig = Rig::new(LiveComputeTarget::RemoteOnly, LiveTransfer::FinalPicture);
    rig.move_camera();
    rig.settle();
    assert!(only_render(&rig.sent()).request.display_only);
    rig.connected();
    rig.picture(64);
    rig.done();
    rig.run_jobs();
    let generation = rig.epoch().scene_generation();
    let pictures = rig.ui.pictures.borrow();
    let shown = pictures
        .last()
        .map(|(generation, pixels)| (*generation, pixels.as_bytes().to_vec()));
    assert_eq!(shown, Some((generation, vec![9_u8; 64])));
}
