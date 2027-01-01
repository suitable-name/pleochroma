use super::{
    super::testing::{RecordingUi, Rig},
    *,
};
use crate::{
    MainWindow,
    bridge::{
        export_thread::{SceneSnapshot, scene_state_for_job},
        remote::{
            handoff::HandoffState,
            remote_render::{self, Down, FailureCause, SentCommand},
        },
    },
    settings::{LiveTransfer, SettingsFile, SettingsPersister},
};
use std::{sync::Mutex, time::Duration};

/// A refused connection thread starts nothing: the local picture goes on as it was, the reason
/// is told once, and the next settle asks again.
#[test]
fn a_refused_connection_thread_leaves_the_local_picture_alone() {
    let mut rig = Rig::new(LiveComputeTarget::RemoteOnly, LiveTransfer::FullData);
    rig.ui.refuse("connect");
    rig.move_camera();
    rig.tick();
    let restarts = rig.restarts;
    rig.settle();
    rig.run(Duration::from_secs(2));

    assert_eq!(rig.flags(), (false, false));
    assert_eq!(rig.restarts, restarts, "the local picture was not restarted");
    assert!(lock(&rig.state).pending_guide_gen.is_none());
    assert_eq!(rig.machine(), HandoffState::Idle);
    assert!(lock(&rig.state).local_for.is_some());
    assert_eq!(
        *rig.ui.messages.borrow(),
        [(
            "The live picture could not be sent to the coordinator: the worker thread could not \
             be created (refused)."
                .to_owned(),
            MessageKind::Error
        )]
    );

    rig.move_camera();
    rig.settle();
    assert!(matches!(rig.sent().as_slice(), [SentCommand::Render(_)]));
}

/// A first chunk the coordinator cannot take leaves no lane, epoch or denoise result, and the
/// scene stays on this computer.
#[test]
fn a_failed_first_dispatch_leaves_no_lane_and_no_epoch() {
    let mut rig = Rig::new(LiveComputeTarget::Both, LiveTransfer::FullData);
    {
        let mut ctx = RenderContext::lock(&rig.ctx);
        ctx.width = 8192;
        ctx.height = 8192;
    }
    rig.move_camera();
    rig.settle();
    rig.run(Duration::from_secs(2));

    assert!(rig.sent().is_empty());
    assert!(!rig.has_lane());
    {
        let s = lock(&rig.state);
        assert!(s.lane_scene.is_none());
        assert!(s.last_denoised.is_none() && s.pending_denoise_gen.is_none());
        assert!(s.local_for.is_some());
        drop(s);
    }
    assert_eq!(rig.flags(), (false, false));
    assert_eq!(rig.machine(), HandoffState::Idle);
    assert_eq!(
        *rig.ui.messages.borrow(),
        [(
            "A picture of 8192x8192 pixels is too large to render on the coordinator. It \
             renders on this computer."
                .to_owned(),
            MessageKind::Info
        )]
    );
}

/// An orchestrator that can dispatch, with its context and the folder of its settings.
struct Lane {
    ctx: Arc<Mutex<RenderContext>>,
    state: Arc<Mutex<Orchestrator>>,
    snapshot: SceneSnapshot,
    worker: WorkerSettings,
    _temp: tempfile::TempDir,
}

impl Lane {
    fn new() -> Self {
        let temp = tempfile::tempdir().expect("a temporary settings folder");
        let settings = Arc::new(SettingsPersister::spawn(
            temp.path().join("settings.toml"),
            SettingsFile::default(),
        ));
        let ctx = Arc::new(Mutex::new(RenderContext::default()));
        let state = Arc::new(Mutex::new(Orchestrator::new(&ctx, &settings)));
        let snapshot = SceneSnapshot::capture(&ctx).expect("default resolves");
        let worker = WorkerSettings {
            address: "127.0.0.1:1".to_owned(),
            ..WorkerSettings::default()
        };
        Self {
            ctx,
            state,
            snapshot,
            worker,
            _temp: temp,
        }
    }

    /// The tick of this orchestrator against `ui`.
    fn tick<'a>(&'a self, ui: &'a dyn super::super::ui::TickUi) -> Tick<'a> {
        Tick {
            ui,
            render_ctx: &self.ctx,
            state: &self.state,
        }
    }

    /// Dispatches the first chunk of a new epoch of an `edge` x `edge` picture.
    fn dispatch(&self, edge: u32) -> (Arc<LiveEpoch>, bool) {
        let epoch = Arc::new(LiveEpoch::new(edge, edge, 100));
        {
            let mut s = lock(&self.state);
            s.live_lane = Some(LiveLane::new(Arc::clone(&epoch), true));
            s.lane_scene = Some(Arc::new(scene_state_for_job(&self.snapshot, edge, edge)));
            s.remote_connection = Some(
                remote_render::spawn_remote_connection(self.worker.clone(), || true)
                    .expect("the connection thread starts"),
            );
            s.current_request_id = None;
            s.remote_handle = None;
        }
        let ui = RecordingUi::default();
        let sent = dispatch_next_chunk(self.tick(&ui), Instant::now());
        (epoch, sent)
    }
}

/// A live dispatch whose frame cannot travel keeps no request: nothing is
/// claimed or current, the lane is finished and every sample is the local tracer's again. A
/// frame that fits is dispatched by the same call. The note the cutter sees is checked in the
/// real window (`ui_harness` scenario `remote_dispatch_refusal_note`).
#[test]
fn a_refused_claim_leaves_no_request_and_returns_its_samples() {
    let lane = Lane::new();

    let (refused, sent) = lane.dispatch(8192);
    assert!(!sent, "nothing went out");
    let s = lock(&lane.state);
    let request = s.current_request_id;
    let has_handle = s.remote_handle.is_some();
    let lane_finished = s.live_lane.as_ref().is_some_and(LiveLane::is_finished);
    drop(s);
    assert_eq!(request, None);
    assert!(!has_handle);
    assert!(lane_finished);
    assert_eq!(
        refused
            .claim_local(100)
            .map(|range| (range.first_sample(), range.samples())),
        Some((0, 8)),
        "the claimed chunk went back"
    );

    let (_fits, sent) = lane.dispatch(64);
    assert!(sent, "a frame that fits is dispatched");
    assert!(lock(&lane.state).current_request_id.is_some());
}

/// Samples that go back to the local tracer outside `apply_update` wake the render loop: a
/// refused claim, and a failed chunk with and without a lane.
#[test]
fn a_failed_chunk_outside_an_update_wakes_the_loop() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let lane = Lane::new();
        RenderContext::lock(&lane.ctx).dirty = false;
        let wake = Arc::clone(&RenderContext::lock(&lane.ctx).wake);
        let seen = wake.epoch();
        let (_epoch, sent) = lane.dispatch(8192);
        assert!(!sent);
        assert_eq!(wake.epoch(), seen + 1, "the refused claim");

        let ui = MainWindow::new().expect("a window");
        let fail = || {
            on_chunk_failed(
                lane.tick(&ui),
                99,
                FailureCause::Down(Down::NoAnswer),
                "The connection worker stopped.",
                Instant::now(),
            );
        };
        fail();
        assert_eq!(wake.epoch(), seen + 2, "a lane with another chunk");
        lock(&lane.state).live_lane = None;
        fail();
        assert_eq!(wake.epoch(), seen + 3, "no lane");
    });
}
