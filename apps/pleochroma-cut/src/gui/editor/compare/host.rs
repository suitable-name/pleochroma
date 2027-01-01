//! The compare surfaces and their sessions -- everything between the render workers and
//! Slint.
//!
//! # Two surfaces, a session each, UI thread only
//!
//! A comparison is shown on a [`Surface`]: the pop-out `CompareWindow`, or the
//! comparison pane embedded in the main window (that window's own `CompareModel`
//! instance -- Slint instantiates every global once per top-level window). [`COMPARE`]
//! holds the window (created on first use, then only hidden and re-shown, since a real
//! OS window is expensive to create), a weak handle to the main window, and one
//! [`Place`] per surface: its live session, the camera a dropped session left behind and
//! its solve thread. The two surfaces are independent. The registry releases this state
//! with the window. Opening on a surface that has a live session replaces it -- dropping
//! the old session drops its workers (their threads end) and its timer, and its late
//! frames are rejected on their session id.
//!
//! Every borrow of [`COMPARE`] here is short and never spans a call that could
//! re-enter this module: model setters, `show`/`hide`, and the originating feature's
//! `invoke_*` handlers all run with the cell released.
//!
//! # The release rule
//!
//! The instant solid pair (and the difference overlay riding on it) follows an orbit
//! drag live; the traced pair never starts while the mouse button is held
//! (`requests::set_drag`, [`shared::traced_may_start`]) -- it starts `TRACED_DEBOUNCE`
//! after the release, or after the last wheel tick.

use super::{
    follow::Follow,
    origins::KeepGuard,
    render::{self, LatestWorker, SideGeometry, ViewRequest},
    session::{CompareSession, status_text},
};
use crate::{
    CompareMetricRow, CompareModel, CompareWindow, MainWindow, TiltWindows,
    gui::solid_preview::preview_state::CameraPose,
};
use pleochroma_editor::compare_view::{
    session::{
        self as shared, CompareOrigin, FrameBook, Renderer, SolveFailure, TRACED_SPP,
        TracedProgress, comparison_failed_text, figures_note_text,
    },
    sizes::pixel_size,
    strip::{PatternRunRequest, SessionMetrics, StripText, TiltRequest},
};
use slint::{ComponentHandle, Timer, Weak};
use std::{
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};
use tracing::warn;

/// How long the pose must stay still before a traced pair is started -- orbiting
/// shows the instant solid pair meanwhile.
pub(super) const TRACED_DEBOUNCE: Duration = Duration::from_millis(shared::TRACED_SETTLE_MS);

/// `CompareModel.mode_index` of the difference-overlay layout.
const MODE_OVERLAY: i32 = 2;

crate::gui::window_local::window_local! {
    /// The window, the main-window handle and the two places -- see this module's
    /// doc comment.
    static COMPARE: Host, holds: |host| {
        host.window.is_some()
            || host.ui.is_some()
            || host.popped_out.live.is_some()
            || host.pane.live.is_some()
    };
}

/// The pop-out window when it was created (it may be hidden). UI harness only.
#[cfg(feature = "ui-harness")]
pub fn harness_window() -> Option<CompareWindow> {
    COMPARE.with(|cell| {
        cell
            .window
            .as_ref()
            .map(ComponentHandle::clone_strong)
    })
}

/// Why the comparison on screen is not of its present view yet, or `None` when it is; the pane
/// of the main window before the pop-out window. UI harness only.
#[cfg(feature = "ui-harness")]
pub fn harness_unsettled() -> Option<String> {
    COMPARE.with(|cell| unsettled(cell.pane.live.as_ref().or(cell.popped_out.live.as_ref())))
}

#[cfg(feature = "ui-harness")]
fn unsettled(live: Option<&LiveSession>) -> Option<String> {
    use super::settled::{Pictures, Shown, unsettled_text};

    let shown = live.map(|live| Shown {
        failure: live.failure.as_deref(),
        pictures: live.ready.as_ref().map(|ready| Pictures {
            current: ready.frames.is_current(),
            traced: live.renderer.is_traced(),
            progress: ready.traced_progress,
        }),
    });
    unsettled_text(shown.as_ref())
}

#[cfg(feature = "ui-harness")]
mod harness;
#[cfg(feature = "ui-harness")]
pub use harness::{CompareSurface, SettledCompareView, harness_settled_view};

/// Where a comparison is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Surface {
    /// The pop-out `CompareWindow`.
    Window,
    /// The pane of the main window (that window's own model): Retarget's dialog and the
    /// Optimize tab.
    Embedded,
}

impl Surface {
    /// Both surfaces.
    const ALL: [Self; 2] = [Self::Window, Self::Embedded];
}

/// A strong handle to a [`Surface`]'s top-level window, so its `CompareModel`
/// instance can be reached with [`SurfaceHandle::with_model`].
pub(super) enum SurfaceHandle {
    /// The pop-out window.
    Window(CompareWindow),
    /// The main window, whose own `CompareModel` instance backs the embedded pane.
    Embedded(MainWindow),
}

impl SurfaceHandle {
    /// Runs `f` on this surface's own `CompareModel` instance.
    pub(super) fn with_model<R>(&self, f: impl FnOnce(CompareModel<'_>) -> R) -> R {
        match self {
            Self::Window(window) => f(window.global::<CompareModel>()),
            Self::Embedded(ui) => f(ui.global::<CompareModel>()),
        }
    }

    /// The window's device scale factor.
    pub(super) fn scale_factor(&self) -> f32 {
        match self {
            Self::Window(window) => window.window().scale_factor(),
            Self::Embedded(ui) => ui.window().scale_factor(),
        }
    }
}

/// [`COMPARE`]'s payload.
#[derive(Default)]
struct Host {
    window: Option<CompareWindow>,
    ui: Option<Weak<MainWindow>>,
    /// The comparison of the pop-out window.
    popped_out: Place,
    /// The comparison of the main window's pane.
    pane: Place,
}

/// One surface's comparison.
#[derive(Default)]
struct Place {
    live: Option<LiveSession>,
    /// The camera of a session that was dropped (a proposal that did not solve) while its
    /// surface stays in use: the next session continues from it.
    retained_pose: Option<CameraPose>,
    /// The solve thread.
    solver: Solver,
}

impl Host {
    /// The comparison of `surface`.
    const fn place(&self, surface: Surface) -> &Place {
        match surface {
            Surface::Window => &self.popped_out,
            Surface::Embedded => &self.pane,
        }
    }

    /// [`Self::place`], to change it.
    const fn place_mut(&mut self, surface: Surface) -> &mut Place {
        match surface {
            Surface::Window => &mut self.popped_out,
            Surface::Embedded => &mut self.pane,
        }
    }
}

/// What [`replace_live`] needs to start a session.
pub(super) struct NewLive {
    /// The surface that shows it.
    pub(super) surface: Surface,
    /// Which feature asked.
    pub(super) origin: CompareOrigin,
    /// What Keep would commit.
    pub(super) guard: KeepGuard,
    /// The renderer currently selected on that surface.
    pub(super) renderer: Renderer,
    /// The image slot in physical pixels, `(0, 0)` until laid out.
    pub(super) size_px: (u32, u32),
    /// The entry of "Compare Against" its pictures were built for.
    pub(super) reference_index: i32,
    /// What a window comparison was built from; `None` for the pane, which follows by itself.
    pub(super) follow: Option<Follow>,
}

/// One open comparison. `ready` is `None` while both sides are still solving.
pub(super) struct LiveSession {
    id: u64,
    surface: Surface,
    origin: CompareOrigin,
    guard: KeepGuard,
    renderer: Renderer,
    /// The image slot in physical pixels, `(0, 0)` until the surface has laid out.
    size_px: (u32, u32),
    /// The entry of "Compare Against" the pictures were built for.
    reference_index: i32,
    /// Whether the mouse button is held on the image (an orbit drag in progress).
    drag_held: bool,
    /// A layout switch happened and the new slot size has not been pushed yet
    /// (`requests::layout_switched`, cleared by `requests::set_size`). A trace started now
    /// would render at the previous layout's size, so `requests::trace_if_due` waits for the
    /// size first.
    size_settling: bool,
    /// How many times `requests::trace_if_due` has already waited for the size to settle.
    settle_polls: u8,
    /// The pose this session was opened with; stands in for the live pose until it has
    /// solved, so a refresh that lands while this one is still solving keeps the camera.
    seed_pose: Option<CameraPose>,
    ready: Option<ReadySession>,
    /// Why the session will never be built; it stays the status line.
    failure: Option<String>,
    /// What the session was built from, to build it again when the design moves.
    follow: Option<Follow>,
}

impl LiveSession {
    /// The feature that asked for this session.
    pub(super) const fn origin(&self) -> CompareOrigin {
        self.origin
    }

    /// The entry of "Compare Against" this session was built for.
    pub(super) const fn reference_index(&self) -> i32 {
        self.reference_index
    }

    /// What the session was built from.
    pub(super) const fn follow(&self) -> Option<&Follow> {
        self.follow.as_ref()
    }

    /// The session's current shared pose, once it has solved.
    pub(super) fn pose(&self) -> Option<CameraPose> {
        self.ready
            .as_ref()
            .map(|ready| ready.session.pose)
            .or(self.seed_pose)
    }
}

/// A solved session with its render workers.
struct ReadySession {
    session: CompareSession,
    frames: FrameBook,
    latest: Arc<AtomicU64>,
    solid: LatestWorker<ViewRequest>,
    traced: LatestWorker<ViewRequest>,
    traced_timer: Timer,
    traced_progress: TracedProgress,
    /// The samples per pixel each side's last traced frame used; below [`TRACED_SPP`]
    /// only for a slow concave side.
    traced_spp: [u32; 2],
    /// A current traced preparation refusal or lost-light note, never hidden by a late solid
    /// frame.
    trace_refusal: Option<String>,
    /// Why the pictures of the current view are not there: a refused thread or a panic.
    draw_problem: Option<String>,
    /// The optical figures of both sides and the tilt run (see `super::metrics`).
    metrics: SessionMetrics,
}

/// The strip text of `metrics`, the tilt rows averaged over the Preferences range in force.
fn strip_of(metrics: &SessionMetrics) -> StripText {
    metrics.strip(crate::gui::preferences::display_tilt_window_deg())
}

/// The status line for `live`'s current state.
fn current_status(live: &LiveSession) -> String {
    // A later view change must not bring "Solving..." back over a failure.
    if let Some(failure) = &live.failure {
        return failure.clone();
    }
    let ready = live.ready.as_ref();
    if let Some(problem) = ready.and_then(|ready| ready.draw_problem.as_ref()) {
        return problem.clone();
    }
    let mut status = status_text(
        ready.map(|r| &r.session),
        live.renderer,
        ready.map_or(TracedProgress::Done, |r| r.traced_progress),
        TRACED_SPP,
    );
    if live.renderer == Renderer::Traced
        && let Some(ready) = ready
        && ready.traced_progress == TracedProgress::Done
        && let Some(note) = shared::reduced_spp_note(ready.traced_spp, TRACED_SPP)
    {
        status.push_str("  ·  ");
        status.push_str(&note);
    }
    if let Some(reason) = ready.and_then(|ready| ready.trace_refusal.as_ref()) {
        status.push_str("  ·  ");
        status.push_str(reason);
    }
    status
}

/// Session `id` will never be built (its solve thread panicked or never started): says so in
/// place of "Solving...", with the step its origin offers, iff `id` is still the live session of
/// its surface. Returns whether it was.
pub(super) fn on_session_failed(id: u64, what: SolveFailure) -> bool {
    COMPARE.with_mut(|host| {
        for surface in Surface::ALL {
            if let Some(live) = host.place_mut(surface).live.as_mut()
                && awaits(Some(&*live), id)
            {
                live.failure = Some(comparison_failed_text(what, live.origin));
            }
        }
    });
    let shown = with_session(id, |live| {
        live.failure.clone().filter(|_| awaits(Some(&*live), id))
    });
    let Some((handle, Some(status))) = shown else {
        return false;
    };
    // A comparison that stopped is never solved: the button must not promise an answer.
    handle.with_model(|model| {
        push_keep_problem(&model, Some(&status));
        model.set_status(status.into());
    });
    true
}

/// The status line while both sides are still solving.
pub(super) fn solving_status(renderer: Renderer) -> String {
    status_text(None, renderer, TracedProgress::Done, TRACED_SPP)
}

/// A strong handle to `surface`'s window, `None` before it exists (or once the
/// main window is gone).
fn handle_for(host: &Host, surface: Surface) -> Option<SurfaceHandle> {
    match surface {
        Surface::Window => host
            .window
            .as_ref()
            .map(|window| SurfaceHandle::Window(window.clone_strong())),
        Surface::Embedded => host
            .ui
            .as_ref()
            .and_then(Weak::upgrade)
            .map(SurfaceHandle::Embedded),
    }
}

/// A strong handle to `surface`'s window.
pub(super) fn handle(surface: Surface) -> Option<SurfaceHandle> {
    COMPARE.with(|host| handle_for(host, surface))
}

/// The size of `handle`'s picture slot in physical pixels, as its view last wrote it.
pub(super) fn slot_size(handle: &SurfaceHandle) -> (u32, u32) {
    let scale = handle.scale_factor();
    handle.with_model(|model: CompareModel<'_>| {
        pixel_size(model.get_image_width(), model.get_image_height(), scale)
    })
}

/// Remembers the main window (the embedded surface's owner) -- once, at setup.
pub(super) fn set_main_window(ui: &MainWindow) {
    COMPARE.with_mut(|host| host.ui = Some(ui.as_weak()));
    // A high-contrast switch draws the open comparison again in the other palette. The sink
    // is first called while it registers, which is not a switch.
    let weak = ui.as_weak();
    let registered = std::cell::Cell::new(false);
    crate::gui::preferences::register_theme_sink(move |_| {
        if weak.upgrade().is_none() {
            return false;
        }
        if registered.replace(true) {
            for surface in Surface::ALL {
                request_frames(surface, TRACED_DEBOUNCE);
                show_maps(surface);
            }
        }
        true
    });
    // A new Tilt Average Range shows the finished tilt rows again at once, from the kept
    // profiles. The sink is first called while it registers, when nothing is live yet.
    let weak = ui.as_weak();
    crate::gui::preferences::register_tilt_range_sink(move |_| {
        if weak.upgrade().is_none() {
            return false;
        }
        represent_tilt();
        true
    });
}

/// The pop-out window, once created.
pub(super) fn window() -> Option<CompareWindow> {
    COMPARE.with(|cell| {
        cell
            .window
            .as_ref()
            .map(ComponentHandle::clone_strong)
    })
}

/// Stores the freshly created pop-out window.
pub(super) fn store_window(window: &CompareWindow) {
    COMPARE.with_mut(|cell| cell.window = Some(window.clone_strong()));
}

/// Runs `f` on `surface`'s live session (if it has one and its window exists), returning the
/// surface's handle alongside the result so the caller can touch Slint with the cell released.
pub(super) fn with_live_on<T>(
    surface: Surface,
    f: impl FnOnce(&mut LiveSession) -> T,
) -> Option<(SurfaceHandle, T)> {
    COMPARE.with_mut(|host| {
        let handle = handle_for(host, surface)?;
        let live = host.place_mut(surface).live.as_mut()?;
        Some((handle, f(live)))
    })
}

/// [`with_live_on`] for the session `id`, on whichever surface holds it: the way every answer of
/// a worker finds its session, or nothing.
pub(super) fn with_session<T>(
    id: u64,
    f: impl FnOnce(&mut LiveSession) -> T,
) -> Option<(SurfaceHandle, T)> {
    let surface = COMPARE.with(|host| {
        Surface::ALL.into_iter().find(|&surface| {
            host.place(surface)
                .live
                .as_ref()
                .is_some_and(|live| live.id == id)
        })
    })?;
    with_live_on(surface, f)
}

/// The pane's Keep guard, iff it holds an Optimize comparison with both sides solved. Only the
/// pane has something to keep.
pub(super) fn keep_guard() -> Option<KeepGuard> {
    with_live_on(Surface::Embedded, |live| {
        let solved = live
            .ready
            .as_ref()
            .is_some_and(|ready| ready.session.can_keep());
        (solved && matches!(live.guard, KeepGuard::Optimize { .. })).then(|| live.guard.clone())
    })
    .and_then(|(_, guard)| guard)
}

/// The last session id handed out, by which a late answer is told from a current one. It lives
/// outside [`Host`] on purpose: a host that is recreated with its window starts with nothing, and
/// a counter inside it would hand out ids that an earlier host's late frames and metrics still
/// carry, so they would populate the new session.
static LAST_SESSION_ID: AtomicU64 = AtomicU64::new(0);

/// A session id no earlier session of this process ever had.
fn next_session_id() -> u64 {
    LAST_SESSION_ID.fetch_add(1, Ordering::Relaxed) + 1
}

/// Makes `new` the live session of its surface, returning its id and the session of that
/// surface it replaced (to be dropped by the caller with the cell released).
pub(super) fn replace_live(new: NewLive) -> (u64, Option<LiveSession>) {
    COMPARE.with_mut(|host| {
        let id = next_session_id();
        let surface = new.surface;
        let live = LiveSession {
            id,
            surface,
            origin: new.origin,
            guard: new.guard,
            renderer: new.renderer,
            size_px: new.size_px,
            reference_index: new.reference_index,
            drag_held: false,
            size_settling: false,
            settle_polls: 0,
            seed_pose: None,
            ready: None,
            failure: None,
            follow: new.follow,
        };
        (id, host.place_mut(surface).live.replace(live))
    })
}

/// Whether `id` is a live session that still waits for its solved sides: the only state in which
/// a built session may be published and its render workers started.
pub(super) fn awaits_build(id: u64) -> bool {
    COMPARE.with(|host| {
        Surface::ALL.into_iter().any(|surface| {
            awaits(host.place(surface).live.as_ref(), id) && handle_for(host, surface).is_some()
        })
    })
}

/// [`awaits_build`]'s identity part: `live` is session `id` and has not been published yet.
fn awaits(live: Option<&LiveSession>, id: u64) -> bool {
    live.is_some_and(|live| live.id == id && live.ready.is_none())
}

/// Records the pose live session `id` was opened with (see [`LiveSession::pose`]).
pub(super) fn seed_pose(id: u64, pose: CameraPose) {
    COMPARE.with_mut(|host| {
        for surface in Surface::ALL {
            if let Some(live) = host
                .place_mut(surface)
                .live
                .as_mut()
                .filter(|live| live.id == id)
            {
                live.seed_pose = Some(pose);
            }
        }
    });
}

/// The camera a dropped session of `surface` left behind, taken once.
pub(super) fn take_retained_pose(surface: Surface) -> Option<CameraPose> {
    COMPARE.with_mut(|host| host.place_mut(surface).retained_pose.take())
}

/// Forgets the retained camera of `surface` (its comparison is closing).
fn clear_retained_pose(surface: Surface) {
    COMPARE.with_mut(|host| host.place_mut(surface).retained_pose = None);
}

/// Makes both surfaces' solve threads refuse, so a comparison opens with everything but the
/// solve.
#[cfg(test)]
pub(super) fn refuse_solves() {
    COMPARE.with_mut(|host| {
        for surface in Surface::ALL {
            host.place_mut(surface).solver = Solver(LatestWorker::without_thread());
        }
    });
}

mod frames;
mod pattern_run;
mod requests;
mod solve;
mod strip_model;
#[cfg(test)]
mod tests;
mod tilt_run;

use frames::post_frame;
use pattern_run::{show_maps, spawn_pattern_run};
pub(super) use pattern_run::start_pattern;
pub(in crate::gui) use requests::backdrop_changed;
pub(super) use requests::{
    change_pose, layout_switched, request_frames, set_drag, set_renderer, set_size,
};
use solve::Solver;
pub(super) use solve::{SolveJob, submit_solve};
use strip_model::push_strip;
pub(super) use strip_model::{clear_strip, push_keep_problem, reset_surface};
use tilt_run::spawn_tilt_run;
pub(super) use tilt_run::{bind_tilt_range, cancel_tilt, represent_tilt, start_tilt};

/// Takes the live session of `surface`. A session that is not built yet stops its solve.
fn take_live_on(surface: Surface) -> Option<LiveSession> {
    COMPARE.with_mut(|host| {
        let place = host.place_mut(surface);
        let taken = place.live.take();
        if taken.as_ref().is_some_and(|live| live.ready.is_none()) {
            place.solver.0.cancel();
        }
        taken
    })
}

/// Drops the window's live session (its workers and timer with it) and empties the
/// window; hides it when `hide` (`false` from the titlebar close, which hides the
/// window itself).
pub(super) fn close_window(hide: bool) {
    let Some(window) = handle(Surface::Window) else {
        return;
    };
    // Dropped with the cell released: the timer and worker senders go here.
    drop(take_live_on(Surface::Window));
    reset_surface(&window, "");
    if hide && let SurfaceHandle::Window(window) = &window {
        match window.hide() {
            Ok(()) => crate::gui::keyboard_home::hidden(window),
            Err(error) => warn!("Could not hide the Compare window: {error}"),
        }
    }
}

/// Drops the embedded pane's session (if it has one) and shows `status` in the
/// emptied pane.
pub(super) fn drop_embedded(status: &str) {
    let dropped = take_live_on(Surface::Embedded);
    if let Some(pose) = dropped.as_ref().and_then(LiveSession::pose) {
        COMPARE.with_mut(|host| host.pane.retained_pose = Some(pose));
    }
    drop(dropped);
    if let Some(pane) = handle(Surface::Embedded) {
        reset_surface(&pane, status);
    }
}

/// The dialog or the tab that shows the pane was closed: its session and its camera go.
pub(super) fn close_embedded_session() {
    drop_embedded("");
    clear_retained_pose(Surface::Embedded);
}

/// A freshly solved session arrives with its measured figures: keeps it iff it is still
/// the live one, spawns its two workers and renders the first view. With both sides there the
/// figures show, with the pattern rating and the tilt average already running
/// ([`start_shown_runs`]). The labels were set when the session was opened.
pub(super) fn on_session_built(id: u64, session: CompareSession, metrics: SessionMetrics) {
    // Validate before spawning: a session that is no longer the one waiting for its solve
    // (replaced, closed, its window gone) starts no render thread at all.
    if !awaits_build(id) {
        return;
    }
    let sides = || {
        (
            session.before.as_ref().map(SideGeometry::from_side),
            session.after.as_ref().map(SideGeometry::from_side),
        )
    };
    let latest = Arc::new(AtomicU64::new(0));
    let solid = render::spawn_solid_worker(id, sides(), Arc::clone(&latest), post_frame);
    let traced = render::spawn_traced_worker(id, sides(), Arc::clone(&latest), post_frame);
    let keep_problem = session.keep_problem();
    let shows_strip = session.before.is_some() && session.after.is_some();
    // The figures ignore Inclusions, Surface Finish and Play-of-Color, if either side has them.
    let figures_note = {
        let [inclusions, surface, structure] = std::array::from_fn::<bool, 3, _>(|i| {
            [&session.before, &session.after]
                .into_iter()
                .flatten()
                .any(|side| side.figures_ignored[i])
        });
        figures_note_text(inclusions, surface, structure).unwrap_or_default()
    };
    // Read here, not at the opening: a view mounted while the sides solved has written its own
    // size by now.
    let Some((slot, ())) = with_session(id, |_| ()) else {
        return;
    };
    let size_px = slot_size(&slot);
    let stored = with_session(id, |live| {
        live.size_px = size_px;
        live.ready = Some(ReadySession {
            session,
            frames: FrameBook::default(),
            latest,
            solid,
            traced,
            traced_timer: Timer::default(),
            traced_progress: TracedProgress::Done,
            traced_spp: [TRACED_SPP; 2],
            trace_refusal: None,
            draw_problem: None,
            metrics,
        });
        live.surface
    });
    let Some((handle, surface)) = stored else {
        return;
    };
    handle.with_model(|model| {
        push_keep_problem(&model, keep_problem);
        model.set_figures_note(figures_note.into());
    });
    if shows_strip {
        start_shown_runs(id, &handle);
    }
    request_frames(surface, Duration::ZERO);
}

/// The strip of session `id` is shown: its pattern rating and its tilt average start at once,
/// each on a worker thread of its own, so the rows and the maps follow without a click. Pushes
/// the strip with both runs going (the table-up figures alone when a side has none, and then
/// nothing starts). Both runs end with the session; the buttons only start one again after a
/// Cancel or a failure.
fn start_shown_runs(id: u64, handle: &SurfaceHandle) {
    let begun = with_session(id, |live| {
        let ready = live.ready.as_mut()?;
        let pattern = ready.metrics.begin_pattern(&ready.session);
        let tilt = ready.metrics.begin_tilt(&ready.session);
        Some((pattern, tilt, strip_of(&ready.metrics)))
    });
    let Some((_, Some((pattern, tilt, strip)))) = begun else {
        return;
    };
    handle.with_model(|model| push_strip(&model, &strip));
    if let Some(request) = pattern {
        spawn_pattern_run(id, request);
    }
    if let Some(request) = tilt {
        spawn_tilt_run(id, request);
    }
}
