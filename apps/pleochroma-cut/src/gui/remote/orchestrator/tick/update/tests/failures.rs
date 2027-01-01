//! What the tick does with a refused, a lost and a silent coordinator.

use super::super::super::{
    poll::RemoteOrchestratorHandle,
    state::{DispatchKey, lock},
    testing::Rig,
};
use crate::{
    bridge::{
        remote::{
            guard::RemoteRefusal,
            handoff::HandoffState,
            remote_render::{Down, FailureCause, SentCommand},
        },
        render_thread::{RenderContext, progress::Stage},
    },
    gui::messages::MessageKind,
    settings::{LiveComputeTarget, LiveTransfer},
};
use std::{sync::Arc, time::Duration};

const HDR: FailureCause = FailureCause::Refused(RemoteRefusal::HdrEnvironment);
const ZONES: FailureCause = FailureCause::Refused(RemoteRefusal::NoZoningSupport);
const OFF: FailureCause = FailureCause::Down(Down::NoAnswer);
const HDR_NOTE: &str =
    "The coordinator does not support HDR maps. This picture renders on this computer.";
const ZONE_NOTE: &str =
    "The coordinator does not support color zones. This picture renders on this computer.";
const UNREACHABLE: &str = "Studio PC cannot be reached. This computer renders the live picture. \
                           Test Connection in File > Remote Rendering... says why.";

fn renders(sent: &[SentCommand]) -> usize {
    sent.iter()
        .filter(|command| matches!(command, SentCommand::Render(_)))
        .count()
}

fn move_and_settle(rig: &mut Rig) {
    rig.move_camera();
    rig.settle();
}

fn key_of(rig: &Rig) -> DispatchKey {
    let (scene_generation, mode) = {
        let mut ctx = RenderContext::lock(&rig.ctx);
        (ctx.scene_generation(), ctx.live_compute_target)
    };
    DispatchKey {
        endpoint_revision: lock(&rig.state).endpoint_revision,
        scene_generation,
        mode,
    }
}

/// The picture that is kept on this computer. The state is free again when this returns, so
/// [`key_of`] can lock it in the same expression.
fn local_for(rig: &Rig) -> Option<DispatchKey> {
    lock(&rig.state).local_for
}

fn messages(rig: &Rig) -> Vec<(String, MessageKind)> {
    rig.ui.messages.borrow().clone()
}

/// A rig of `target` whose first chunk was sent.
fn settled(target: LiveComputeTarget) -> Rig {
    let mut rig = Rig::new(target, LiveTransfer::FullData);
    move_and_settle(&mut rig);
    rig
}

/// Sends the refused picture: the request is accepted and then refused.
fn refused_picture(rig: &mut Rig, cause: FailureCause) {
    move_and_settle(rig);
    rig.sent();
    rig.connected();
    rig.fail(cause);
}

#[test]
fn a_refused_scene_is_asked_once_and_explained_with_its_reason() {
    let mut rig = settled(LiveComputeTarget::Both);
    assert_eq!(renders(&rig.sent()), 1);
    rig.connected();
    rig.fail(HDR);
    rig.run(Duration::from_secs(10));
    assert_eq!(renders(&rig.sent()), 0, "not asked again");
    assert_eq!(messages(&rig), [(HDR_NOTE.to_owned(), MessageKind::Info)]);
    assert_eq!(rig.machine(), HandoffState::Idle);
    assert_eq!(local_for(&rig), Some(key_of(&rig)));

    move_and_settle(&mut rig);
    assert_eq!(renders(&rig.sent()), 1);
    rig.connected();
    rig.fail(HDR);
    assert_eq!(messages(&rig).len(), 1, "told once");
}

#[test]
fn a_lost_connection_is_tried_once_more() {
    let rows = [
        (Down::NoAnswer, true),
        (Down::Request, true),
        (Down::NoCapacity, false),
    ];
    for (down, retried) in rows {
        let mut rig = settled(LiveComputeTarget::RemoteOnly);
        rig.sent();
        let cause = FailureCause::Down(down);
        rig.fail(cause);
        let sent = rig.sent();
        if retried {
            let [SentCommand::Render(render)] = sent.as_slice() else {
                panic!("{down:?}: one render, not {}", sent.len());
            };
            assert_eq!(
                (render.request.first_sample, render.request.samples),
                (0, 8),
                "{down:?}"
            );
            rig.fail(cause);
            assert_eq!(renders(&rig.sent()), 0, "{down:?}");
        } else {
            assert_eq!(renders(&sent), 0, "{down:?}");
        }
        assert_eq!(messages(&rig).len(), 1, "{down:?}");
        assert!(RenderContext::lock(&rig.ctx).live_epoch.is_none(), "{down:?}");
    }
}

#[test]
fn a_delivery_lets_the_next_refusal_be_told() {
    // (a) a delivery in between, (b) a DONE without samples, (c) another refusal.
    let mut delivered = Rig::new(LiveComputeTarget::Both, LiveTransfer::FullData);
    refused_picture(&mut delivered, HDR);
    move_and_settle(&mut delivered);
    delivered.sent();
    delivered.connected();
    delivered.frame(8);
    delivered.done();
    delivered.sent();
    delivered.connected();
    delivered.fail(HDR);
    assert_eq!(messages(&delivered).len(), 2);

    let mut empty = Rig::new(LiveComputeTarget::Both, LiveTransfer::FullData);
    refused_picture(&mut empty, HDR);
    move_and_settle(&mut empty);
    empty.sent();
    empty.connected();
    empty.done();
    empty.sent();
    empty.connected();
    empty.fail(HDR);
    assert_eq!(messages(&empty).len(), 1);

    let mut other = Rig::new(LiveComputeTarget::Both, LiveTransfer::FullData);
    refused_picture(&mut other, HDR);
    refused_picture(&mut other, ZONES);
    assert_eq!(
        messages(&other),
        [
            (HDR_NOTE.to_owned(), MessageKind::Info),
            (ZONE_NOTE.to_owned(), MessageKind::Info),
        ]
    );
}

#[test]
fn a_coordinator_that_is_off_is_asked_once_and_told_once() {
    let mut rig = settled(LiveComputeTarget::Both);
    // 1: two tries, one message, and the combined epoch stays.
    assert_eq!(renders(&rig.sent()), 1);
    rig.fail(OFF);
    assert_eq!(renders(&rig.sent()), 1);
    rig.fail(OFF);
    assert_eq!(messages(&rig), [(UNREACHABLE.to_owned(), MessageKind::Info)]);
    assert!(RenderContext::lock(&rig.ctx).live_epoch.is_some());
    // 2: moves within the pause ask nothing.
    for _ in 0..3 {
        move_and_settle(&mut rig);
        assert!(rig.sent().is_empty());
        assert_eq!(rig.machine(), HandoffState::Idle);
        assert_eq!(local_for(&rig), Some(key_of(&rig)));
    }
    assert_eq!(messages(&rig).len(), 1);
    // 3: a resting picture is not restarted, the next settle asks.
    rig.run(Duration::from_secs(5));
    assert!(rig.sent().is_empty());
    move_and_settle(&mut rig);
    assert_eq!(renders(&rig.sent()), 1);
    rig.fail(OFF);
    assert_eq!(renders(&rig.sent()), 1);
    rig.fail(OFF);
    assert_eq!(messages(&rig).len(), 1);
    // 4: the pause doubled.
    rig.run(Duration::from_secs(9));
    move_and_settle(&mut rig);
    assert!(rig.sent().is_empty(), "within 10 s");
    rig.run(Duration::from_secs(1));
    move_and_settle(&mut rig);
    assert_eq!(renders(&rig.sent()), 1);
    // 5: a delivery makes the next outage news again.
    rig.connected();
    rig.frame(8);
    rig.done();
    rig.sent();
    rig.fail(OFF);
    rig.sent();
    rig.fail(OFF);
    assert_eq!(messages(&rig).len(), 2);
}

/// Whether the context's epoch is answered, and how often the coordinator's preparing stage was
/// announced.
fn answered_and_announced(rig: &Rig) -> (bool, usize) {
    let answered = RenderContext::lock(&rig.ctx).remote.answered;
    let announced = rig
        .ui
        .stages
        .borrow()
        .iter()
        .filter(|stage| matches!(stage, Stage::PreparingRemote))
        .count();
    (answered, announced)
}

#[test]
fn the_answer_of_the_coordinator_stops_the_local_trace_once() {
    let mut rig = settled(LiveComputeTarget::RemoteOnly);
    rig.tick();
    let restarts = rig.restarts;
    assert!(RenderContext::lock(&rig.ctx).remote.active);
    assert_eq!(answered_and_announced(&rig), (false, 0));
    rig.sent();
    rig.connected();
    assert_eq!(answered_and_announced(&rig), (true, 1));
    rig.frame(8);
    rig.done();
    rig.sent();
    rig.connected();
    assert_eq!(answered_and_announced(&rig), (true, 1));
    rig.fail(OFF);
    rig.sent();
    rig.fail(OFF);
    rig.tick();
    assert_eq!(rig.restarts, restarts + 1);
    assert_eq!(
        messages(&rig).last().map(|(_, kind)| *kind),
        Some(MessageKind::Warning)
    );

    let mut silent = settled(LiveComputeTarget::RemoteOnly);
    silent.tick();
    let restarts = silent.restarts;
    silent.sent();
    silent.fail(OFF);
    silent.sent();
    silent.fail(OFF);
    silent.tick();
    assert_eq!(silent.flags(), (false, false));
    assert_eq!(silent.restarts, restarts, "it never stopped tracing");
}

#[test]
fn a_successful_test_connection_ends_the_pause() {
    let mut rig = settled(LiveComputeTarget::Both);
    rig.sent();
    rig.fail(OFF);
    rig.sent();
    rig.fail(OFF);
    let handle = RemoteOrchestratorHandle(Arc::clone(&rig.state));
    handle.reached("other:7878", "certs/studio", true);
    move_and_settle(&mut rig);
    assert!(rig.sent().is_empty(), "another coordinator");
    handle.reached("studio:7878", "certs/studio", true);
    rig.tick();
    assert!(rig.sent().is_empty(), "a resting picture is not restarted");
    move_and_settle(&mut rig);
    assert_eq!(renders(&rig.sent()), 1, "without waiting");
}
