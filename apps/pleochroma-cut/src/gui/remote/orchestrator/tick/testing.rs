//! The tick without a window: [`RecordingUi`] notes what the tick tells the window, and [`Rig`]
//! drives the tick with its own clock and answers its requests as a coordinator would.

use super::{
    display_frame::{DisplayJob, decode, land_picture},
    poll::poll_tick,
    redraw::{RedrawJob, draw, show},
    settle::{SceneAnswer, SceneQuestion, land_scene, read_scene},
    state::{Orchestrator, lock},
    ui::{LiveState, RemotePicture, Tick, TickUi},
    update::{RemoteRedraw, is_combining, land},
};
use crate::{
    MainWindow,
    bridge::{
        pixel_buffer::Pixels,
        remote::{
            handoff::HandoffState,
            live_lane::LiveLane,
            remote_render::{
                FailureCause, RemoteConnectionHandle, RemoteUpdate, SentCommand, SentQueue,
                SentRender,
            },
        },
        render_thread::{RenderContext, progress::Stage},
        sample_cursor::LiveEpoch,
    },
    gui::{latest_worker::Refused, messages::MessageKind},
    settings::{
        LiveComputeTarget, LiveTransfer, RemoteEndpoint, SettingsFile, SettingsPersister,
        WorkerSettings,
    },
};
use glam::Vec3;
use pleochroma_net::{
    client::{Accumulator, ConnectionInfo, PeerServices},
    messages::{
        Backend, DisplayEncoding, DisplayFrameHeader, FrameHeader, LostLight, PayloadEncoding,
        RenderCapability, StreamEvent,
    },
    radiance,
};
use slint::Weak;
use std::{
    cell::{Cell, RefCell},
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, Instant},
};

/// The edge of the rig's picture in pixels.
const EDGE: u32 = 4;
/// The number of pixels of that picture.
const PIXELS: usize = 16;
/// What the timer of the app waits between two ticks.
const STEP: Duration = Duration::from_millis(100);

/// A window that only notes what the tick tells it.
#[derive(Default)]
pub(super) struct RecordingUi {
    pub(super) messages: RefCell<Vec<(String, MessageKind)>>,
    pub(super) labels: RefCell<Vec<Option<String>>>,
    pub(super) stages: RefCell<Vec<Stage>>,
    pub(super) live_states: RefCell<Vec<LiveState>>,
    pub(super) pictures: RefCell<Vec<(u64, Pixels)>>,
    /// The newest redraw job that was not yet run, as the one-slot mailbox keeps it.
    pub(super) redraw: RefCell<Option<RedrawJob>>,
    /// The newest decode job that was not yet run.
    pub(super) display: RefCell<Option<DisplayJob>>,
    /// The command queue of every connection the tick has started.
    queues: RefCell<Vec<SentQueue>>,
    refusals: RefCell<Vec<&'static str>>,
    /// How many scene questions were taken.
    pub(super) questions: Cell<u32>,
    /// How often the window was told that the endpoint changed.
    pub(super) endpoint_changes: Cell<u32>,
    /// The newest scene question that was not yet read.
    question: RefCell<Option<SceneQuestion>>,
}

impl RecordingUi {
    /// Makes the next call of `what` fail.
    pub(super) fn refuse(&self, what: &'static str) {
        self.refusals.borrow_mut().push(what);
    }

    /// The newest scene question that was not yet read, for a test that hands it on itself.
    pub(super) fn take_question(&self) -> Option<SceneQuestion> {
        self.question.borrow_mut().take()
    }

    fn refused(&self, what: &str) -> bool {
        let mut refusals = self.refusals.borrow_mut();
        let at = refusals.iter().position(|refusal| *refusal == what);
        at.map(|at| refusals.remove(at)).is_some()
    }
}

impl TickUi for RecordingUi {
    fn handle(&self) -> Weak<MainWindow> {
        Weak::default()
    }

    fn message(&self, text: &str, kind: MessageKind) {
        self.messages.borrow_mut().push((text.to_owned(), kind));
    }

    fn endpoint_changed(&self, _endpoint: Option<&RemoteEndpoint>) {
        self.endpoint_changes.set(self.endpoint_changes.get() + 1);
    }

    fn served_by(&self, label: Option<&str>) {
        self.labels.borrow_mut().push(label.map(str::to_owned));
    }

    fn live_state(&self, state: &LiveState) {
        self.live_states.borrow_mut().push(*state);
    }

    fn progress(&self, stage: &Stage, _generation: u64, _completed: u32, _target: u32) {
        self.stages.borrow_mut().push(stage.clone());
    }

    fn picture(&self, _ctx: &Mutex<RenderContext>, picture: RemotePicture) {
        let RemotePicture { generation, pixels } = picture;
        self.pictures.borrow_mut().push((generation, pixels));
    }

    fn draw(&self, _tick: Tick<'_>, job: RedrawJob) -> Result<(), Refused<RedrawJob>> {
        if self.refused("draw") {
            return Err(Refused {
                request: Box::new(job),
                error: std::io::Error::other("refused"),
            });
        }
        *self.redraw.borrow_mut() = Some(job);
        Ok(())
    }

    fn decode(&self, _tick: Tick<'_>, job: DisplayJob) -> Result<(), Refused<DisplayJob>> {
        if self.refused("decode") {
            return Err(Refused {
                request: Box::new(job),
                error: std::io::Error::other("refused"),
            });
        }
        *self.display.borrow_mut() = Some(job);
        Ok(())
    }

    fn connect(
        &self,
        worker: WorkerSettings,
        _is_current: Box<dyn Fn() -> bool + Send + Sync>,
    ) -> std::io::Result<RemoteConnectionHandle> {
        if self.refused("connect") {
            return Err(std::io::Error::other("refused"));
        }
        let (connection, queue) = RemoteConnectionHandle::unserved(worker);
        self.queues.borrow_mut().push(queue);
        Ok(connection)
    }

    fn read_scene(
        &self,
        _tick: Tick<'_>,
        question: SceneQuestion,
    ) -> Result<(), Refused<SceneQuestion>> {
        if self.refused("scene") {
            return Err(Refused {
                request: Box::new(question),
                error: std::io::Error::other("refused"),
            });
        }
        self.questions.set(self.questions.get() + 1);
        *self.question.borrow_mut() = Some(question);
        Ok(())
    }
}

/// The newest render request the rig has seen.
struct Asked {
    request_id: u32,
    first_sample: u32,
    samples: u32,
    accumulator: Arc<Mutex<Accumulator>>,
}

/// One orchestrator with a configured remote, a small picture and a clock of its own.
pub(super) struct Rig {
    pub(super) ui: RecordingUi,
    pub(super) ctx: Arc<Mutex<RenderContext>>,
    pub(super) state: Arc<Mutex<Orchestrator>>,
    pub(super) settings: Arc<SettingsPersister>,
    pub(super) now: Instant,
    /// How often the render loop restarted its picture.
    pub(super) restarts: u32,
    newest: Option<Asked>,
    /// The request whose accumulator was started.
    started: Option<u32>,
    /// The read scene that has not landed yet.
    answer: Option<SceneAnswer>,
    /// The test reads and lands the scenes itself.
    holding_scenes: bool,
    _temp: tempfile::TempDir,
}

impl Rig {
    pub(super) fn new(target: LiveComputeTarget, transfer: LiveTransfer) -> Self {
        let temp = tempfile::tempdir().expect("a temporary settings folder");
        let mut file = SettingsFile::default();
        let mut endpoint = RemoteEndpoint::new(WorkerSettings {
            name: "Studio PC".to_owned(),
            address: "studio:7878".to_owned(),
            cert_dir: "certs/studio".to_owned(),
            ..WorkerSettings::default()
        });
        endpoint.live_transfer = transfer;
        file.settings.remote = Some(endpoint);
        let settings = Arc::new(SettingsPersister::spawn(
            temp.path().join("settings.toml"),
            file,
        ));
        let ctx = Arc::new(Mutex::new(RenderContext {
            width: EDGE,
            height: EDGE,
            live_compute_target: target,
            target_samples: 64,
            ..RenderContext::default()
        }));
        RenderContext::lock(&ctx).switches.denoise_enabled = false;
        let state = Arc::new(Mutex::new(Orchestrator::new(&ctx, &settings)));
        Self {
            ui: RecordingUi::default(),
            ctx,
            state,
            settings,
            restarts: 0,
            newest: None,
            started: None,
            answer: None,
            holding_scenes: false,
            _temp: temp,
            now: Instant::now(),
        }
    }

    pub(super) fn tick_parts(&self) -> Tick<'_> {
        Tick {
            ui: &self.ui,
            render_ctx: &self.ctx,
            state: &self.state,
        }
    }

    /// One timer tick, 100 ms later, and a frame of the render loop.
    pub(super) fn tick(&mut self) {
        self.now += STEP;
        poll_tick(self.tick_parts(), &self.settings, self.now);
        if !self.holding_scenes {
            self.read_held();
            self.land_held();
        }
        self.loop_frame();
    }

    /// Stops or lets the ticks read and land the scenes they ask for.
    pub(super) fn hold_scenes(&mut self, hold: bool) {
        self.holding_scenes = hold;
    }

    /// What the worker does with a question.
    pub(super) fn read_held(&mut self) {
        let question = self.ui.question.borrow_mut().take();
        if let Some(question) = question {
            self.answer = Some(read_scene(&question));
        }
    }

    /// What the event loop does with the worker's answer.
    pub(super) fn land_held(&mut self) {
        if let Some(answer) = self.answer.take() {
            land_scene(self.tick_parts(), answer, self.now);
        }
    }

    /// Runs the jobs kept at the doors, as the workers and the event loop would.
    pub(super) fn run_jobs(&self) {
        let job = self.ui.redraw.borrow_mut().take();
        if let Some(job) = job
            && let Some(drawn) = draw(&job)
        {
            show(self.tick_parts(), drawn);
        }
        let job = self.ui.display.borrow_mut().take();
        if let Some(job) = job {
            let outcome = decode(&job);
            land_picture(self.tick_parts(), job.into_decoded(outcome), self.now);
        }
    }

    /// What the render loop does with the context.
    fn loop_frame(&mut self) {
        let mut ctx = RenderContext::lock(&self.ctx);
        if !ctx.dirty {
            return;
        }
        ctx.dirty = false;
        self.restarts += 1;
        let generation = ctx.scene_generation();
        if ctx
            .live_epoch
            .as_ref()
            .is_some_and(|epoch| epoch.scene_generation() != generation)
        {
            ctx.clear_remote_state();
        }
    }

    /// Ticks through `duration`.
    pub(super) fn run(&mut self, duration: Duration) {
        let end = self.now + duration;
        while self.now < end {
            self.tick();
        }
    }

    pub(super) fn move_camera(&self) {
        RenderContext::lock(&self.ctx).yaw += 0.1;
    }

    pub(super) fn edit_scene(&self) {
        let mut ctx = RenderContext::lock(&self.ctx);
        ctx.exposure += 0.5;
        ctx.dirty = true;
    }

    /// Ticks until the view is neither previewing nor cancelled.
    pub(super) fn settle(&mut self) {
        loop {
            self.tick();
            if !matches!(
                self.machine(),
                HandoffState::Previewing | HandoffState::Cancelled
            ) {
                break;
            }
        }
    }

    /// How many connections the tick has started.
    pub(super) fn connections(&self) -> usize {
        self.ui.queues.borrow().len()
    }

    /// Closes the queue of connection `number` (the first is 1), as its thread does when it
    /// ends.
    pub(super) fn close_connection(&self, number: usize) {
        self.ui.queues.borrow()[number - 1].close();
    }

    /// Whether the queue of connection `number` still takes commands.
    pub(super) fn connection_is_open(&self, number: usize) -> bool {
        self.ui.queues.borrow()[number - 1].is_open()
    }

    /// All commands sent since the last call.
    pub(super) fn sent(&mut self) -> Vec<SentCommand> {
        let commands: Vec<SentCommand> = self
            .ui
            .queues
            .borrow()
            .iter()
            .flat_map(SentQueue::take)
            .collect();
        for command in &commands {
            if let SentCommand::Render(render) = command {
                self.remember(render);
            }
        }
        commands
    }

    fn remember(&mut self, render: &SentRender) {
        self.newest = Some(Asked {
            request_id: render.request.request_id,
            first_sample: render.request.first_sample,
            samples: render.request.samples,
            accumulator: Arc::clone(&render.accumulator),
        });
    }

    fn newest(&self) -> &Asked {
        self.newest.as_ref().expect("a render was sent")
    }

    /// Lands `update` as the event loop would.
    fn deliver(&self, update: RemoteUpdate) {
        let revision = lock(&self.state).endpoint_revision;
        land(
            self.tick_parts(),
            RemoteRedraw {
                revision,
                update,
                width: EDGE,
                height: EDGE,
                chunk_accumulator: Arc::clone(&self.newest().accumulator),
            },
            self.now,
        );
    }

    /// The coordinator accepted the newest request.
    pub(super) fn connected(&mut self) {
        let (request_id, first_sample, samples) = {
            let asked = self.newest();
            (asked.request_id, asked.first_sample, asked.samples)
        };
        if self.started != Some(request_id) {
            self.newest()
                .accumulator
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .begin_request_for_range(request_id, first_sample, samples);
            self.started = Some(request_id);
        }
        let info = ConnectionInfo {
            protocol_version: 0,
            build_hash: [0; 8],
            render: Some(RenderCapability {
                backend: Backend::Coordinator {
                    workers: 2,
                    threads: 16,
                    gpus: 0,
                },
                max_pixels: u32::MAX,
                min_cadence_ms: 0,
                hdr: false,
            }),
            services: PeerServices {
                library: false,
                tilt_curves: false,
                zoning: false,
            },
            payload_encoding: PayloadEncoding::Raw,
            source_hashes_differ: false,
        };
        self.deliver(RemoteUpdate::Connected { request_id, info });
    }

    /// `n` further samples of the newest request arrived.
    pub(super) fn frame(&self, n: u32) {
        let asked = self.newest();
        let request_id = asked.request_id;
        let samples_done = {
            let mut accumulator = asked
                .accumulator
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            let bytes = radiance::encode(&[Vec3::ONE; PIXELS]);
            let header = FrameHeader::for_payload_sized(
                request_id,
                asked.first_sample,
                n,
                (EDGE, EDGE),
                &bytes,
            );
            accumulator
                .apply(&StreamEvent::Frame(header), Some(&bytes))
                .expect("the frame applies");
            accumulator.samples_done()
        };
        if !is_combining(&self.ctx) {
            self.deliver(RemoteUpdate::Frame {
                request_id,
                samples_done,
            });
        }
    }

    /// A finished picture of `n` samples arrived.
    pub(super) fn picture(&self, n: u32) {
        let asked = self.newest();
        let request_id = asked.request_id;
        let png = pleochroma_net::display::encode_rgba8(
            DisplayEncoding::Png,
            EDGE,
            EDGE,
            &[9_u8; PIXELS * 4],
        )
        .expect("the picture encodes");
        let header = DisplayFrameHeader {
            request_id,
            samples_done: n,
            width: EDGE,
            height: EDGE,
            encoding: DisplayEncoding::Png,
            payload_len: u32::try_from(png.len()).expect("a small PNG"),
            lost: LostLight::NONE,
        };
        asked
            .accumulator
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .apply(&StreamEvent::DisplayFrame(header), Some(&png))
            .expect("the picture applies");
        self.deliver(RemoteUpdate::DisplayFrame {
            request_id,
            samples_done: n,
        });
    }

    /// Ends the newest request as the connection does: the merge first, then the update.
    fn end(&self, update: RemoteUpdate) {
        let epoch = lock(&self.state)
            .live_lane
            .as_ref()
            .map(|lane| Arc::clone(lane.epoch()));
        // A lane that was let go has no sum left to merge into.
        if let Some(epoch) = epoch {
            epoch.merge_chunk(&self.newest().accumulator);
        }
        self.deliver(update);
    }

    pub(super) fn done(&self) {
        self.end(RemoteUpdate::Done {
            request_id: self.newest().request_id,
            cancelled: false,
        });
    }

    pub(super) fn cancelled(&self) {
        self.end(RemoteUpdate::Done {
            request_id: self.newest().request_id,
            cancelled: true,
        });
    }

    pub(super) fn fail(&self, cause: FailureCause) {
        self.end(RemoteUpdate::Failed {
            request_id: self.newest().request_id,
            cause,
            message: "boom".to_owned(),
        });
    }

    /// Answers every request in full until the lane is finished.
    pub(super) fn finish(&mut self) {
        for _ in 0..100 {
            self.sent();
            self.connected();
            let asked = self.newest();
            let traced = asked
                .accumulator
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .samples_done();
            let rest = asked.samples - traced;
            if rest > 0 {
                self.frame(rest);
            }
            self.done();
            self.run_jobs();
            self.tick();
            if self.lane_finished() {
                return;
            }
        }
        assert!(self.lane_finished(), "the lane never finished");
    }

    /// The epoch of the live lane.
    pub(super) fn epoch(&self) -> Arc<LiveEpoch> {
        lock(&self.state)
            .live_lane
            .as_ref()
            .map(|lane| Arc::clone(lane.epoch()))
            .expect("a live lane")
    }

    pub(super) fn lane_finished(&self) -> bool {
        lock(&self.state)
            .live_lane
            .as_ref()
            .is_some_and(LiveLane::is_finished)
    }

    pub(super) fn has_lane(&self) -> bool {
        lock(&self.state).live_lane.is_some()
    }

    pub(super) fn machine(&self) -> HandoffState {
        lock(&self.state).handoff.state()
    }

    /// `(remote.active, an epoch is installed)` of the context.
    pub(super) fn flags(&self) -> (bool, bool) {
        let ctx = RenderContext::lock(&self.ctx);
        (ctx.remote.active, ctx.live_epoch.is_some())
    }
}
