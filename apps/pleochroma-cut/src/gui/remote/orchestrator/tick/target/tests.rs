//! The tick after the sample target of a finished picture changes.

use super::super::{state::lock, testing::Rig};
use crate::{
    bridge::{
        remote::{
            handoff::HandoffState,
            remote_render::{Down, SentCommand},
        },
        render_thread::RenderContext,
        sample_cursor::LiveEpoch,
    },
    settings::{LiveComputeTarget, LiveTransfer},
};
use std::{sync::Arc, time::Duration};

/// A Local + Remote view whose final picture of 64 samples is on screen.
fn final_picture() -> Rig {
    let mut rig = Rig::new(LiveComputeTarget::Both, LiveTransfer::FinalPicture);
    rig.move_camera();
    rig.settle();
    rig.sent();
    rig.connected();
    rig.picture(64);
    rig.done();
    rig.run_jobs();
    rig.sent();
    assert!(rig.lane_finished());
    rig
}

fn context_epoch(rig: &Rig) -> Option<Arc<LiveEpoch>> {
    RenderContext::lock(&rig.ctx).live_epoch.clone()
}

/// Ticks `count` times; no tick may send anything.
fn quiet_ticks(rig: &mut Rig, count: u32) {
    for tick in 1..=count {
        rig.tick();
        assert!(rig.sent().is_empty(), "tick {tick}");
    }
}

/// The samples of the one render `sent` holds.
fn rendered_samples(sent: &[SentCommand]) -> u32 {
    let [SentCommand::Render(render)] = sent else {
        panic!("one render, not {} commands", sent.len());
    };
    assert_eq!(render.request.first_sample, 0);
    render.request.samples
}

#[test]
fn a_new_target_replaces_the_final_picture_without_a_local_restart() {
    let mut rig = final_picture();
    let first = context_epoch(&rig).expect("an epoch");
    let restarts = rig.restarts;
    set_target(&rig, 128);
    for tick in 1..=20 {
        rig.tick();
        let sent = rig.sent();
        if tick == 7 {
            assert_eq!(rendered_samples(&sent), 128);
        } else {
            assert!(sent.is_empty(), "tick {tick}");
        }
        let remote = RenderContext::lock(&rig.ctx).remote;
        assert!(
            remote.active && remote.display_only && remote.answered,
            "tick {tick}"
        );
        let epoch = context_epoch(&rig).expect("an epoch");
        assert_eq!(Arc::ptr_eq(&epoch, &first), tick <= 6, "tick {tick}");
    }
    assert_eq!(rig.restarts, restarts);

    let mut unfinished = Rig::new(LiveComputeTarget::Both, LiveTransfer::FinalPicture);
    unfinished.move_camera();
    unfinished.settle();
    let sent = unfinished.sent();
    let [SentCommand::Render(render)] = sent.as_slice() else {
        panic!("one render, not {} commands", sent.len());
    };
    let id = render.request.request_id;
    unfinished.connected();
    set_target(&unfinished, 128);
    quiet_ticks(&mut unfinished, 6);
    unfinished.tick();
    assert!(matches!(
        unfinished.sent().as_slice(),
        [SentCommand::Cancel(cancelled), SentCommand::Render(_)] if *cancelled == id
    ));
}

#[test]
fn a_dragged_slider_sends_one_request() {
    let mut rig = final_picture();
    for step in 0..10 {
        set_target(&rig, 72 + step * 8);
        quiet_ticks(&mut rig, 1);
    }
    rig.run(Duration::from_secs(1));
    assert_eq!(rendered_samples(&rig.sent()), 144);

    let mut back = final_picture();
    let first = context_epoch(&back).expect("an epoch");
    set_target(&back, 72);
    quiet_ticks(&mut back, 1);
    set_target(&back, 64);
    quiet_ticks(&mut back, 1);
    back.run(Duration::from_secs(1));
    assert!(back.sent().is_empty());
    assert!(Arc::ptr_eq(&back.epoch(), &first));
    set_target(&back, 72);
    quiet_ticks(&mut back, 6);
    back.tick();
    assert_eq!(rendered_samples(&back.sent()), 72);
}

#[test]
fn a_final_picture_that_cannot_be_replaced_is_released_in_full() {
    for down in [true, false] {
        let mut rig = final_picture();
        let restarts = rig.restarts;
        if down {
            lock(&rig.state).health.gave_up(Down::NoAnswer, rig.now);
        } else {
            lock(&rig.state).remote_connection = None;
            rig.ui.refuse("connect");
        }
        set_target(&rig, 128);
        rig.run(Duration::from_secs(1));

        assert!(rig.sent().is_empty(), "{down}");
        assert!(context_epoch(&rig).is_none(), "{down}");
        {
            let ctx = RenderContext::lock(&rig.ctx);
            assert_eq!(
                (ctx.remote.active, ctx.remote.display_only, ctx.remote.answered),
                (false, false, false),
                "{down}"
            );
            assert_eq!(ctx.effective_live_target(), LiveComputeTarget::Both);
        }
        assert_eq!(rig.restarts, restarts + 1, "{down}");
        assert!(lock(&rig.state).local_for.is_some(), "{down}");
    }
}

/// The final picture is kept and the question for the new scene waits.
fn kept_and_asking() -> Rig {
    let mut rig = final_picture();
    rig.hold_scenes(true);
    set_target(&rig, 128);
    for _ in 0..7 {
        rig.tick();
    }
    assert!(!rig.has_lane());
    assert!(lock(&rig.state).kept_picture.upgrade().is_some());
    rig
}

#[test]
fn a_kept_picture_that_the_scene_left_behind_does_not_mark_the_next_epoch() {
    let mut edited = final_picture();
    let restarts = edited.restarts;
    edited.hold_scenes(true);
    set_target(&edited, 128);
    for _ in 0..7 {
        edited.tick();
    }
    edited.edit_scene();
    edited.tick();
    edited.hold_scenes(false);
    edited.run(Duration::from_secs(1));
    assert_eq!(rendered_samples(&edited.sent()), 128);
    assert!(!RenderContext::lock(&edited.ctx).remote.answered);
    assert_eq!(edited.restarts, restarts + 2);

    let mut moved = kept_and_asking();
    moved.move_camera();
    moved.tick();
    assert!(context_epoch(&moved).is_none());
    assert!(lock(&moved.state).kept_picture.upgrade().is_none());
    assert!(moved.sent().is_empty());
}

#[test]
fn a_new_target_during_a_pause_waits_for_its_end() {
    let mut rig = final_picture();
    let first = context_epoch(&rig).expect("an epoch");
    RenderContext::lock(&rig.ctx).suspend.paused = true;
    set_target(&rig, 128);
    rig.run(Duration::from_secs(2));
    assert!(rig.sent().is_empty());
    assert!(Arc::ptr_eq(&rig.epoch(), &first));

    RenderContext::lock(&rig.ctx).suspend.paused = false;
    quiet_ticks(&mut rig, 6);
    rig.tick();
    assert_eq!(rendered_samples(&rig.sent()), 128);
}

/// A Remote Only picture that is finished at 64 samples.
fn finished() -> Rig {
    let mut rig = Rig::new(LiveComputeTarget::RemoteOnly, LiveTransfer::FullData);
    rig.move_camera();
    rig.settle();
    rig.finish();
    rig.sent();
    rig
}

fn set_target(rig: &Rig, samples: u32) {
    RenderContext::lock(&rig.ctx).target_samples = samples;
}

#[test]
fn a_drag_after_a_raised_target_cancels_the_chunk() {
    let mut rig = finished();
    set_target(&rig, 128);
    rig.tick();
    let sent = rig.sent();
    let [SentCommand::Render(render)] = sent.as_slice() else {
        panic!("one render, not {} commands", sent.len());
    };
    assert_eq!(render.request.first_sample, 64);
    let id = render.request.request_id;
    assert_eq!(rig.machine(), HandoffState::RemoteRendering);

    rig.move_camera();
    rig.tick();
    assert!(matches!(rig.sent().as_slice(), [SentCommand::Cancel(cancelled)] if *cancelled == id));
    assert!(!rig.has_lane());
    assert_eq!(rig.flags(), (false, false));
    assert_eq!(rig.machine(), HandoffState::Cancelled);

    rig.done();
    assert!(rig.sent().is_empty(), "the late end asks for nothing");
}

#[test]
fn a_drag_lets_go_of_a_finished_lane_whose_epoch_was_released() {
    let mut rig = finished();
    rig.move_camera();
    RenderContext::lock(&rig.ctx).dirty = true;
    rig.tick();
    assert!(rig.has_lane(), "the loop released the epoch after the tick");
    assert_eq!(rig.machine(), HandoffState::Previewing);
    rig.move_camera();
    rig.tick();
    let s = lock(&rig.state);
    assert!(s.live_lane.is_none() && s.lane_scene.is_none());
    drop(s);
    assert!(rig.sent().is_empty());
}

#[test]
fn a_lowered_target_ends_idle() {
    let mut rig = finished();
    let epoch = rig.epoch();
    set_target(&rig, 32);
    for _ in 0..2 {
        rig.tick();
        assert!(rig.sent().is_empty());
        assert_eq!(rig.machine(), HandoffState::Idle);
        assert!(rig.lane_finished());
        assert!(Arc::ptr_eq(&rig.epoch(), &epoch));
    }
}
