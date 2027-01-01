//! Reading the scene of a settled view: once per settle, and what becomes of the answer.

use super::{
    super::{
        state::{DispatchKey, lock},
        testing::Rig,
        wording::{NO_MATERIAL, NO_SIZE, NO_THREAD, cannot_send},
    },
    present_key,
};
use crate::{
    bridge::{
        remote::{handoff::HandoffState, remote_render::SentCommand},
        render_thread::RenderContext,
    },
    gui::messages::MessageKind,
    harness_support::refuse_next_thread,
    settings::{LiveComputeTarget, LiveTransfer},
};
use pleochroma::optics::materials::{GemMaterial, ametrine_zoning};
use std::time::Duration;

const ZONE_NOTE: &str =
    "The coordinator does not support color zones. This picture renders on this computer.";
const SECOND: Duration = Duration::from_secs(1);

fn rig(target: LiveComputeTarget) -> Rig {
    Rig::new(target, LiveTransfer::FullData)
}

fn move_and_settle(rig: &mut Rig) {
    rig.move_camera();
    rig.settle();
}

fn renders(sent: &[SentCommand]) -> usize {
    sent.iter()
        .filter(|command| matches!(command, SentCommand::Render(_)))
        .count()
}

fn key_of(rig: &Rig) -> DispatchKey {
    present_key(rig.tick_parts())
}

fn local_for(rig: &Rig) -> Option<DispatchKey> {
    lock(&rig.state).local_for
}

/// The stone stays here, nothing is sent and no message stands.
fn assert_nothing_started(rig: &mut Rig, row: &str) {
    assert!(rig.sent().is_empty(), "{row}");
    assert!(
        RenderContext::lock(&rig.ctx).live_epoch.is_none(),
        "{row}"
    );
    assert_eq!(local_for(rig), None, "{row}");
    assert!(rig.ui.messages.borrow().is_empty(), "{row}");
}

#[test]
fn a_refused_scene_is_read_once_until_it_changes() {
    let mut rig = rig(LiveComputeTarget::Both);
    RenderContext::lock(&rig.ctx).material_override =
        Some(GemMaterial::diamond().with_zoning(ametrine_zoning()));
    lock(&rig.state).remote_zoning = Some(false);
    move_and_settle(&mut rig);
    rig.run(Duration::from_secs(60));
    assert_eq!(rig.ui.questions.get(), 1);
    assert_eq!(
        *rig.ui.messages.borrow(),
        [(ZONE_NOTE.to_owned(), MessageKind::Info)]
    );
    assert!(rig.sent().is_empty());
    assert_eq!(local_for(&rig), Some(key_of(&rig)));

    rig.edit_scene();
    rig.run(SECOND);
    assert_eq!(rig.ui.questions.get(), 2);
    assert_eq!(rig.ui.messages.borrow().len(), 1);
    assert!(rig.sent().is_empty());
}

#[test]
fn one_settle_reads_the_scene_once() {
    let mut rig = rig(LiveComputeTarget::RemoteOnly);
    lock(&rig.state).remote_zoning = Some(false);
    rig.hold_scenes(true);
    move_and_settle(&mut rig);
    let key = lock(&rig.state).reading.expect("a question is out");
    rig.read_held();
    rig.land_held();
    assert_eq!(rig.ui.questions.get(), 1);
    let sent = rig.sent();
    let [SentCommand::Render(render)] = sent.as_slice() else {
        panic!("one render, not {} commands", sent.len());
    };
    assert_eq!(
        render.request.scene.yaw.to_bits(),
        RenderContext::lock(&rig.ctx).yaw.to_bits()
    );
    assert_eq!(rig.epoch().scene_generation(), key.scene_generation);
}

#[test]
fn a_scene_that_changed_while_it_was_read_is_not_sent() {
    let waiting = |target| {
        let mut rig = rig(target);
        rig.hold_scenes(true);
        move_and_settle(&mut rig);
        assert_eq!(rig.machine(), HandoffState::Settling);
        rig
    };

    let mut edited_after = waiting(LiveComputeTarget::Both);
    edited_after.read_held();
    edited_after.edit_scene();
    edited_after.land_held();
    assert_eq!(edited_after.machine(), HandoffState::Idle);
    assert_nothing_started(&mut edited_after, "edited after the reading");

    let mut edited_before = waiting(LiveComputeTarget::Both);
    edited_before.edit_scene();
    edited_before.read_held();
    edited_before.land_held();
    assert_eq!(edited_before.machine(), HandoffState::Idle);
    assert_nothing_started(&mut edited_before, "edited before the reading");

    let mut switched = waiting(LiveComputeTarget::Both);
    switched.read_held();
    RenderContext::lock(&switched.ctx).live_compute_target = LiveComputeTarget::RemoteOnly;
    switched.land_held();
    assert_eq!(switched.machine(), HandoffState::Idle);
    assert_nothing_started(&mut switched, "another compute target");

    let mut moved = waiting(LiveComputeTarget::Both);
    moved.read_held();
    moved.move_camera();
    moved.tick();
    moved.land_held();
    assert_eq!(moved.machine(), HandoffState::Cancelled);
    assert_nothing_started(&mut moved, "the camera moved");

    let mut unasked = waiting(LiveComputeTarget::Both);
    unasked.read_held();
    lock(&unasked.state).reading = None;
    unasked.land_held();
    assert_eq!(unasked.machine(), HandoffState::Settling);
    assert_nothing_started(&mut unasked, "no longer waited for");

    edited_after.hold_scenes(false);
    edited_after.run(SECOND);
    assert_eq!(edited_after.ui.questions.get(), 2);
    assert_eq!(renders(&edited_after.sent()), 1);
    assert_eq!(
        edited_after.epoch().scene_generation(),
        key_of(&edited_after).scene_generation
    );
}

#[test]
fn a_pause_while_the_scene_is_read_starts_nothing() {
    let mut rig = rig(LiveComputeTarget::Both);
    rig.hold_scenes(true);
    move_and_settle(&mut rig);
    RenderContext::lock(&rig.ctx).suspend.paused = true;
    rig.read_held();
    rig.land_held();
    rig.hold_scenes(false);
    rig.run(SECOND);
    assert_eq!(rig.machine(), HandoffState::Idle);
    assert_nothing_started(&mut rig, "paused");

    RenderContext::lock(&rig.ctx).suspend.paused = false;
    rig.run(SECOND);
    assert_eq!(renders(&rig.sent()), 1);
}

#[test]
fn only_a_remote_only_full_data_lane_gets_a_view() {
    let rows = [
        (LiveComputeTarget::RemoteOnly, LiveTransfer::FullData, true),
        (LiveComputeTarget::Both, LiveTransfer::FullData, false),
        (LiveComputeTarget::RemoteOnly, LiveTransfer::FinalPicture, false),
    ];
    for (target, transfer, wants) in rows {
        let mut rig = Rig::new(target, transfer);
        move_and_settle(&mut rig);
        let view = lock(&rig.state).lane_view.clone();
        assert_eq!(view.is_some(), wants, "{target:?} {transfer:?}");
        if let Some(view) = view {
            assert_eq!(
                view.picture().scene_generation,
                rig.epoch().scene_generation()
            );
        }
        rig.move_camera();
        rig.tick();
        assert!(lock(&rig.state).lane_view.is_none(), "{target:?} {transfer:?}");
    }
}

#[test]
fn a_blocked_start_names_its_reason() {
    for reason in [NO_SIZE, NO_MATERIAL, NO_THREAD] {
        let mut blocked = rig(LiveComputeTarget::Both);
        if reason == NO_SIZE {
            RenderContext::lock(&blocked.ctx).width = 0;
        } else if reason == NO_MATERIAL {
            RenderContext::lock(&blocked.ctx).material_unresolved =
                Some("Unknown stone.".to_owned());
        } else {
            for _ in 0..5 {
                blocked.ui.refuse("scene");
            }
        }
        move_and_settle(&mut blocked);
        assert!(blocked.ui.messages.borrow().is_empty(), "{reason}");
        blocked.run(Duration::from_secs(10));
        let messages = blocked.ui.messages.borrow();
        assert_eq!(
            *messages,
            [(cannot_send(reason), MessageKind::Info)],
            "{reason}"
        );
        assert!(!messages[0].0.contains("Unknown stone."));
    }
}

#[test]
fn a_blocked_reading_is_tried_again_and_told_once() {
    let mut refused = rig(LiveComputeTarget::Both);
    refused.ui.refuse("scene");
    move_and_settle(&mut refused);
    assert_eq!(refused.machine(), HandoffState::Idle);
    assert!(refused.sent().is_empty());
    assert!(refused.ui.messages.borrow().is_empty());
    refused.run(SECOND);
    assert_eq!(renders(&refused.sent()), 1);

    let mut unknown = rig(LiveComputeTarget::Both);
    RenderContext::lock(&unknown.ctx).material_unresolved = Some("Unknown stone.".to_owned());
    move_and_settle(&mut unknown);
    unknown.run(Duration::from_secs(10));
    assert_eq!(unknown.ui.questions.get(), 5);
    assert_eq!(unknown.ui.messages.borrow().len(), 1);
    assert_eq!(local_for(&unknown), Some(key_of(&unknown)));
    assert!(unknown.sent().is_empty());

    let mut unsized_view = rig(LiveComputeTarget::Both);
    RenderContext::lock(&unsized_view.ctx).width = 0;
    move_and_settle(&mut unsized_view);
    assert_eq!(unsized_view.ui.questions.get(), 0);
    assert_eq!(unsized_view.machine(), HandoffState::Idle);

    // The worker of the window answers a refused thread with the question and starts with
    // the next one.
    let mut held = rig(LiveComputeTarget::Both);
    held.hold_scenes(true);
    move_and_settle(&mut held);
    let question = held.ui.take_question().expect("a question is out");
    let key = question.key;
    let fault = refuse_next_thread("remote-scene");
    let first = lock(&held.state).scene_worker.submit(question);
    let Err(refused) = first else {
        panic!("the thread was not refused");
    };
    assert_eq!(refused.request.key, key);
    let second = lock(&held.state).scene_worker.submit(*refused.request);
    assert!(matches!(second, Ok(None)));
    drop(fault);
}
