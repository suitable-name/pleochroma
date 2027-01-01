//! The raster queue: jobs out to the `viewport` background thread, frames back in.
//!
//! One [`RasterWorker`] lives behind a mutex on a dedicated queue. Every job carries a
//! [`Generation`] token; a job that a newer one superseded while it waited is skipped by
//! the worker before it does any work, so a burst of camera moves costs one picture. A
//! finished frame hops back to the UI thread with `upgrade_in_event_loop`, becomes a
//! Slint image there and lands in the viewport state.

use std::{
    cell::RefCell,
    rc::Rc,
    sync::{Arc, Mutex, OnceLock, PoisonError},
    time::{Duration, Instant},
};

use pleochroma_cut_core::Design;
use pleochroma_mobile_core::{
    app_state::AppState,
    settings::ThemeChoice,
    tasks::{BackgroundQueue, Generation},
    viewport::{
        FrameKey, JobInputs,
        frame::{RasterFrame, RasterJob, RasterWorker},
        render_view,
    },
};
use pleochroma_solid::{diagram2d::DiagramFrame, preview::PickBuffer};
use slint::{ComponentHandle, Image, Rgba8Pixel, SharedPixelBuffer, Timer};

use crate::{AppWindow, ViewportModel, design::Shared};

/// How long a frame waits when the state is borrowed at the moment it arrives.
const RETRY: Duration = Duration::from_millis(16);

/// Everything the UI thread keeps for the raster queue.
struct Runtime {
    queue: BackgroundQueue,
    worker: Arc<Mutex<RasterWorker>>,
    /// The diagram the viewport replaced and no longer reads, on its way back to the worker:
    /// the UI thread puts it here (never blocking on the worker) and the queue hands it to
    /// the worker before the next job runs. One slot, so it never grows.
    spent: Arc<Mutex<Option<DiagramFrame>>>,
    /// The Solid pick buffer the viewport replaced, back to the worker the same way as `spent`.
    spent_pick: Arc<Mutex<Option<PickBuffer>>>,
    generation: Generation,
    /// The key of the newest job submitted, to skip a push that changed nothing.
    last_key: Option<FrameKey>,
    /// Whether the last job was drawn in the high-contrast palette.
    high_contrast: bool,
    /// A snapshot of the design for jobs, kept while the session does not change.
    snapshot: Option<Snapshot>,
    window: slint::Weak<AppWindow>,
    state: Shared,
}

/// A design copy and what it was taken of.
struct Snapshot {
    /// The address of the session's generation counter (a new session has a new one).
    counter: usize,
    generation: u64,
    design: Arc<Design>,
}

thread_local! {
    static RUNTIME: RefCell<Option<Runtime>> = const { RefCell::new(None) };
}

/// The time since the first call: stamps the history's coalescing windows and the
/// gesture timing.
pub(super) fn since_start() -> Duration {
    static ORIGIN: OnceLock<Instant> = OnceLock::new();
    ORIGIN.get_or_init(Instant::now).elapsed()
}

/// Starts the queue and remembers the window and the state for frames that arrive later.
pub(super) fn install(window: &AppWindow, state: &Shared) {
    let _started = since_start();
    RUNTIME.with(|cell| {
        *cell.borrow_mut() = Some(Runtime {
            queue: BackgroundQueue::new("viewport"),
            worker: Arc::new(Mutex::new(RasterWorker::new())),
            spent: Arc::new(Mutex::new(None)),
            spent_pick: Arc::new(Mutex::new(None)),
            generation: Generation::default(),
            last_key: None,
            high_contrast: false,
            snapshot: None,
            window: window.as_weak(),
            state: Rc::clone(state),
        });
    });
}

/// Ends the raster thread and forgets the state. Call on the UI thread when the event
/// loop has ended (see `design::shutdown`).
pub fn shutdown() {
    let runtime = RUNTIME.with(|cell| cell.borrow_mut().take());
    drop(runtime);
}

/// The app state, from the UI thread (for callbacks that only have a timer or an event
/// loop closure).
pub(super) fn shared() -> Option<Shared> {
    RUNTIME.with(|cell| {
        let guard = cell.try_borrow().ok()?;
        guard.as_ref().map(|runtime| Rc::clone(&runtime.state))
    })
}

/// Queues a new picture when what the current one depends on changed.
pub(super) fn request(window: &AppWindow, state: &AppState) {
    RUNTIME.with(|cell| {
        let Ok(mut guard) = cell.try_borrow_mut() else {
            return;
        };
        if let Some(runtime) = guard.as_mut() {
            runtime.request(window, state);
        }
    });
}

impl Runtime {
    fn request(&mut self, window: &AppWindow, state: &AppState) {
        let (width, height) = state.viewport.view_size;
        if width < 1.0 || height < 1.0 {
            // The viewport has not been laid out yet; its first size triggers a push.
            return;
        }
        if state.viewport.mode.is_render() && !render_view::live_solid(state) {
            // The Render mode shows the ray-traced picture; the raster is not on show.
            // Leaving the mode compares the frame key again and draws if it moved. While
            // the camera is dragged the raster is on show at the live pose (it shares the
            // Solid view's path, so it is as smooth), until the new pose's trace lands.
            return;
        }
        let session = &state.session;
        let generation = session.current_generation();
        let selected = state
            .selected_tier
            .filter(|&tier| tier < session.design.tiers.len());
        let solved = state.solve.current_tiers(generation);
        let key = state.viewport.frame_key(
            generation,
            solved.is_some(),
            selected,
            &session.multi_selected,
        );
        // The theme is not part of the frame key: a switch forgets the key, so the next
        // request draws the picture again in the other palette.
        let high_contrast = state.settings.theme == ThemeChoice::HighContrast;
        if high_contrast != self.high_contrast {
            self.high_contrast = high_contrast;
            self.last_key = None;
        }
        if self.last_key.as_ref() == Some(&key) {
            return;
        }
        self.last_key = Some(key);
        let inputs = JobInputs {
            design: self.design_for(session),
            generation,
            solved: solved.map(<[_]>::to_vec),
            selected_tier: selected,
            multi_selected: session.multi_selected.clone(),
            high_contrast,
        };
        let token = self.generation.advance();
        let job = state.viewport.job(token, inputs);
        window.global::<ViewportModel>().set_busy(true);
        self.submit(job);
    }

    /// A shared copy of the session's design, made again only when the session moved.
    fn design_for(&mut self, session: &pleochroma_editor::EditorSession) -> Arc<Design> {
        let counter = Arc::as_ptr(&session.generation) as usize;
        let generation = session.current_generation();
        if let Some(snapshot) = &self.snapshot
            && snapshot.counter == counter
            && snapshot.generation == generation
        {
            return Arc::clone(&snapshot.design);
        }
        let design = Arc::new(session.design.clone());
        self.snapshot = Some(Snapshot {
            counter,
            generation,
            design: Arc::clone(&design),
        });
        design
    }

    fn submit(&self, job: RasterJob) {
        let worker = Arc::clone(&self.worker);
        let spent = Arc::clone(&self.spent);
        let spent_pick = Arc::clone(&self.spent_pick);
        let generation = self.generation.clone();
        let weak = self.window.clone();
        self.queue.submit(move || {
            let token = job.token;
            {
                let mut worker = worker.lock().unwrap_or_else(PoisonError::into_inner);
                // A replaced diagram goes back before the job draws the next one.
                let returned = spent.lock().unwrap_or_else(PoisonError::into_inner).take();
                if let Some(diagram) = returned {
                    worker.recycle_diagram(diagram);
                }
                let returned_pick = spent_pick
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .take();
                if let Some(pick) = returned_pick {
                    worker.recycle_pick(pick);
                }
                worker.run(&job, &|| generation.is_current(token), &mut |frame| {
                    deliver(&weak, frame);
                });
            }
            // Queued after every frame of the job, so the busy bar goes out last.
            let _queued = weak.upgrade_in_event_loop(move |window| job_done(&window, token));
        });
    }
}

/// Runs on the worker thread: makes the pixel buffer and hops to the UI thread.
fn deliver(weak: &slint::Weak<AppWindow>, frame: RasterFrame) {
    let buffer = (!frame.rgba.is_empty()).then(|| {
        let (width, height) = frame.size;
        let mut buffer = SharedPixelBuffer::<Rgba8Pixel>::new(width, height);
        let bytes = buffer.make_mut_bytes();
        if bytes.len() == frame.rgba.len() {
            bytes.copy_from_slice(&frame.rgba);
        }
        buffer
    });
    if let Err(error) = weak.upgrade_in_event_loop(move |window| land(&window, frame, buffer)) {
        tracing::debug!(%error, "a viewport frame was dropped: the UI thread is gone");
    }
}

/// Runs on the UI thread: shows the picture and hands the frame to the viewport state.
fn land(window: &AppWindow, frame: RasterFrame, buffer: Option<SharedPixelBuffer<Rgba8Pixel>>) {
    let Some(state) = shared() else {
        return;
    };
    let Ok(mut app) = state.try_borrow_mut() else {
        // The state is busy (an edit is being applied): try again in a moment.
        let weak = window.as_weak();
        Timer::single_shot(RETRY, move || {
            if let Some(window) = weak.upgrade() {
                land(&window, frame, buffer);
            }
        });
        return;
    };
    let model = window.global::<ViewportModel>();
    if let Some(buffer) = buffer {
        model.set_frame(Image::from_rgba8(buffer));
        model.set_has_frame(true);
    }
    let _outcome = app.viewport.land(frame);
    let spent = app.viewport.take_spent_diagram();
    let spent_pick = app.viewport.take_spent_pick();
    drop(app);
    if let Some(diagram) = spent {
        hand_back(diagram);
    }
    if let Some(pick) = spent_pick {
        hand_back_pick(pick);
    }
    super::push(window, &state.borrow());
}

/// Puts a diagram the viewport replaced where the queue hands it to the worker before its
/// next job. A diagram already waiting there is dropped: the slot holds one. When the
/// runtime is busy or gone the diagram is simply dropped.
fn hand_back(diagram: DiagramFrame) {
    RUNTIME.with(|cell| {
        if let Ok(guard) = cell.try_borrow()
            && let Some(runtime) = guard.as_ref()
        {
            *runtime.spent.lock().unwrap_or_else(PoisonError::into_inner) = Some(diagram);
        }
    });
}

/// [`hand_back`] for the Solid pick buffer of a replaced frame; the same one-slot rule.
fn hand_back_pick(pick: PickBuffer) {
    RUNTIME.with(|cell| {
        if let Ok(guard) = cell.try_borrow()
            && let Some(runtime) = guard.as_ref()
        {
            *runtime
                .spent_pick
                .lock()
                .unwrap_or_else(PoisonError::into_inner) = Some(pick);
        }
    });
}

/// Runs on the UI thread after a job ended: the viewport is idle again unless a newer
/// job was queued meanwhile.
fn job_done(window: &AppWindow, token: u64) {
    if token_is_current(token) {
        window.global::<ViewportModel>().set_busy(false);
    }
}

/// Whether `token` is the newest job's.
fn token_is_current(token: u64) -> bool {
    RUNTIME.with(|cell| {
        cell.try_borrow()
            .ok()
            .and_then(|guard| {
                guard
                    .as_ref()
                    .map(|runtime| runtime.generation.is_current(token))
            })
            .unwrap_or(true)
    })
}
