//! The render parts of a running `serve` that start when the own lane first needs them.
//!
//! The own lane can be switched on while the coordinator runs, also when `serve` started with
//! render off. What only a lane that renders needs is therefore made at that moment and not at
//! start:
//!
//! - the durable job service and its executor (`jobs`, `admin`): jobs exist from the first
//!   switch-on, and stay (finished jobs, their pictures, the list) when the lane goes off again;
//! - the GPU stream hub of preview batches ([`BatchSetup::refresh`]);
//! - the hybrid CPU/GPU calibration and the shader warm-up, once per GPU backend, on a thread of
//!   their own so the change that switched the lane on does not wait for them.
//!
//! [`LiveRender::lane_changed`] is the one entry: `serve` calls it at start (when the lane is on)
//! and after every change of the lane. While the lane has never been on, no job service exists:
//! `jobs()` and `admin()` answer `None` and the job requests are refused as without render.

use super::{stream_hub::BatchSetup, warmup, worker_side};
use crate::{
    assets::AssetCache,
    blocks::{lock::lock, thread_start::spawn_named},
    cli::ComputeMode,
    control::{api::ControlState, jobs::JobAdmin, renders::RenderBook},
    coordinator::{OwnLaneSlot, OwnLaneState},
    jobs::{JobService, RenderLane},
};
use pleochroma::renderer::gpu_backend::GpuBackend;
use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Instant,
};

/// Opens the durable job service and starts its executor with `start`.
///
/// The status warning line ("durable jobs unavailable: ...") when the service cannot be opened
/// or its executor cannot be started: a service without an executor would accept jobs that
/// nothing runs, so the job requests are refused in plain words instead (the next change of the
/// lane tries again), and the line says why.
fn open_running_service(
    anchor: &std::path::Path,
    assets: Option<Arc<AssetCache>>,
    start: impl FnOnce(&Arc<JobService>) -> std::io::Result<()>,
) -> Result<Arc<JobService>, String> {
    let service = JobService::open_configured(anchor, assets)?;
    start(&service).map_err(|error| {
        let line = format!(
            "durable jobs unavailable: the job executor did not start ({error}); job requests \
             are refused until it does"
        );
        tracing::warn!("pleochroma-worker serve: {line}");
        line
    })?;
    Ok(service)
}

/// The job service as far as it is open.
#[derive(Default)]
struct JobsPart {
    /// The service and the admin view over it, once opened.
    admin: Option<Arc<JobAdmin>>,
    /// Why the job service could not be opened or started, as the status warning line; `None`
    /// while it is open or has not been tried.
    unavailable: Option<String>,
    /// The control layer the job events go to, once it exists.
    control: Option<ControlState>,
    /// Shutdown began: nothing is opened any more.
    closed: bool,
}

/// What the warm-up and the calibration did.
#[derive(Default)]
struct WarmPart {
    /// The backend (its address) and whether the lane is hybrid, as last warmed.
    key: Option<(usize, bool)>,
    handle: Option<Arc<dyn WarmRun>>,
    closed: bool,
}

/// One running shader warm-up as far as the live parts need it: cancelling it and waiting for
/// its end. [`warmup::Handle`] is the real one; a test brings its own, so the restart logic is
/// checked without a GPU.
trait WarmRun: Send + Sync {
    /// Asks the warm-up to stop after its current step.
    fn cancel(&self);
    /// Waits until `end` for the warm-up to have ended; `true` when it did.
    fn wait_ended(&self, end: Instant) -> bool;
}

impl WarmRun for warmup::Handle {
    fn cancel(&self) {
        Self::cancel(self);
    }

    fn wait_ended(&self, end: Instant) -> bool {
        Self::wait_ended(self, end)
    }
}

/// Starts the warm-up on a backend; `None` when there is nothing to warm up.
type WarmStart = Box<dyn Fn(&Arc<GpuBackend>) -> Option<Arc<dyn WarmRun>> + Send + Sync>;

/// See the module documentation.
pub struct LiveRender {
    /// The library path the job folder is placed next to.
    db_path: PathBuf,
    assets: Option<Arc<AssetCache>>,
    own: Arc<OwnLaneSlot>,
    batch: Arc<BatchSetup>,
    jobs: Mutex<JobsPart>,
    warm: Mutex<WarmPart>,
    /// The renders this `serve` lists, reporting its warm-up. The warm-up state is this
    /// `serve`'s own, never shared with another coordinator of the process.
    renders: Arc<RenderBook>,
    /// How a warm-up starts: the tracker's own `start_in`, or a double in a test.
    start_warmup: WarmStart,
}

impl LiveRender {
    /// The parts of a `serve` whose own lane is `own`; nothing is opened yet. `preparing` holds
    /// the `PREPARING` counts of the computers joined to this coordinator (its worker registry's
    /// [`preparing_counts`](crate::coordinator::Registry::preparing_counts), or a fresh set when
    /// it has no worker port).
    #[must_use]
    pub fn new(
        db_path: PathBuf,
        assets: Option<Arc<AssetCache>>,
        own: Arc<OwnLaneSlot>,
        batch: Arc<BatchSetup>,
        preparing: Arc<warmup::RemotePreparing>,
    ) -> Arc<Self> {
        Self::with_tracker(
            db_path,
            assets,
            own,
            batch,
            warmup::Tracker::with_remote(preparing),
        )
    }

    /// [`Self::new`] on the warm-up state `tracker`.
    fn with_tracker(
        db_path: PathBuf,
        assets: Option<Arc<AssetCache>>,
        own: Arc<OwnLaneSlot>,
        batch: Arc<BatchSetup>,
        tracker: Arc<warmup::Tracker>,
    ) -> Arc<Self> {
        let for_start = Arc::clone(&tracker);
        let start: WarmStart = Box::new(move |gpu| {
            warmup::start_in(&for_start, Arc::clone(gpu), "serve")
                .map(|handle| Arc::new(handle) as Arc<dyn WarmRun>)
        });
        Self::with_start(db_path, assets, own, batch, tracker, start)
    }

    /// [`Self::with_tracker`] with the warm-up start as a parameter.
    fn with_start(
        db_path: PathBuf,
        assets: Option<Arc<AssetCache>>,
        own: Arc<OwnLaneSlot>,
        batch: Arc<BatchSetup>,
        tracker: Arc<warmup::Tracker>,
        start_warmup: WarmStart,
    ) -> Arc<Self> {
        Arc::new(Self {
            start_warmup,
            db_path,
            assets,
            own,
            batch,
            jobs: Mutex::new(JobsPart::default()),
            warm: Mutex::new(WarmPart::default()),
            renders: RenderBook::new(tracker),
        })
    }

    /// The renders of this `serve` and its warm-up: the status reads them, and its connection
    /// threads bind to the book when they start.
    #[must_use]
    pub const fn renders(&self) -> &Arc<RenderBook> {
        &self.renders
    }

    /// The job service: `None` until the own lane has been on once (or when its folder cannot
    /// be opened).
    #[must_use]
    pub fn jobs(&self) -> Option<Arc<JobService>> {
        lock(&self.jobs)
            .admin
            .as_ref()
            .map(|admin| Arc::clone(admin.service()))
    }

    /// Why durable jobs are unavailable, as the status warning line ("durable jobs unavailable:
    /// ..."): the last try to open the service failed and no later one has succeeded. `None`
    /// while the service is open and before the own lane has first been on.
    #[must_use]
    pub fn jobs_unavailable(&self) -> Option<String> {
        lock(&self.jobs).unavailable.clone()
    }

    /// Every owner's jobs, for the coordinator window; present when the job service is.
    #[must_use]
    pub fn admin(&self) -> Option<Arc<JobAdmin>> {
        lock(&self.jobs).admin.clone()
    }

    /// The control layer exists: job events go to its activity feed, those of a service that is
    /// already open and of the one that opens later.
    pub fn attach_control(&self, control: &ControlState) {
        let mut part = lock(&self.jobs);
        part.control = Some(control.clone());
        if let Some(admin) = &part.admin {
            worker_side::publish_job_events(admin.service(), control);
        }
    }

    /// The own lane is as it is now (it just started on, or changed): the parts it needs are
    /// made when they do not exist yet, and the stream hub follows its engines.
    ///
    /// `at_start` lets the hybrid calibration finish before this returns, so the first request
    /// does not pay for its probe; a later change leaves it to a thread of its own.
    pub fn lane_changed(self: &Arc<Self>, at_start: bool) {
        let lane = self.own.state();
        let setup = &lane.setup;
        self.batch
            .refresh(&setup.gpu, setup.compute_mode, lane.enabled);
        if lane.enabled {
            self.ensure_jobs();
            self.warm(&lane, at_start);
        }
    }

    /// Opens the durable job service and starts its executor, once.
    ///
    /// The executor asks the own lane before every job, so it takes none while the lane is off
    /// and uses the engines and threads the lane has then.
    fn ensure_jobs(&self) {
        let mut part = lock(&self.jobs);
        if part.closed || part.admin.is_some() {
            return;
        }
        let own = Arc::clone(&self.own);
        let lane = move || {
            let lane = own.current()?;
            Some(RenderLane {
                prefer_gpu: lane.compute_mode != ComputeMode::OnlyCpu,
                gpu: lane.gpu,
                threads: lane.threads,
            })
        };
        let service = match open_running_service(&self.db_path, self.assets.clone(), |service| {
            service.start_executor_following(lane)
        }) {
            Ok(service) => service,
            Err(reason) => {
                part.unavailable = Some(reason);
                return;
            }
        };
        part.unavailable = None;
        if let Some(control) = &part.control {
            worker_side::publish_job_events(&service, control);
        }
        part.admin = Some(Arc::new(JobAdmin::new(service)));
    }

    /// Calibrates the hybrid split and builds the shader kernels for a lane that uses a GPU,
    /// once per backend. The calibration is the slow part, so after the start it runs on a
    /// thread named `lane-warmup`.
    fn warm(self: &Arc<Self>, lane: &OwnLaneState, at_start: bool) {
        let setup = &lane.setup;
        if setup.compute_mode == ComputeMode::OnlyCpu {
            return;
        }
        let hybrid =
            setup.compute_mode == ComputeMode::Hybrid && setup.gpu.adapter_label().is_some();
        let key = (Arc::as_ptr(&setup.gpu).addr(), hybrid);
        {
            let mut part = lock(&self.warm);
            if part.closed || part.key == Some(key) {
                return;
            }
            part.key = Some(key);
        }
        let this = Arc::clone(self);
        let gpu = Arc::clone(&setup.gpu);
        let (threads, mode) = (setup.threads, setup.compute_mode);
        let work = move || {
            if hybrid {
                crate::render_core::hybrid::calibrate_now(
                    &gpu,
                    &worker_side::probe_scene(),
                    threads,
                    mode,
                );
            }
            this.begin_warmup(&gpu);
        };
        if at_start {
            work();
        } else if let Err(error) = spawn_named("lane-warmup", work) {
            tracing::warn!("pleochroma-worker serve: the shader warm-up did not start ({error})");
        }
    }

    /// Starts the shader warm-up on `gpu` and keeps its handle for the shutdown.
    fn begin_warmup(&self, gpu: &Arc<GpuBackend>) {
        let mut part = lock(&self.warm);
        if part.closed {
            return;
        }
        if let Some(old) = part.handle.take() {
            // The new warm-up queues behind this one until its thread has ended.
            old.cancel();
        }
        part.handle = (self.start_warmup)(gpu);
    }

    /// Shutdown: nothing opens any more, the executor stops after its current job and the
    /// warm-up after its current step.
    pub fn close(&self) {
        {
            let mut part = lock(&self.jobs);
            part.closed = true;
            if let Some(admin) = &part.admin {
                admin.service().stop();
            }
        }
        let mut part = lock(&self.warm);
        part.closed = true;
        // Kept, so the shutdown can wait for the warm-up thread ([`Self::warmup_ended`]).
        if let Some(handle) = &part.handle {
            handle.cancel();
        }
    }

    /// Waits for the shader warm-up thread until `end`; `true` when it ended (or there is none).
    /// A compile already in the driver runs to its end, so this can outlast [`Self::close`].
    #[must_use]
    pub fn warmup_ended(&self, end: Instant) -> bool {
        let handle = lock(&self.warm).handle.clone();
        handle.is_none_or(|handle| handle.wait_ended(end))
    }

    /// Waits for the job executor until `end`; `true` when it ended (or there is none).
    #[must_use]
    pub fn jobs_ended(&self, end: Instant) -> bool {
        self.jobs().is_none_or(|service| service.shutdown(end))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{coordinator::OwnLaneSetup, test_support::TempDir};
    use pleochroma::renderer::gpu_backend::GpuBackend;

    fn cpu_lane() -> OwnLaneSetup {
        OwnLaneSetup {
            gpu: Arc::new(GpuBackend::disabled()),
            threads: 2,
            compute_mode: ComputeMode::OnlyCpu,
        }
    }

    fn live(dir: &TempDir, start_on: bool) -> (Arc<LiveRender>, Arc<OwnLaneSlot>) {
        let slot = Arc::new(OwnLaneSlot::new(start_on.then(cpu_lane)));
        slot.make_switchable(cpu_lane());
        let render = LiveRender::new(
            dir.join("library.sqlite"),
            None,
            Arc::clone(&slot),
            Arc::new(BatchSetup::default()),
            Arc::default(),
        );
        (render, slot)
    }

    /// Two `serve`s in one process each own their render book and their warm-up
    /// tracker: a render of one, and the `PREPARING` count of a computer joined to one, are
    /// invisible to the other.
    #[test]
    fn two_serves_in_one_process_share_neither_renders_nor_warm_up() {
        use crate::control::renders::{ActiveRenderStart, RenderRoute};
        use pleochroma_net::admin::status::RenderKind;
        let dir = TempDir::new("live-render-two");
        let counts = Arc::new(warmup::RemotePreparing::default());
        let slot = Arc::new(OwnLaneSlot::new(None));
        let first = LiveRender::new(
            dir.join("first.sqlite"),
            None,
            Arc::clone(&slot),
            Arc::new(BatchSetup::default()),
            Arc::clone(&counts),
        );
        let (second, _slot) = live(&dir, false);
        let guard = first.renders().begin(ActiveRenderStart {
            device: "first".to_owned(),
            fingerprint: String::new(),
            kind: RenderKind::Live,
            engine: String::new(),
            width: 2,
            height: 2,
            target: None,
            route: RenderRoute::new(true, 0),
        });
        counts.note(1, 4, 8);
        assert_eq!(first.renders().snapshot().len(), 1);
        assert_eq!(first.renders().snapshot()[0].preparing, Some((4, 8)));
        assert!(
            second.renders().snapshot().is_empty(),
            "the other serve lists no render of this one"
        );
        assert_eq!(second.renders().warmup().preparing(), None);
        assert!(!Arc::ptr_eq(first.renders(), second.renders()));
        drop(guard);
    }

    /// With render off at start there is no job service; switching the lane on opens it,
    /// switching it off again keeps it but the executor gets no lane, and a shutdown closes it.
    #[test]
    fn the_job_service_opens_at_the_first_switch_on_and_follows_the_lane_after() {
        let dir = TempDir::new("live-render-jobs");
        let (render, slot) = live(&dir, false);
        render.lane_changed(true);
        assert!(render.jobs().is_none() && render.admin().is_none());

        assert!(slot.update(|now| (true, now.setup.clone())));
        render.lane_changed(false);
        let first = render.jobs().expect("the first switch-on opens the jobs");
        assert!(render.admin().is_some());

        assert!(slot.update(|now| (false, now.setup.clone())));
        render.lane_changed(false);
        assert!(slot.current().is_none(), "the executor is offered no lane");
        assert!(
            Arc::ptr_eq(&first, &render.jobs().expect("the jobs stay listed")),
            "a lane that comes back uses the same service"
        );

        assert!(slot.update(|now| (true, now.setup.clone())));
        render.lane_changed(false);
        assert!(Arc::ptr_eq(&first, &render.jobs().expect("still open")));

        render.close();
        assert!(render.jobs_ended(Instant::now() + std::time::Duration::from_secs(10)));
    }

    /// A job service whose executor thread could not be started is not handed out: it
    /// would accept jobs that nothing runs. The job requests are then refused as without render.
    #[test]
    fn a_job_service_without_a_running_executor_is_not_handed_out() {
        let dir = TempDir::new("live-render-no-executor");
        let anchor = dir.join("library.sqlite");
        let refused = open_running_service(&anchor, None, |_| {
            Err(std::io::Error::other("no thread for the executor"))
        });
        let Err(line) = refused else {
            panic!("a service without an executor is not handed out");
        };
        assert!(line.starts_with("durable jobs unavailable: "), "{line}");
        assert!(line.contains("no thread for the executor"), "{line}");
    }

    /// With the executor started the service is handed out.
    #[test]
    fn a_job_service_with_a_started_executor_is_handed_out() {
        let dir = TempDir::new("live-render-executor-ok");
        let anchor = dir.join("library.sqlite");
        let service = open_running_service(&anchor, None, |_| Ok(()));
        assert!(service.is_ok());
    }

    /// The reason the job service did not open is kept for the status as its warning line, and
    /// dropped once a later try opens the service. Fails if `ensure_jobs` stops keeping the line
    /// (the refusal is only logged) or stops clearing it on success.
    #[test]
    fn the_reason_the_jobs_did_not_open_is_kept_until_a_later_try_opens_them() {
        let dir = TempDir::new("live-render-unavailable");
        let (render, _slot) = live(&dir, true);
        let (jobs_dir, _) = crate::jobs::configured_location(&dir.join("library.sqlite"));
        // A file where the job folder belongs: the store cannot be opened.
        std::fs::write(&jobs_dir, b"not a folder").unwrap();
        assert_eq!(render.jobs_unavailable(), None, "nothing was tried yet");

        render.lane_changed(true);
        let line = render.jobs_unavailable().expect("the refusal is kept");
        assert!(line.starts_with("durable jobs unavailable: "), "{line}");
        assert!(render.jobs().is_none());

        std::fs::remove_file(&jobs_dir).unwrap();
        render.lane_changed(false);
        assert_eq!(
            render.jobs_unavailable(),
            None,
            "cleared once the service opens"
        );
        assert!(render.jobs().is_some());
        render.close();
    }

    /// After the shutdown began, a late switch-on opens nothing.
    #[test]
    fn nothing_opens_after_the_shutdown_began() {
        let dir = TempDir::new("live-render-closed");
        let (render, slot) = live(&dir, false);
        render.close();
        assert!(slot.update(|now| (true, now.setup.clone())));
        render.lane_changed(false);
        assert!(render.jobs().is_none());
    }

    /// A warm-up double: running until cancelled.
    #[derive(Default)]
    struct FakeWarm {
        cancelled: std::sync::atomic::AtomicBool,
    }

    impl WarmRun for FakeWarm {
        fn cancel(&self) {
            self.cancelled
                .store(true, std::sync::atomic::Ordering::SeqCst);
        }

        fn wait_ended(&self, _end: Instant) -> bool {
            self.cancelled.load(std::sync::atomic::Ordering::SeqCst)
        }
    }

    type Started = Arc<Mutex<Vec<Arc<FakeWarm>>>>;

    fn fake_start(started: &Started) -> WarmStart {
        let started = Arc::clone(started);
        Box::new(move |_gpu| {
            let run = Arc::new(FakeWarm::default());
            lock(&started).push(Arc::clone(&run));
            Some(run as Arc<dyn WarmRun>)
        })
    }

    fn gpu_lane() -> OwnLaneSetup {
        OwnLaneSetup {
            gpu: Arc::new(GpuBackend::disabled()),
            threads: 2,
            compute_mode: ComputeMode::OnlyGpu,
        }
    }

    fn live_with(
        dir: &TempDir,
        label: &str,
        tracker: &Arc<warmup::Tracker>,
        started: &Started,
    ) -> (Arc<LiveRender>, Arc<OwnLaneSlot>) {
        let slot = Arc::new(OwnLaneSlot::new(Some(gpu_lane())));
        slot.make_switchable(gpu_lane());
        let render = LiveRender::with_start(
            dir.join(label),
            None,
            Arc::clone(&slot),
            Arc::new(BatchSetup::default()),
            Arc::clone(tracker),
            fake_start(started),
        );
        (render, slot)
    }

    /// A start, a warm-up in progress, a new backend, a stop and a restart,
    /// with a tracker of the test's own and a warm-up double that runs until it is cancelled.
    /// The new backend cancels the running warm-up and starts the next; `close` cancels the
    /// running one and `warmup_ended` then reports the end; a second `serve` over the same
    /// tracker starts its own warm-up. Fails if a replaced warm-up is not cancelled, if
    /// `close` stops cancelling, or if `warmup_ended` stops following the handle.
    #[test]
    fn a_restart_while_a_warm_up_runs_cancels_it_and_starts_the_next_without_a_gpu() {
        use std::time::Duration;
        let dir = TempDir::new("live-render-restart-double");
        let tracker = warmup::Tracker::new();
        let started: Started = Arc::default();
        let (first, slot) = live_with(&dir, "first.sqlite", &tracker, &started);
        first.lane_changed(true);
        assert_eq!(lock(&started).len(), 1, "the first warm-up started");
        assert!(
            !first.warmup_ended(Instant::now()),
            "the warm-up is still in progress"
        );

        // A new backend replaces the warm-up: the old run is cancelled, the next one starts.
        assert!(slot.update(|now| (
            true,
            OwnLaneSetup {
                gpu: Arc::new(GpuBackend::disabled()),
                ..now.setup.clone()
            }
        )));
        first.lane_changed(true);
        assert_eq!(lock(&started).len(), 2);
        assert!(
            lock(&started)[0].wait_ended(Instant::now()),
            "the old run was cancelled"
        );
        assert!(!lock(&started)[1].wait_ended(Instant::now()));

        first.close();
        assert!(first.warmup_ended(Instant::now() + Duration::from_secs(1)));

        let (second, _slot) = live_with(&dir, "second.sqlite", &tracker, &started);
        second.lane_changed(true);
        assert_eq!(
            lock(&started).len(),
            3,
            "the restart started its own warm-up"
        );
        assert!(lock(&second.warm).handle.is_some());
        second.close();
        assert!(second.warmup_ended(Instant::now() + Duration::from_secs(1)));
    }

    /// A start, a warm-up in progress, a stop and a restart. The test owns
    /// its warm-up state (a tracker of its own, shared by the two starts as a restart in one
    /// process shares it), so it runs beside every other test. The tracker's hold keeps the
    /// first warm-up inside its run, blocked on the cancel's waker (no polling), until the
    /// shutdown cancels it, so the order is fixed: the warm-up is still running when `close`
    /// is called, the cancel ends it (the shutdown can wait for that end), and the second
    /// start on the same backend is allowed to warm up again. A computer without a usable
    /// adapter skips it (reported on stderr).
    ///
    /// It fails if `close` stops cancelling the warm-up (the hold never lets go), if the
    /// warm-up's end is not tracked (`warmup_ended` stays false) or if the first run still
    /// blocks the next one.
    #[cfg(feature = "gpu")]
    #[test]
    fn a_restart_while_the_shader_warm_up_runs_ends_the_first_warm_up_and_starts_the_next() {
        use std::time::Duration;
        let tracker = warmup::Tracker::new();
        let gpu = Arc::new(GpuBackend::acquire());
        if gpu.adapter_label().is_none() {
            pleochroma_vault::test_designs::report_skip(
                "a_restart_while_the_shader_warm_up_runs_ends_the_first_warm_up_and_starts_the_next: \
                 no usable GPU adapter on this computer",
            );
            return;
        }
        let lane = || OwnLaneSetup {
            gpu: Arc::clone(&gpu),
            threads: 2,
            compute_mode: ComputeMode::OnlyGpu,
        };
        let start = |label: &str| {
            let dir = TempDir::new(label);
            let slot = Arc::new(OwnLaneSlot::new(Some(lane())));
            slot.make_switchable(lane());
            let render = LiveRender::with_tracker(
                dir.join("library.sqlite"),
                None,
                slot,
                Arc::new(BatchSetup::default()),
                Arc::clone(&tracker),
            );
            (dir, render)
        };

        let (entered_tx, entered_rx) = std::sync::mpsc::channel::<()>();
        tracker.set_hold(move |cancel| {
            let _ = entered_tx.send(());
            cancel.wait_raised();
        });
        let (_first_dir, first) = start("live-render-restart-1");
        first.lane_changed(true);
        entered_rx
            .recv()
            .expect("the first warm-up thread is inside its run");
        assert!(
            !first.warmup_ended(Instant::now()),
            "the warm-up is still in progress when the stop comes"
        );

        first.close();
        assert!(
            first.warmup_ended(Instant::now() + Duration::from_secs(120)),
            "the stop ended the first warm-up"
        );

        let (_second_dir, second) = start("live-render-restart-2");
        second.lane_changed(true);
        assert!(
            lock(&second.warm).handle.is_some(),
            "the restart's own warm-up was started"
        );
        second.close();
        assert!(second.warmup_ended(Instant::now() + Duration::from_secs(120)));
    }

    /// A warm-up double stuck in a compile: it never ends, cancelled or not.
    struct StuckWarm;

    impl WarmRun for StuckWarm {
        fn cancel(&self) {}

        fn wait_ended(&self, _end: Instant) -> bool {
            false
        }
    }

    /// The shutdown of the coordinator waits for the warm-up and names it when it has not
    /// ended by the deadline; one that ends on the cancel leaves the report clean. Fails when
    /// `Lifecycle::shutdown` stops asking `warmup_ended`, or does not close the own lane.
    #[test]
    fn a_shutdown_names_a_warm_up_that_outlasts_its_deadline() {
        use std::time::Duration;
        let dir = TempDir::new("live-render-stuck-warm-up");
        let shutdown_of = |label: &str, start_warmup: WarmStart| {
            let slot = Arc::new(OwnLaneSlot::new(Some(gpu_lane())));
            slot.make_switchable(gpu_lane());
            let render = LiveRender::with_start(
                dir.join(label),
                None,
                slot,
                Arc::new(BatchSetup::default()),
                warmup::Tracker::new(),
                start_warmup,
            );
            render.lane_changed(true);
            let mut lifecycle = crate::serve::lifecycle::Lifecycle::new();
            lifecycle.set_render(render);
            lifecycle.shutdown(Duration::from_secs(10))
        };

        let stuck: WarmStart = Box::new(|_gpu| Some(Arc::new(StuckWarm) as Arc<dyn WarmRun>));
        assert_eq!(
            shutdown_of("stuck.sqlite", stuck).unfinished,
            vec!["shader warm-up"]
        );
        let ending = fake_start(&Started::default());
        let report = shutdown_of("ending.sqlite", ending);
        assert!(report.is_clean(), "{report:?}");
    }

    /// A lane that starts on has its jobs at once (the start calls `lane_changed`).
    #[test]
    fn a_lane_that_starts_on_opens_the_jobs_at_start() {
        let dir = TempDir::new("live-render-start-on");
        let (render, _slot) = live(&dir, true);
        render.lane_changed(true);
        assert!(render.jobs().is_some());
        render.close();
    }
}
