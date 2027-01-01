//! Comparison surface wiring. Retarget and automatic Optimize stay in the main
//! window; snapshots and saved variants keep the standalone comparison window.
//! Both surfaces share the rendering, camera, metrics and guarded Apply machinery.

use super::{
    entries::{self, Entry, Opening, Refusal},
    follow::Follow,
    host::{self, NewLive, Surface, SurfaceHandle, TRACED_DEBOUNCE},
    origins::{self, OpenRequest, VariantSide},
};
use crate::{
    CompareModel, CompareWindow, EditorModel, MainWindow,
    bridge::render_thread::RenderContext,
    gui::{
        editor::state::EditorState, messages::MessageKind, show_toast,
        solid_preview::preview_state::CameraPose, tutorial_events::raise,
    },
};
use pleochroma_editor::{
    DesignWatch,
    compare_view::{
        origins::{Reference, reference_options},
        session::{self, CompareOrigin, Renderer, SolveFailure},
        sizes::pixel_size,
    },
    guide::solving_events::COMPARE_WINDOW_OPENED,
};
use slint::{ComponentHandle, Image, ModelRc, SharedString, VecModel, Weak};
use std::{
    cell::RefCell,
    rc::Rc,
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};
use tracing::warn;

/// What Keep and Discard need from the editor, captured once.
#[derive(Clone)]
pub(super) struct CompareDeps {
    /// The main window.
    pub(super) ui: Weak<MainWindow>,
    /// The editor state (read only here -- Keep goes through the Apply handlers).
    pub(super) state: Rc<RefCell<EditorState>>,
    /// The render context (custom materials, the live camera pose).
    pub(super) render_ctx: Arc<Mutex<RenderContext>>,
    /// The design the editor holds; readable while the state is borrowed.
    pub(super) watch: DesignWatch,
}

crate::gui::window_local::window_local! {
    /// The entry handles, kept for the places that open a comparison without a
    /// `CompareModel` callback of their own (the Variants view). UI-thread-only.
    static ENTRY_DEPS: Option<CompareDeps>, holds: Option::is_some;
}

/// Closes the compare window and the embedded pane if they are open -- called
/// wherever the main window hides, so a leftover compare window never keeps the
/// event loop (and the process) alive after the main window is gone.
pub(in crate::gui) fn close_compare_window() {
    host::close_embedded_session();
    host::close_window(true);
}

/// "Apply This Candidate" of the pane: re-checks that Optimize would still commit what was
/// compared, closes the pane, then invokes its OWN Apply handler
/// (`EditorModel.optimize_apply()`), so undo, dirty and generation bookkeeping are
/// exactly the Apply button's.
fn on_keep(deps: &CompareDeps) {
    let Some(ui) = deps.ui.upgrade() else {
        return;
    };
    let Some(guard) = host::keep_guard() else {
        return;
    };
    let still_current = {
        let Ok(st) = deps.state.try_borrow() else {
            return;
        };
        origins::guard_still_matches(&guard, &st)
    };
    if !still_current {
        show_toast(
            &ui,
            "The change you compared is no longer the pending one -- open Compare again to \
             see the current one.",
            MessageKind::Warning,
        );
        return;
    }
    host::close_embedded_session();
    ui.global::<EditorModel>().invoke_optimize_apply();
}

/// "Discard" of the pane: closes it and turns the Optimize tab's "Preview" checkbox off
/// through its own toggle handler. The pending result itself stays, so the cutter can adjust
/// it and compare again.
fn on_discard(deps: &CompareDeps) {
    host::close_embedded_session();
    let Some(ui) = deps.ui.upgrade() else {
        return;
    };
    ui.global::<EditorModel>()
        .invoke_optimize_preview_toggled(false);
}

/// Registers the view callbacks both surfaces share on `model`: orbit, zoom, reset,
/// the drag release rule, and the layout, renderer and size switches. Each acts on the
/// live session of `surface` only.
fn register_view_callbacks(model: &CompareModel<'_>, surface: Surface) {
    model.on_orbit(move |dx, dy| {
        host::change_pose(surface, |pose, _| session::orbit(pose, dx, dy));
    });
    model.on_zoom(move |delta| {
        host::change_pose(surface, |pose, radius| session::zoom(pose, delta, radius));
    });
    model.on_reset_pose(move || {
        host::change_pose(surface, |_, radius| session::default_pose(radius));
    });
    model.on_drag_begin(move || host::set_drag(surface, true));
    model.on_drag_end(move || host::set_drag(surface, false));
    // The slot size changes with the layout; `size_changed` follows on its own. The
    // selected renderer is re-read from the UI (its one source of truth) so the layout
    // switch keeps rendering -- and, when traced, tracing -- in the highlighted mode.
    // `request_frames` also bumps the generation and re-reads `mode_index` for the
    // solid request's `overlay_wanted`: entering Overlay (even with an unchanged camera)
    // therefore builds the difference layer, and leaving it simply stops building it.
    model.on_mode_changed(move || {
        let Some(handle) = host::handle(surface) else {
            return;
        };
        let renderer = Renderer::from_index(handle.with_model(|model| model.get_renderer_index()));
        if host::layout_switched(surface, renderer) {
            host::request_frames(surface, TRACED_DEBOUNCE);
        }
    });
    model.on_renderer_changed(move |index| {
        if host::set_renderer(surface, Renderer::from_index(index)) {
            host::request_frames(surface, Duration::ZERO);
        }
    });
    model.on_size_changed(move |width, height| {
        let Some(handle) = host::handle(surface) else {
            return;
        };
        let size = pixel_size(width, height, handle.scale_factor());
        if host::set_size(surface, size) {
            host::request_frames(surface, TRACED_DEBOUNCE);
        }
    });
}

/// Says `text` in the main window, where the buttons of a comparison are.
pub(super) fn tell(ui: &MainWindow, text: &str, kind: MessageKind) {
    show_toast(ui, text, kind);
}

/// "Compare Against" of the pane: re-opens the Optimize comparison with the other
/// reference. A refused reference change retains its frames, camera and picker selection. This
/// user action differs from a superseded Retarget proposal, whose old frames must go.
fn change_reference(deps: &CompareDeps, index: i32) {
    let shown = host::with_live_on(Surface::Embedded, |live| {
        (live.origin(), live.reference_index())
    });
    let Some((pane, (CompareOrigin::Optimize, previous))) = shown else {
        return;
    };
    let entry = Entry::Optimize(Reference::from_index(index));
    if let Err(refusal) = entries::try_open(deps, entry, Opening::Asked) {
        pane.with_model(|model| model.set_reference_index(previous));
        let (text, kind) = match refusal {
            Refusal::Told => return,
            Refusal::Because(text) => (text, MessageKind::Info),
            Refusal::Failed(text) => (text, MessageKind::Error),
        };
        if let Some(ui) = deps.ui.upgrade() {
            tell(&ui, &text, kind);
        }
    }
}

/// Registers the window's own callbacks -- once, when the window is created. The window shows
/// only comparisons with nothing to keep.
pub(super) fn register_window_callbacks(window: &CompareWindow, deps: &CompareDeps) {
    let model = window.global::<CompareModel>();
    register_view_callbacks(&model, Surface::Window);
    model.on_close(|| host::close_window(true));
    // The metrics strip's tilt average and pattern rating start by themselves once the strip is
    // shown (`host::on_session_built`); these buttons start one again after a Cancel or a failure.
    model.on_tilt_requested(|| host::start_tilt(Surface::Window));
    model.on_tilt_cancelled(|| host::cancel_tilt(Surface::Window));
    model.on_pattern_requested(|| host::start_pattern(Surface::Window));
    crate::gui::help::wire_help_buttons(window, &deps.ui);
    // The titlebar X is "Close": the window hides itself, so only the session goes.
    let x_window = window.as_weak();
    window.window().on_close_requested(move || {
        host::close_window(false);
        if let Some(window) = x_window.upgrade() {
            crate::gui::keyboard_home::hidden(&window);
        }
        slint::CloseRequestResponse::HideWindow
    });
}

/// The window on screen, created (and its callbacks registered) on first use.
///
/// # Errors
///
/// The system could not create or show the window.
pub(super) fn shown_window(deps: &CompareDeps) -> Result<CompareWindow, slint::PlatformError> {
    let window = match host::window() {
        Some(existing) => existing,
        None => new_window(deps)?,
    };
    crate::gui::window_front::show_in_front(&window)?;
    Ok(window)
}

/// Creates the window, wires it and stores it; not shown yet.
fn new_window(deps: &CompareDeps) -> Result<CompareWindow, slint::PlatformError> {
    let window = CompareWindow::new()?;
    crate::gui::keyboard_home::watch(&window);
    crate::gui::messages::install(&window);
    // Starts in the current theme and follows later changes.
    crate::gui::preferences::bind_window_theme(&window);
    host::bind_tilt_range(&window);
    register_window_callbacks(&window, deps);
    host::store_window(&window);
    Ok(window)
}

/// The live viewport's camera pose, centred -- the first view of a session that has no
/// previous session to continue from. The compare view keeps the stone in the middle of
/// its pictures: its renderers draw no pan.
fn viewport_pose(deps: &CompareDeps) -> CameraPose {
    let ctx = deps
        .render_ctx
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    CameraPose {
        roll: ctx.camera_roll,
        yaw: ctx.yaw,
        pitch: ctx.pitch,
        distance: ctx.distance,
        pan: [0.0, 0.0],
    }
}

/// Opens (or re-targets) `surface` on `request`: shows it at once with a
/// "Solving..." status, and solves both sides on a background thread -- a real
/// design can take seconds to solve, which must never freeze the UI. Replaces the
/// live session of `surface`; a session continuing on it keeps its camera. The optical
/// figures are scores: they are measured under the grading tray
/// (`SessionMetrics::measure`), whatever lights the viewport.
///
/// The window is shown before anything is replaced, so a failure leaves the old comparison as
/// it was. A window that only follows the design is neither created nor brought forward.
///
/// # Errors
///
/// The sentence saying that the window could not be opened.
pub(super) fn open_session(
    deps: &CompareDeps,
    surface: Surface,
    request: OpenRequest,
    follow: Option<Follow>,
    opening: Opening,
) -> Result<(), String> {
    let Some(target) = target_of(deps, surface, opening)? else {
        return Ok(());
    };
    let OpenRequest {
        reference,
        origin,
        guard,
        before,
        after,
    } = request;
    let after_waiting = after.is_absent();
    let before_unavailable = before.is_absent();
    // Every open, a refresh on the same surface included, clears the before/after/overlay
    // images: a previous original-design baseline or another candidate must never appear
    // under the new pair's labels. The camera (not the frames) is what a refresh keeps.
    let reference_index = reference.selected.index();
    let size_px = host::slot_size(&target);
    let renderer = target.with_model(|model| {
        model.set_before_label(before.label().into());
        model.set_after_label(after.label().into());
        model.set_before_image(Image::default());
        model.set_after_image(Image::default());
        model.set_overlay_image(Image::default());
        host::clear_strip(&model);
        model.set_after_waiting(after_waiting);
        model.set_before_unavailable(before_unavailable);
        if after_waiting || before_unavailable {
            model.set_mode_index(0);
        }
        model.set_reference_available(reference.original_label.is_some());
        model.set_reference_options(ModelRc::new(VecModel::from(
            reference_options(&reference)
                .into_iter()
                .map(SharedString::from)
                .collect::<Vec<_>>(),
        )));
        model.set_reference_index(reference_index);
        host::push_keep_problem(&model, Some(session::KEEP_WAITS));
        model.set_split_fraction(session::clamp_split_fraction(model.get_split_fraction()));
        Renderer::from_index(model.get_renderer_index())
    });
    let (id, old) = host::replace_live(NewLive {
        surface,
        origin,
        guard,
        renderer,
        size_px,
        reference_index,
        follow,
    });
    let pose = old
        .as_ref()
        .and_then(host::LiveSession::pose)
        .or_else(|| host::take_retained_pose(surface))
        .unwrap_or_else(|| viewport_pose(deps));
    host::seed_pose(id, pose);
    // The replaced session (workers, timer) is dropped with the cell released.
    drop(old);
    target.with_model(|model| {
        model.set_status(host::solving_status(renderer).into());
        model.set_is_open(true);
        model.set_optimizer_inline_open(
            surface == Surface::Embedded && origin == CompareOrigin::Optimize,
        );
    });
    // A click or its answer opens the window; a follow does not.
    if matches!(target, SurfaceHandle::Window(_))
        && opening != Opening::Follows
        && let Some(ui) = deps.ui.upgrade()
    {
        raise(&ui, COMPARE_WINDOW_OPENED);
    }
    let job = host::SolveJob {
        id,
        sides: (before.into_input(), after.into_input()),
        origin,
        pose,
    };
    if let Err(refused) = host::submit_solve(surface, job) {
        warn!(error = %refused.error, "Could not start the compare solve thread.");
        // Nothing will ever solve this session: say so instead of showing "Solving..." for good.
        host::on_session_failed(id, SolveFailure::NotStarted);
    }
    Ok(())
}

/// The surface a comparison of `opening` is shown on, `None` when there is none to show it on.
///
/// # Errors
///
/// The sentence saying that the window could not be opened.
fn target_of(
    deps: &CompareDeps,
    surface: Surface,
    opening: Opening,
) -> Result<Option<SurfaceHandle>, String> {
    if surface == Surface::Window && opening != Opening::Follows {
        let window = shown_window(deps)
            .map_err(|error| format!("The Compare window could not be opened: {error}."))?;
        return Ok(Some(SurfaceHandle::Window(window)));
    }
    Ok(host::handle(surface))
}

/// The entry handles, `None` before [`setup_entry_callbacks`] has run.
pub(super) fn entry_deps() -> Option<CompareDeps> {
    ENTRY_DEPS.with(Clone::clone)
}

/// Opens the pop-out window on two designs from the Variants view.
///
/// `first` goes on the before side and `second` on the after side. View only (no Keep or
/// Discard). Does nothing before [`setup_entry_callbacks`] has run.
pub(in crate::gui::editor) fn open_variants_compare(first: VariantSide, second: VariantSide) {
    let Some(deps) = entry_deps() else {
        return;
    };
    entries::open(&deps, Entry::Pair(Box::new([first, second])));
}

/// [`open_variants_compare`] for sides a worker loaded: a text being typed meanwhile is not
/// applied half written.
pub(in crate::gui::editor) fn open_loaded_compare(first: VariantSide, second: VariantSide) {
    let Some(deps) = entry_deps() else {
        return;
    };
    entries::open_landed(&deps, Entry::Pair(Box::new([first, second])));
}

/// Wires the main window's inline optimizer comparisons, snapshot entry, shared view
/// controls, metrics, guarded Apply, and close/discard handlers.
pub(super) fn setup_entry_callbacks(ui: &MainWindow, deps: &CompareDeps) {
    host::set_main_window(ui);
    ENTRY_DEPS.set(Some(deps.clone()));
    let model = ui.global::<CompareModel>();
    let visibility_deps = deps.clone();
    model.on_inline_visibility_changed(move || {
        if let Some(ui) = visibility_deps.ui.upgrade() {
            crate::gui::render::render_visibility::recompute_tab_visible(
                &ui,
                &visibility_deps.render_ctx,
            );
        }
    });
    let optimize_deps = deps.clone();
    model.on_open_optimize(move || {
        let Some(ui) = optimize_deps.ui.upgrade() else {
            return;
        };
        let model = ui.global::<CompareModel>();
        let reference = if model.get_optimizer_inline_open() {
            Reference::from_index(model.get_reference_index())
        } else {
            Reference::Current
        };
        entries::open(&optimize_deps, Entry::Optimize(reference));
    });
    let snapshot_deps = deps.clone();
    model.on_open_snapshot(move || entries::open(&snapshot_deps, Entry::Baseline));
    register_view_callbacks(&model, Surface::Embedded);
    let keep_deps = deps.clone();
    model.on_keep(move || on_keep(&keep_deps));
    let discard_deps = deps.clone();
    model.on_discard(move || on_discard(&discard_deps));
    model.on_close(host::close_embedded_session);
    model.on_tilt_requested(|| host::start_tilt(Surface::Embedded));
    model.on_tilt_cancelled(|| host::cancel_tilt(Surface::Embedded));
    model.on_pattern_requested(|| host::start_pattern(Surface::Embedded));
    let reference_deps = deps.clone();
    model.on_reference_changed(move |index| {
        change_reference(&reference_deps, index);
    });
    let embedded_deps = deps.clone();
    model.on_open_retarget_embedded(move || entries::open(&embedded_deps, Entry::Retarget));
    model.on_close_embedded(host::close_embedded_session);
}
