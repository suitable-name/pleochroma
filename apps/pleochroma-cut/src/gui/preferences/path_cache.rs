//! The path cache entries of the Preferences dialog: the two switches, the folder, the disk limit,
//! "Open Folder", "Clear Path Cache" and the line that says what happened.

use super::cache_queue::{CacheOp, CacheQueue};
use crate::{
    MainWindow, PreferencesModel,
    bridge::render_thread::RenderContext,
    gui::{
        background::Question,
        external_links::{NotOpened, open_folder},
    },
    settings::{
        SettingsPersister,
        model::{
            AppSettings, MAX_PATH_CACHE_DISK_LIMIT_GB, MIN_PATH_CACHE_DISK_LIMIT_GB,
            clamp_path_cache_disk_limit_gb,
        },
        store::default_render_cache_dir,
    },
};
use pleochroma::renderer::path_cache::lru;
use slint::ComponentHandle;
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

/// Bytes in a decimal gigabyte, the unit of the disk limit (the cache's own `format_bytes` and
/// `DEFAULT_DISK_LIMIT_BYTES` use decimal gigabytes too).
const BYTES_PER_GB: u64 = 1_000_000_000;

/// What the line says when a saved limit has no worker to apply it.
const LIMIT_NOT_APPLIED: &str =
    "The path cache limit was saved but could not be applied: the worker did not start.";

/// What the line says when "Clear Path Cache" has no worker to do it.
const CLEAR_NOT_DONE: &str = "The path cache could not be cleared: the worker did not start.";

/// The disk limit in bytes for a limit of `gb` gigabytes.
#[must_use]
fn disk_limit_bytes(gb: u32) -> u64 {
    u64::from(gb) * BYTES_PER_GB
}

/// What "Clear Path Cache" tells the user after clearing `root` with [`lru::clear`]: it deletes
/// the kept path caches (folders named by their key); a cache another process is writing, anything
/// else in the folder and a missing folder are left as they are.
fn clear_path_cache_status(root: &Path) -> Result<String, String> {
    match lru::clear(root) {
        Ok(0) => Ok("There was no path cache to clear.".to_owned()),
        Ok(1) => Ok("Cleared 1 path cache.".to_owned()),
        Ok(count) => Ok(format!("Cleared {count} path caches.")),
        Err(error) => Err(format!("The path cache could not be cleared: {error}")),
    }
}

/// Saves the disk limit (limited to what the field offers) and returns the value saved.
fn save_path_cache_limit(store: &SettingsPersister, gb: u32) -> u32 {
    let gb = clamp_path_cache_disk_limit_gb(gb);
    store.update(|s| s.settings.path_cache_disk_limit_gb = gb);
    gb
}

/// Deletes the least recently used caches under `root` until the folder fits `gb` gigabytes;
/// returns how many were deleted, or the reason it could not be applied (the worker posts it to
/// the Preferences status line, see [`limit_failure_status`]).
fn enforce_path_cache_limit(gb: u32, root: &Path) -> Result<usize, String> {
    lru::enforce_limit(root, disk_limit_bytes(gb), None)
        .map(|evicted| evicted.len())
        .map_err(|error| error.to_string())
}

/// The status line text for the outcome of applying the limit: the failure, or nothing to post
/// (a success changes no line, and the Clear status stays as it is).
fn limit_failure_status(outcome: &Result<usize, String>) -> Option<String> {
    outcome
        .as_ref()
        .err()
        .map(|error| format!("The path cache limit could not be applied: {error}"))
}

/// The limit a typed `text` names: a whole number of gigabytes in the offered range.
fn parse_limit(text: &str) -> Result<u32, String> {
    text.trim()
        .parse::<u32>()
        .ok()
        .filter(|gb| (MIN_PATH_CACHE_DISK_LIMIT_GB..=MAX_PATH_CACHE_DISK_LIMIT_GB).contains(gb))
        .ok_or_else(|| {
            format!(
                "Enter the disk limit as a whole number of gigabytes, from \
                 {MIN_PATH_CACHE_DISK_LIMIT_GB} to {MAX_PATH_CACHE_DISK_LIMIT_GB}."
            )
        })
}

/// What an entered text means for the disk limit.
#[derive(Debug, PartialEq, Eq)]
enum LimitStep {
    /// The saved limit in some spelling: show it as saved.
    Same,
    /// A new limit: save, show and apply it.
    Apply(u32),
    /// No limit: say why; put the saved text back when the dialog is closed.
    Refused { why: String, put_back: bool },
}

/// Reads the entered `text` against the `saved` limit.
fn limit_step(text: &str, saved: u32, dialog_open: bool) -> LimitStep {
    match parse_limit(text) {
        Ok(gb) if gb == saved => LimitStep::Same,
        Ok(gb) => LimitStep::Apply(gb),
        Err(why) => LimitStep::Refused {
            why,
            put_back: !dialog_open,
        },
    }
}

/// Makes the cache folder at `root`, so that "Open Folder" has one to show.
fn made_cache_folder(root: &Path) -> Result<PathBuf, NotOpened> {
    std::fs::create_dir_all(root)
        .map_err(|error| format!("Could not create {}: {error}", root.display()))?;
    Ok(root.to_path_buf())
}

/// Writes the line under the path cache buttons: what happened, and whether it failed.
fn show_status(ui: &MainWindow, outcome: Result<String, String>) {
    let (text, is_error) = match outcome {
        Ok(text) => (text, false),
        Err(text) => (text, true),
    };
    let prefs = ui.global::<PreferencesModel>();
    prefs.set_path_cache_status(text.into());
    prefs.set_path_cache_status_is_error(is_error);
}

/// Takes a standing error off the line; a line that is no error stays.
fn forget_error(ui: &MainWindow) {
    if ui
        .global::<PreferencesModel>()
        .get_path_cache_status_is_error()
    {
        show_status(ui, Ok(String::new()));
    }
}

/// Puts `gb` into the disk limit field.
fn show_limit(ui: &MainWindow, gb: u32) {
    ui.global::<PreferencesModel>()
        .set_path_cache_limit_text(gb.to_string().into());
}

/// Carries out what the field holds. `submit` queues an operation; `false`: nothing will run it.
fn enter_limit(ui: &MainWindow, store: &SettingsPersister, submit: impl Fn(CacheOp) -> bool) {
    let prefs = ui.global::<PreferencesModel>();
    let saved = store.snapshot().settings.path_cache_disk_limit_gb;
    match limit_step(
        &prefs.get_path_cache_limit_text(),
        saved,
        prefs.get_dialog_open(),
    ) {
        LimitStep::Same => {
            show_limit(ui, saved);
            forget_error(ui);
        }
        LimitStep::Apply(gb) => {
            forget_error(ui);
            let gb = save_path_cache_limit(store, gb);
            show_limit(ui, gb);
            if !submit(CacheOp::Limit(gb)) {
                show_status(ui, Err(LIMIT_NOT_APPLIED.to_owned()));
            }
        }
        LimitStep::Refused { why, put_back } => {
            show_status(ui, Err(why));
            if put_back {
                show_limit(ui, saved);
            }
        }
    }
}

/// Saves the "Speed Up Still Views With a Path Cache" switch and hands it to the render thread.
/// A real change marks the context dirty, so the picture restarts under the new rule.
fn apply_path_cache_viewport(
    render_ctx: &Mutex<RenderContext>,
    store: &SettingsPersister,
    on: bool,
) {
    store.update(|s| s.settings.viewport_flags.path_cache_viewport = on);
    let mut ctx = RenderContext::lock(render_ctx);
    if ctx.options.path_cache_viewport != on {
        ctx.options.path_cache_viewport = on;
        ctx.dirty = true;
    }
}

/// Saves the "Instant Lighting Changes in the Ray-Traced View" switch and hands it to the render
/// thread. A real change marks the context dirty, so the picture restarts under the new rule.
fn apply_instant_lighting(render_ctx: &Mutex<RenderContext>, store: &SettingsPersister, on: bool) {
    store.update(|s| s.settings.viewport_flags.instant_lighting = on);
    let mut ctx = RenderContext::lock(render_ctx);
    if ctx.options.instant_lighting != on {
        ctx.options.instant_lighting = on;
        ctx.dirty = true;
    }
}

/// Shows the cache folder, the saved disk limit and the instant lighting switch in the Preferences
/// model. Called at start-up.
pub(super) fn seed_path_cache(ui: &MainWindow, settings: &AppSettings) {
    let prefs = ui.global::<PreferencesModel>();
    prefs.set_path_cache_viewport(settings.viewport_flags.path_cache_viewport);
    // The app renders with exit collection, which does not use the path cache, so the path
    // cache rows are hidden while it is the process default. The saved values are kept.
    let branching = pleochroma::optics::raytracer::default_estimator()
        == pleochroma::optics::raytracer::Estimator::Branching;
    prefs.set_path_cache_available(branching);
    prefs.set_instant_lighting(settings.viewport_flags.instant_lighting);
    prefs.set_path_cache_dir(
        default_render_cache_dir()
            .to_string_lossy()
            .into_owned()
            .into(),
    );
    show_limit(ui, settings.path_cache_disk_limit_gb);
}

/// Wires the path cache entries of the Preferences dialog: the viewport switch (it needs the
/// render context), the disk limit, "Open Folder" and "Clear Path Cache". Called next to
/// `setup_preferences_callbacks`, once.
pub(in crate::gui) fn setup_path_cache_callbacks(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    settings_store: &Arc<SettingsPersister>,
) {
    let prefs = ui.global::<PreferencesModel>();

    let lighting_ctx = Arc::clone(render_ctx);
    let lighting_store = Arc::clone(settings_store);
    prefs.on_instant_lighting_changed(move |on: bool| {
        apply_instant_lighting(&lighting_ctx, &lighting_store, on);
    });

    let render_ctx = Arc::clone(render_ctx);
    let store = Arc::clone(settings_store);
    prefs.on_path_cache_viewport_changed(move |on: bool| {
        apply_path_cache_viewport(&render_ctx, &store, on);
    });

    // Evicting and clearing can take a moment: one ordered worker, never the UI thread.
    let queue = Arc::new(spawn_cache_queue(ui.as_weak()));
    let limit_queue = Arc::clone(&queue);
    let store = Arc::clone(settings_store);
    let ui_weak = ui.as_weak();
    prefs.on_path_cache_limit_entered(move || {
        if let Some(ui) = ui_weak.upgrade() {
            enter_limit(&ui, &store, |op| limit_queue.submit(op));
        }
    });

    let ui_weak = ui.as_weak();
    let question = Question::default();
    prefs.on_open_path_cache_folder(move || {
        let Some(ui) = ui_weak.upgrade() else {
            return;
        };
        let root = default_render_cache_dir();
        open_folder(
            &ui,
            question.ask(),
            move || made_cache_folder(&root),
            |ui, answer| {
                if let Err(problem) = answer {
                    problem.log();
                    show_status(ui, Err(problem.text));
                }
            },
        );
    });

    let ui_weak = ui.as_weak();
    prefs.on_clear_path_cache(move || {
        if !queue.submit(CacheOp::Clear)
            && let Some(ui) = ui_weak.upgrade()
        {
            show_status(&ui, Err(CLEAR_NOT_DONE.to_owned()));
        }
    });
}

/// The worker that applies the disk limit and clears the path cache, in submit order; a
/// Clear and a failed limit report in the Preferences status line.
fn spawn_cache_queue(ui_weak: slint::Weak<MainWindow>) -> CacheQueue {
    CacheQueue::spawn(move |op| match op {
        CacheOp::Limit(gb) => {
            let outcome = enforce_path_cache_limit(gb, &default_render_cache_dir());
            if let Some(status) = limit_failure_status(&outcome) {
                tracing::warn!("{status}");
                // Posted guarded: nothing happens when the window is already gone.
                let _ = ui_weak.upgrade_in_event_loop(move |ui| show_status(&ui, Err(status)));
            }
        }
        CacheOp::Clear => {
            let outcome = clear_path_cache_status(&default_render_cache_dir());
            let _ = ui_weak.upgrade_in_event_loop(move |ui| show_status(&ui, outcome));
        }
    })
}

#[cfg(test)]
mod tests;
