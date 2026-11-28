//! The File menu's saves and downloads. Each builds its bytes with the shared-crate
//! string API, then hands them to [`download_bytes`]:
//!
//! - Save `.asc`: `Design::to_asc_schedule_from_solved_with` and
//!   `pleochroma_formats::asc::to_asc_string` (CRLF, the `GemCAD` convention). File: the
//!   design's `.asc` name.
//! - Export `.gcs` (experimental): the same schedule through
//!   `pleochroma_formats::gcs::to_gcs_string_with_frosting`; concave tiers ride along as
//!   footnotes. File: the design's name with `.gcs`.
//! - Save design: `pleochroma_cut_core::native::design_to_string_with_draft`, the checked
//!   writer, writing the opened file's `[meta]` table (stamped) and attachments back. File:
//!   `<name>.psdd`.
//! - Save to library: the same file as Save design, stored in the design library
//!   (`crate::library`) instead of downloaded. File: `<name>.psdd`.
//! - Cutting sheet (HTML): `pleochroma_editor::cut_sheet::cutting_sheet_document_with_default`,
//!   which takes the design's stored default axis from its custom material. File:
//!   `<name>_cutting_sheet.html`.
//! - Cutting sheet (PDF): `pleochroma_editor::cut_sheet::cutting_sheet_pdf_with_default`
//!   with the same arguments. File: `<name>_cutting_sheet.pdf`.
//! - Diagram: `pleochroma_editor::cut_sheet::diagram_export_png`. File: `<name>_diagram.png`.
//!
//! File names come from `pleochroma_editor::files`. A design that solves but does not
//! close gets the "NOT A CLOSED SOLID" header and a warning. A design that does not solve
//! is saved only as a draft design file. `.asc`, `.gcs`, the cutting sheets and the
//! diagram refuse it, and the PDF sheet also refuses a design that solves but does not
//! close (it has no drawings).
//!
//! # Tutorial events
//!
//! Each action reports to an open lesson once its download has been handed to the browser, never
//! on the click and never when it was refused: `DESIGN_SAVED` (Save design, a draft included),
//! `ASC_EXPORTED`, `GCS_EXPORTED`, `SHEET_EXPORTED` (either cutting sheet) and `DIAGRAM_EXPORTED`.
//! Save to Library downloads nothing and raises none of them.

use super::download::{MIME_ASC, MIME_DESIGN, MIME_HTML, MIME_PDF, MIME_PNG, download_bytes};
use crate::{
    app::{
        Ctx,
        persist::schedule_save,
        push::{MessageKind, push_design, show_message},
        solve::with_solved,
        stamp::stamped_metadata,
    },
    editor::guide::raise,
};
use pleochroma::geometry::meet_solver::SolvedTier;
use pleochroma_cut_core::{
    Design,
    native::{DesignExtras, design_to_string_with_draft},
};
use pleochroma_editor::{
    cut_sheet::{
        SheetDetails, cutting_sheet_document_with_default, cutting_sheet_pdf_with_default,
        diagram_export_png,
    },
    files::{
        cutting_sheet_file_name, cutting_sheet_pdf_file_name, degenerate_marker_header,
        diagram_file_name,
    },
    guide::viewing_events::{
        ASC_EXPORTED, DESIGN_SAVED, DIAGRAM_EXPORTED, GCS_EXPORTED, SHEET_EXPORTED,
    },
    view_model::solid_status::status_text_and_is_problem_from_solved,
};
use pleochroma_formats::native::design::DesignMetadata;
use pleochroma_web_core::{
    custom_material::stored_default_orientation, open_route::design_file_name_for_asc,
};

/// Downloads, reporting success or failure through [`show_message`].
fn deliver(ctx: &Ctx, file_name: &str, mime: &str, bytes: &[u8]) -> bool {
    match download_bytes(file_name, mime, bytes) {
        Ok(()) => true,
        Err(message) => {
            show_message(ctx, MessageKind::Error, &message);
            false
        }
    }
}

/// `design`'s "does not close" message for a solve that succeeded, `None` when it
/// closes (or has no tiers).
fn closure_problem(design: &Design, solved: &[SolvedTier]) -> Option<String> {
    let (text, problem) = status_text_and_is_problem_from_solved(design, solved);
    problem.then_some(text)
}

/// Marks the design saved under `asc_name` after a save, and tells an open lesson.
///
/// The `DESIGN_SAVED` event goes out before the action that waited behind the unsaved-changes
/// dialog's Save goes on, so a lesson sees the save before whatever replaces the design.
fn mark_saved(ctx: &Ctx, asc_name: String) {
    {
        let mut app = ctx.state.borrow_mut();
        if let Some(design) = app.design.as_mut() {
            design.session.mark_saved();
            design.asc_filename = Some(asc_name);
        }
    }
    if let Some(ui) = ctx.ui.upgrade() {
        push_design(&ui, &ctx.state.borrow());
    }
    schedule_save(ctx);
    // A tutorial step may wait for the design to be saved (a draft counts: the file is there).
    raise(ctx, DESIGN_SAVED);
    // An action waiting behind the unsaved-changes dialog's Save can go on now.
    crate::editor::unsaved::design_saved(ctx);
}

/// File > Save `.asc`: the edited schedule as `.asc` text.
pub fn save_asc(ctx: &Ctx) {
    with_solved(ctx, |ctx, solved| {
        let solved = match solved {
            Ok(solved) => solved,
            Err(missing) => {
                show_message(
                    ctx,
                    MessageKind::Error,
                    &format!("Cannot export: {missing}."),
                );
                return;
            }
        };
        let built = {
            let app = ctx.state.borrow();
            let Some(state) = &app.design else {
                return;
            };
            let design = &state.session.design;
            let mut schedule =
                design.to_asc_schedule_from_solved_with(&solved, &app.custom_materials);
            let problem = closure_problem(design, &solved);
            if let Some(message) = &problem
                && let Some(header) = degenerate_marker_header(&schedule.headers, message)
            {
                schedule.headers.insert(0, header);
            }
            pleochroma_formats::asc::to_asc_string(&schedule)
                .map(|text| (text, state.save_asc_name(), problem))
                .map_err(|e| format!("Cannot write this schedule as .asc: {e}"))
        };
        match built {
            Ok((text, name, problem)) => {
                if deliver(ctx, &name, MIME_ASC, text.as_bytes()) {
                    match problem {
                        Some(message) => show_message(
                            ctx,
                            MessageKind::Warning,
                            &format!("Downloaded {name}, marked NOT A CLOSED SOLID: {message}"),
                        ),
                        None => {
                            show_message(ctx, MessageKind::Success, &format!("Downloaded {name}."));
                        }
                    }
                    // A tutorial step may wait for the file to be written.
                    raise(ctx, ASC_EXPORTED);
                }
            }
            Err(message) => show_message(ctx, MessageKind::Error, &message),
        }
    });
}

/// `asc_name` with its extension replaced by `.gcs` (`round.asc` becomes `round.gcs`), or
/// `.gcs` appended when it has none.
fn gcs_file_name(asc_name: &str) -> String {
    std::path::Path::new(asc_name)
        .with_extension("gcs")
        .to_string_lossy()
        .into_owned()
}

/// File > Export `.gcs` (Experimental): the edited schedule as a Gem Cut Studio `.gcs` file.
///
/// Built from the same `AscSchedule` as the `.asc` save, through
/// `pleochroma_formats::gcs::to_gcs_string_with_frosting`. `.gcs` has no concave record, so the
/// concave tiers are added as footnotes (`Design::append_concave_footnotes`) and the success
/// message says so. The writer refuses a design that does not close (it needs a bounded stone),
/// and its message is shown. Exporting does not mark the design saved.
pub fn save_gcs(ctx: &Ctx) {
    with_solved(ctx, |ctx, solved| {
        let solved = match solved {
            Ok(solved) => solved,
            Err(missing) => {
                show_message(
                    ctx,
                    MessageKind::Error,
                    &format!("Cannot export: {missing}."),
                );
                return;
            }
        };
        let built = {
            let app = ctx.state.borrow();
            let Some(state) = &app.design else {
                return;
            };
            let design = &state.session.design;
            let mut schedule =
                design.to_asc_schedule_from_solved_with(&solved, &app.custom_materials);
            design.append_concave_footnotes(&mut schedule);
            pleochroma_formats::gcs::to_gcs_string_with_frosting(
                &schedule,
                &design.gcs_frosting_spec(),
            )
            .map(|text| {
                (
                    text,
                    gcs_file_name(&state.save_asc_name()),
                    design.concave_tiers.len(),
                )
            })
            .map_err(|e| format!("Cannot write this schedule as .gcs: {e}"))
        };
        match built {
            Ok((text, name, concave)) => {
                if !deliver(ctx, &name, MIME_ASC, text.as_bytes()) {
                    return;
                }
                if concave == 0 {
                    show_message(ctx, MessageKind::Success, &format!("Downloaded {name}."));
                } else {
                    show_message(
                        ctx,
                        MessageKind::Warning,
                        &format!(
                            "Downloaded {name}. It has no concave tools: the {concave} concave \
                             tier(s) are written as footnotes only."
                        ),
                    );
                }
                // A tutorial step may wait for the file to be written.
                raise(ctx, GCS_EXPORTED);
            }
            Err(message) => show_message(ctx, MessageKind::Error, &message),
        }
    });
}

/// The open design as a self-contained `.psdd` file, ready to download or to store in the
/// library.
pub struct BuiltDesign {
    /// The file text.
    pub text: String,
    /// The design's `.asc` name (`round.asc`); the file is `design_file_name_for_asc` of it.
    pub asc_name: String,
    /// Why the solid does not close or the design does not solve, if it does not.
    pub problem: Option<String>,
    /// The design did not solve and was written as a draft.
    pub draft: bool,
    /// The stamped `[meta]` table that was written (a fresh id on a first save).
    pub metadata: DesignMetadata,
}

/// Builds the open design's `.psdd` file from its solve; `None` without a design, the writer's
/// error text when it refuses (an attachment over the size cap or with a bad name).
pub fn build_design_file(
    ctx: &Ctx,
    solved: &Result<Vec<SolvedTier>, String>,
) -> Option<Result<BuiltDesign, String>> {
    let app = ctx.state.borrow();
    let state = app.design.as_ref()?;
    let design = &state.session.design;
    let problem = match solved {
        Ok(solved) => closure_problem(design, solved),
        Err(missing) => Some(missing.clone()),
    };
    let draft = solved.is_err() && !design.tiers.is_empty();
    let history = state.session.history.description_log().to_vec();
    // The descriptive table and the attachments the file was opened with go
    // back as they were; only the stamp (modified time, a missing id) changes.
    let metadata = stamped_metadata(state);
    Some(
        design_to_string_with_draft(
            design,
            state.printed_proportions.as_ref(),
            &DesignExtras {
                custom_material: state.custom_snapshot(),
                history_entries: &history,
                metadata: Some(&metadata),
                attachments: &state.attachments,
            },
            draft,
        )
        .map(|text| BuiltDesign {
            text,
            asc_name: state.save_asc_name(),
            problem,
            draft,
            metadata,
        })
        .map_err(|e| e.to_string()),
    )
}

/// File > Save design: one self-contained `.psdd` file (no `.asc`), the format
/// "Open" reads on its own. A design that does not solve is saved as a draft.
pub fn save_design(ctx: &Ctx) {
    with_solved(ctx, |ctx, solved| {
        let BuiltDesign {
            text,
            asc_name,
            problem,
            draft,
            metadata,
        } = match build_design_file(ctx, &solved) {
            None => return,
            Some(Ok(built)) => built,
            Some(Err(e)) => {
                // Includes an attachment that is over the size cap or has a bad name.
                show_message(ctx, MessageKind::Error, &format!("Cannot save: {e}"));
                return;
            }
        };
        let file_name = design_file_name_for_asc(&asc_name);
        if !deliver(ctx, &file_name, MIME_DESIGN, text.as_bytes()) {
            return;
        }
        {
            // The stamped table is now the design's: the next save keeps its id.
            let mut app = ctx.state.borrow_mut();
            if let Some(state) = app.design.as_mut() {
                state.metadata = metadata;
            }
        }
        match problem {
            Some(message) if draft => show_message(
                ctx,
                MessageKind::Warning,
                &format!("Downloaded {file_name}, saved as a draft: {message}"),
            ),
            Some(message) => show_message(
                ctx,
                MessageKind::Warning,
                &format!("Downloaded {file_name}. The solid does not close: {message}"),
            ),
            None => show_message(
                ctx,
                MessageKind::Success,
                &format!("Downloaded {file_name}."),
            ),
        }
        mark_saved(ctx, asc_name);
    });
}

/// File > Save to Library: the same `.psdd` File > Save design builds, kept in the browser's
/// design library instead of downloaded (see `crate::library`).
///
/// The design is not marked saved -- the library copy is not the file on disk -- but its
/// stamped `[meta]` table (the id a first save assigns) becomes the design's, so the next save
/// of either kind keeps the id and the library entry is updated instead of duplicated.
pub fn save_to_library(ctx: &Ctx) {
    with_solved(ctx, |ctx, solved| {
        let built = match build_design_file(ctx, &solved) {
            None => return,
            Some(Ok(built)) => built,
            Some(Err(e)) => {
                show_message(
                    ctx,
                    MessageKind::Error,
                    &format!("Cannot add this design to the library: {e}"),
                );
                return;
            }
        };
        crate::library::add_open_design(ctx, built, solved.ok());
    });
}

/// File > Download Cutting Sheet (HTML): the printable HTML sheet with its embedded
/// diagram.
pub fn download_cutting_sheet(ctx: &Ctx) {
    with_solved(ctx, |ctx, solved| {
        let solved = match solved {
            Ok(solved) => solved,
            Err(missing) => {
                show_message(
                    ctx,
                    MessageKind::Error,
                    &format!("Cannot build a cutting sheet: {missing}."),
                );
                return;
            }
        };
        let built = {
            let app = ctx.state.borrow();
            let Some(state) = &app.design else {
                return;
            };
            let design = &state.session.design;
            // The design's custom material brings its stored default axis (the snapshot the
            // design carries), so a default of tilt 0 prints the Orientation block too.
            cutting_sheet_document_with_default(
                design,
                &solved,
                &app.custom_materials,
                stored_default_orientation(state.custom_snapshot()),
                &SheetDetails::from_design(design),
            )
            .map(|html| (html, cutting_sheet_file_name(&state.save_asc_name())))
        };
        // The state is no longer borrowed, so the message can be shown.
        let (html, name) = match built {
            Ok(built) => built,
            Err(mismatch) => {
                show_message(
                    ctx,
                    MessageKind::Error,
                    &format!("Cannot build a cutting sheet: {mismatch}."),
                );
                return;
            }
        };
        if deliver(ctx, &name, MIME_HTML, html.as_bytes()) {
            show_message(ctx, MessageKind::Success, &format!("Downloaded {name}."));
            // A tutorial step may wait for the sheet to be written.
            raise(ctx, SHEET_EXPORTED);
        }
    });
}

/// File > Download Cutting Sheet (PDF): the standard template alone, on US Letter pages.
///
/// Built from what [`download_cutting_sheet`] uses (the solve, the page's custom materials, the
/// stored default axis of the design's custom material and the design's own header words). A
/// design that does not solve gets the same refusal as the HTML sheet; one that solves but does
/// not close to a solid has no drawings for the template, so the builder's reason is shown and
/// nothing is downloaded.
pub fn download_cutting_sheet_pdf(ctx: &Ctx) {
    with_solved(ctx, |ctx, solved| {
        let solved = match solved {
            Ok(solved) => solved,
            Err(missing) => {
                show_message(
                    ctx,
                    MessageKind::Error,
                    &format!("Cannot build a cutting sheet: {missing}."),
                );
                return;
            }
        };
        let built = {
            let app = ctx.state.borrow();
            let Some(state) = &app.design else {
                return;
            };
            let design = &state.session.design;
            cutting_sheet_pdf_with_default(
                design,
                &solved,
                &app.custom_materials,
                stored_default_orientation(state.custom_snapshot()),
                &SheetDetails::from_design(design),
            )
            .map(|pdf| (pdf, cutting_sheet_pdf_file_name(&state.save_asc_name())))
        };
        match built {
            Ok((pdf, name)) => {
                if deliver(ctx, &name, MIME_PDF, &pdf) {
                    show_message(ctx, MessageKind::Success, &format!("Downloaded {name}."));
                    // A tutorial step may wait for the sheet to be written.
                    raise(ctx, SHEET_EXPORTED);
                }
            }
            Err(message) => show_message(
                ctx,
                MessageKind::Error,
                &format!("Cannot build a cutting sheet: {message}"),
            ),
        }
    });
}

/// File > Download diagram PNG: the 2D diagram at print resolution.
pub fn download_diagram(ctx: &Ctx) {
    with_solved(ctx, |ctx, solved| {
        let solved = match solved {
            Ok(solved) => solved,
            Err(missing) => {
                show_message(
                    ctx,
                    MessageKind::Error,
                    &format!("Cannot draw this design: {missing}."),
                );
                return;
            }
        };
        let built = {
            let app = ctx.state.borrow();
            let Some(state) = &app.design else {
                return;
            };
            diagram_export_png(&state.session.design, &solved)
                .map(|png| (png, diagram_file_name(&state.save_asc_name())))
        };
        match built {
            Ok((png, name)) => {
                if deliver(ctx, &name, MIME_PNG, &png) {
                    show_message(ctx, MessageKind::Success, &format!("Downloaded {name}."));
                    // A tutorial step may wait for the picture to be written.
                    raise(ctx, DIAGRAM_EXPORTED);
                }
            }
            Err(message) => show_message(ctx, MessageKind::Error, &message),
        }
    });
}
