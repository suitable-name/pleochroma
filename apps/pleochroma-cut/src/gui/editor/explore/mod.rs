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
//! - [`state`]: the desktop's stored runs and panel fields; the form, the progress, the levels,
//!   the breadcrumb and the selection rules are `pleochroma_editor::explore_view`'s.
//! - [`rows`] and [`view`]: the view data as Slint structs, pushed to both instances of
//!   `PathsModel` (the main window's and the pop-out window's) by one function.
//! - [`pictures`] and [`detail`]: the card pictures and the detail page's traces, on worker threads.
//! - [`actions`]: what the controls do; [`page`] has the detail page's part of them.
//!
//! Everything runs on the UI thread except the workers; they hand owned data back through
//! `Weak::upgrade_in_event_loop`. An edit, another document and a changed light are reported to
//! it: [`design_moved`] and the light watch of the render context.

mod actions;
mod apply;
mod detail;
mod detail_cache;
mod grid;
#[cfg(test)]
mod grid_tests;
mod page;
mod pictures;
#[cfg(test)]
mod recovery_tests;
mod rows;
mod run;
mod sense_run;
mod shown;
#[cfg(any(test, feature = "ui-harness"))]
mod staged;
mod state;
#[cfg(test)]
mod tests;
mod view;

use self::{
    state::{Level, Origin, StoredRun, with_panel},
    view::Side,
};
use crate::{
    MainWindow, PathsAlone, PathsModel, PathsWindow,
    bridge::render_thread::RenderContext,
    gui::{
        editor::{state::EditorState, stone_preview, variants::VariantsHandle},
        messages::MessageKind,
        show_toast,
        solid_preview::preview_state::{SolidLastSolved, SolidPreviewState},
        window_local::window_local,
    },
};
use pleochroma::optics::materials::GemMaterial;
use pleochroma_cut_core::{Design, explore::SenseResult};
use pleochroma_editor::{
    DesignWatch, HistoryDesignId,
    explore_view::text::{BUSY_TEXT, STALE_STONE_TEXT, STALE_TEXT},
    material_lookup::selection_specific_gravity,
    stone_preview::PreviewOwner,
};
use slint::{ComponentHandle, Weak};
use std::{
    cell::RefCell,
    rc::Rc,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

/// The handles the actions need, kept for the life of the window.
struct Deps {
    state: Rc<RefCell<EditorState>>,
    render_ctx: Arc<Mutex<RenderContext>>,
    preview_state: Arc<SolidPreviewState>,
    solid_last_solved: SolidLastSolved,
    /// The window's Variants state, for "Save as Variant...".
    variants: VariantsHandle,
    /// Names the open design also while the editor state is borrowed.
    watch: DesignWatch,
}

impl Deps {
    /// The open design and its generation, `None` while the editor state is borrowed.
    fn open_design(&self) -> Option<(Design, u64)> {
        let state = self.state.try_borrow().ok()?;
        Some((state.design.clone(), state.current_generation()))
    }

    /// The open design's origin, if the editor state can be borrowed.
    fn origin(&self) -> Option<Origin> {
        let state = self.state.try_borrow().ok()?;
        Some(Origin::of(&state.session))
    }

    /// The generation of the open design, `None` while the editor state is borrowed.
    fn generation(&self) -> Option<u64> {
        Some(self.state.try_borrow().ok()?.current_generation())
    }

    /// The catalogue's custom materials, shared with the window.
    fn custom_materials(&self) -> Arc<Vec<GemMaterial>> {
        RenderContext::custom_catalog(&self.render_ctx)
    }

    /// The specific gravity a stone of `design` weighs at, the custom materials' recorded
    /// figures included.
    fn gravity_of(&self, design: &Design) -> Option<f64> {
        let custom = Arc::clone(
            &self
                .render_ctx
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .custom_material_specific_gravity,
        );
        selection_specific_gravity(&design.material, &custom)
    }

    /// Whether the open design's stone is another one than `run` was asked in; `None` while
    /// the editor is in use.
    fn stone_changed(&self, run: &StoredRun) -> Option<bool> {
        let (design, _) = self.open_design()?;
        let Ok(stone) = RenderContext::design_material(&self.render_ctx, &design) else {
            return Some(true);
        };
        Some(!run.rates(&stone.rendered(0.0), self.gravity_of(&design)))
    }

    /// Why nothing can be applied from `level` now; `None` when it can.
    fn refusal(&self, level: &Level) -> Option<&'static str> {
        let Some(open) = self.origin() else {
            return Some(BUSY_TEXT);
        };
        if !level.origin.is_current(&open) {
            return Some(STALE_TEXT);
        }
        (self.stone_changed(&level.run) == Some(true)).then_some(STALE_STONE_TEXT)
    }
}

/// Whether the shown level cannot be applied or explored further now; the reason is told. No
/// level reads as a stale one.
fn refused(ui: &MainWindow, deps: &Deps) -> bool {
    let reason = match with_panel(|panel| panel.level().map(|level| deps.refusal(level))) {
        Some(None) => return false,
        Some(Some(reason)) => reason,
        None => STALE_TEXT,
    };
    let kind = if reason == BUSY_TEXT {
        MessageKind::Info
    } else {
        MessageKind::Warning
    };
    show_toast(ui, reason, kind);
    true
}

/// Notes whether the shown run was asked in another stone than the design has now. While the
/// editor is in use the note stays as it is.
fn note_stone(deps: &Deps) {
    let Some(run) = with_panel(|panel| panel.level().map(|level| Arc::clone(&level.run))) else {
        return;
    };
    if let Some(changed) = deps.stone_changed(&run) {
        with_panel(|panel| panel.stone_changed = changed);
    }
}

/// The custom materials changed. The work is posted, because the caller may hold the editor or
/// the render context.
pub(in crate::gui) fn materials_changed(ui: &MainWindow) {
    // Without an event loop there is no window that shows a result.
    let _ = ui
        .as_weak()
        .upgrade_in_event_loop(|ui| materials_moved(&ui));
}

/// Marks a result of another stone, and drops a look rated in the old form of a custom material.
fn materials_moved(ui: &MainWindow) {
    let Some(deps) = deps() else {
        return;
    };
    note_stone(&deps);
    let named = deps.open_design().and_then(|(design, _)| design.material.name);
    if let Some(name) = named {
        let custom = RenderContext::custom_catalog(&deps.render_ctx);
        if custom
            .iter()
            .any(|material| material.name.eq_ignore_ascii_case(&name))
        {
            sense_run::drop_sense(ui);
        }
    }
    view::push_all(ui);
}

/// The stone's preview changed: the bar over a previewed path goes when no path holds the stone.
pub(in crate::gui::editor) fn preview_changed(ui: &MainWindow) {
    if !matches!(
        stone_preview::current(ui),
        Some((PreviewOwner::Path { .. }, _))
    ) {
        page::end_alone(ui, PathsAlone::Preview);
    }
    view::push_all(ui);
}

window_local! {
    /// The handles the panel was set up with.
    static DEPS: Option<Rc<Deps>>, holds: Option::is_some;
}

/// The handles, once [`setup_explore`] has run.
fn deps() -> Option<Rc<Deps>> {
    DEPS.with(Clone::clone)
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
            .map(|stored| Arc::clone(&stored.base.sense))
    })
}

/// Builds the gallery's rows from the model's cards with the column count the gallery last
/// reported, for the UI harness and the screens that fill the model
/// without the gallery's callback; not part of the app.
#[cfg(feature = "ui-harness")]
pub(in crate::gui) fn harness_rebuild_paths_grid(model: &PathsModel<'_>) {
    grid::rebuild_with_reported_columns(model);
}

// The staged results of the UI harness.
#[cfg(feature = "ui-harness")]
pub(in crate::gui) use staged::{harness_repeat_paths, show as harness_show_paths_result};

/// A clone of the live Paths window, or `None` when it was never created or was dropped; for the
/// UI harness, not part of the app.
#[cfg(feature = "ui-harness")]
#[must_use]
pub(in crate::gui) fn harness_window() -> Option<PathsWindow> {
    view::window()
}

/// The parts every detail fill asked for since the shown result began, by name, in order;
/// for the UI harness.
#[cfg(feature = "ui-harness")]
#[must_use]
pub(in crate::gui) fn harness_detail_asks() -> Vec<Vec<&'static str>> {
    use self::state::Asks;
    const NAMES: [(&str, u8); 4] = [
        ("path", Asks::PATH),
        ("path_wide", Asks::PATH_WIDE),
        ("base_maps", Asks::BASE_MAPS),
        ("base_wide", Asks::BASE_WIDE),
    ];
    with_panel(|panel| {
        panel
            .detail
            .asks_log
            .iter()
            .map(|asks| {
                NAMES
                    .iter()
                    .filter(|(_, part)| asks.has(*part))
                    .map(|(name, _)| *name)
                    .collect()
            })
            .collect()
    })
}

/// Opens the Paths view of the Optimize tab: a Check's button, the offer of the Optimize result,
/// the palette.
pub(in crate::gui::editor) fn open_paths(ui: &MainWindow) {
    actions::open_paths(ui);
}

/// Makes Paths the view of the Optimize tab.
pub(in crate::gui::editor) fn show_paths_view(ui: &MainWindow) {
    actions::show_paths_view(ui);
}

/// Takes the Paths view off the Optimize tab.
pub(in crate::gui::editor) fn leave_paths_view(ui: &MainWindow) {
    actions::leave_paths_view(ui);
}

/// Hides the standalone Paths window before the main event loop exits.
pub(in crate::gui) fn close_popout_for_app() {
    if let Some(window) = view::window() {
        let _ = window.hide();
    }
    view::release_window();
}

/// Wires `PathsModel` of the main window and listens to the light of the render context.
pub(in crate::gui::editor) fn setup_explore(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    preview_state: &Arc<SolidPreviewState>,
    solid_last_solved: &SolidLastSolved,
    variants: &VariantsHandle,
) {
    let handles = Rc::new(Deps {
        state: Rc::clone(state),
        render_ctx: Arc::clone(render_ctx),
        preview_state: Arc::clone(preview_state),
        solid_last_solved: Arc::clone(solid_last_solved),
        variants: variants.clone(),
        watch: state.borrow().design_watch(),
    });
    DEPS.set(Some(handles));
    // So that another document is told apart from the first one on: the first `design_moved`
    // may already be another one.
    let open_at_setup = state.borrow().current_design_id();
    with_panel(|panel| panel.seen_document = Some(open_at_setup));
    let weak = ui.as_weak();
    wire(&ui.global::<PathsModel>(), Side::Main, &weak);
    view::push_fixed_texts(&ui.global::<PathsModel>());
    watch_the_light(ui, render_ctx);
    // A change of the "Tilt Average Range" averages the open detail page again.
    let tilt_weak = ui.as_weak();
    crate::gui::preferences::register_tilt_range_sink(move |_degrees| {
        let Some(ui) = tilt_weak.upgrade() else {
            return false;
        };
        page::range_changed(&ui);
        true
    });
    // A change of the palette repaints the maps of the open detail page.
    let theme_weak = ui.as_weak();
    crate::gui::preferences::register_theme_sink(move |high_contrast| {
        let Some(ui) = theme_weak.upgrade() else {
            return false;
        };
        detail::show_open(&ui, high_contrast);
        true
    });
    view::push_all(ui);
}

/// Has a changed light reported on the window thread. The listener runs while the context is
/// locked, so it only posts, once for all changes of a turn.
fn watch_the_light(ui: &MainWindow, render_ctx: &Arc<Mutex<RenderContext>>) {
    let posted = Arc::new(AtomicBool::new(false));
    let weak = ui.as_weak();
    RenderContext::lock(render_ctx).light_watch.set(move || {
        if !posted.swap(true, Ordering::AcqRel) {
            let posted = Arc::clone(&posted);
            // Without an event loop there is no window that shows a result.
            let _ = weak.upgrade_in_event_loop(move |ui| {
                posted.store(false, Ordering::Release);
                light_changed(&ui);
            });
        }
    });
}

/// The light of the viewport changed: offers "Refresh Pictures" when it is another one than the
/// shown pictures were made under, and takes the offer back when it is theirs again.
pub(super) fn light_changed(ui: &MainWindow) {
    if deps().is_some_and(|deps| actions::mark_light_difference(&deps)) {
        view::push_all(ui);
    }
}

/// The open design is another one now: another document drops the result, an edit of the same
/// one drops an outdated look and marks the result. A second call for the same design changes
/// nothing.
pub(in crate::gui::editor) fn design_moved(ui: &MainWindow, design: &HistoryDesignId) {
    with_panel(|panel| panel.design_moved_to(design));
    // The layer of Optical Diagnostics goes with an edit, and so does its bar.
    page::end_alone(ui, PathsAlone::Layer);
    if with_panel(|panel| panel.note_document(design)) {
        actions::document_replaced(ui);
        return;
    }
    let deps = deps();
    if let Some(deps) = &deps {
        note_stone(deps);
    }
    match deps.and_then(|deps| deps.generation()) {
        Some(now) => design_changed(ui, now),
        None => view::push_all(ui),
    }
}

/// The design changed: an outdated sensing result is dropped (the Center card goes whether or
/// not this panel showed it). A look at the design as it is now stays.
fn design_changed(ui: &MainWindow, now: u64) {
    let current = with_panel(|panel| panel.sense.as_ref().map(|stored| stored.generation == now));
    match current {
        Some(false) => sense_run::drop_sense(ui),
        None => crate::bridge::center_card::show(ui, None),
        Some(true) => {}
    }
    view::push_all(ui);
}

/// A callback without an argument.
fn plain(weak: &Weak<MainWindow>, handler: fn(&MainWindow)) -> impl Fn() + 'static {
    let weak = weak.clone();
    move || {
        if let Some(ui) = weak.upgrade() {
            handler(&ui);
        }
    }
}

/// A callback with one value.
fn numbered<V: 'static>(
    weak: &Weak<MainWindow>,
    handler: fn(&MainWindow, V),
) -> impl Fn(V) + 'static {
    let weak = weak.clone();
    move |value| {
        if let Some(ui) = weak.upgrade() {
            handler(&ui, value);
        }
    }
}

/// A callback with two numbers.
fn paired(
    weak: &Weak<MainWindow>,
    handler: fn(&MainWindow, i32, i32),
) -> impl Fn(i32, i32) + 'static {
    let weak = weak.clone();
    move |first, second| {
        if let Some(ui) = weak.upgrade() {
            handler(&ui, first, second);
        }
    }
}

/// Answers every callback of one instance of `PathsModel`.
fn wire(model: &PathsModel<'_>, side: Side, weak: &Weak<MainWindow>) {
    wire_form_and_run(model, weak);
    wire_cards(model, weak);
    wire_detail_and_places(model, weak);
    grid::wire(model, side, weak);
}

/// The mode, the form and the run.
fn wire_form_and_run(model: &PathsModel<'_>, weak: &Weak<MainWindow>) {
    model.on_form_edited(plain(weak, view::push_form));
    model.on_size_picked(plain(weak, |ui| {
        let model = ui.global::<PathsModel>();
        model.set_seeds_text(slint::SharedString::new());
        model.set_refine_text(slint::SharedString::new());
        model.set_steps_text(slint::SharedString::new());
        view::push_form(ui);
    }));
    model.on_look_at_design(plain(weak, sense_run::look));
    model.on_explore(plain(weak, |ui| actions::start_run(ui, None)));
    model.on_explore_again(plain(weak, |ui| actions::start_run(ui, None)));
    model.on_stop(plain(weak, actions::stop));
    model.on_show_in_live_render(numbered(weak, actions::show_in_live_render));
}

/// The cards.
fn wire_cards(model: &PathsModel<'_>, weak: &Weak<MainWindow>) {
    model.on_explore_again_without_meet_points(plain(
        weak,
        actions::explore_again_without_meet_points,
    ));
    model.on_show_dismissed(plain(weak, actions::show_dismissed));
    model.on_breadcrumb_start(plain(weak, actions::breadcrumb_start));
    model.on_refresh_pictures(plain(weak, actions::refresh_pictures));
    model.on_select(numbered(weak, actions::select));
    model.on_preview(numbered(weak, actions::preview));
    model.on_compare(numbered(weak, actions::compare));
    model.on_apply(numbered(weak, apply::apply));
    model.on_apply_step(paired(weak, apply::apply_step));
    model.on_save_as_variant(numbered(weak, apply::save_as_variant));
    model.on_keep_as_trial(numbered(weak, apply::keep_as_trial));
    model.on_explore_further(numbered(weak, actions::explore_further));
    model.on_dismiss(numbered(weak, actions::dismiss));
}

/// The detail page and where the gallery is.
fn wire_detail_and_places(model: &PathsModel<'_>, weak: &Weak<MainWindow>) {
    model.on_open_detail(numbered(weak, page::open_detail));
    model.on_close_detail(plain(weak, page::close_detail));
    model.on_previous_path(plain(weak, |ui| page::step_detail(ui, -1)));
    model.on_next_path(plain(weak, |ui| page::step_detail(ui, 1)));
    model.on_toggle_section(numbered(weak, page::toggle_section));
    model.on_pick_map_layer(numbered(weak, page::pick_map_layer));
    model.on_open_gallery(plain(weak, |ui| {
        ui.global::<PathsModel>().set_gallery_open(true);
    }));
    model.on_close_gallery(plain(weak, close_gallery));
    model.on_back_to_paths(plain(weak, page::back_to_paths));
    model.on_pop_out(plain(weak, pop_out));
    model.on_dock(plain(weak, dock));
}

/// "Close" in the gallery's header: the gallery goes and a preview ends with it.
fn close_gallery(ui: &MainWindow) {
    actions::end_preview(ui);
    let model = ui.global::<PathsModel>();
    model.set_gallery_open(false);
    page::back_to_paths(ui);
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
    crate::gui::keyboard_home::watch(&window);
    crate::gui::messages::install(&window);
    crate::gui::help::wire_help_buttons(&window, &ui.as_weak());
    crate::gui::preferences::bind_window_theme(&window);
    let weak = ui.as_weak();
    wire(&window.global::<PathsModel>(), Side::Window, &weak);
    view::push_fixed_texts(&window.global::<PathsModel>());
    let window_weak = window.as_weak();
    window.window().on_close_requested(move || {
        if let Some(ui) = weak.upgrade() {
            dock(&ui);
        } else if let Some(window) = window_weak.upgrade() {
            crate::gui::keyboard_home::hidden(&window);
        }
        slint::CloseRequestResponse::HideWindow
    });
    view::store_window(&window);
    Some(window)
}

/// "Pop Out": the gallery moves into its window.
fn pop_out(ui: &MainWindow) {
    pop_out_into(ui, ensure_window(ui));
}

/// [`pop_out`] into `window`, `None` when it could not be created. A window made while a page
/// is open gets the page too.
fn pop_out_into(ui: &MainWindow, window: Option<PathsWindow>) {
    let Some(window) = window else {
        show_toast(ui, "The Paths window could not be opened.", MessageKind::Error);
        return;
    };
    let model = ui.global::<PathsModel>();
    model.set_popped_out(true);
    model.set_gallery_open(true);
    page::cards_changed(ui, true);
    if let Err(error) = crate::gui::window_front::show_in_front(&window) {
        tracing::warn!("Could not show the Paths window: {error}");
        model.set_popped_out(false);
    }
}

/// "Dock", or the window's close: the gallery comes back inline.
fn dock(ui: &MainWindow) {
    if let Some(window) = view::window() {
        crate::gui::keyboard_home::hidden(&window);
        let _ = window.hide();
    }
    let model = ui.global::<PathsModel>();
    model.set_popped_out(false);
    model.set_gallery_open(true);
    view::push_all(ui);
}
