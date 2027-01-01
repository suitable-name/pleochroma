//! The reload of the saved HDR map at the start.
//!
//! The map decodes on the HDR worker. Its answer goes to whoever still waits for that path: the
//! remembered normal lighting while another lighting shows (`gui::render::design_lighting`), the
//! live view while `RenderContext::env_map_pending` holds it, and nobody once a choice made by
//! hand ended the wait. The path stays in the settings either way, so a transient failure (an
//! unmounted drive, say) does not forget it.

use crate::gui::messages::MessageKind;
use crate::{
    MainWindow,
    bridge::{
        remote::hdr_asset::{MapUse, queue_hdr_work},
        render_thread::{RenderContext, load_env_map},
    },
    gui::{
        render::design_lighting::{MapLine, keep_saved_map, show_map_line},
        show_toast,
    },
};
use pleochroma::renderer::env_map::EnvironmentMap;
use slint::ComponentHandle;
use std::sync::{Arc, Mutex};

/// Decodes the saved HDR map at `path` on the shared HDR worker, so the first frame does not
/// wait on the file. The answer lands through the event loop ([`land_saved_hdr`]).
pub(super) fn reload_saved_hdr(ui: &MainWindow, render_ctx: &Arc<Mutex<RenderContext>>, path: &str) {
    let weak = ui.as_weak();
    let ctx = Arc::clone(render_ctx);
    let work_path = path.to_owned();
    show_map_line(ui, MapLine::Remark(saved_hdr_loading_status(path)));
    let path = path.to_owned();
    // While the decode is in flight a lighting saved by the cutter records this map.
    RenderContext::lock(render_ctx).begin_saved_env_reload(&path);
    // The scenarios hold the answer at the door of the UI thread.
    #[cfg(feature = "ui-harness")]
    let request = {
        let request = crate::gui::render_jobs::view::session::next_map_choice().1;
        crate::harness_support::HDR_ANSWERS.opened(request);
        request
    };
    let queued = queue_hdr_work(
        MapUse::Start,
        move || load_env_map(&work_path),
        move |result| {
            let _ = weak.upgrade_in_event_loop(move |ui| {
                let land = move |ui: &MainWindow| {
                    land_saved_hdr(ui, &ctx, &path, result);
                    true
                };
                #[cfg(feature = "ui-harness")]
                crate::harness_support::HDR_ANSWERS.deliver(request, &ui, land);
                #[cfg(not(feature = "ui-harness"))]
                land(&ui);
            });
        },
    );
    if let Err(refusal) = queued {
        RenderContext::lock(render_ctx).end_saved_env_reload();
        let message = saved_hdr_failure_status(&refusal);
        show_map_line(ui, MapLine::Remark(message.clone()));
        show_toast(ui, &message, MessageKind::Error);
    }
}

/// Gives the answer of the start's decode of `path` to the lighting that waits for it.
///
/// The remembered normal lighting takes it without a change on screen, and only a failure is
/// told. A normal lighting on screen shows it. When neither waits for this path, a newer choice
/// took its place and the answer is dropped.
pub(in crate::gui) fn land_saved_hdr(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    path: &str,
    result: Result<Arc<EnvironmentMap>, String>,
) {
    if keep_saved_map(path, &result) {
        if let Err(reason) = result {
            show_toast(ui, &saved_hdr_failure_status(&reason), MessageKind::Error);
        }
    } else if RenderContext::lock(render_ctx).env_map_pending.as_deref() == Some(path) {
        finish_saved_hdr(ui, render_ctx, path, result);
    }
}

/// The Lighting tab's status line while the saved HDR map decodes on the worker.
fn saved_hdr_loading_status(path: &str) -> String {
    let name = std::path::Path::new(path)
        .file_name()
        .map_or_else(|| path.to_string(), |n| n.to_string_lossy().into_owned());
    format!("Loading the saved HDR map {name}...")
}

/// The status line and toast text when the saved HDR map could not be reloaded.
#[must_use]
pub(in crate::gui) fn saved_hdr_failure_status(reason: &str) -> String {
    format!("Could not reload the saved HDR map: {reason}")
}

/// Shows the reloaded saved HDR map (or the reason it could not be reloaded).
fn finish_saved_hdr(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    path: &str,
    result: Result<Arc<EnvironmentMap>, String>,
) {
    match result {
        Ok(map) => {
            show_map_line(ui, MapLine::loaded(&map, path));
            let mut ctx = RenderContext::lock(render_ctx);
            ctx.set_env_map(map, path);
            ctx.dirty = true;
        }
        Err(err) => {
            RenderContext::lock(render_ctx).end_saved_env_reload();
            let message = saved_hdr_failure_status(&err);
            show_map_line(ui, MapLine::Remark(message.clone()));
            show_toast(ui, &message, MessageKind::Error);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Arc, EnvironmentMap, MainWindow, MapLine, Mutex, RenderContext, land_saved_hdr,
        saved_hdr_failure_status, saved_hdr_loading_status,
    };
    use crate::{MessageModel, SettingsModel};
    use pleochroma_cut_ui_units::on_ui_thread;
    use slint::ComponentHandle;

    fn map() -> Arc<EnvironmentMap> {
        Arc::new(EnvironmentMap::uniform(2, 2, [1.0, 1.0, 1.0]))
    }

    /// A context whose start still decodes "a.hdr".
    fn waiting() -> Arc<Mutex<RenderContext>> {
        let ctx = Arc::new(Mutex::new(RenderContext::default()));
        RenderContext::lock(&ctx).begin_saved_env_reload("a.hdr");
        ctx
    }

    /// The map shown and the map still waited for.
    fn state(ctx: &Arc<Mutex<RenderContext>>) -> (Option<String>, Option<String>) {
        let ctx = RenderContext::lock(ctx);
        (
            ctx.shown_env_source().map(str::to_owned),
            ctx.env_map_pending.clone(),
        )
    }

    fn says(shown: Option<&str>, pending: Option<&str>) -> (Option<String>, Option<String>) {
        (shown.map(str::to_owned), pending.map(str::to_owned))
    }

    #[test]
    fn a_map_chosen_by_hand_ends_the_wait() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            crate::gui::messages::install(&ui);
            let told = ui.global::<MessageModel>();

            let ctx = waiting();
            land_saved_hdr(&ui, &ctx, "a.hdr", Ok(map()));
            assert_eq!(state(&ctx), says(Some("a.hdr"), None));

            let ctx = waiting();
            RenderContext::lock(&ctx).set_env_map(map(), "b.hdr");
            land_saved_hdr(&ui, &ctx, "a.hdr", Ok(map()));
            assert_eq!(state(&ctx), says(Some("b.hdr"), None));

            let ctx = waiting();
            RenderContext::lock(&ctx).clear_env_map();
            land_saved_hdr(&ui, &ctx, "a.hdr", Ok(map()));
            assert_eq!(state(&ctx), says(None, None));

            let ctx = waiting();
            RenderContext::lock(&ctx).begin_saved_env_reload("c.hdr");
            land_saved_hdr(&ui, &ctx, "a.hdr", Ok(map()));
            assert_eq!(state(&ctx), says(None, Some("c.hdr")));
            assert_eq!(told.get_text(), "");

            let ctx = waiting();
            land_saved_hdr(&ui, &ctx, "a.hdr", Err("no file".to_owned()));
            let failed = "Could not reload the saved HDR map: no file";
            assert_eq!(state(&ctx), says(None, None));
            assert_eq!(ui.global::<SettingsModel>().get_env_map_status(), failed);
            assert_eq!(told.get_text(), failed);
            assert_eq!(told.get_kind(), "error");

            let mut ctx = RenderContext::default();
            ctx.begin_saved_env_reload("a.hdr");
            assert_eq!(ctx.take_saved_env_reload(), Some("a.hdr".to_owned()));
            assert_eq!(ctx.take_saved_env_reload(), None);
        });
    }

    /// While the saved HDR map decodes the status line says so, and a failed reload leaves its
    /// reason in the line. Neither sentence may count as a loaded map.
    #[test]
    fn the_saved_hdr_reload_shows_a_loading_status_and_keeps_its_failure() {
        let loading = saved_hdr_loading_status("C:/maps/sky.hdr");
        assert_eq!(loading, "Loading the saved HDR map sky.hdr...");
        let failed = saved_hdr_failure_status("file not found");
        assert_eq!(
            failed,
            "Could not reload the saved HDR map: file not found"
        );
        assert_eq!(MapLine::Remark(loading).name(), "");
        assert_eq!(MapLine::Remark(failed).name(), "");
        let loaded = MapLine::loaded(
            &EnvironmentMap::uniform(4, 2, [1.0, 1.0, 1.0]),
            "C:/maps/a.hdr",
        );
        assert_eq!(loaded.name(), "a.hdr");
    }

    /// The message at the start is built from the loader's refusal. Fails when the reload words
    /// the refusal by itself.
    #[test]
    fn a_refused_reload_says_the_loaders_own_sentence() {
        let refusal = crate::gui::thread_start::refusal_sentence(
            "The HDR map could not be loaded",
            &std::io::Error::other("no memory"),
        );
        let told = saved_hdr_failure_status(&refusal);
        assert!(
            told.starts_with(
                "Could not reload the saved HDR map: The HDR map could not be loaded: "
            ),
            "{told}"
        );
        assert!(told.contains("no memory"), "{told}");
    }
}
