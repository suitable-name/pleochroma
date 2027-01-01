//! Starts direct exports after resolving the output picker and finished stone.

use crate::gui::messages::MessageKind;
use std::sync::{Arc, Mutex, atomic::AtomicBool};

use pleochroma_solid::preview::StoneGeometryBuf;
use slint::ComponentHandle;

use crate::{
    ActivityModel, ExportRunModel, MainWindow, TiltVideoExportModel,
    bridge::render_thread::RenderContext, gui::live_view_hold::LiveViewHold,
    settings::SettingsPersister,
};

use super::{
    CurrentExportRun, build_request, resolve_export_directory_then, run, sends_to_remote,
};

/// `on_start_video_export`'s handler body: validates every setting, and either starts
/// the background render (`run::spawn`) or reports why it couldn't.
///
/// The folder picker of [`resolve_export_directory_then`] runs off the UI thread, so this
/// function is continuation-passing: the folder is resolved first, then [`build_request`]
/// validates everything else (angle range, curves ready, resolution and fps). A cutter with no
/// remembered folder therefore picks one before learning that the sweep is still computing.
pub(super) fn handle_start_video_export(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    settings_store: &Arc<SettingsPersister>,
    current_run: &CurrentExportRun,
    axis_index: i32,
) {
    let model = ui.global::<TiltVideoExportModel>();
    if model.get_is_exporting() {
        // The Start button is disabled while exporting
        // (`performance_graph/tilt_video_export_section.slint`),
        // so this is only reachable via a stray double-invoke -- guarded defensively
        // rather than trusted to the UI alone.
        return;
    }
    // One export at a time (the Start button is disabled too).
    if refuse_while_busy(ui) {
        return;
    }
    // Before the folder is asked. The section is on screen, so its status line says it.
    if let Some(reason) = super::step_refusal(ui) {
        model.set_has_error(true);
        model.set_status_message(reason.into());
        return;
    }

    let render_ctx = Arc::clone(render_ctx);
    let settings_store = settings_store.clone();
    let current_run = Arc::clone(current_run);
    let settings_store_dir = Arc::clone(&settings_store);
    resolve_export_directory_then(ui, &settings_store_dir, move |ui, export_dir| {
        let Some(export_dir) = export_dir else {
            // The cutter's own explicit cancel -- no error banner.
            return;
        };
        if !crate::gui::editor::drain_pending_edits(ui) {
            return;
        }
        // The video shows the FINISHED gem whatever the Cut slider says (the tilt curves
        // were swept for it too -- see `gui::editor::finished_stone`). With the slider cut
        // back and no current solve in the editor's cache, the stone is solved on the
        // editor's solve worker and the request is built when it lands: a solve never runs
        // on the UI thread.
        let render_ctx_later = Arc::clone(&render_ctx);
        crate::gui::editor::finished_stone_then(
            ui,
            &render_ctx,
            |ui| {
                let model = ui.global::<TiltVideoExportModel>();
                model.set_has_error(false);
                model.set_status_message("Preparing the finished stone...".into());
            },
            move |ui, finished| match finished {
                Ok(finished) => start_video_run(
                    ui,
                    &render_ctx_later,
                    &settings_store,
                    &current_run,
                    axis_index,
                    &export_dir,
                    finished.as_ref(),
                ),
                // The design does not solve, or changed while its stone was prepared: never
                // render the half-cut stone the render context holds.
                Err(withheld) => {
                    let model = ui.global::<TiltVideoExportModel>();
                    model.set_has_error(true);
                    model.set_status_message(
                        withheld
                            .message(crate::gui::editor::Refused::Export)
                            .into(),
                    );
                }
            },
        );
    });
}

/// Refuses a start while another export runs: says why in the section's status line and a
/// toast, and returns `true`.
fn refuse_while_busy(ui: &MainWindow) -> bool {
    let Some(reason) = crate::gui::export_run::busy_refusal(ui) else {
        return false;
    };
    let model = ui.global::<TiltVideoExportModel>();
    model.set_has_error(true);
    model.set_status_message(reason.into());
    crate::gui::show_toast(ui, reason, MessageKind::Info);
    true
}

/// [`handle_start_video_export`]'s tail, once the export folder and the finished stone are
/// known: builds the request and starts the background render, or reports why it could
/// not.
fn start_video_run(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    settings_store: &Arc<SettingsPersister>,
    current_run: &CurrentExportRun,
    axis_index: i32,
    export_dir: &std::path::Path,
    finished: Option<&StoneGeometryBuf>,
) {
    let model = ui.global::<TiltVideoExportModel>();
    if model.get_is_exporting() {
        // A second click while the finished stone was being solved: the first one is
        // already running.
        return;
    }
    // A still export or a queue job may have started while the folder or the finished stone
    // was being prepared.
    if refuse_while_busy(ui) {
        return;
    }
    let request = match build_request(
        ui,
        render_ctx,
        settings_store,
        axis_index,
        export_dir,
        finished,
    ) {
        Ok(request) => request,
        Err(message) => {
            model.set_has_error(true);
            model.set_status_message(message.into());
            return;
        }
    };
    // "Last used": the section opens with these values next time (and the Render & Output tab
    // lists them). The transfer only counts when this run actually sends work to the remote.
    crate::gui::render::output_defaults::remember_tilt(
        ui,
        settings_store,
        sends_to_remote(&request),
    );
    let cancel = Arc::new(AtomicBool::new(false));
    // Real progress (`run::produce`'s own frame counter -- frames done / total,
    // `report_progress`) and a real cancel handle -- registered only once
    // the request itself is known good, so a request that fails to build
    // (an unset curve) never leaves an orphaned activity behind.
    let activity_id = ui.global::<ActivityModel>().invoke_start_external(
        "tilt_video".into(),
        "Tilt video export".into(),
        true,
    );
    *current_run
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some((activity_id, cancel.clone()));

    model.set_is_exporting(true);
    model.set_encoding(false);
    model.set_has_error(false);
    model.set_status_message("Rendering...".into());
    model.set_current_frame(0);
    model.set_total_frames(i32::try_from(request.total_frames).unwrap_or(i32::MAX));
    model.set_progress(0.0);
    model.set_eta_text(String::new().into());

    // Pauses the live view for the whole video; the run gives it back when it ends, however
    // it ends. Not under Remote Only: that run traces nothing here.
    let hold = run::pauses_viewport(&request).then(|| LiveViewHold::acquire(render_ctx));
    // The header indicator says so while the viewport is held still.
    ui.global::<ExportRunModel>()
        .set_live_view_paused(hold.is_some());
    // The folder is claimed on the video's thread: a slow drive does not hold up the window.
    run::spawn(ui.as_weak(), hold, request, cancel, activity_id);
}
