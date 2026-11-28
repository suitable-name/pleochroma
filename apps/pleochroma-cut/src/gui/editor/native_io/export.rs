//! "Export .asc" / "Export Cutting Sheet" / "Export Diagram": writes the edited
//! schedule (or a rendering of it) to a user-chosen path, file only -- the
//! catalogue stays read-only on every path in this module. See this group's own
//! `mod.rs` doc comment for why this is a distinct path from "Save".

use super::{
    confirm::{StatusDecision, ask_write_confirm, confirm_keys, decide_write_status},
    picker::{PickKind, pick_file, suggested_file_name},
    save_finish::record_last_saved_path,
    save_helpers::{
        degenerate_marker_header, snapshot_custom_materials, stamp_source_entry_footnote,
    },
    solve::{SolveFailure, resolve_solve_at},
};
use crate::{
    EditorModel, MainWindow,
    bridge::render_thread::RenderContext,
    gui::{
        editor::{
            cut_sheet::{SheetFormat, current_date_text, write_cutting_sheet_with},
            ri_range::details_then,
            state::EditorState,
        },
        optics::crystal_optics::stored_default_orientation_of,
        show_toast,
        tutorial_events::raise,
    },
};
use pleochroma::geometry::meet_solver::SolvedTier;
use pleochroma_cut_core::{Design, native::RiRangeChoice};
use pleochroma_editor::{
    files::{cutting_sheet_file_name, cutting_sheet_pdf_file_name},
    guide::viewing_events as events,
};
use pleochroma_vault::db::sqlite::Database;
use slint::ComponentHandle;
use std::{
    cell::RefCell,
    rc::Rc,
    sync::{Arc, Mutex, atomic::Ordering},
};

/// Flattens a write-time solve result for the export paths: a genuine solve
/// failure becomes its message, but a solve displaced by a newer request says
/// nothing about the geometry, so it aborts the export with a toast (`None`) and
/// nothing is written.
fn flatten_export_solve(
    ui: &MainWindow,
    result: Result<Vec<SolvedTier>, SolveFailure>,
) -> Option<Result<Vec<SolvedTier>, String>> {
    match result {
        Ok(solved) => Some(Ok(solved)),
        Err(SolveFailure::Failed(message)) => Some(Err(message)),
        Err(SolveFailure::Superseded) => {
            show_toast(
                ui,
                "Export was interrupted by a newer save or export. Nothing was written; \
                 export again.",
                "error",
            );
            None
        }
    }
}

/// "Export Cutting Sheet (HTML)..." and "Export Cutting Sheet (PDF)...": the printable sheet in
/// the standard template, one File-menu item per format. The HTML page adds the renderings and
/// further details after the template; the PDF holds the template alone. See
/// [`export_cutting_sheet`] for the shared flow.
pub(in crate::gui::editor) fn setup_export_cutting_sheet_callback(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    db: &Arc<Mutex<Database>>,
) {
    for format in [SheetFormat::Html, SheetFormat::Pdf] {
        let state = Rc::clone(state);
        let render_ctx = Arc::clone(render_ctx);
        let db = Arc::clone(db);
        let ui_weak = ui.as_weak();
        let handler = move || {
            if let Some(ui) = ui_weak.upgrade() {
                export_cutting_sheet(&ui, &state, &render_ctx, &db, format);
            }
        };
        match format {
            SheetFormat::Html => ui.global::<EditorModel>().on_export_cutting_sheet(handler),
            SheetFormat::Pdf => ui
                .global::<EditorModel>()
                .on_export_cutting_sheet_pdf(handler),
        }
    }
}

/// The shared body of both cutting-sheet callbacks, writing the sheet in `format`.
///
/// Goes through [`resolve_solve_at`] (a matching cached solve, else a
/// background [`SolveService`] solve -- a design that does not solve has no
/// masts to print) and [`pick_file`] (the save-as picker on a background
/// thread), never solving inline on the UI thread or blocking on a native
/// save-file dialog; the sheet build and file write also run on a background
/// thread.
///
/// The dialog offers `format`'s file type only and proposes `<name>_cutting_sheet.html` or
/// `<name>_cutting_sheet.pdf`. The written format follows the picked name
/// ([`write_cutting_sheet_with`]); a PDF name left without its extension gets `.pdf`
/// ([`SheetFormat::path_for`]).
fn export_cutting_sheet(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    db: &Arc<Mutex<Database>>,
    format: SheetFormat,
) {
    let label = match format {
        SheetFormat::Html => "export_cutting_sheet",
        SheetFormat::Pdf => "export_cutting_sheet_pdf",
    };
    crate::gui::editor::stall_guard::stall_guard(label, || {
        // The open design's own file details (title, designer, shape, notes) head the
        // printed sheet; read here so no `EditorState` borrow outlives this block.
        let (design, base_name, generation, file_metadata) = {
            let st = state.borrow();
            (
                st.design.clone(),
                suggested_file_name(&st),
                st.generation.load(Ordering::Relaxed),
                // The `[meta]` with the design's own RI range choice, which Undo moves.
                st.file_extras_for_write().metadata,
            )
        };
        let render_ctx = Arc::clone(render_ctx);
        let db = Arc::clone(db);
        resolve_solve_at(
            ui,
            Arc::new(design),
            generation,
            move |ui, design, solved_result| {
                crate::gui::editor::stall_guard::stall_guard("export_cutting_sheet_solved", || {
                    let Some(solved_result) = flatten_export_solve(ui, solved_result) else {
                        return;
                    };
                    let solved = match solved_result {
                        Ok(solved) => solved,
                        Err(missing) => {
                            show_toast(
                                ui,
                                &format!("Cannot build a cutting sheet: {missing}."),
                                "error",
                            );
                            return;
                        }
                    };
                    // Custom-catalogue-aware: the printed "Refractive index" row
                    // must match a CUSTOM material's own `n_D`.
                    let custom_materials = snapshot_custom_materials(&render_ctx);
                    // The material's stored default axis, from its library row: the
                    // baked axes cannot show a default of tilt 0.
                    let stored_default = stored_default_orientation_of(&db, &design);
                    let kind = match format {
                        SheetFormat::Html => PickKind::SaveCuttingSheet {
                            default_name: cutting_sheet_file_name(&base_name),
                        },
                        SheetFormat::Pdf => PickKind::SaveCuttingSheetPdf {
                            default_name: cutting_sheet_pdf_file_name(&base_name),
                        },
                    };
                    // Empty file fields fall back to the design's `.asc` header lines; the date
                    // is the export month and year. The RI range row is settled first: a design
                    // on the Pleochroma estimate waits for the traced range (or Cancel).
                    let details_design = Arc::clone(&design);
                    details_then(
                        ui,
                        &details_design,
                        &file_metadata,
                        &current_date_text(),
                        move |ui, details| {
                            pick_file(ui, kind, move |ui, dest_path| {
                                // A dismissed dialog is the cutter's own cancel -- no toast.
                                let Some(dest_path) = dest_path else {
                                    return;
                                };
                                let dest_path = format.path_for(dest_path);
                                let ui_weak = ui.as_weak();
                                std::thread::spawn(move || {
                                    let result = write_cutting_sheet_with(
                                        &design,
                                        &solved,
                                        &dest_path,
                                        &custom_materials,
                                        stored_default,
                                        &details,
                                    );
                                    let _ = ui_weak.upgrade_in_event_loop(move |ui| match result {
                                        Ok(()) => {
                                            show_toast(
                                                &ui,
                                                &format!(
                                                    "Wrote cutting sheet to {}",
                                                    dest_path.display()
                                                ),
                                                "success",
                                            );
                                            // A tutorial step may wait for the sheet.
                                            raise(&ui, events::SHEET_EXPORTED);
                                        }
                                        Err(message) => show_toast(&ui, &message, "error"),
                                    });
                                });
                            });
                        },
                    );
                });
            },
        );
    });
}

/// "Export Diagram": the 2D crown/pavilion/profile drawing as a PNG -- the same
/// render the cutting sheet embeds, written on its own.
///
/// Follows the same [`resolve_solve_at`] + [`pick_file`] pattern as
/// [`setup_export_cutting_sheet_callback`], never solving inline on the UI
/// thread or blocking on a native file dialog.
pub(in crate::gui::editor) fn setup_export_diagram_callback(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
) {
    let state = Rc::clone(state);
    let ui_weak = ui.as_weak();
    ui.global::<EditorModel>().on_export_diagram(move || {
        let Some(ui) = ui_weak.upgrade() else {
            return;
        };
        crate::gui::editor::stall_guard::stall_guard("export_diagram", || {
            let (design, base_name, generation) = {
                let st = state.borrow();
                (
                    st.design.clone(),
                    suggested_file_name(&st),
                    st.generation.load(Ordering::Relaxed),
                )
            };
            resolve_solve_at(
                &ui,
                Arc::new(design),
                generation,
                move |ui, design, solved_result| {
                    crate::gui::editor::stall_guard::stall_guard("export_diagram_solved", || {
                        let Some(solved_result) = flatten_export_solve(ui, solved_result) else {
                            return;
                        };
                        let solved = match solved_result {
                            Ok(solved) => solved,
                            Err(missing) => {
                                show_toast(
                                    ui,
                                    &format!("Cannot draw this design: {missing}."),
                                    "error",
                                );
                                return;
                            }
                        };
                        let base = base_name.trim_end_matches(".asc").to_string();
                        pick_file(
                            ui,
                            PickKind::SaveDiagram {
                                default_name: format!("{base}_diagram.png"),
                            },
                            move |ui, dest_path| {
                                let Some(dest_path) = dest_path else {
                                    return;
                                };
                                let ui_weak = ui.as_weak();
                                std::thread::spawn(move || {
                                    let result = crate::gui::editor::cut_sheet::write_diagram_png(
                                        &design, &solved, &dest_path,
                                    );
                                    let _ = ui_weak.upgrade_in_event_loop(move |ui| match result {
                                        Ok(()) => {
                                            show_toast(
                                                &ui,
                                                &format!(
                                                    "Wrote diagram to {}",
                                                    dest_path.display()
                                                ),
                                                "success",
                                            );
                                            // A tutorial step may wait for the image.
                                            raise(&ui, events::DIAGRAM_EXPORTED);
                                        }
                                        Err(message) => show_toast(&ui, &message, "error"),
                                    });
                                });
                            },
                        );
                    });
                },
            );
        });
    });
}

/// Which file format "Export Edited .asc" / "Export as Gem Cut Studio (.gcs)..."
/// writes the edited schedule in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ScheduleFormat {
    /// `.asc` cutting instructions (`pleochroma_formats::asc::to_asc_string`).
    Asc,
    /// Experimental Gem Cut Studio `.gcs` (`pleochroma_formats::gcs::to_gcs_string`),
    /// written from the published Gem Cut Studio 1.1 file description.
    Gcs,
}

impl ScheduleFormat {
    /// The format's file extension, without the dot.
    const fn extension(self) -> &'static str {
        match self {
            Self::Asc => "asc",
            Self::Gcs => "gcs",
        }
    }
}

/// The file text `schedule` is written as in `format`.
///
/// `frosting` is the design's frosted tiers and facets (`Design::gcs_frosting_spec`): a `.gcs`
/// keeps them, a `.asc` has no notation for them and ignores the list. An empty list writes
/// the text a design without frosting always got.
///
/// `ri_range` is the design's RI range choice: a `.gcs` states a designer's range in its
/// `<info>` element, and writes nothing for Off or the Pleochroma estimate (an estimate is never
/// put into a file). A `.asc` has no place for a range and ignores it.
///
/// # Errors
///
/// A toast-ready message naming the format and the writer's error.
pub(super) fn schedule_file_text_with_frosting(
    schedule: &pleochroma_formats::asc::AscSchedule,
    format: ScheduleFormat,
    frosting: &[(usize, pleochroma_formats::gcs::GcsTierFrosting)],
    ri_range: RiRangeChoice,
) -> Result<String, String> {
    match format {
        ScheduleFormat::Asc => pleochroma_formats::asc::to_asc_string(schedule)
            .map_err(|e| format!("Cannot write this schedule as .asc: {e}")),
        ScheduleFormat::Gcs => {
            pleochroma_formats::gcs::to_gcs_string_with_ri_range(schedule, frosting, ri_range)
                .map_err(|e| format!("Cannot write this schedule as .gcs: {e}"))
        }
    }
}

/// `file_name` with its extension replaced by `format`'s (`round.asc` ->
/// `round.gcs`), or appended when it has none.
pub(super) fn file_name_for_format(file_name: &str, format: ScheduleFormat) -> String {
    std::path::Path::new(file_name)
        .with_extension(format.extension())
        .to_string_lossy()
        .into_owned()
}

/// "Export Edited .asc" and "Export as Gem Cut Studio (.gcs)...": write the edited schedule
/// (never the catalogue's unedited one) to a user-chosen path. Both formats are written from
/// the same `AscSchedule`. File only: no database write, the catalogue stays read-only.
/// See [`export_edited_schedule`] for the shared flow.
pub(in crate::gui::editor) fn setup_export_asc_callback(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
) {
    for format in [ScheduleFormat::Asc, ScheduleFormat::Gcs] {
        let state = Rc::clone(state);
        let render_ctx = Arc::clone(render_ctx);
        let ui_weak = ui.as_weak();
        let handler = move || {
            if let Some(ui) = ui_weak.upgrade() {
                export_edited_schedule(&ui, &state, &render_ctx, format);
            }
        };
        match format {
            ScheduleFormat::Asc => ui.global::<EditorModel>().on_export_asc(handler),
            ScheduleFormat::Gcs => ui.global::<EditorModel>().on_export_gcs(handler),
        }
    }
}

/// The shared body of both export callbacks.
///
/// The "not a closed solid" confirmation uses [`ask_write_confirm`] (in-window, never
/// blocking), the save-as picker uses [`pick_file`] and the write runs on a background
/// thread. Building `schedule` (`to_asc_schedule_with`, which solves internally) stays
/// on the UI thread: the other write paths resolve their solve off-thread via
/// [`resolve_solve_at`], but doing that here needs a `SolveService` request kind that
/// also builds an `AscSchedule`.
fn export_edited_schedule(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    format: ScheduleFormat,
) {
    let label = match format {
        ScheduleFormat::Asc => "export_asc",
        ScheduleFormat::Gcs => "export_gcs",
    };
    crate::gui::editor::stall_guard::stall_guard(label, || {
        // Custom-catalogue-aware: a design on a CUSTOM catalogue material must
        // export that material's own `n_D`, not the legacy schedule RI
        // `to_asc_schedule` alone would fall back to.
        let custom_materials = snapshot_custom_materials(render_ctx);
        // The RI range a `.gcs` states; a `.asc` has no place for it.
        let ri_range = state.borrow().design.ri_range_choice;
        // `to_asc_schedule_with` solves every tier's mast and can fail. A `MissingAnchor`
        // is the "add a Scale Reference tier" problem the validation banner already shows,
        // so it becomes a toast rather than a schedule with fabricated masts.
        let (
            mut schedule,
            default_file_name,
            design,
            used_placeholder,
            generation,
            omitted,
            frosting,
        ) = {
            let st = state.borrow();
            let mut schedule = match st.design.to_asc_schedule_with(&custom_materials) {
                Ok(schedule) => schedule,
                Err(missing) => {
                    show_toast(ui, &format!("Cannot export: {missing}."), "error");
                    return;
                }
            };
            // `.asc`/`.gcs` have no concave record, so the concave tiers are carried as
            // footnotes. This keeps the catalogue-aware `to_asc_schedule_with` and appends
            // the same footnotes as `Design::to_asc_schedule_for_export`; a no-op for a
            // planar design.
            st.design.append_concave_footnotes(&mut schedule);
            // Lets a later re-import of this file match its source row instead of creating
            // a duplicate (see `stamp_source_entry_footnote`).
            stamp_source_entry_footnote(&mut schedule.footnotes, st.source_entry_id);
            (
                schedule,
                file_name_for_format(&suggested_file_name(&st), format),
                st.design.clone(),
                st.used_placeholder,
                st.generation.load(Ordering::Relaxed),
                export_notice(&st.design, format),
                st.design.gcs_frosting_spec(),
            )
        };
        // What the written file keeps differently from the design (the relations as plain
        // angles), as the sentences the success toast ends with.
        let export_notes = export_notes_text(&design);
        // The same marker Save writes: a schedule whose masts came from the angle-table
        // reconstruction says so in the file itself.
        if used_placeholder {
            pleochroma_formats::asc::mark_reconstructed(
                &mut schedule,
                "angle-table reconstruction, no attached .asc",
            );
        }
        // `to_asc_schedule_with` only means every tier solved some mast, not that the
        // masts close a solid (see `decide_write_status`). This path writes only the
        // `.asc`/`.gcs` text of `schedule`, never a design file.
        resolve_solve_at(
            ui,
            Arc::new(design),
            generation,
            move |ui, design, solved_result| {
                crate::gui::editor::stall_guard::stall_guard("export_status_resolved", || {
                    let Some(solved_result) = flatten_export_solve(ui, solved_result) else {
                        return;
                    };
                    match decide_write_status(
                        &design,
                        solved_result.as_deref().map_err(String::as_str),
                    ) {
                        StatusDecision::Fine => finish_export_after_notice(
                            ui,
                            schedule,
                            default_file_name,
                            format,
                            omitted,
                            (frosting, ri_range, export_notes),
                        ),
                        StatusDecision::NeedsConfirm(message) => {
                            // One dialog for both questions, so the cutter is never asked twice.
                            let heading_message = export_confirm_text(&message, omitted);
                            ask_write_confirm(
                                ui,
                                "This Design Is Not a Closed Solid",
                                heading_message,
                                "Export Anyway",
                                Some(confirm_keys::NOT_CLOSED_SOLID),
                                move |ui| {
                                    let mut schedule = schedule;
                                    if let Some(header) =
                                        degenerate_marker_header(&schedule.headers, &message)
                                    {
                                        schedule.headers.insert(0, header);
                                    }
                                    finish_export_schedule(
                                        ui,
                                        &schedule,
                                        default_file_name,
                                        format,
                                        (frosting.as_slice(), ri_range, export_notes),
                                    );
                                },
                            );
                        }
                    }
                });
            },
        );
    });
}

/// The text of the "not a closed solid" dialog of an export: `message`, then the notice of what
/// the format omits (one dialog for both questions), then the question itself.
fn export_confirm_text(message: &str, omitted: Option<(&'static str, String)>) -> String {
    let shown = omitted.map_or_else(
        || message.to_string(),
        |(_, notice)| format!("{message}\n\n{notice}"),
    );
    format!(
        "{shown}\n\nExport anyway? The written file will note this in \
         its own header."
    )
}

/// What a file export of `design` loses, as one dialog paragraph; `None` for a planar
/// design. `.asc` and `.gcs` hold no concave tier, so the cutter is told before the
/// file is written rather than discovering it when the sheet comes back short.
fn concave_export_notice(design: &Design) -> Option<String> {
    let warnings = design.export_warnings();
    (!warnings.is_empty()).then(|| {
        warnings
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("\n")
    })
}

/// What exporting `design` in `format` loses, as the dialog's title and paragraph: the
/// concave tiers ([`concave_export_notice`]) and, for `.asc` only, the frosting. `None`
/// when nothing is lost.
fn export_notice(design: &Design, format: ScheduleFormat) -> Option<(&'static str, String)> {
    let concave = concave_export_notice(design);
    let frosting = (format == ScheduleFormat::Asc)
        .then(|| design.asc_frosting_note())
        .flatten();
    match (concave, frosting) {
        (None, None) => None,
        (Some(concave), None) => Some(("Concave Tiers Are Not Part of This Format", concave)),
        (None, Some(frosting)) => Some(("Frosting Is Not Part of This Format", frosting)),
        (Some(concave), Some(frosting)) => Some((
            "Some Content Is Not Part of This Format",
            format!("{concave}\n{frosting}"),
        )),
    }
}

/// [`export_edited_schedule`]'s tail for a design that raised no write-status question:
/// finishes straight away when nothing is lost, and after the cutter accepts the loss
/// (`omitted`, see [`export_notice`]) otherwise.
fn finish_export_after_notice(
    ui: &MainWindow,
    schedule: pleochroma_formats::asc::AscSchedule,
    default_file_name: String,
    format: ScheduleFormat,
    omitted: Option<(&'static str, String)>,
    (frosting, ri_range, export_notes): (
        Vec<(usize, pleochroma_formats::gcs::GcsTierFrosting)>,
        RiRangeChoice,
        String,
    ),
) {
    match omitted {
        // Nothing is lost, so no question is asked.
        None => finish_export_schedule(
            ui,
            &schedule,
            default_file_name,
            format,
            (frosting.as_slice(), ri_range, export_notes),
        ),
        Some((title, notice)) => ask_write_confirm(
            ui,
            title,
            format!("{notice}\n\nExport anyway?"),
            "Export Anyway",
            None,
            move |ui| {
                finish_export_schedule(
                    ui,
                    &schedule,
                    default_file_name,
                    format,
                    (frosting.as_slice(), ri_range, export_notes),
                );
            },
        ),
    }
}

/// The sentences [`Design::export_notes`] gives for the exported file, joined and led by a
/// space to follow the sentence before them; empty when the file loses nothing of that kind.
fn export_notes_text(design: &Design) -> String {
    let notes = design.export_notes();
    if notes.is_empty() {
        String::new()
    } else {
        format!(" {}", notes.join(" "))
    }
}

/// The toast sentence on how exactly the written file keeps the schedule's meets: the file
/// text is read back with the format's own reader and compared with `schedule`. Starts with a
/// space, to follow the sentence before it. Solves two stones, so call it off the UI thread.
fn precision_note(
    schedule: &pleochroma_formats::asc::AscSchedule,
    text: &str,
    format: ScheduleFormat,
) -> String {
    let reopened = match format {
        ScheduleFormat::Asc => pleochroma_formats::asc::parse_asc(text).map_err(|e| e.to_string()),
        ScheduleFormat::Gcs => pleochroma_formats::gcs::parse_gcs(text)
            .map(|gcs| pleochroma_formats::gcs::gcs_to_asc_schedule(&gcs))
            .map_err(|e| e.to_string()),
    };
    match reopened.and_then(|reopened| {
        pleochroma_cut_core::meet_preservation::check_schedule_precision(schedule, &reopened)
            .map_err(|e| e.to_string())
    }) {
        Ok(facts) => format!(" {}", facts.summary()),
        Err(reason) => format!(
            " Meet precision is not certified: {}. Keep the native design for exact authoring.",
            reason.trim_end_matches('.')
        ),
    }
}

/// [`export_edited_schedule`]'s tail once the status question is settled
/// (clean, or confirmed with `schedule.headers` already stamped): builds the file
/// text ([`schedule_file_text_with_frosting`]), picks a destination ([`pick_file`], background
/// thread) and writes it (background thread).
fn finish_export_schedule(
    ui: &MainWindow,
    schedule: &pleochroma_formats::asc::AscSchedule,
    default_file_name: String,
    format: ScheduleFormat,
    (frosting, ri_range, export_notes): (
        &[(usize, pleochroma_formats::gcs::GcsTierFrosting)],
        RiRangeChoice,
        String,
    ),
) {
    let text = match schedule_file_text_with_frosting(schedule, format, frosting, ri_range) {
        Ok(text) => text,
        Err(message) => {
            show_toast(ui, &message, "error");
            return;
        }
    };
    // The precision check reparses the text and solves two stones: it runs on the write
    // thread, after the file dialog, so neither the dialog nor the UI waits for it.
    let schedule = schedule.clone();
    let kind = match format {
        ScheduleFormat::Asc => PickKind::SaveAsc {
            default_name: default_file_name,
        },
        ScheduleFormat::Gcs => PickKind::SaveGcs {
            default_name: default_file_name,
        },
    };
    pick_file(ui, kind, move |ui, dest_path| {
        // A dismissed file dialog is the cutter's own cancel. No toast: it could replace
        // an error toast still waiting to be read.
        let Some(dest_path) = dest_path else {
            return;
        };
        let ui_weak = ui.as_weak();
        std::thread::spawn(move || {
            if let Some(parent) = dest_path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let result = std::fs::write(&dest_path, &text)
                .map_err(|e| format!("Failed to write {}: {e}", dest_path.display()));
            let precision = if result.is_ok() {
                precision_note(&schedule, &text, format)
            } else {
                String::new()
            };
            let _ = ui_weak.upgrade_in_event_loop(move |ui| match result {
                Ok(()) => {
                    record_last_saved_path(&ui, &dest_path);
                    let note = match format {
                        ScheduleFormat::Asc => "",
                        ScheduleFormat::Gcs => {
                            " (experimental Gem Cut Studio file -- check it in Gem Cut Studio \
                             before cutting from it)"
                        }
                    };
                    show_toast(
                        &ui,
                        &format!(
                            "Exported edited schedule to {}{note}.{precision}{export_notes}",
                            dest_path.display()
                        ),
                        "success",
                    );
                    // A tutorial step may wait for the file to be written.
                    raise(
                        &ui,
                        match format {
                            ScheduleFormat::Asc => events::ASC_EXPORTED,
                            ScheduleFormat::Gcs => events::GCS_EXPORTED,
                        },
                    );
                }
                Err(message) => show_toast(&ui, &message, "error"),
            });
        });
    });
}
