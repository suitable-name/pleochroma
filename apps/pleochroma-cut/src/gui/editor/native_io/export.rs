//! "Export Edited .asc" / "Export Cutting Sheet" / "Export Diagram": writes the edited
//! schedule (or a rendering of it) to a user-chosen path.
//!
//! An export writes a file and nothing else: it changes neither the library nor the design's
//! save location. Save does both.

mod loss;
mod schedule_text;
pub(in crate::gui) use loss::{confirm_loss_then, loss_notice};
#[cfg(test)]
pub(super) use schedule_text::schedule_file_text_with_frosting;
pub(super) use schedule_text::{ScheduleFormat, file_name_for_format, write_schedule_file};

use crate::gui::messages::MessageKind;
use super::{
    catalogue::design_row,
    confirm::{
        PickedDestination, StatusDecision, approve_final_path, ask_write_confirm, confirm_keys,
        decide_write_status,
    },
    picker::{PickKind, pick_file, suggested_file_name},
    design_paths::ensure_extension,
    save_helpers::{
        snapshot_custom_specific_gravity, source_stamp_then,
        stamp_source_entry_footnote,
    },
    solve::{SolveFailure, resolve_solve_at},
};
use crate::{
    EditorModel, ExportModel, MainWindow,
    bridge::render_thread::RenderContext,
    gui::{
        editor::{
            cut_sheet::{
                SheetFormat, current_date_text, write_cutting_sheet_with, write_diagram_png_to,
            },
            ri_range::{SheetTrace, details_then},
            state::{EditorState, EmbeddedMaterial},
        },
        optics::crystal_optics::stored_default_orientation_of,
        pickers::save_dialog_asks,
        show_toast,
        thread_start::start_thread,
        tutorial_events::raise,
    },
    publish::FinalTarget,
};
use pleochroma::geometry::meet_solver::SolvedTier;
use pleochroma_cut_core::{Design, native::RiRangeChoice};
use pleochroma_editor::{
    embedded_material::normalize_export_material,
    files::{cutting_sheet_file_name, cutting_sheet_pdf_file_name, diagram_file_name},
    guide::viewing_events as events,
};
use pleochroma_vault::db::sqlite::Database;
use slint::ComponentHandle;
use std::{
    cell::RefCell,
    path::{Path, PathBuf},
    rc::Rc,
    sync::{Arc, Mutex, atomic::Ordering},
};

/// Asks for the destination of an export. The disk is looked at on a worker
/// ([`approve_final_path`]), never on the window thread.
fn pick_export_target(
    ui: &MainWindow,
    kind: PickKind,
    resolve: impl FnOnce(PathBuf) -> PathBuf + 'static,
    accepted: impl FnOnce(&MainWindow, FinalTarget) + 'static,
) {
    pick_file(ui, kind, move |ui, picked| {
        if let Some(picked) = picked {
            let destination = PickedDestination {
                path: resolve(picked.clone()),
                picked,
                native_backup: false,
                library: None,
                dialog_asked: save_dialog_asks(),
            };
            approve_final_path(ui, destination, accepted);
        }
    });
}

/// Remembers the file an export wrote, for Open Exports Folder. It says nothing about the
/// open design. A path that is not text is left out, because the field holds text.
fn record_last_export(ui: &MainWindow, path: &Path) {
    if let Some(path) = path.to_str() {
        ui.global::<ExportModel>().set_last_export_path(path.into());
    }
}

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
        Err(SolveFailure::NotStarted(sentence)) => {
            show_toast(
                ui,
                &format!("{sentence} Nothing was exported; export again."),
                MessageKind::Error,
            );
            None
        }
        Err(SolveFailure::WindowClosed) => {
            show_toast(
                ui,
                "Export was not finished because the window was closed. Nothing was written.",
                MessageKind::Error,
            );
            None
        }
        Err(SolveFailure::Superseded) => {
            show_toast(
                ui,
                "Export was interrupted by a newer save or export. Nothing was written; \
                 export again.",
                MessageKind::Error,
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
        if !super::design_is_open(ui, state) || !crate::gui::editor::drain_pending_edits(ui) {
            return;
        }
        // The open design's own file details (title, designer, shape, notes) head the
        // printed sheet; read here so no `EditorState` borrow outlives this block.
        let (design, base_name, generation, design_key, file_metadata, embedded) = {
            let st = state.borrow();
            (
                st.design.clone(),
                suggested_file_name(&st),
                st.generation.load(Ordering::Relaxed),
                // The design the sheet is written for: its RI range is the range of THIS design.
                crate::gui::editor::ri_range::DesignKey::of(&st),
                // The `[meta]` with the design's own RI range choice, which Undo moves.
                st.file_metadata_for_write(),
                st.file_extras.embedded_material_for(&st.design).cloned(),
            )
        };
        let custom_materials = RenderContext::custom_catalog(render_ctx);
        let custom_sg = snapshot_custom_specific_gravity(render_ctx);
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
                                MessageKind::Error,
                            );
                            return;
                        }
                    };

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
                    details_then(
                        ui,
                        SheetTrace::new(&design, &solved, &custom_materials, design_key),
                        &file_metadata,
                        &current_date_text(),
                        move |ui, mut details| {
                            add_recovery_to_sheet(&design, &mut details);
                            pick_export_target(
                                ui,
                                kind,
                                move |path| format.path_for(path),
                                move |ui, target| {
                                    run_sheet_write(
                                        ui,
                                        target,
                                        SheetOutput {
                                            design,
                                            solved,
                                            custom_materials,
                                            custom_sg,
                                            embedded,
                                            db,
                                            details,
                                        },
                                    );
                                },
                            );
                        },
                    );
                });
            },
        );
    });
}

struct SheetOutput {
    design: Arc<Design>,
    solved: Vec<SolvedTier>,
    custom_materials: Arc<Vec<pleochroma::optics::materials::GemMaterial>>,
    custom_sg: Arc<Vec<(String, f64)>>,
    embedded: Option<EmbeddedMaterial>,
    db: Arc<Mutex<Database>>,
    details: pleochroma_editor::cut_sheet::SheetDetails,
}

/// An export whose thread the system refused: nothing was written.
fn report_refused_export(ui: &MainWindow, error: &std::io::Error) {
    show_toast(
        ui,
        &format!("Could not start the export ({error}). Nothing was written."),
        MessageKind::Error,
    );
}

/// The default crystal orientation the sheet names: that of the design file's own material,
/// else the one the library stores. `Err` is the sentence for a library that cannot be read.
fn sheet_default_orientation(
    db: &Mutex<Database>,
    design: &Design,
    embedded: Option<&EmbeddedMaterial>,
) -> Result<Option<pleochroma_cut_core::CrystalOrientation>, String> {
    let Some(embedded) = embedded else {
        return stored_default_orientation_of(db, design)
            .map_err(|error| format!("The cutting sheet was not written. {error:#}."));
    };
    let (tilt, azimuth, second) = embedded.snapshot.default_orientation();
    Ok(tilt.zip(azimuth).map(|(tilt, azimuth)| {
        pleochroma_cut_core::CrystalOrientation::from_angles(
            f64::from(tilt),
            f64::from(azimuth),
            second.map(f64::from),
        )
    }))
}

fn run_sheet_write(ui: &MainWindow, target: FinalTarget, output: SheetOutput) {
    let ui_weak = ui.as_weak();
    let started = start_thread("export-sheet", move || {
        let SheetOutput {
            design,
            solved,
            mut custom_materials,
            custom_sg,
            embedded,
            db,
            details,
        } = output;
        let mut design = Arc::unwrap_or_clone(design);
        let result = sheet_default_orientation(&db, &design, embedded.as_ref()).and_then(
            |stored_default| {
                normalize_export_material(&mut design, &mut custom_materials, embedded.as_ref())?;
                write_cutting_sheet_with(
                    &design,
                    &solved,
                    &target,
                    pleochroma_editor::cut_sheet::SheetMaterials {
                        custom: &custom_materials,
                        specific_gravity: &custom_sg,
                    },
                    stored_default,
                    &details,
                )
            },
        );
        let _ = ui_weak.upgrade_in_event_loop(move |ui| match result {
            Ok(pdf_notice) => {
                record_last_export(&ui, target.path());
                let (message, kind) = sheet_write_toast(&design, &target, pdf_notice.as_deref());
                show_toast(&ui, &message, kind);
                raise(&ui, events::SHEET_EXPORTED);
            }
            Err(message) => show_toast(&ui, &message, MessageKind::Error),
        });
    });
    if let Err(error) = started {
        report_refused_export(ui, &error);
    }
}

fn sheet_write_toast(
    design: &Design,
    target: &FinalTarget,
    pdf_notice: Option<&str>,
) -> (String, MessageKind) {
    let mut message = format!("Wrote cutting sheet to {}.", target.path().display());
    let recovery = crate::gui::editor::loading::recovery_notice(design);
    if let Some(notice) = recovery {
        message.push(' ');
        message.push_str(&notice.sentence());
    }
    if let Some(notice) = pdf_notice {
        message.push(' ');
        message.push_str(notice);
    }
    let kind = if recovery.is_some() || pdf_notice.is_some() {
        MessageKind::Warning
    } else {
        MessageKind::Success
    };
    (message, kind)
}

fn add_recovery_to_sheet(
    design: &Design,
    details: &mut pleochroma_editor::cut_sheet::SheetDetails,
) {
    if let Some(notice) = crate::gui::editor::loading::recovery_notice(design) {
        details.comments.insert(0, notice.sentence());
    }
}

/// The dialog of the diagram export, proposing the design's name.
fn diagram_pick(base_name: &str) -> PickKind {
    PickKind::SaveDiagram {
        default_name: diagram_file_name(base_name),
    }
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
            if !super::design_is_open(&ui, &state)
                || !crate::gui::editor::drain_pending_edits(&ui)
            {
                return;
            }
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
                                    MessageKind::Error,
                                );
                                return;
                            }
                        };
                        pick_export_target(
                            ui,
                            diagram_pick(&base_name),
                            |path| ensure_extension(path, "png"),
                            move |ui, target| {
                                let dest_path = target.path().to_path_buf();
                                let ui_weak = ui.as_weak();
                                let started = start_thread("export-diagram", move || {
                                    let result = write_diagram_png_to(&design, &solved, &target);
                                    let _ = ui_weak.upgrade_in_event_loop(move |ui| match result {
                                        Ok(()) => {
                                            record_last_export(&ui, &dest_path);
                                            show_toast(
                                                &ui,
                                                &format!(
                                                    "Wrote diagram to {}",
                                                    dest_path.display()
                                                ),
                                                MessageKind::Success,
                                            );
                                            // A tutorial step may wait for the image.
                                            raise(&ui, events::DIAGRAM_EXPORTED);
                                        }
                                        Err(message) => show_toast(&ui, &message, MessageKind::Error),
                                    });
                                });
                                if let Err(error) = started {
                                    report_refused_export(ui, &error);
                                }
                            },
                        );
                    });
                },
            );
        });
    });
}

/// "Export Edited .asc" and "Export as Gem Cut Studio (.gcs)...": write the edited schedule
/// (never the catalogue's unedited one) to a user-chosen path. Both formats are written from
/// the same `AscSchedule`. File only: no database write, the catalogue stays read-only.
/// See [`export_edited_schedule`] for the shared flow.
pub(in crate::gui::editor) fn setup_export_asc_callback(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    db: &Arc<Mutex<Database>>,
) {
    for format in [ScheduleFormat::Asc, ScheduleFormat::Gcs] {
        let state = Rc::clone(state);
        let render_ctx = Arc::clone(render_ctx);
        let db = Arc::clone(db);
        let ui_weak = ui.as_weak();
        let handler = move || {
            if let Some(ui) = ui_weak.upgrade() {
                export_edited_schedule(&ui, &state, &render_ctx, &db, format);
            }
        };
        match format {
            ScheduleFormat::Asc => ui.global::<EditorModel>().on_export_asc(handler),
            ScheduleFormat::Gcs => ui.global::<EditorModel>().on_export_gcs(handler),
        }
    }
}

/// Resolves the captured design once, then builds the schedule from that result and checks it.
fn export_edited_schedule(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    db: &Arc<Mutex<Database>>,
    format: ScheduleFormat,
) {
    if !super::design_is_open(ui, state) || !crate::gui::editor::drain_pending_edits(ui) {
        return;
    }
    let mut custom_materials = RenderContext::custom_catalog(render_ctx);
    let (design, generation, default_name, row, used_placeholder, embedded) = {
        let st = state.borrow();
        (
            Arc::new(st.design.clone()),
            st.current_generation(),
            file_name_for_format(&suggested_file_name(&st), format),
            design_row(&st),
            st.used_placeholder,
            st.file_extras.embedded_material_for(&st.design).cloned(),
        )
    };
    let started = source_stamp_then(ui, db, row, move |ui, stamp| {
        resolve_solve_at(ui, design, generation, move |ui, design, result| {
            let Some(result) = flatten_export_solve(ui, result) else {
                return;
            };
            let solved = match result {
                Ok(solved) => solved,
                Err(error) => {
                    show_toast(ui, &format!("Cannot export ({error})."), MessageKind::Error);
                    return;
                }
            };
            let mut design = Arc::unwrap_or_clone(design);
            if let Err(message) =
                normalize_export_material(&mut design, &mut custom_materials, embedded.as_ref())
            {
                show_toast(ui, &message, MessageKind::Error);
                return;
            }
            let mut schedule = schedule_from_export_solve(
                &design,
                &solved,
                &custom_materials,
                stamp.as_ref(),
                used_placeholder,
            );
            let omitted = export_notice(&design, format);
            let notes = export_notes_text(&design);
            let details = (design.gcs_frosting_spec(), design.ri_range_choice, notes);
            let StatusDecision::NeedsConfirm(message) = decide_write_status(&design, Ok(&solved))
            else {
                schedule.headers =
                    pleochroma_editor::files::headers_with_closure_marker(&schedule.headers, None);
                finish_export_after_notice(ui, schedule, default_name, format, omitted, details);
                return;
            };
            ask_write_confirm(
                ui,
                "This Design Is Not a Closed Solid",
                format!("{message}\n\nExport anyway? The file will record the geometric issue."),
                "Export Anyway",
                Some(confirm_keys::NOT_CLOSED_SOLID),
                move |ui| {
                    schedule.headers = pleochroma_editor::files::headers_with_closure_marker(
                        &schedule.headers,
                        Some(&message),
                    );
                    finish_export_after_notice(
                        ui,
                        schedule,
                        default_name,
                        format,
                        omitted,
                        details,
                    );
                },
            );
        });
    });
    if let Err(error) = started {
        report_refused_export(ui, &error);
    }
}

fn schedule_from_export_solve(
    design: &Design,
    solved: &[SolvedTier],
    custom: &[pleochroma::optics::materials::GemMaterial],
    stamp: Option<&pleochroma_vault::local::SourceStamp>,
    used_placeholder: bool,
) -> pleochroma_formats::asc::AscSchedule {
    let mut schedule = design.to_asc_schedule_for_export_with(solved, custom);
    stamp_source_entry_footnote(&mut schedule.footnotes, stamp);
    if used_placeholder && !crate::gui::editor::loading::is_reconstructed(design) {
        pleochroma_formats::asc::mark_reconstructed(
            &mut schedule,
            pleochroma_formats::asc::ANGLE_TABLE_NOTE,
        );
    }
    schedule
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
    loss_notice(concave, frosting)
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
    confirm_loss_then(ui, omitted, move |ui| {
        finish_export_schedule(
            ui,
            schedule,
            default_file_name,
            format,
            (frosting, ri_range, export_notes),
        );
    });
}

/// The sentences [`Design::export_notes`] gives for the exported file, then the recovery
/// sentence of a design that is not the designer's own file. Led by a space to follow the
/// sentence before them; empty when there is neither.
fn export_notes_text(design: &Design) -> String {
    let notes = design.export_notes();
    let mut text = if notes.is_empty() {
        String::new()
    } else {
        format!(" {}", notes.join(" "))
    };
    if let Some(notice) = crate::gui::editor::loading::recovery_notice(design) {
        text.push(' ');
        text.push_str(&notice.sentence());
    }
    text
}

/// What the cutter reads after an export of the edited design: the file, then what it does
/// not keep.
fn exported_text(path: &Path, precision: &str, export_notes: &str) -> String {
    format!(
        "Exported the edited design to {}.{precision}{export_notes}",
        path.display()
    )
}

/// [`export_edited_schedule`]'s tail once the status question is settled
/// (clean, or confirmed with `schedule.headers` already stamped): builds the file
/// text and writes it ([`write_schedule_file`], background thread) to the destination picked
/// with [`pick_file`] (background thread).
fn finish_export_schedule(
    ui: &MainWindow,
    schedule: pleochroma_formats::asc::AscSchedule,
    default_file_name: String,
    format: ScheduleFormat,
    (frosting, ri_range, export_notes): (
        Vec<(usize, pleochroma_formats::gcs::GcsTierFrosting)>,
        RiRangeChoice,
        String,
    ),
) {
    let kind = match format {
        ScheduleFormat::Asc => PickKind::SaveAsc {
            default_name: default_file_name,
        },
        ScheduleFormat::Gcs => PickKind::SaveGcs {
            default_name: default_file_name,
        },
    };
    pick_export_target(
        ui,
        kind,
        move |path| ensure_extension(path, format.extension()),
        move |ui, target| {
            let dest_path = target.path().to_path_buf();
            let ui_weak = ui.as_weak();
            let started = start_thread("export-schedule", move || {
                let result = write_schedule_file(&schedule, format, &frosting, ri_range, &target);
                let _ = ui_weak.upgrade_in_event_loop(move |ui| match result {
                    Ok(precision) => {
                        record_last_export(&ui, &dest_path);
                        show_toast(
                            &ui,
                            &exported_text(&dest_path, &precision, &export_notes),
                            MessageKind::Success,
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
                    Err(message) => show_toast(&ui, &message, MessageKind::Error),
                });
            });
            if let Err(error) = started {
                report_refused_export(ui, &error);
            }
        },
    );
}

#[cfg(test)]
mod tests;
