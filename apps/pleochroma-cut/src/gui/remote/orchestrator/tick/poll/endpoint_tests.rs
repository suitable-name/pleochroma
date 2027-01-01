use super::{
    super::{state::Notice, testing::Rig},
    *,
};
use crate::{
    bridge::{
        remote::remote_render::{RemoteConnectionHandle, SentCommand, SentRender},
        sample_cursor::LiveEpoch,
    },
    settings::{LiveTransfer, SettingsFile},
};

const UNREACHABLE: &str = "Studio PC cannot be reached. This computer renders the live picture. \
                           Test Connection in File > Remote Rendering... says why.";

/// The one render request among `sent`.
fn only_render(sent: &[SentCommand]) -> &SentRender {
    match sent {
        [SentCommand::Render(render)] => render,
        _ => panic!("one render, not {} commands", sent.len()),
    }
}

/// Saves `next` as the remote endpoint and waits for the writer.
fn commit(rig: &Rig, revision: u64, next: Option<RemoteEndpoint>) {
    let (ack, answer) = std::sync::mpsc::channel();
    rig.settings
        .commit_remote(revision, next, move |result| ack.send(result).unwrap());
    answer.recv().unwrap().unwrap();
}

/// A `RemoteOnly` rig with a request in flight on its first connection.
fn in_flight() -> Rig {
    let mut rig = Rig::new(LiveComputeTarget::RemoteOnly, LiveTransfer::FullData);
    rig.move_camera();
    rig.settle();
    assert_eq!(rig.sent().len(), 1);
    rig
}

/// [`in_flight`] whose request was accepted and has two samples.
fn streaming() -> Rig {
    let mut rig = in_flight();
    rig.connected();
    rig.frame(2);
    rig
}

#[test]
fn a_saved_endpoint_retires_the_connection_and_the_next_request_uses_the_new_one() {
    let mut rig = Rig::new(LiveComputeTarget::RemoteOnly, LiveTransfer::FullData);
    assert!(lock(&rig.state).health.gave_up(Down::NoAnswer, rig.now));
    rig.run(Duration::from_secs(6));
    rig.move_camera();
    rig.settle();
    assert!(!rig.sent().is_empty(), "a request is in flight");
    assert_eq!(rig.connections(), 1);
    assert!(lock(&rig.state).health.cause().is_some());

    let (revision, endpoint) = rig.settings.remote_snapshot();
    let mut endpoint = endpoint.expect("a configured remote");
    endpoint.connection.cert_dir = "certs/new".to_owned();
    commit(&rig, revision, Some(endpoint));
    // The scene the new epoch asks for is held, so the tick ends before it is dispatched.
    rig.hold_scenes(true);
    rig.tick();

    assert!(!rig.connection_is_open(1));
    {
        let s = lock(&rig.state);
        assert!(s.remote_connection.is_none());
        assert!(s.live_lane.is_none());
        assert!(s.health.cause().is_none());
        drop(s);
    }
    assert!(!rig.flags().1, "no epoch");
    assert_eq!(rig.ui.endpoint_changes.get(), 1);

    rig.hold_scenes(false);
    rig.run(Duration::from_secs(1));
    assert_eq!(rig.connections(), 2);
    assert_eq!(
        lock(&rig.state)
            .remote_connection
            .as_ref()
            .map(|connection| connection.worker().cert_dir.clone()),
        Some("certs/new".to_owned())
    );
    let sent = rig.sent();
    assert_eq!(only_render(&sent).request.worker.cert_dir, "certs/new");
    rig.run(Duration::from_secs(1));
    assert_eq!(rig.connections(), 2);
}

#[test]
fn a_dead_connection_fails_its_chunk_and_the_next_one_goes_on() {
    let mut rig = streaming();
    rig.close_connection(1);
    rig.tick();

    assert_eq!(rig.connections(), 2);
    assert!(
        lock(&rig.state)
            .remote_connection
            .as_ref()
            .is_some_and(RemoteConnectionHandle::is_open)
    );
    let sent = rig.sent();
    let request = &only_render(&sent).request;
    assert_eq!((request.first_sample, request.samples), (0, 8));
    assert_eq!(rig.epoch().remote_done(), 0);
    assert!(rig.ui.messages.borrow().is_empty());
}

/// Both ways of giving up end the same: nothing remote is left and the reason is told once.
fn assert_given_up(rig: &mut Rig, connections: usize) {
    assert_eq!(rig.machine(), HandoffState::Idle);
    assert!(!rig.flags().1, "no epoch");
    assert!(!rig.has_lane());
    assert_eq!(
        *rig.ui.messages.borrow(),
        [(UNREACHABLE.to_owned(), MessageKind::Warning)]
    );
    rig.run(Duration::from_secs(1));
    assert!(rig.sent().is_empty());
    assert_eq!(rig.connections(), connections);
}

#[test]
fn a_connection_that_keeps_dying_gives_up() {
    let mut rig = streaming();
    rig.close_connection(1);
    rig.tick();
    rig.close_connection(2);
    rig.tick();
    assert_given_up(&mut rig, 2);

    let mut refused = streaming();
    refused.ui.refuse("connect");
    refused.close_connection(1);
    refused.tick();
    assert_given_up(&mut refused, 1);
}

#[test]
fn a_connection_that_dies_between_chunks_is_replaced_only_for_a_lane_with_work() {
    let mut rig = in_flight();
    rig.connected();
    rig.frame(4);
    RenderContext::lock(&rig.ctx).suspend.paused = true;
    rig.tick();
    assert!(matches!(rig.sent().as_slice(), [SentCommand::Cancel(1)]));
    rig.cancelled();
    rig.close_connection(1);
    rig.tick();
    assert_eq!(rig.connections(), 2);
    assert!(rig.sent().is_empty(), "nothing while paused");
    RenderContext::lock(&rig.ctx).suspend.paused = false;
    rig.tick();
    let sent = rig.sent();
    assert_eq!(only_render(&sent).request.first_sample, 4);

    let mut finished = in_flight();
    finished.finish();
    finished.close_connection(1);
    finished.tick();
    assert!(lock(&finished.state).remote_connection.is_none());
    assert_eq!(finished.connections(), 1);
    assert!(finished.flags().1, "the epoch stays");
    assert!(finished.ui.messages.borrow().is_empty());

    let mut retired = in_flight();
    let (revision, old) = retired.settings.remote_snapshot();
    commit(&retired, revision, Some(endpoint("replacement")));
    retired.close_connection(1);
    replace_dead_connection(retired.tick_parts(), old.as_ref(), retired.now);
    assert!(
        lock(&retired.state)
            .remote_connection
            .as_ref()
            .is_some_and(|connection| !connection.is_open()),
        "the dead handle is left for the endpoint change"
    );
    assert!(retired.has_lane());
    assert_eq!(retired.connections(), 1);
    assert!(retired.sent().is_empty());
}

#[test]
fn same_mode_replacement_rejects_late_updates_and_clears_endpoint_refusals() {
    check_live_invalidation(Some(endpoint("replacement")));
}

#[test]
fn removing_an_active_worker_releases_its_lane_and_cached_connection() {
    check_live_invalidation(None);
}

fn endpoint(name: &str) -> RemoteEndpoint {
    RemoteEndpoint::new(crate::settings::WorkerSettings {
        name: name.into(),
        address: format!("{name}:7878"),
        cert_dir: format!("worker-certs/{name}"),
        ..Default::default()
    })
}

fn check_live_invalidation(next: Option<RemoteEndpoint>) {
    let temp = tempfile::tempdir().unwrap();
    let old = endpoint("previous");
    let mut settings = SettingsFile::default();
    settings.settings.remote = Some(old.clone());
    let writer = Arc::new(SettingsPersister::spawn(
        temp.path().join("settings.toml"),
        settings,
    ));
    let ctx = Arc::new(Mutex::new(RenderContext::default()));
    let mut orchestrator = Orchestrator::new(&ctx, &writer);
    let epoch = Arc::new(LiveEpoch::new(1, 1, 20).for_scene(11));
    let mut lane = LiveLane::new(Arc::clone(&epoch), true);
    assert!(lane.next_chunk(17, Instant::now()).is_some());
    orchestrator.live_lane = Some(lane);
    orchestrator.current_request_id = Some(17);
    orchestrator.local_for = Some(DispatchKey {
        endpoint_revision: 0,
        scene_generation: 11,
        mode: LiveComputeTarget::Both,
    });
    orchestrator.notices.set(Notice::DisplayOnlyRefused, true);
    orchestrator.remote_hdr = Some(false);
    orchestrator.remote_zoning = Some(false);
    orchestrator.remote_connection = Some(RemoteConnectionHandle::unserved(old.connection).0);
    {
        let mut context = RenderContext::lock(&ctx);
        context.remote.active = true;
        context.live_epoch = Some(epoch);
    }
    let state = Arc::new(Mutex::new(orchestrator));
    assert!(lock(&state).accepts_update(0, 17));
    let (ack, result) = std::sync::mpsc::channel();
    writer.commit_remote(0, next, move |res| ack.send(res).unwrap());
    // Every commit is answered, also when the writer is gone, so this needs no limit.
    let revision = result.recv().unwrap().unwrap();
    assert!(!lock(&state).accepts_update(0, 17));

    assert!(invalidate_endpoint(&ctx, &state, revision));
    {
        let state = lock(&state);
        assert!(state.live_lane.is_none());
        assert!(state.remote_connection.is_none());
        assert!(state.local_for.is_none());
        assert!(state.remote_hdr.is_none());
        assert!(state.remote_zoning.is_none());
        assert!(!state.notices.is_set(Notice::DisplayOnlyRefused));
        assert!(!state.accepts_update(0, 17));
        drop(state);
    }
    let context = RenderContext::lock(&ctx);
    assert!(!context.remote.active);
    assert!(context.live_epoch.is_none());
    assert!(context.dirty);
    drop(context);
}
