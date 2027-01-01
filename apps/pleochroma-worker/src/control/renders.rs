//! The renders viewers asked for that this coordinator serves now.
//!
//! The durable job queue ([`super::jobs`]) knows stored jobs only. A viewer's live stream, a
//! final picture, the tilt curves, a live pass and a batch of previews are answered
//! on the viewer's connection and leave no record there, so the Overview could not show them.
//! This module is that record: a [`RenderBook`] of [`ActiveRender`]s. The book is an instance:
//! the `LiveRender` of a `serve` owns one (next to its warm-up tracker), a `join` makes its own,
//! and a test builds its own, so two coordinators in one process never list each other's renders.
//!
//! - **[`begin`]** adds an entry to the book the calling thread is bound to
//!   ([`RenderBook::bind_thread`]: the connection threads of a coordinator are bound when they
//!   start) and returns a [`RenderGuard`]; dropping the guard removes it, whatever ended the
//!   request (done, cancelled, the viewer left, an error, a panic).
//! - **The emitter** reports progress through [`note_progress`], on the connection thread that
//!   owns the guard, so no guard has to be threaded through the render code. [`note_route`] does
//!   the same for the route once the coordinator has planned the request, and [`preparing`]
//!   reads the warm-up of the book's tracker for the `PREPARING` event.
//! - **[`RenderBook::snapshot`]** copies the entries for the status. The book is one short
//!   [`Mutex`] that no one holds across work, so the status never waits for a render or for a
//!   GPU renderer.

use super::status::unix_now;
use crate::serve::warmup::Tracker;
use pleochroma_net::admin::status::{
    ActiveRender, DeviceStatus, RenderKind, RouteKind, fingerprint_short,
};
use std::{
    cell::RefCell,
    collections::HashMap,
    fmt,
    hash::BuildHasher,
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

/// The route text of a render this computer's own lane traces.
pub const THIS_COMPUTER: &str = "This computer";

/// The route text of a render that waits for a joined render computer and has no lane yet.
pub const WAITING_FOR_COMPUTER: &str = "Waiting for a render computer";

/// The activity a device shows while one of its renders runs.
pub const RENDERING: &str = "Rendering";

/// The engine text of the path tracer.
pub const PATH_TRACED: &str = "Path-Traced";

/// The engine text of the ray tracer.
pub const RAY_TRACED: &str = "Ray-Traced";

/// A request for this many samples per pixel or more is an open-ended live view (it has no
/// target to show a bar against).
pub const OPEN_ENDED_SAMPLES: u32 = 100_000;

/// How long the rate is measured over before it is refreshed.
const RATE_WINDOW: Duration = Duration::from_secs(2);

/// How long a render may report no new sample before its rate is dropped: two windows. A rate
/// of work that stopped would otherwise stay on the screen as if it still ran.
const STALL_AFTER: Duration = Duration::from_secs(4);

/// Everything static about a render when it begins.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActiveRenderStart {
    /// The asking device's name; empty to show its short fingerprint (the status replaces it by
    /// the name on the Devices page).
    pub device: String,
    /// The asking device's fingerprint (hex); empty for a viewer with no certificate.
    pub fingerprint: String,
    /// What kind of request it is.
    pub kind: RenderKind,
    /// [`PATH_TRACED`] or [`RAY_TRACED`]; empty when unknown.
    pub engine: String,
    /// Picture width in pixels.
    pub width: u32,
    /// Picture height in pixels.
    pub height: u32,
    /// The target samples per pixel; `None` for an open-ended live view.
    pub target: Option<u32>,
    /// Who traces it (see [`RenderRoute`]).
    pub route: RenderRoute,
}

/// Who traces a render: the text the window shows and the same fact as a kind.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenderRoute {
    /// "This computer", "2 render computers", "This computer + 1 render computer".
    pub text: String,
    /// The same fact as a kind, for code that decides on it.
    pub kind: RouteKind,
}

impl RenderRoute {
    /// The route of a render the own lane traces when `own`, together with `workers` joined
    /// render computers. A render nothing can be said for falls back to this computer.
    #[must_use]
    pub fn new(own: bool, workers: usize) -> Self {
        let kind = match (own, workers) {
            (_, 0) => RouteKind::ThisComputer,
            (true, _) => RouteKind::ThisComputerAndRenderComputers,
            (false, _) => RouteKind::RenderComputers,
        };
        Self {
            text: route_text(own, workers),
            kind,
        }
    }

    /// The route of a render on a coordinator without an own lane: the `workers` joined render
    /// computers, or [`Self::waiting`] while none has joined. It never names this computer.
    #[must_use]
    pub fn without_own_lane(workers: usize) -> Self {
        if workers == 0 {
            Self::waiting()
        } else {
            Self::new(false, workers)
        }
    }

    /// The route of a render that waits for joined render computers and has no own lane: no
    /// lane has started yet, so nothing can be named, and it is not this computer's work.
    /// The lanes that start replace it with the computers that ran.
    #[must_use]
    pub fn waiting() -> Self {
        Self {
            text: WAITING_FOR_COMPUTER.to_owned(),
            kind: RouteKind::RenderComputers,
        }
    }
}

/// One registered render and the window its rate is measured over.
struct Entry {
    render: ActiveRender,
    /// When and at how many samples the rate was last refreshed.
    anchor: (Instant, u32),
    /// When the samples last grew (or the render began or restarted).
    progressed: Instant,
}

impl Entry {
    fn new(id: u64, info: ActiveRenderStart, now: Instant) -> Self {
        let device = if info.device.is_empty() {
            fingerprint_short(&info.fingerprint)
        } else {
            info.device
        };
        Self {
            render: ActiveRender {
                id,
                device,
                fingerprint: info.fingerprint,
                kind: info.kind,
                engine: info.engine,
                width: info.width,
                height: info.height,
                samples_done: 0,
                samples_target: info.target,
                started_unix: unix_now(),
                route: info.route.text,
                route_kind: info.route.kind,
                rate_mps: None,
                preparing: None,
            },
            anchor: (now, 0),
            progressed: now,
        }
    }

    /// Whether no new sample has arrived for [`STALL_AFTER`] at `now`.
    fn stalled(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.progressed) >= STALL_AFTER
    }

    /// The render as the status shows it at `now`: a rate measured before the work stopped is
    /// not shown as current.
    fn shown(&self, now: Instant) -> ActiveRender {
        let mut render = self.render.clone();
        if self.stalled(now) {
            render.rate_mps = None;
        }
        render
    }

    /// Records the samples per pixel traced so far and refreshes the rate once a window has
    /// passed. A restart (fewer samples than the window began with) and a stall (no new sample
    /// for [`STALL_AFTER`]) drop the old rate: it described work that no longer runs.
    fn record(&mut self, samples: u32, now: Instant) {
        let previous = self.render.samples_done;
        self.render.samples_done = samples;
        let (since, base) = self.anchor;
        if samples < base {
            self.anchor = (now, samples);
            self.progressed = now;
            self.render.rate_mps = None;
            return;
        }
        if samples > previous {
            self.progressed = now;
        } else if self.stalled(now) {
            self.anchor = (now, samples);
            self.render.rate_mps = None;
            return;
        }
        let elapsed = now.saturating_duration_since(since);
        if elapsed >= RATE_WINDOW {
            let pixels = f64::from(self.render.width) * f64::from(self.render.height);
            let work = f64::from(samples - base) * pixels;
            self.render.rate_mps = Some(work / elapsed.as_secs_f64() / 1.0e6);
            self.anchor = (now, samples);
        }
    }
}

/// The registered renders of one coordinator (oldest first) and the warm-up state they report.
///
/// An instance, not a process-wide list: `LiveRender` owns the book of its `serve`, so a second
/// coordinator in the same process (or a test) lists only its own renders.
pub struct RenderBook {
    entries: Mutex<Vec<Entry>>,
    /// The next render id (0 is never used: it means "none").
    next_id: AtomicU64,
    /// The warm-up of this computer's graphics card, with the joined computers' counts.
    warmup: Arc<Tracker>,
}

impl fmt::Debug for RenderBook {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RenderBook").finish_non_exhaustive()
    }
}

/// What the current thread is bound to: the book its renders go to and the render it serves.
#[derive(Default)]
struct Context {
    book: Option<Arc<RenderBook>>,
    /// The render the thread serves (the one it began last), 0 for none.
    id: u64,
}

thread_local! {
    static CONTEXT: RefCell<Context> = const { RefCell::new(Context { book: None, id: 0 }) };
}

/// The book and render the current thread is bound to (`None` and 0 for an unbound thread).
fn context() -> (Option<Arc<RenderBook>>, u64) {
    CONTEXT
        .try_with(|context| {
            let context = context.borrow();
            (context.book.clone(), context.id)
        })
        .unwrap_or_default()
}

/// Binds the current thread to a book until dropped; the previous binding comes back then.
#[derive(Debug)]
#[must_use = "the thread is bound only while the binding lives"]
pub struct ThreadBinding {
    previous: Option<Context>,
}

impl fmt::Debug for Context {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Context")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

impl Drop for ThreadBinding {
    fn drop(&mut self) {
        let previous = self.previous.take().unwrap_or_default();
        let _ = CONTEXT.try_with(|context| *context.borrow_mut() = previous);
    }
}

impl RenderBook {
    /// An empty book that reports the warm-up of `warmup`.
    #[must_use]
    pub fn new(warmup: Arc<Tracker>) -> Arc<Self> {
        Arc::new(Self {
            entries: Mutex::new(Vec::new()),
            next_id: AtomicU64::new(1),
            warmup,
        })
    }

    /// The warm-up tracker of this book's computer.
    #[must_use]
    pub const fn warmup(&self) -> &Arc<Tracker> {
        &self.warmup
    }

    /// Binds the calling thread to this book: [`begin`], [`note_progress`], [`note_route`],
    /// [`route_sink`] and [`preparing`] on this thread then work on it. The connection threads
    /// of a coordinator and the slot threads of a `join` bind at their start.
    pub fn bind_thread(self: &Arc<Self>) -> ThreadBinding {
        let bound = Context {
            book: Some(Arc::clone(self)),
            id: 0,
        };
        let previous = CONTEXT
            .try_with(|context| std::mem::replace(&mut *context.borrow_mut(), bound))
            .ok();
        ThreadBinding { previous }
    }

    /// The entries, whoever panicked while holding them.
    fn entries(&self) -> MutexGuard<'_, Vec<Entry>> {
        crate::blocks::lock::lock(&self.entries)
    }

    /// Runs `apply` on the entry `id`, if it is still registered.
    fn update(&self, id: u64, apply: impl FnOnce(&mut Entry)) {
        let mut list = self.entries();
        if let Some(entry) = list.iter_mut().find(|entry| entry.render.id == id) {
            apply(entry);
        }
    }

    /// Registers a render in this book and makes it the current one of this thread, which is
    /// bound to the book too (see [`note_progress`]).
    #[must_use = "the render is listed only while the guard lives"]
    pub fn begin(self: &Arc<Self>, info: ActiveRenderStart) -> RenderGuard {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let entry = Entry::new(id, info, Instant::now());
        self.entries().push(entry);
        let _ = CONTEXT.try_with(|context| {
            let mut context = context.borrow_mut();
            context.book = Some(Arc::clone(self));
            context.id = id;
        });
        RenderGuard {
            book: Some(Arc::clone(self)),
            id,
        }
    }

    /// The registered renders, newest first. `preparing` is filled from the shader warm-up for
    /// a render that has traced nothing yet. Never waits for a render.
    #[must_use]
    pub fn snapshot(&self) -> Vec<ActiveRender> {
        self.snapshot_with(self.warmup.preparing())
    }

    /// [`Self::snapshot`] with the warm-up counts given.
    fn snapshot_with(&self, preparing: Option<(u32, u32)>) -> Vec<ActiveRender> {
        self.snapshot_at(preparing, Instant::now())
    }

    /// [`Self::snapshot_with`] at the moment `now`, which decides whether a rate is stale.
    fn snapshot_at(&self, preparing: Option<(u32, u32)>, now: Instant) -> Vec<ActiveRender> {
        let mut list: Vec<ActiveRender> = self
            .entries()
            .iter()
            .map(|entry| entry.shown(now))
            .collect();
        list.reverse();
        for render in &mut list {
            render.preparing = if render.samples_done == 0 {
                preparing
            } else {
                None
            };
        }
        list
    }
}

/// A registered render. Dropping it removes the render from its book.
///
/// It is `Send` and `Sync`, so it may be dropped on any thread.
#[derive(Debug)]
pub struct RenderGuard {
    /// `None` for the guard of a thread that is bound to no book: it lists nothing.
    book: Option<Arc<RenderBook>>,
    id: u64,
}

/// Registers a render in the book the calling thread is bound to.
///
/// The book is the one [`RenderBook::bind_thread`] bound, and the render becomes the current one
/// of this thread (see [`note_progress`]). On a thread bound to no book the guard lists nothing.
#[must_use = "the render is listed only while the guard lives"]
pub fn begin(info: ActiveRenderStart) -> RenderGuard {
    context().0.map_or_else(
        || RenderGuard { book: None, id: 0 },
        |book| book.begin(info),
    )
}

/// The guard's own handles on its entry. Production code reports through the thread-bound
/// `note_progress` / `note_route` and the [`RouteSink`], which reach the same entry from the
/// emitter's threads; these are the test seam that drives one entry directly, so a test sets the
/// samples, the route and the rate of the render it began and finds it in the listing by id.
#[cfg(test)]
impl RenderGuard {
    /// The render's id, as [`ActiveRender::id`] shows it (0 for a guard that lists nothing).
    #[must_use]
    pub const fn id(&self) -> u64 {
        self.id
    }

    /// Records the samples per pixel traced so far. Cheap: one short lock.
    pub fn progress(&self, samples_done: u32) {
        if let Some(book) = &self.book {
            book.update(self.id, |entry| entry.record(samples_done, Instant::now()));
        }
    }

    /// Replaces the route once it is known.
    pub fn route(&self, route: &RenderRoute) {
        if let Some(book) = &self.book {
            book.update(self.id, |entry| set_route(&mut entry.render, route));
        }
    }

    /// Sets the measured rate, in millions of samples times pixels per second.
    pub fn rate(&self, rate_mps: f64) {
        if let Some(book) = &self.book {
            book.update(self.id, |entry| entry.render.rate_mps = Some(rate_mps));
        }
    }
}

impl Drop for RenderGuard {
    fn drop(&mut self) {
        let Some(book) = &self.book else {
            return;
        };
        book.entries().retain(|entry| entry.render.id != self.id);
        let _ = CONTEXT.try_with(|context| {
            let mut context = context.borrow_mut();
            if context.id == self.id {
                context.id = 0;
            }
        });
    }
}

/// Records progress for the render this thread serves, as [`RenderGuard::progress`] does.
///
/// The stream emitter calls it with the value it sends to the viewer; it does nothing on a thread
/// that serves no registered render (a joined worker's connection).
pub fn note_progress(samples_done: u32) {
    if let (Some(book), id) = context()
        && id != 0
    {
        book.update(id, |entry| entry.record(samples_done, Instant::now()));
    }
}

/// Sets the route of the render this thread serves, as [`RenderGuard::route`] does.
pub fn note_route(route: &RenderRoute) {
    if let (Some(book), id) = context()
        && id != 0
    {
        book.update(id, |entry| set_route(&mut entry.render, route));
    }
}

/// `Some((done, total))` while a request on this thread that has traced nothing should be told
/// the graphics card is being prepared.
///
/// That is while the warm-up of the book the thread is bound to runs, or a joined computer
/// reported `PREPARING` (see [`Tracker::preparing`]). `None` on an unbound thread. Never waits
/// for a render.
#[must_use]
pub fn preparing() -> Option<(u32, u32)> {
    context().0.and_then(|book| book.warmup.preparing())
}

/// The way to set the route of the render the creating thread serves, from any thread.
///
/// The job's producer thread learns which lanes ran long after the connection thread
/// registered the render ([`note_route`] only reaches the calling thread's render).
#[derive(Debug, Clone, Default)]
pub struct RouteSink {
    book: Option<Arc<RenderBook>>,
    id: u64,
}

impl RouteSink {
    /// Sets the route of the render, as [`note_route`] does; nothing when the render is gone
    /// or there was none.
    pub fn set(&self, route: &RenderRoute) {
        if let Some(book) = &self.book
            && self.id != 0
        {
            book.update(self.id, |entry| set_route(&mut entry.render, route));
        }
    }
}

/// The [`RouteSink`] of the render this thread serves (a sink that sets nothing on a thread
/// that serves none).
#[must_use]
pub fn route_sink() -> RouteSink {
    let (book, id) = context();
    RouteSink { book, id }
}

/// Writes `route` into `render`: the text and the kind together.
fn set_route(render: &mut ActiveRender, route: &RenderRoute) {
    route.text.clone_into(&mut render.route);
    render.route_kind = route.kind;
}

/// The device and fingerprint a viewer connection's identity key stands for.
///
/// `certificate:<hex>` gives the fingerprint (the device is its short form, until [`apply_device_names`] replaces
/// it), `address:<ip>` the address, and anything else a plain "Viewer".
#[must_use]
pub fn viewer_identity(key: &str) -> (String, String) {
    if let Some(hex) = key.strip_prefix("certificate:") {
        return (fingerprint_short(hex), hex.to_owned());
    }
    if let Some(address) = key.strip_prefix("address:") {
        return (address.to_owned(), String::new());
    }
    ("Viewer".to_owned(), String::new())
}

/// "This computer", "2 render computers", "This computer + 1 render computer": who traces a
/// render. A render nothing can be said for falls back to this computer.
#[must_use]
pub fn route_text(own: bool, workers: usize) -> String {
    let computers = match workers {
        0 => String::new(),
        1 => "1 render computer".to_owned(),
        n => format!("{n} render computers"),
    };
    match (own, computers.is_empty()) {
        (_, true) => THIS_COMPUTER.to_owned(),
        (true, false) => format!("{THIS_COMPUTER} + {computers}"),
        (false, false) => computers,
    }
}

/// The engine text for a scene.
#[must_use]
pub const fn engine_text(is_ray: bool) -> &'static str {
    if is_ray { RAY_TRACED } else { PATH_TRACED }
}

/// Whether the render's route includes this computer's own lane.
#[must_use]
pub const fn uses_this_computer(render: &ActiveRender) -> bool {
    render.route_kind.uses_this_computer()
}

/// Whether the own render lane is busy: a job runs, or a render's route includes this computer.
#[must_use]
pub fn own_lane_busy(job_running: bool, renders: &[ActiveRender]) -> bool {
    job_running || renders.iter().any(uses_this_computer)
}

/// Shows each render under the name its device has on the Devices page. `names` maps a
/// fingerprint (hex) to a name; a render with no entry keeps what it has.
pub fn apply_device_names<S: BuildHasher>(
    renders: &mut [ActiveRender],
    names: &HashMap<String, String, S>,
) {
    for render in renders {
        if let Some(name) = names.get(&render.fingerprint)
            && !name.is_empty()
        {
            name.clone_into(&mut render.device);
        }
    }
}

/// Says "Rendering" on every device that has a render running, unless the job rule already
/// wrote something there.
pub fn mark_device_activity(devices: &mut [DeviceStatus], renders: &[ActiveRender]) {
    for device in devices {
        if device.activity.is_empty()
            && renders.iter().any(|render| {
                !render.fingerprint.is_empty() && render.fingerprint == device.fingerprint
            })
        {
            RENDERING.clone_into(&mut device.activity);
        }
    }
}

#[cfg(test)]
mod tests;
