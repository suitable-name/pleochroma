//! App-wide preferences: the Simple/Advanced switch, the UI scale, high contrast and the Tilt
//! Average Range.
//!
//! It also holds the larger drag handles and the tutorial resets, plus the Snap/Slice pills
//! the Solid viewport remembers.
//!
//! The Slint side is `ui/models/preferences.slint` (`PreferencesModel`), the Preferences
//! dialog (`ui/components/preferences_dialog.slint`, Edit > Preferences..., Ctrl+Comma) and
//! the header's "Simple | Advanced" pill. This module is the Rust half:
//!
//! - [`apply_loaded`] seeds the models from the loaded `AppSettings` at start-up;
//! - [`setup_preferences_callbacks`] saves each change through the `SettingsPersister` and
//!   applies it;
//! - high contrast reaches every window: each window's own `Theme` (a Slint global exists
//!   once per window) is bound with [`bind_window_theme`] when the window is created;
//! - the Tilt Average Range reaches every window that words a tilt figure: the range in force
//!   is [`display_tilt_window_deg`], and each window or presenter registers a sink with
//!   [`register_tilt_range_sink`] that is told every change (it sets the `TiltWindows` words
//!   or shows the tilt rows again from the kept profiles; only a Design Path's detail page
//!   measures the tilts it is missing);
//! - [`saved_ui_scale_factor`] turns the saved UI scale into `SLINT_SCALE_FACTOR`, and
//!   [`apply_saved_ui_scale`] sets it; `main` calls it before any window exists, so a change
//!   needs a restart.

mod cache_queue;
mod path_cache;
mod saved_feedback;
mod sinks;

use self::{saved_feedback::acknowledge_saved, sinks::Sinks};
use crate::{
    CrystalAxisModel, MainWindow, ManipulateModel, OptimizeModel, PreferencesModel, Theme,
    TiltWindows,
    bridge::render_thread::RenderContext,
    gui::{
        tutorial_events::raise_weak,
        window_local::window_local,
    },
    settings::{
        SettingsPersister,
        model::{AppSettings, UiMode, ui_scale_factor_text},
        store::peek_ui_scale_percent,
    },
};
use pleochroma::color::metrics::TILT_ANGLES_DEG;
use pleochroma_editor::{
    guide::viewing_events as events,
    metric_deltas::{
        DEFAULT_DISPLAY_TILT_WINDOW_DEG, DISPLAY_TILT_WINDOW_CHOICES_DEG,
        display_tilt_window_caption, display_tilt_window_plain,
    },
    preferences::{
        handle_scale, ui_scale_index_for_percent, ui_scale_labels, ui_scale_percent_for_index,
    },
};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use std::{
    cell::Cell,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU8, Ordering},
    },
};

pub(super) use path_cache::setup_path_cache_callbacks;

// --- UI scale -----------------------------------------------------------------------

/// What `SLINT_SCALE_FACTOR` should be set to for the saved `percent`. `None` leaves it
/// alone: Automatic, a percentage that is not offered, or a variable the user has set
/// themselves (their value wins).
fn scale_factor_override(percent: u16, user_set_variable: bool) -> Option<String> {
    if user_set_variable {
        None
    } else {
        ui_scale_factor_text(percent)
    }
}

/// The value to put in `SLINT_SCALE_FACTOR` for the saved UI scale, or `None` to leave the
/// operating system's scale in charge.
///
/// Reads the settings file directly (see `settings::store::peek_ui_scale_percent`) because
/// the scale has to be in place before the first window exists, which is earlier than the
/// normal settings load. `main` calls this first thing, before any thread starts.
#[must_use]
pub fn saved_ui_scale_factor() -> Option<String> {
    let user_set = std::env::var_os("SLINT_SCALE_FACTOR").is_some_and(|value| !value.is_empty());
    scale_factor_override(peek_ui_scale_percent(), user_set)
}

/// Passes the saved UI scale (Edit > Preferences...) to the windowing layer as
/// `SLINT_SCALE_FACTOR`.
///
/// The windowing layer reads it when the first window is created, so a change takes effect at
/// the next start. Does nothing for the Automatic setting, and leaves a `SLINT_SCALE_FACTOR`
/// the user set. Every picking and raster path reads the window's real scale factor, so one
/// value here keeps them consistent.
///
/// # Safety
///
/// No other thread may read or write the process environment while this runs.
pub unsafe fn apply_saved_ui_scale() {
    if let Some(factor) = saved_ui_scale_factor() {
        // SAFETY: the caller guarantees that nothing else touches the environment now. Slint
        // has no scale-factor entry; its backend reads this variable.
        unsafe { std::env::set_var("SLINT_SCALE_FACTOR", factor) };
    }
}

// --- High contrast across windows ----------------------------------------------------

thread_local! {
    /// The current high-contrast state, so a window created later starts in it. UI-thread
    /// only, like every Slint handle.
    static HIGH_CONTRAST: Cell<bool> = const { Cell::new(false) };
}

window_local! {
    /// One sink per window that shows the app's colors.
    static THEME_SINKS: Sinks<bool>, holds: |_| false;
    /// One sink per window or presenter that words or shows a tilt figure.
    static TILT_RANGE_SINKS: Sinks<u8>, holds: |_| false;
}

/// The high-contrast state for threads other than the UI thread (the Solid preview's plan
/// worker reads it; `HIGH_CONTRAST` above is UI-thread only).
static HIGH_CONTRAST_SHARED: AtomicBool = AtomicBool::new(false);

/// Whether the high-contrast palette is on right now (UI thread only).
pub(crate) fn high_contrast_enabled() -> bool {
    HIGH_CONTRAST.get()
}

/// Whether the high-contrast palette is on right now, from any thread. The Solid viewport's
/// plan worker draws its facet style in that palette.
pub(crate) fn high_contrast_flag() -> bool {
    HIGH_CONTRAST_SHARED.load(Ordering::Relaxed)
}

/// Registers `sink` and brings it up to the current state at once. A sink that reports its
/// window gone (`false`) is not kept.
pub(crate) fn register_theme_sink(sink: impl Fn(bool) -> bool + 'static) {
    sinks::register(&THEME_SINKS, high_contrast_enabled(), sink);
}

/// Switches the palette in every registered window, dropping the sinks of closed ones.
pub(in crate::gui) fn apply_high_contrast(on: bool) {
    HIGH_CONTRAST.set(on);
    HIGH_CONTRAST_SHARED.store(on, Ordering::Relaxed);
    sinks::notify(&THEME_SINKS, on);
}

// --- Tilt average range ----------------------------------------------------------------

/// The Tilt Average Range in force, for threads other than the UI thread too (Baseline's worker
/// and Compare's tilt thread read it when they present).
static TILT_RANGE_SHARED: AtomicU8 = AtomicU8::new(DEFAULT_DISPLAY_TILT_WINDOW_DEG);

/// The range in force, in degrees each way from table up: 15, 20, 30, 45, 60 or 90 (the default,
/// every tilt). Set at start-up and on every change.
#[must_use]
pub fn display_tilt_window_deg() -> u8 {
    TILT_RANGE_SHARED.load(Ordering::Relaxed)
}

/// Registers `sink` and brings it up to the range in force at once. A sink that reports its
/// window gone (`false`) is not kept, then or later.
pub(crate) fn register_tilt_range_sink(sink: impl FnMut(u8) -> bool + 'static) {
    sinks::register(&TILT_RANGE_SINKS, display_tilt_window_deg(), sink);
}

/// Makes `degrees` the range in force and tells every sink.
fn apply_tilt_range(degrees: u8) {
    TILT_RANGE_SHARED.store(degrees, Ordering::Relaxed);
    sinks::notify(&TILT_RANGE_SINKS, degrees);
}

/// The range the scoring tools average over, as hints word it: every tilt the engine traces.
fn scored_tilt_words() -> String {
    let largest = TILT_ANGLES_DEG.iter().copied().fold(0.0_f32, f32::max);
    format!("\u{b1}{largest:.0}\u{b0}")
}

/// Sets the words of a window's `TiltWindows`: for `degrees` "to ±90°" for captions and
/// "to 90°" for sentences, and `scored`, which does not depend on `degrees`.
pub(crate) fn set_tilt_words(words: &TiltWindows<'_>, degrees: u8) {
    words.set_displayed(display_tilt_window_caption(degrees).into());
    words.set_displayed_plain(display_tilt_window_plain(degrees).into());
    words.set_scored(scored_tilt_words().into());
}

/// The labels of the Tilt Average Range combo: "±15°" up to "±90° (all tilts)", one per
/// [`DISPLAY_TILT_WINDOW_CHOICES_DEG`] entry, in that order.
fn tilt_range_labels() -> Vec<String> {
    DISPLAY_TILT_WINDOW_CHOICES_DEG
        .iter()
        .map(|&degrees| {
            if degrees == DEFAULT_DISPLAY_TILT_WINDOW_DEG {
                format!("\u{b1}{degrees}\u{b0} (all tilts)")
            } else {
                format!("\u{b1}{degrees}\u{b0}")
            }
        })
        .collect()
}

/// The range combo entry `index` stands for: 90 for anything out of range.
fn tilt_range_for_index(index: i32) -> u8 {
    usize::try_from(index)
        .ok()
        .and_then(|entry| DISPLAY_TILT_WINDOW_CHOICES_DEG.get(entry))
        .copied()
        .unwrap_or(DEFAULT_DISPLAY_TILT_WINDOW_DEG)
}

/// The combo entry for a stored range: the entry of that range, else the one of 90.
pub(crate) fn tilt_range_index_for(degrees: u8) -> i32 {
    DISPLAY_TILT_WINDOW_CHOICES_DEG
        .iter()
        .position(|&choice| choice == degrees)
        .or_else(|| {
            DISPLAY_TILT_WINDOW_CHOICES_DEG
                .iter()
                .position(|&choice| choice == DEFAULT_DISPLAY_TILT_WINDOW_DEG)
        })
        .and_then(|entry| i32::try_from(entry).ok())
        .unwrap_or(0)
}

/// Makes the main window's `TiltWindows` words follow the Tilt Average Range preference.
fn bind_main_window_tilt_words(ui: &MainWindow) {
    let weak = ui.as_weak();
    register_tilt_range_sink(move |degrees| {
        let Some(ui) = weak.upgrade() else {
            return false;
        };
        set_tilt_words(&ui.global::<TiltWindows>(), degrees);
        true
    });
}

/// Makes `window` follow the high-contrast preference, from its present state on. Every place that
/// creates a window calls it once.
pub(in crate::gui) fn bind_window_theme<W>(window: &W)
where
    W: ComponentHandle + 'static,
    for<'a> Theme<'a>: slint::Global<'a, W>,
{
    let weak = window.as_weak();
    register_theme_sink(move |on| {
        let Some(window) = weak.upgrade() else {
            return false;
        };
        window.global::<Theme>().set_high_contrast(on);
        true
    });
}

// --- Start-up and callbacks ----------------------------------------------------------

/// Seeds the preference models, the Solid viewport's remembered Snap/Slice pills and the
/// main window's palette from the loaded `settings`. Called once from
/// `main_window::callbacks::setup_without_library`, before the library is opened.
pub(super) fn apply_loaded(ui: &MainWindow, settings: &AppSettings) {
    let prefs = ui.global::<PreferencesModel>();
    prefs.set_simple_mode(settings.ui_mode.is_simple());
    // Optimize keeps the design's look from the start in Simple and not in Advanced. Set once
    // here; switching modes later leaves the session's choice alone.
    ui.global::<OptimizeModel>()
        .set_keep_look(settings.ui_mode.is_simple());
    prefs.set_ui_scale_options(ModelRc::new(VecModel::from(
        ui_scale_labels()
            .into_iter()
            .map(SharedString::from)
            .collect::<Vec<_>>(),
    )));
    prefs.set_ui_scale_index(ui_scale_index_for_percent(settings.ui_scale_percent));
    prefs.set_tilt_range_options(ModelRc::new(VecModel::from(
        tilt_range_labels()
            .into_iter()
            .map(SharedString::from)
            .collect::<Vec<_>>(),
    )));
    prefs.set_tilt_range_index(tilt_range_index_for(settings.tilt_average_range_deg));
    prefs.set_high_contrast(settings.ui_flags.high_contrast);
    prefs.set_large_handles(settings.ui_flags.large_handles);
    prefs.set_adaptive_viewport(settings.viewport_flags.adaptive_viewport);
    path_cache::seed_path_cache(ui, settings);
    // The welcome tour itself reads this flag; here it only says whether one is due.
    prefs.set_first_run_tour_pending(!settings.ui_flags.first_run_tour_done);

    let manipulate = ui.global::<ManipulateModel>();
    manipulate.set_snap_off(settings.tool_flags.manipulate_snap_off);
    manipulate.set_slice_symmetric(settings.tool_flags.slice_symmetric);
    manipulate.set_handle_scale(handle_scale(settings.ui_flags.large_handles));
    // The Solid viewport's "Crystal Axis" toggle, remembered per user (off on a new install).
    ui.global::<CrystalAxisModel>()
        .set_show_axis(settings.tool_flags.show_crystal_axis);

    HIGH_CONTRAST.set(settings.ui_flags.high_contrast);
    HIGH_CONTRAST_SHARED.store(settings.ui_flags.high_contrast, Ordering::Relaxed);
    bind_window_theme(ui);
    TILT_RANGE_SHARED.store(settings.tilt_average_range_deg, Ordering::Relaxed);
    bind_main_window_tilt_words(ui);
}

/// The line under "Show the Welcome Tour Again" once the choice is saved.
const TOUR_FEEDBACK: &str = "The welcome dialog opens when you close Preferences.";

/// Wires every `PreferencesModel` callback: each change is saved through the debounced
/// `SettingsPersister` and applied at once (all but the UI scale, which needs a restart).
pub(super) fn setup_preferences_callbacks(
    ui: &MainWindow,
    settings_store: &Arc<SettingsPersister>,
) {
    let prefs = ui.global::<PreferencesModel>();

    // The interface mode, scale and contrast changes below are also reported to an open
    // tutorial; Larger Handles is read as a UI fact instead.
    let store = Arc::clone(settings_store);
    let ui_weak = ui.as_weak();
    prefs.on_simple_mode_changed(move |simple: bool| {
        store.update(|s| s.settings.ui_mode = UiMode::from_simple(simple));
        raise_weak(&ui_weak, events::INTERFACE_MODE_CHANGED);
    });

    let store = Arc::clone(settings_store);
    let ui_weak = ui.as_weak();
    prefs.on_ui_scale_changed(move |index: i32| {
        let percent = ui_scale_percent_for_index(index);
        store.update(|s| s.settings.set_ui_scale_percent(i32::from(percent)));
        raise_weak(&ui_weak, events::UI_SCALE_CHANGED);
    });

    // The Tilt Average Range applies at once: the words and the open tilt rows follow, nothing is
    // measured again but the tilts a Design Path's detail page is missing.
    let store = Arc::clone(settings_store);
    prefs.on_tilt_range_changed(move |index: i32| {
        let degrees = tilt_range_for_index(index);
        store.update(|s| s.settings.set_tilt_average_range_deg(i32::from(degrees)));
        apply_tilt_range(degrees);
    });

    let store = Arc::clone(settings_store);
    let ui_weak = ui.as_weak();
    prefs.on_high_contrast_changed(move |on: bool| {
        store.update(|s| s.settings.ui_flags.high_contrast = on);
        apply_high_contrast(on);
        raise_weak(&ui_weak, events::HIGH_CONTRAST_CHANGED);
    });

    let store = Arc::clone(settings_store);
    let ui_weak = ui.as_weak();
    prefs.on_large_handles_changed(move |on: bool| {
        store.update(|s| s.settings.ui_flags.large_handles = on);
        if let Some(ui) = ui_weak.upgrade() {
            ui.global::<ManipulateModel>()
                .set_handle_scale(handle_scale(on));
        }
    });

    let store = Arc::clone(settings_store);
    let ui_weak = ui.as_weak();
    prefs.on_reset_tutorials(move || {
        store.update(|s| s.settings.reset_tutorials());
        acknowledge_saved(&ui_weak, &store, "Tutorial progress was reset.");
    });

    let store = Arc::clone(settings_store);
    let ui_weak = ui.as_weak();
    prefs.on_show_tour_again(move || {
        store.update(|s| s.settings.show_tour_again());
        if let Some(ui) = ui_weak.upgrade() {
            ui.global::<PreferencesModel>()
                .set_first_run_tour_pending(true);
        }
        acknowledge_saved(&ui_weak, &store, TOUR_FEEDBACK);
    });

    crate::gui::batch::preview::setup_import_choice(ui, settings_store);

    // The "Snap Angle and Depth When Dragging" switch while no library is open. The editor's own handler of
    // the Snap pill, which saves the same way, takes this one's place once it is wired.
    let store = Arc::clone(settings_store);
    let ui_weak = ui.as_weak();
    ui.global::<ManipulateModel>().on_snap_toggled(move || {
        if let Some(ui) = ui_weak.upgrade() {
            let off = ui.global::<ManipulateModel>().get_snap_off();
            store.update(|s| s.settings.tool_flags.manipulate_snap_off = off);
        }
    });
}

// --- Adaptive sampling in the viewport -------------------------------------------------

/// Saves the "Adaptive Sampling in the Viewport" switch and hands it to the render thread. A
/// real change marks the context dirty, so the picture restarts under the new rule (a switch
/// set to what it already was restarts nothing).
fn apply_adaptive_viewport(render_ctx: &Mutex<RenderContext>, store: &SettingsPersister, on: bool) {
    store.update(|s| s.settings.viewport_flags.adaptive_viewport = on);
    let mut ctx = RenderContext::lock(render_ctx);
    if ctx.options.adaptive_viewport != on {
        ctx.options.adaptive_viewport = on;
        ctx.dirty = true;
    }
}

/// Wires `PreferencesModel.adaptive_viewport_changed`: it needs the render context, which
/// [`setup_preferences_callbacks`] does not take. Called next to it, once.
pub(super) fn setup_adaptive_viewport_callback(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    settings_store: &Arc<SettingsPersister>,
) {
    let render_ctx = Arc::clone(render_ctx);
    let store = Arc::clone(settings_store);
    ui.global::<PreferencesModel>()
        .on_adaptive_viewport_changed(move |on: bool| {
            apply_adaptive_viewport(&render_ctx, &store, on);
        });
}

// --- The Solid viewport's remembered pills -------------------------------------------

/// Saves the Snap pill (`ManipulateModel.snap_off`) through the ambient persister. Called
/// from the pill's `snap_toggled` handler, which has no settings handle of its own.
pub(super) fn persist_snap_off(snap_off: bool) {
    if let Some(store) = SettingsPersister::installed_for_this_thread() {
        store.update(|s| s.settings.tool_flags.manipulate_snap_off = snap_off);
    }
}

/// Saves the Slice tool's Symmetric pill (`ManipulateModel.slice_symmetric`). The Slice
/// mode itself is deliberately never saved: it changes what a left-drag does.
pub(super) fn persist_slice_symmetric(symmetric: bool) {
    if let Some(store) = SettingsPersister::installed_for_this_thread() {
        store.update(|s| s.settings.tool_flags.slice_symmetric = symmetric);
    }
}

/// Saves the toolbar's "Crystal Axis" toggle (`CrystalAxisModel.show_axis`) through the
/// ambient persister. Called from the toggle's `show_axis_toggled` handler only: the
/// session-only switch-on (`gui::render::crystal_axis_ui::show_axis_for_session`) is not saved.
pub(in crate::gui) fn persist_show_crystal_axis(show: bool) {
    if let Some(store) = SettingsPersister::installed_for_this_thread() {
        store.update(|s| s.settings.tool_flags.show_crystal_axis = show);
    }
}

#[cfg(test)]
mod tests;
