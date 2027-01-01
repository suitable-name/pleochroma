//! File input and output.
//!
//! Input: [`picker`] (File > Open, multi-select) and [`drop`] (drag-and-drop onto
//! the canvas) both end in [`open_files`], which sorts the files by kind
//! (`InputFileKind::classify`) and loads them through [`load`]
//! (designs) or [`hdr`] (HDR maps).
//!
//! Output: [`save`] builds every File menu download and hands it to [`download`]; the Angle
//! Sweep dialog's Copy CSV and the figures card's copy write the page's clipboard through
//! [`clipboard`].
//!
//! Both directions tell an open tutorial what succeeded: an opened design raises
//! `DESIGN_REPLACED` ([`open_files`]), the saves and downloads their own events (see [`save`]).

pub mod clipboard;
pub mod download;
pub mod drop;
pub mod hdr;
pub mod load;
pub mod picker;
pub mod save;

use crate::{
    app::{
        Ctx,
        persist::schedule_save,
        push::{MessageKind, push_all, push_settings, show_message},
        solve::auto_solve,
        state::WebApp,
    },
    render::{
        design_lighting,
        job_view::{self, JobView},
    },
};
use load::Opened;
use pleochroma_editor::{files::InputFileKind, guide::viewing_events::DESIGN_REPLACED};
use pleochroma_render_jobs::job_view::EndReason;
use pleochroma_web_core::{
    design_lighting::PickedMap, design_meta::uuid_v4_from_bytes, design_state::browser_file_url,
};

/// One opened or dropped file: its name and its bytes.
pub struct IncomingFile {
    /// The file name as the browser reports it (no directory).
    pub name: String,
    /// The whole file.
    pub bytes: Vec<u8>,
}

/// Why the file called `name` of `size_bytes` (`File.size`) must not be read, if it must not.
///
/// Checked before a picked or dropped file is copied into wasm memory, against
/// `pleochroma_web_core::input`'s limits (64 MiB for an `.hdr` map, 16 MiB for a design).
#[must_use]
pub fn oversize_message(name: &str, size_bytes: f64) -> Option<String> {
    let is_hdr = InputFileKind::from_file_name(name) == Some(InputFileKind::Hdr);
    pleochroma_web_core::input::size_refusal(name, size_bytes, is_hdr)
}

/// Opens a set of files picked or dropped together:
///
/// - `.hdr` maps are checked against the browser caps and kept for rendering;
/// - each file is routed by its content where the name cannot tell
///   (`InputFileKind::classify`): a `.psdd` design file is
///   self-contained;
/// - of the designs, a design file wins, then a `.asc`, then a `.gem`/`.gcs`; any
///   further design file is named as ignored;
/// - anything else is named as not supported.
///
/// `asked` is `render::design_lighting::opening_mark` from when the user chose the files: a
/// map read after another design opened does not cover that design's lighting.
///
/// Replacing a design with unsaved changes asks first, in the Save / Discard / Cancel
/// dialog (`crate::editor::unsaved`); the files wait in the dialog's continuation.
///
/// While a render job's view shows, a map that comes with a design waits for that design: the
/// design ends the view, and a map put into the view would go with it.
pub fn open_files(ctx: &Ctx, files: Vec<IncomingFile>, asked: u64) {
    let mut designs: Vec<(InputFileKind, IncomingFile)> = Vec::new();
    let mut maps: Vec<IncomingFile> = Vec::new();
    let mut unsupported: Vec<String> = Vec::new();
    for file in files {
        match InputFileKind::classify(&file.name, &file.bytes) {
            Some(InputFileKind::Hdr) => maps.push(file),
            Some(kind) => designs.push((kind, file)),
            None => unsupported.push(file.name),
        }
    }
    let waits = !designs.is_empty() && ctx.state.borrow().job_view.is_some();
    if !waits {
        for map in std::mem::take(&mut maps) {
            open_hdr(ctx, map, asked);
        }
    }
    if !unsupported.is_empty() {
        show_message(
            ctx,
            MessageKind::Warning,
            &format!(
                "Not opened (unsupported file type): {}. Open .psdd, .asc, .gem, .gcs or .hdr files.",
                unsupported.join(", ")
            ),
        );
    }
    if designs.is_empty() {
        return;
    }
    let c = ctx.clone();
    crate::editor::unsaved::confirm_discard(ctx, move || open_designs(&c, designs, maps, asked));
}

/// [`open_files`]'s second half, once nothing unsaved is at stake: loads the best
/// design among `designs` and installs it. `maps` waited for the design to end a job's view.
fn open_designs(
    ctx: &Ctx,
    designs: Vec<(InputFileKind, IncomingFile)>,
    maps: Vec<IncomingFile>,
    asked: u64,
) {
    let (result, ignored) = load_best(&ctx.state.borrow(), designs);
    if result.is_ok() && !maps.is_empty() {
        job_view::end(ctx, EndReason::DesignOpened);
    }
    for map in maps {
        open_hdr(ctx, map, asked);
    }
    match result {
        Ok((opened, label)) => commit_opened(ctx, opened, &label, &ignored),
        Err(message) => show_message(ctx, MessageKind::Error, &message),
    }
}

/// Keeps an `.hdr` upload for the renderer, or says why not.
fn open_hdr(ctx: &Ctx, file: IncomingFile, asked: u64) {
    let name = file.name.clone();
    match hdr::accept_hdr(&file.name, file.bytes) {
        Ok(upload) => {
            if design_lighting::picked_map(asked) == PickedMap::Keep {
                design_lighting::keep_picked_map(ctx, upload);
                return;
            }
            let summary = format!(
                "HDR map {name} ({} x {}, {:.1} MiB) is ready for rendering.",
                upload.width,
                upload.height,
                upload.bytes.len() as f64 / (1024.0 * 1024.0)
            );
            {
                let mut app = ctx.state.borrow_mut();
                JobView::put_map(&mut app, Some(upload));
                // A different map starts unturned (the follow switch stays as it was).
                app.settings.hdr_yaw_deg = 0.0;
            }
            schedule_save(ctx);
            if let Some(ui) = ctx.ui.upgrade() {
                push_settings(&ui, &ctx.state.borrow());
            }
            show_message(ctx, MessageKind::Success, &summary);
            // The renderer uploads it to its Workers (and reports the admission).
            crate::render::request_sync(ctx);
        }
        Err(message) => show_message(ctx, MessageKind::Error, &message),
    }
}

/// Picks the design to open among `designs` and loads it. Returns the load
/// result (with the label to name it by) and the names of the design files not
/// opened.
fn load_best(
    app: &WebApp,
    mut designs: Vec<(InputFileKind, IncomingFile)>,
) -> (Result<(Opened, String), String>, Vec<String>) {
    let position = |kinds: &[InputFileKind], designs: &[(InputFileKind, IncomingFile)]| {
        designs.iter().position(|(kind, _)| kinds.contains(kind))
    };
    let result = if let Some(at) = position(&[InputFileKind::Design], &designs) {
        let (_, file) = designs.remove(at);
        open_design_file(app, &file)
    } else if let Some(asc_at) = position(&[InputFileKind::Asc], &designs) {
        let (_, asc) = designs.remove(asc_at);
        load::load_asc(&asc.name, &asc.bytes).map(|opened| (opened, asc.name))
    } else if let Some(at) = position(&[InputFileKind::Gem, InputFileKind::Gcs], &designs) {
        let (kind, file) = designs.remove(at);
        load::load_converted(&file.name, kind, &file.bytes).map(|opened| (opened, file.name))
    } else {
        Err("No design file among the opened files.".to_string())
    };
    let ignored = designs.into_iter().map(|(_, file)| file.name).collect();
    (result, ignored)
}

/// A self-contained design file (`.psdd`).
fn open_design_file(app: &WebApp, file: &IncomingFile) -> Result<(Opened, String), String> {
    let text = std::str::from_utf8(&file.bytes)
        .map_err(|_| format!("\"{}\" is not a text (UTF-8) design file.", file.name))?;
    load::load_design_file(app, &file.name, text).map(|opened| (opened, file.name.clone()))
}

/// Installs an opened design, refreshes everything, solves if small, persists,
/// and reports.
///
/// A picked or dropped `.psdd` design file or bare `.asc` that came with a saved file
/// keeps that file on the design, for "Edit as Text"'s Compare With... (`Saved File on
/// Disk`); a converted design has none.
fn commit_opened(ctx: &Ctx, opened: Opened, label: &str, ignored: &[String]) {
    let Opened {
        design,
        mut notes,
        mut needs_attention,
        saved_file,
    } = opened;
    // An opened file's UUID is the name-based one of its name and text, so reopening it
    // finds its lighting; a converted design has no file name to key on and gets a fresh one.
    let design = match saved_file {
        Some(file) => {
            let url = browser_file_url(&file.name, &file.text);
            let mut design = design.with_design_uuid(Some(&url), || {
                uuid_v4_from_bytes(crate::platform::random_bytes())
            });
            design.remember_saved_file(file);
            design
        }
        None => {
            design.with_design_uuid(None, || uuid_v4_from_bytes(crate::platform::random_bytes()))
        }
    };
    // A color pattern this build cannot apply renders as the plain material; the message says so.
    if let Some(problem) =
        pleochroma_editor::material_lookup::design_pattern_problem(&design.session.design)
    {
        notes.push(problem);
        needs_attention = true;
    }
    ctx.state.borrow_mut().replace_design(design);
    // The Rough Planner hides when another design replaces the open one.
    crate::planner::hide(ctx);
    crate::editor::sweep::design_changed(ctx);
    if let Some(ui) = ctx.ui.upgrade() {
        push_all(&ui, &ctx.state.borrow());
    }
    auto_solve(ctx);
    schedule_save(ctx);
    // A tutorial step may wait for a different design to replace the open one. The event
    // re-checks the step; an opened file may also already meet a state goal of it.
    crate::editor::guide::raise(ctx, DESIGN_REPLACED);
    design_lighting::design_opened(ctx);
    crate::editor::raw_text::design_moved(ctx);
    crate::editor::guide::check_progress(ctx);
    if !ignored.is_empty() {
        notes.push(format!(
            "Only one design opens at a time; not opened: {}.",
            ignored.join(", ")
        ));
    }
    let text = if notes.is_empty() {
        format!("Opened {label}.")
    } else {
        format!("Opened {label}. {}", notes.join(" "))
    };
    let kind = if needs_attention || !ignored.is_empty() {
        MessageKind::Warning
    } else {
        MessageKind::Success
    };
    show_message(ctx, kind, &text);
}
