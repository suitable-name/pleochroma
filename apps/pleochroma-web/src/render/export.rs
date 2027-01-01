//! File > Export PNG: the dialog (`ui/components/export_dialog.slint`) and its choices.
//!
//! "Export" freezes the live scene at the export's size -- the view's aspect with the chosen
//! long edge (`display::export_size`, at most 4096 px) -- and renders it at once
//! ([`super::still_run`], `Borrower::Export`: the live render pauses, the dialog shows the
//! progress and offers Cancel, and while a render job renders it says to pause the queue
//! first). The finished picture and, with "Include Optical Diagnostics", its companion text
//! file are downloaded under the desktop's default export name and the dialog closes. "Add to
//! Queue" freezes the same choices into a job instead ([`super::jobs`]).

mod optical_still;
mod pending;

pub(super) use pending::Ticket;

use super::{
    lease, live,
    still_run::{self, CaptureOptions, RunError, RunEvent, RunMap, StillOutput},
};
use crate::{
    AppWindow, RenderModel,
    app::{
        Ctx,
        persist::schedule_save,
        push::{MessageKind, show_message},
        solve::with_solved,
    },
    editor::guide,
};
use optical_still::{chosen_style, optical_export_refusal};
use pleochroma_editor::guide::viewing_events::RENDER_EXPORT_OPENED;
use pleochroma_web_core::{
    display::{MAX_DENOISE_PIXELS, export_color_space, export_size},
    render_lease::Borrower,
    settings::ExportSettings,
};
use slint::ComponentHandle;
use std::rc::Rc;

/// The dialog's current choices, sanitised.
fn read_dialog(ui: &AppWindow) -> ExportSettings {
    let model = ui.global::<RenderModel>();
    ExportSettings {
        long_edge: u32::try_from(model.get_export_long_edge()).unwrap_or(1),
        spp: u32::try_from(model.get_export_spp()).unwrap_or(0),
        ray_taps: model.get_export_ray_taps(),
        color_space: model.get_export_color_space(),
        denoise: model.get_export_denoise(),
    }
}

fn push_dialog(ui: &AppWindow, export: &ExportSettings) {
    let model = ui.global::<RenderModel>();
    model.set_export_long_edge(export.long_edge.cast_signed());
    model.set_export_spp(export.spp.cast_signed());
    model.set_export_ray_taps(export.ray_taps);
    model.set_export_color_space(export.color_space);
    model.set_export_denoise(export.denoise);
}

/// The export size for the current view and `export`.
fn planned_size(ctx: &Ctx, export: &ExportSettings) -> (u32, u32) {
    let app = ctx.state.borrow();
    export_size(
        app.view.render_width,
        app.view.render_height,
        export.long_edge,
    )
}

/// Whether the chosen denoise does not fit the chosen size.
fn too_large_to_denoise(ctx: &Ctx, export: &ExportSettings) -> bool {
    let (width, height) = planned_size(ctx, export);
    export.denoise
        && ctx.state.borrow().settings.engine_spec().denoises()
        && u64::from(width) * u64::from(height) > MAX_DENOISE_PIXELS
}

fn push_size_text(ctx: &Ctx, ui: &AppWindow, export: &ExportSettings) {
    let (width, height) = planned_size(ctx, export);
    let mut text = format!("{width} x {height} px, the view's aspect");
    if too_large_to_denoise(ctx, export) {
        text.push_str(" -- too large to denoise (up to 2048 x 2048)");
    }
    ui.global::<RenderModel>().set_export_size_text(text.into());
}

/// Stores the dialog's (sanitised) choices in the settings.
fn store_dialog(ctx: &Ctx, ui: &AppWindow) -> ExportSettings {
    let export = {
        let mut app = ctx.state.borrow_mut();
        let mut settings = app.settings.clone();
        settings.export = read_dialog(ui);
        app.settings = settings.sanitized();
        app.settings.export.clone()
    };
    push_dialog(ui, &export);
    push_size_text(ctx, ui, &export);
    export
}

/// The dialog's choices, ready to be rendered; `None` with the reason in the dialog.
///
/// The optical diagnostics refusal comes before any render, as on the desktop: the pass does
/// not depend on the beauty render, and the dialog says why it cannot run. `verb` starts the
/// sentence ("export", "add to queue").
pub(super) fn checked_dialog(ctx: &Ctx, verb: &str) -> Option<ExportSettings> {
    let ui = ctx.ui.upgrade()?;
    let export = store_dialog(ctx, &ui);
    schedule_save(ctx);
    if too_large_to_denoise(ctx, &export) {
        set_status(
            ctx,
            "Denoise is available up to 2048 x 2048 pixels: lower the long edge or turn denoise off.",
            0.0,
        );
        return None;
    }
    if let Some(style) = chosen_style(&ui)
        && !ctx.state.borrow().settings.export_engine_spec().is_ray()
        && let Some(reason) = optical_export_refusal(ctx, style)
    {
        set_status(ctx, &format!("Cannot {verb}: {reason}"), 0.0);
        return None;
    }
    Some(export)
}

/// What the dialog's choices ask a still to be, for the current view.
pub(super) fn dialog_options(ctx: &Ctx, export: &ExportSettings) -> Option<CaptureOptions> {
    let ui = ctx.ui.upgrade()?;
    let (width, height) = planned_size(ctx, export);
    Some(CaptureOptions {
        width,
        height,
        samples: export.spp,
        engine: ctx.state.borrow().settings.export_engine_spec(),
        color_space: export.color_space,
        denoise: export.denoise,
        optical: chosen_style(&ui),
    })
}

/// File > Export PNG.
pub fn open_export_dialog(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    if ctx.state.borrow().design.is_none() {
        show_message(
            ctx,
            MessageKind::Info,
            "Open or create a design to export a render.",
        );
        return;
    }
    let export = ctx.state.borrow().settings.export.clone();
    push_dialog(&ui, &export);
    push_size_text(ctx, &ui, &export);
    let model = ui.global::<RenderModel>();
    if !still_run::running(Borrower::Export) {
        model.set_export_status(slint::SharedString::new());
        model.set_export_progress(0.0);
    }
    if !model.get_export_open() {
        pending::dialog_opened();
    }
    model.set_export_open(true);
    guide::raise(ctx, RENDER_EXPORT_OPENED);
}

/// The dialog's status line and progress bar.
pub(super) fn set_status(ctx: &Ctx, text: &str, progress: f32) {
    if let Some(ui) = ctx.ui.upgrade() {
        let model = ui.global::<RenderModel>();
        model.set_export_status(text.into());
        model.set_export_progress(progress);
    }
}

fn set_running(ctx: &Ctx, running: bool) {
    if let Some(ui) = ctx.ui.upgrade() {
        ui.global::<RenderModel>().set_export_running(running);
    }
}

/// "Export": solves first when needed, then starts, for the view as it was when asked.
fn start(ctx: &Ctx) {
    if still_run::running(Borrower::Export) {
        return;
    }
    // A rendering job keeps the pool and its HDR map; freezing the view would touch the map.
    if lease::holder() == Some(Borrower::RenderJob) {
        set_status(ctx, BUSY, 0.0);
        return;
    }
    let Some(export) = checked_dialog(ctx, "export") else {
        return;
    };
    let Some(options) = dialog_options(ctx, &export) else {
        return;
    };
    let ticket = Ticket::take(ctx);
    set_status(ctx, "Preparing...", 0.0);
    with_solved(ctx, move |ctx, solved| {
        // A closed dialog is a cancel; so is one that was closed and opened again.
        if !ticket.owns_dialog(ctx) {
            ticket.refuse(ctx, "The export was cancelled: its dialog was closed.");
            return;
        }
        if let Some(reason) = ticket.changed(ctx) {
            ticket.refuse(ctx, &format!("Cannot export: {reason}. Export again."));
            return;
        }
        match solved {
            Ok(_) => begin(ctx, &options),
            Err(message) => ticket.refuse(ctx, &format!("Cannot export: {message}")),
        }
    });
}

/// The refusal while a render job renders.
const BUSY: &str = "A render job is rendering; pause the queue first.";

/// Freezes the view and renders it.
fn begin(ctx: &Ctx, options: &CaptureOptions) {
    let pool = match live::ensure_pool(ctx) {
        Ok(pool) => pool,
        Err(error) => {
            set_status(ctx, &error, 0.0);
            return;
        }
    };
    let captured = match still_run::capture(ctx, &pool, options) {
        Ok(captured) => captured,
        Err(reason) => {
            set_status(ctx, &format!("Cannot export: {reason}"), 0.0);
            return;
        }
    };
    let file_name = captured.file_name;
    let scene = &captured.scene;
    let summary = format!(
        "{file_name} ({} x {}, {} spp, {})",
        scene.spec.width,
        scene.spec.height,
        scene.samples,
        export_color_space(scene.color_space).label()
    );
    let events = Rc::new(move |ctx: &Ctx, event: RunEvent| match event {
        RunEvent::Progress { text, fraction } => {
            set_running(ctx, true);
            set_status(ctx, &text, fraction);
        }
        RunEvent::Finished(result) => {
            set_running(ctx, false);
            finished(ctx, &file_name, &summary, result);
        }
    });
    // An export is never preempted; the only refusal is a render job that renders.
    if still_run::start(ctx, Borrower::Export, captured.scene, RunMap::Live, events).is_err() {
        set_status(ctx, BUSY, 0.0);
    }
}

/// Downloads the picture, says so and closes the dialog, or says why there is none.
fn finished(ctx: &Ctx, file_name: &str, summary: &str, result: Result<StillOutput, RunError>) {
    let output = match result {
        Ok(output) => output,
        Err(error) => {
            let error = match error {
                RunError::WorkerStopped => {
                    "a render worker stopped; restart the workers and export again".to_owned()
                }
                RunError::Failed(error) => error,
            };
            set_status(ctx, &format!("Export failed: {error}"), 0.0);
            return;
        }
    };
    if let Err(error) = still_run::deliver_files(file_name, &output) {
        set_status(ctx, &error.to_string(), 1.0);
        return;
    }
    let exported = format!("Exported {summary} in {:.0} s.", output.seconds);
    match &output.solve_warning {
        None => show_message(ctx, MessageKind::Success, &exported),
        Some(warning) => show_message(ctx, MessageKind::Warning, &format!("{exported} {warning}.")),
    }
    if let Some(ui) = ctx.ui.upgrade() {
        ui.global::<RenderModel>().set_export_open(false);
    }
}

fn cancel(ctx: &Ctx) {
    if still_run::running(Borrower::Export) {
        still_run::cancel(ctx, Borrower::Export);
        set_running(ctx, false);
        set_status(ctx, "Cancelled.", 0.0);
    }
}

pub(super) fn wire(ui: &AppWindow, ctx: &Ctx) {
    let model = ui.global::<RenderModel>();
    let c = ctx.clone();
    model.on_export_edited(move || {
        if let Some(ui) = c.ui.upgrade() {
            store_dialog(&c, &ui);
        }
    });
    let c = ctx.clone();
    model.on_export_start(move || start(&c));
    let c = ctx.clone();
    model.on_export_cancel(move || cancel(&c));
    let c = ctx.clone();
    model.on_export_close(move || {
        cancel(&c);
        if let Some(ui) = c.ui.upgrade() {
            ui.global::<RenderModel>().set_export_open(false);
        }
        schedule_save(&c);
    });
}
