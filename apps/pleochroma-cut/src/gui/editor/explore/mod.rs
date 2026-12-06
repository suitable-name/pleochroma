//! Design Paths on the desktop: the glue between `PathsModel` and the engine.
//!
//! What a path is, how it is found and every sentence about it live elsewhere
//! (`pleochroma_cut_core::explore`, `pleochroma_editor::explore_view`). This folder does the rest:
//!
//! - [`run`]: the run thread (a worker that calls the engine, a 250 ms ticker), the one place that
//!   calls the search's entry points and chooses the scorer: the render server when one is set,
//!   else this computer.
//! - [`sense_run`]: "Look at This Design", and the sensing result kept for the design's generation
//!   (it feeds the Checks note, the live figures' Center card and the Optical Diagnostics' own look
//!   through the places that read [`current_sense`]).
//! - [`state`]: the form, the progress, the stored runs, the breadcrumb, the dismissed set and the
//!   selection; the first half is pure.
//! - [`rows`] and [`view`]: the view data as Slint structs, pushed to both instances of
//!   `PathsModel` (the main window's and the pop-out window's) by one function.
//! - [`pictures`] and [`detail`]: the card pictures and the detail page's traces, on worker threads.
//! - [`actions`]: what the controls do.
//!
//! Everything runs on the UI thread except the workers; they hand owned data back through
//! `Weak::upgrade_in_event_loop`. A slow timer ([`poll`]) notices a design edit and the Optical
//! Diagnostics' look, as no other module reports them to this one.

mod actions;
mod detail;
mod pictures;
mod rows;
mod run;
mod sense_run;
mod state;
#[cfg(test)]
mod tests;
mod view;

use self::{
    state::{PanelState, with_panel},
    view::Side,
};
use crate::{
    MainWindow, OpticalModel, PathsModel, PathsWindow, Theme,
    bridge::render_thread::RenderContext,
    gui::{
        editor::state::EditorState,
        show_toast,
        solid_preview::preview_state::{SolidLastSolved, SolidPreviewState},
    },
};
use pleochroma::optics::materials::GemMaterial;
use pleochroma_cut_core::{Design, explore::SenseResult};
use slint::{ComponentHandle, Timer, TimerMode, Weak};
use std::{
    cell::RefCell,
    rc::Rc,
    sync::{Arc, Mutex},
    time::Duration,
};

/// How often the panel looks for a design edit and for the layers' look.
const POLL_INTERVAL: Duration = Duration::from_millis(300);

/// The handles the actions need, kept for the life of the window.
struct Deps {
    state: Rc<RefCell<EditorState>>,
    render_ctx: Arc<Mutex<RenderContext>>,
    preview_state: Arc<SolidPreviewState>,
    solid_last_solved: SolidLastSolved,
}

impl Deps {
    /// The open design and its generation, `None` while the editor state is borrowed.
    fn open_design(&self) -> Option<(Design, u64)> {
        let state = self.state.try_borrow().ok()?;
        Some((state.design.clone(), state.current_generation()))
    }

    /// The generation of the open design, `None` while the editor state is borrowed.
    fn generation(&self) -> Option<u64> {
        Some(self.state.try_borrow().ok()?.current_generation())
    }

    /// The catalogue's custom materials.
    fn custom_materials(&self) -> Vec<GemMaterial> {
        self.render_ctx
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .custom_materials
            .as_ref()
            .clone()
    }
}

thread_local! {
    static DEPS: RefCell<Option<Rc<Deps>>> = const { RefCell::new(None) };
    static POLLER: RefCell<Option<Timer>> = const { RefCell::new(None) };
}

/// The handles, once [`setup_explore`] has run.
fn deps() -> Option<Rc<Deps>> {
    DEPS.with(|cell| cell.borrow().clone())
}

/// The sensing result of the open design, when one is kept for its current generation.
///
/// Read by the Checks note's worker and by [`super::verdict::apply_sense`].
#[must_use]
pub(in crate::gui::editor) fn current_sense() -> Option<Arc<SenseResult>> {
    let now = deps().and_then(|deps| deps.generation());
    with_panel(|panel| {
        panel
            .sense
            .as_ref()
            .filter(|stored| now.is_none_or(|generation| generation == stored.generation))
            .map(|stored| Arc::clone(&stored.sense))
    })
}

/// Opens the Paths view of the Optimize tab from a Check's "Explore Paths" button.
pub(in crate::gui::editor) fn open_paths_from_checks(ui: &MainWindow) {
    actions::open_paths(ui);
}

/// Opens the Paths view of the Optimize tab from the Optimize result's "Explore Paths" offer.
pub(in crate::gui::editor) fn open_paths_from_optimize(ui: &MainWindow) {
    actions::open_paths(ui);
}

/// Lets go of everything the Paths panel holds for a window that is going away.
pub(in crate::gui::editor) fn release_window_state() {
    view::release_window();
    pictures::clear();
    with_panel(|panel| *panel = PanelState::default());
    DEPS.with(|cell| *cell.borrow_mut() = None);
    POLLER.with(|cell| *cell.borrow_mut() = None);
}

/// Wires `PathsModel` of the main window and starts the panel's timer.
pub(in crate::gui::editor) fn setup_explore(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    preview_state: &Arc<SolidPreviewState>,
    solid_last_solved: &SolidLastSolved,
) {
    let handles = Rc::new(Deps {
        state: Rc::clone(state),
        render_ctx: Arc::clone(render_ctx),
        preview_state: Arc::clone(preview_state),
        solid_last_solved: Arc::clone(solid_last_solved),
    });
    DEPS.with(|cell| *cell.borrow_mut() = Some(handles));
    with_panel(|panel| *panel = PanelState::default());
    let weak = ui.as_weak();
    wire(&ui.global::<PathsModel>(), Side::Main, &weak);
    let timer = Timer::default();
    let poll_weak = ui.as_weak();
    timer.start(TimerMode::Repeated, POLL_INTERVAL, move || {
        if let Some(ui) = poll_weak.upgrade() {
            poll(&ui);
        }
    });
    POLLER.with(|cell| *cell.borrow_mut() = Some(timer));
    // A change of the "Tilt Average Range" averages the open detail page again.
    let tilt_weak = ui.as_weak();
    crate::gui::preferences::register_tilt_range_sink(move |_degrees| {
        let Some(ui) = tilt_weak.upgrade() else {
            return false;
        };
        if ui.global::<PathsModel>().get_detail_open() {
            detail::fill(&ui);
        }
        true
    });
    view::push_all(ui);
}

/// One tick of the timer: an edit of the design drops what described the old one, and the layers'
/// own look switches the waiting layer on when it has landed.
fn poll(ui: &MainWindow) {
    if let Some(now) = deps().and_then(|deps| deps.generation()) {
        let changed = with_panel(|panel| {
            let changed = panel.seen_generation != now;
            panel.seen_generation = now;
            changed
        });
        if changed {
            design_changed(ui, now);
        }
    }
    if let Some(deps) = deps()
        && actions::mark_light_difference(&deps)
    {
        view::push_all(ui);
    }
    let waiting = with_panel(|panel| panel.pending_layer);
    if let Some(layer) = waiting
        && ui.global::<OpticalModel>().get_pattern_sensed()
    {
        with_panel(|panel| panel.pending_layer = None);
        actions::switch_layer(ui, layer);
    }
}

/// The design changed: the sensing result is dropped (the Center card goes whether or not this
/// panel showed it), and a preview that was on the stone is gone with the redraw.
fn design_changed(ui: &MainWindow, now: u64) {
    let stale = with_panel(|panel| {
        panel.previewed = None;
        panel
            .sense
            .as_ref()
            .is_some_and(|stored| stored.generation != now)
    });
    if stale {
        sense_run::drop_sense(ui);
    } else {
        crate::gui::editor::center_figures::show(ui, None);
    }
    view::push_all(ui);
}

/// A callback without an argument: the instance's own values are copied to the other one first.
fn plain(weak: &Weak<MainWindow>, side: Side, handler: fn(&MainWindow)) -> impl Fn() + 'static {
    let weak = weak.clone();
    move || {
        if let Some(ui) = weak.upgrade() {
            view::mirror_inputs(&ui, side);
            handler(&ui);
        }
    }
}

/// A callback with one number.
fn numbered(
    weak: &Weak<MainWindow>,
    side: Side,
    handler: fn(&MainWindow, i32),
) -> impl Fn(i32) + 'static {
    let weak = weak.clone();
    move |value| {
        if let Some(ui) = weak.upgrade() {
            view::mirror_inputs(&ui, side);
            handler(&ui, value);
        }
    }
}

/// A callback with two numbers.
fn paired(
    weak: &Weak<MainWindow>,
    side: Side,
    handler: fn(&MainWindow, i32, i32),
) -> impl Fn(i32, i32) + 'static {
    let weak = weak.clone();
    move |first, second| {
        if let Some(ui) = weak.upgrade() {
            view::mirror_inputs(&ui, side);
            handler(&ui, first, second);
        }
    }
}

/// Answers every callback of one instance of `PathsModel`.
fn wire(model: &PathsModel<'_>, side: Side, weak: &Weak<MainWindow>) {
    wire_form_and_run(model, side, weak);
    wire_cards(model, side, weak);
    wire_detail_and_places(model, side, weak);
}

/// The mode, the form and the run.
fn wire_form_and_run(model: &PathsModel<'_>, side: Side, weak: &Weak<MainWindow>) {
    model.on_mode_changed(plain(weak, side, actions::mode_changed));
    model.on_back_to_optimize(plain(weak, side, view::push_all));
    model.on_form_edited(plain(weak, side, view::push_all));
    model.on_size_picked(numbered(weak, side, |ui, _size| {
        view::each_model(ui, |model| {
            model.set_seeds_text(slint::SharedString::new());
            model.set_refine_text(slint::SharedString::new());
            model.set_steps_text(slint::SharedString::new());
        });
        view::push_all(ui);
    }));
    model.on_look_at_design(plain(weak, side, sense_run::look));
    model.on_explore(plain(weak, side, |ui| actions::start_run(ui, None)));
    model.on_explore_again(plain(weak, side, |ui| actions::start_run(ui, None)));
    model.on_stop(plain(weak, side, actions::stop));
    model.on_show_in_live_render(numbered(weak, side, actions::show_in_live_render));
}

/// The cards.
fn wire_cards(model: &PathsModel<'_>, side: Side, weak: &Weak<MainWindow>) {
    model.on_explore_again_without_meet_points(plain(
        weak,
        side,
        actions::explore_again_without_meet_points,
    ));
    model.on_show_dismissed(plain(weak, side, actions::show_dismissed));
    model.on_breadcrumb_start(plain(weak, side, actions::breadcrumb_start));
    model.on_refresh_pictures(plain(weak, side, actions::refresh_pictures));
    model.on_select(numbered(weak, side, actions::select));
    model.on_preview(numbered(weak, side, actions::preview));
    model.on_compare(numbered(weak, side, actions::compare));
    model.on_apply(numbered(weak, side, actions::apply));
    model.on_apply_step(paired(weak, side, actions::apply_step));
    model.on_save_as_variant(numbered(weak, side, actions::save_as_variant));
    model.on_keep_as_trial(numbered(weak, side, actions::keep_as_trial));
    model.on_explore_further(numbered(weak, side, actions::explore_further));
    model.on_dismiss(numbered(weak, side, actions::dismiss));
}

/// The detail page and where the gallery is.
fn wire_detail_and_places(model: &PathsModel<'_>, side: Side, weak: &Weak<MainWindow>) {
    model.on_open_detail(numbered(weak, side, actions::open_detail));
    model.on_close_detail(plain(weak, side, view::push_all));
    model.on_previous_path(plain(weak, side, |ui| actions::step_detail(ui, -1)));
    model.on_next_path(plain(weak, side, |ui| actions::step_detail(ui, 1)));
    model.on_open_gallery(plain(weak, side, |ui| {
        view::each_model(ui, |model| model.set_gallery_open(true));
    }));
    model.on_close_gallery(plain(weak, side, close_gallery));
    model.on_pop_out(plain(weak, side, pop_out));
    model.on_dock(plain(weak, side, dock));
}

/// "Close" in the gallery's header: the gallery goes and a preview ends with it.
fn close_gallery(ui: &MainWindow) {
    actions::end_preview(ui);
    view::each_model(ui, |model| {
        model.set_gallery_open(false);
        model.set_preview_alone(false);
    });
    view::push_all(ui);
}

/// The pop-out window, created on first use.
fn ensure_window(ui: &MainWindow) -> Option<PathsWindow> {
    if let Some(window) = view::window() {
        return Some(window);
    }
    let window = match PathsWindow::new() {
        Ok(window) => window,
        Err(error) => {
            tracing::warn!("Could not create the Paths window: {error}");
            return None;
        }
    };
    let theme_weak = window.as_weak();
    crate::gui::preferences::register_theme_sink(move |high_contrast| {
        let Some(window) = theme_weak.upgrade() else {
            return false;
        };
        window.global::<Theme>().set_high_contrast(high_contrast);
        true
    });
    let weak = ui.as_weak();
    wire(&window.global::<PathsModel>(), Side::Window, &weak);
    window.window().on_close_requested(move || {
        if let Some(ui) = weak.upgrade() {
            dock(&ui);
        }
        slint::CloseRequestResponse::HideWindow
    });
    view::store_window(&window);
    view::mirror_inputs(ui, Side::Main);
    Some(window)
}

/// "Pop Out": the gallery moves into its window.
fn pop_out(ui: &MainWindow) {
    let Some(window) = ensure_window(ui) else {
        show_toast(ui, "The Paths window could not be opened.", "error");
        return;
    };
    view::each_model(ui, |model| {
        model.set_popped_out(true);
        model.set_gallery_open(true);
    });
    view::push_all(ui);
    if let Err(error) = window.show() {
        tracing::warn!("Could not show the Paths window: {error}");
        view::each_model(ui, |model| model.set_popped_out(false));
    }
}

/// "Dock", or the window's close: the gallery comes back inline.
fn dock(ui: &MainWindow) {
    if let Some(window) = view::window() {
        let _ = window.hide();
    }
    view::each_model(ui, |model| {
        model.set_popped_out(false);
        model.set_gallery_open(true);
    });
    view::push_all(ui);
}
