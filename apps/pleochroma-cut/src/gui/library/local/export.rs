//! Exports a library design to an `.asc` file or a Gem Cut Studio `.gcs` file. Import and organize live in their own sibling modules.

use crate::gui::messages::MessageKind;
use super::{
    super::{
        detail::{
            export_attachment,
            target::{CommittedDetail, local_revision},
        },
        diagram_list::NO_SELECTION,
        status::{self, StatusOwner},
    },
    export_turn::{ExportTurn, begin},
    export_write::{BuiltExport, ExportBinding, publish_export},
};
use crate::{
    FileItem, LibraryModel, MainWindow,
    bridge::library::source::LibrarySource,
    gui::{
        background::{Lost, guarded, run_in_background},
        editor::native_io::{confirm_loss_then, loss_notice},
        exports_folder::exports_folder,
        show_toast,
    },
};
use pleochroma_cut_core::design::asc_frosting_sentence;
use pleochroma_editor::files::unused_file_name;
use pleochroma_vault::{
    db::sqlite::Database,
    local,
    local::{DesignFileKind, STAND_IN_REFRACTIVE_INDEX},
    model::entry::FullDiagramRecord,
};
use slint::{ComponentHandle, Model, SharedString};
use std::sync::{Arc, Mutex};

pub(in crate::gui::library) mod stored;

/// What a lost worker is told to have stopped.
pub(super) const NOT_EXPORTED: &str = "The design could not be exported";
/// What the cutter is told when the selection moved on while an export waited.
const SELECTION_SENTENCE: &str = "The library selection changed. Export the design again.";

/// The library's row of the design is not the one on screen any more.
#[derive(Debug)]
struct ShownDesignChanged;

impl std::fmt::Display for ShownDesignChanged {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("This design changed in the library. Select it again, then export it.")
    }
}

impl std::error::Error for ShownDesignChanged {}

/// What every step of an export hands on. It holds the turn, so it lives on the window thread
/// only.
pub(super) struct LibraryExport {
    pub(super) target: CommittedDetail,
    pub(super) binding: ExportBinding,
    pub(super) turn: ExportTurn,
}

/// Whether `target` is still the design on screen; says so when it is not.
pub(super) fn still_selected(ui: &MainWindow, target: &CommittedDetail) -> bool {
    let current = target.is_current(ui);
    if !current {
        show_toast(ui, SELECTION_SENTENCE, MessageKind::Warning);
    }
    current
}

/// Runs a conversion of a stored design file; a panic becomes a message about the file.
pub(super) fn converted<T>(convert: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    guarded("converting a library design", convert).unwrap_or_else(|text| {
        Err(format!(
            "This design's file could not be converted (internal error: {text})."
        ))
    })
}

/// How many of `full`'s schedule rows are concave tiers (rows carrying a tool).
fn concave_row_count(full: &pleochroma_vault::model::entry::FullDiagramRecord) -> usize {
    full.angle_settings
        .iter()
        .filter(|row| row.tool.is_some())
        .count()
}

/// What exporting `full` as a tier list loses, as one dialog paragraph; `None` for a planar
/// design. The wording comes from the editor's `ManufacturabilityWarning`, so the two match.
fn concave_export_notice(
    full: &pleochroma_vault::model::entry::FullDiagramRecord,
) -> Option<String> {
    let count = concave_row_count(full);
    (count > 0).then(|| {
        pleochroma_cut_core::ManufacturabilityWarning::ConcaveTiersOmittedFromExport { count }
            .to_string()
    })
}

/// Splits `full`'s schedule for a reconstructed `.asc`. The flat rows form the tier list.
/// Each concave row becomes footnote lines, written by cut-core's own footnote writer. Without
/// the split, a concave row would be a flat tier with a placeholder mast, which is a facet the
/// stone does not have.
fn split_concave_rows(
    full: &pleochroma_vault::model::entry::FullDiagramRecord,
) -> (
    Vec<pleochroma_vault::model::angle::AngleSetting>,
    Vec<String>,
) {
    use pleochroma_cut_core::design::{concave_facet_footnote, concave_tool_footnote};
    let mut flat = Vec::with_capacity(full.angle_settings.len());
    let mut footnotes = Vec::new();
    for row in &full.angle_settings {
        if row.tool.is_none() {
            flat.push(row.clone());
            continue;
        }
        footnotes.push(concave_facet_footnote(
            &row.facet, &row.angle, &row.index, &row.notes,
        ));
        if let Some(line) = &row.tool_line {
            footnotes.push(concave_tool_footnote(line));
        }
    }
    (flat, footnotes)
}

/// Wires "Export .asc".
///
/// A design with a file of the format saves that file unchanged, by the way of the file cards,
/// from a local or a remote library. The stored bytes are the file as imported, so a
/// Windows-1252 file stays Windows-1252. Readers decode both the raw bytes and older UTF-8
/// copies with `pleochroma_formats::asc::decode_asc_bytes`. Only a local design without one
/// gets a new file: the `.asc` is rebuilt from the angle table, and the result is marked
/// `RECONSTRUCTED`.
///
/// Also wires "Export Gem Cut Studio File" (see
/// [`setup_export_gcs_callback`]).
pub fn setup_export_asc_callback(
    ui: &MainWindow,
    db: &Arc<Mutex<Database>>,
    source: &Arc<Mutex<LibrarySource>>,
) {
    let db_export = Arc::clone(db);
    let source_export = Arc::clone(source);
    let ui_weak = ui.as_weak();
    ui.global::<LibraryModel>().on_export_asc(move || {
        let Some(ui) = ui_weak.upgrade() else {
            return;
        };
        let Some((target, turn)) = start_export(&ui, DesignFileKind::Asc) else {
            return;
        };
        if let Some(file) = stored_file(&ui, DesignFileKind::Asc) {
            export_stored_asc(&ui, &db_export, &source_export, target, file, turn);
            return;
        }

        // The record (attachment bytes included) is read on a worker; the dialogs
        // continue from the event loop once it lands.
        let db_for_start = Arc::clone(&db_export);
        read_full_record_then(
            &ui,
            &db_export,
            target,
            turn,
            |_| (),
            move |ui, export, full, ()| {
                start_asc_export(ui, &db_for_start, export, full);
            },
        );
    });

    setup_export_gcs_callback(ui, db, source);
}

/// The design on screen and the window's one export of `kind`; `None` after saying why there is
/// none.
fn start_export(ui: &MainWindow, kind: DesignFileKind) -> Option<(CommittedDetail, ExportTurn)> {
    let Some(target) = CommittedDetail::capture(ui) else {
        show_toast(ui, NO_SELECTION, MessageKind::Error);
        return None;
    };
    let model = ui.global::<LibraryModel>();
    let reason = if kind == DesignFileKind::Gcs {
        model.get_gcs_export_reason()
    } else {
        model.get_asc_export_reason()
    };
    if !reason.is_empty() {
        show_toast(ui, &reason, MessageKind::Warning);
        return None;
    }
    begin(ui).map(|turn| (target, turn))
}

/// The committed file of `kind` that an export saves unchanged.
fn stored_file(ui: &MainWindow, kind: DesignFileKind) -> Option<FileItem> {
    let files = ui.global::<LibraryModel>().get_current_files();
    let names: Vec<SharedString> = files.iter().map(|file| file.name).collect();
    let at = stored::stored(names.iter().map(SharedString::as_str), kind)?;
    files.row_data(at)
}

/// Saves the stored `.asc`, after asking about the frosting it does not hold.
fn export_stored_asc(
    ui: &MainWindow,
    db: &Arc<Mutex<Database>>,
    source: &Arc<Mutex<LibrarySource>>,
    target: CommittedDetail,
    file: FileItem,
    turn: ExportTurn,
) {
    let frosted = ui.global::<LibraryModel>().get_detail_frosted_tiers();
    // `.asc` holds no frosting: the library keeps it beside the stored file.
    let notice = loss_notice(
        None,
        asc_frosting_sentence(usize::try_from(frosted).unwrap_or_default()),
    );
    let (db, source) = (Arc::clone(db), Arc::clone(source));
    confirm_loss_then(ui, notice, move |ui| {
        if still_selected(ui, &target) {
            export_attachment(ui, &db, &source, target.request.entry_id, &file.id, turn);
        }
    });
}

/// What the read brought, or `None` after saying why the export ends here.
fn read_answer<T>(
    ui: &MainWindow,
    target: &CommittedDetail,
    answer: Result<anyhow::Result<Option<T>>, Lost>,
) -> Option<T> {
    let message = match answer {
        Ok(Ok(Some(read))) => return still_selected(ui, target).then_some(read),
        Ok(Ok(None)) => "This design is no longer in the library.".to_owned(),
        Ok(Err(error)) if error.is::<ShownDesignChanged>() => error.to_string(),
        Ok(Err(error)) => unreadable_sentence(&error),
        Err(lost) => lost.sentence(NOT_EXPORTED),
    };
    show_toast(ui, &message, MessageKind::Error);
    None
}

/// The sentence of a read that failed with `error`. A context of the read may say the
/// beginning of the sentence itself, so the first other message of the chain is the cause.
fn unreadable_sentence(error: &anyhow::Error) -> String {
    const UNREADABLE: &str = "The design could not be read from the library";
    let cause = error
        .chain()
        .map(ToString::to_string)
        .find(|message| message != UNREADABLE)
        .unwrap_or_default();
    format!("{UNREADABLE}: {cause}")
}

/// The record of the committed design `target` and what binds its export; `None` when the
/// library holds no such design. Runs on the read worker.
///
/// # Errors
///
/// [`ShownDesignChanged`] when the library's row is not the one on screen, else the error of
/// the read.
fn read_for_export(
    db: &Database,
    target: &CommittedDetail,
) -> anyhow::Result<Option<(FullDiagramRecord, ExportBinding)>> {
    // The record and its binding are of one moment, so the export can prove later that the
    // library and the exact row are still the ones it came from.
    let Some((full, binding)) = ExportBinding::read(db, target.request.entry_id)? else {
        return Ok(None);
    };
    let row = binding.row();
    if target.revision.as_str() != local_revision(row.updated_at) || target.url.as_str() != row.url
    {
        return Err(ShownDesignChanged.into());
    }
    Ok(Some((full, binding)))
}

/// Reads `target`'s full record, with every attachment's bytes, on a worker over a
/// read-only connection, together with the vault and row binding the export is published
/// against. `prepare` also runs there, on the record (a conversion that would otherwise stall
/// the window). Then `then` runs on the UI thread with the record and what `prepare` made, or a
/// message says why not.
fn read_full_record_then<P: Send + 'static>(
    ui: &MainWindow,
    db: &Arc<Mutex<Database>>,
    target: CommittedDetail,
    turn: ExportTurn,
    prepare: impl FnOnce(&FullDiagramRecord) -> P + Send + 'static,
    then: impl FnOnce(&MainWindow, LibraryExport, FullDiagramRecord, P) + 'static,
) {
    let db = Arc::clone(db);
    let wanted = target.clone();
    let work = move || {
        let read = crate::gui::library::read_access::with_read_db(&db, |db| {
            read_for_export(db, &wanted)
        });
        read.map(|found| {
            found.map(|(full, binding)| {
                let prepared = prepare(&full);
                (full, binding, prepared)
            })
        })
    };
    run_in_background(
        "library-export-read",
        ui,
        work,
        move |ui: &MainWindow, answer| {
            let Some((full, binding, prepared)) = read_answer(ui, &target, answer) else {
                return;
            };
            let export = LibraryExport {
                target,
                binding,
                turn,
            };
            then(ui, export, full, prepared);
        },
    );
}

/// The body of "Export .asc" once the record is in hand: picks the default file name,
/// asks about concave tiers if the reconstruction would lose them, then opens the
/// Save As dialog.
fn start_asc_export(
    ui: &MainWindow,
    db_export: &Arc<Mutex<Database>>,
    export: LibraryExport,
    full: FullDiagramRecord,
) {
    // Every branch writes to a user-chosen destination. One Save As dialog serves them all,
    // and it opens before any work starts, so cancelling writes nothing.
    // The picker runs off the UI thread. The export itself runs in its continuation.
    // A `.gem`/`.gcs`-only design exports its converted cutting instructions under
    // `<stem>.asc` (see `finish_export_asc`).
    let default_file_name = asc_default_name(&full);
    let db_for_publish = Arc::clone(db_export);
    // Only the reconstruction loses concave tiers: a `.gem` or `.gcs` cannot hold one.
    let concave =
        local::design_attachment_position(full.attached_files.iter().map(|f| f.name.as_str()))
            .is_none()
            .then(|| concave_export_notice(&full))
            .flatten();
    // The frosting is lost on every path: no `.asc` holds it.
    let notice = loss_notice(concave, asc_frosting_sentence(full.frosting.len()));
    confirm_loss_then(ui, notice, move |ui| {
        if !still_selected(ui, &export.target) {
            return;
        }
        crate::gui::pickers::pick(
            ui,
            crate::gui::pickers::PickerRequest {
                kind: crate::gui::pickers::PickerKind::SaveNewFile,
                title: None,
                filters: vec![crate::gui::pickers::PickerFilter {
                    label: ".asc Design".to_string(),
                    extensions: vec!["asc".to_string()],
                }],
                default_file_name: Some(default_file_name),
                start_at: Some(exports_folder()),
            },
            move |ui, dest_path| {
                if still_selected(ui, &export.target) {
                    finish_export_asc(ui, export, &db_for_publish, full, dest_path);
                }
            },
        );
    });
}

/// "Export Gem Cut Studio File" for the selected design. It is
/// registered by [`setup_export_asc_callback`]. A design with a file of the format saves that
/// file unchanged, by the way of the file cards, from a local or a remote library. Only a local
/// design without one gets a new file, from [`gcs_export_for_record`]; a design that cannot be
/// built is reported before any picker opens.
fn setup_export_gcs_callback(
    ui: &MainWindow,
    db: &Arc<Mutex<Database>>,
    source: &Arc<Mutex<LibrarySource>>,
) {
    let db_export = Arc::clone(db);
    let source_export = Arc::clone(source);
    let ui_weak = ui.as_weak();
    ui.global::<LibraryModel>().on_export_gcs(move || {
        let Some(ui) = ui_weak.upgrade() else {
            return;
        };
        let Some((target, turn)) = start_export(&ui, DesignFileKind::Gcs) else {
            return;
        };
        if let Some(file) = stored_file(&ui, DesignFileKind::Gcs) {
            let entry_id = target.request.entry_id;
            export_attachment(&ui, &db_export, &source_export, entry_id, &file.id, turn);
            return;
        }
        let db_for_start = Arc::clone(&db_export);
        read_full_record_then(
            &ui,
            &db_export,
            target,
            turn,
            |full| converted(|| gcs_export_for_record(full)),
            move |ui, export, full, gcs| {
                start_gcs_export(ui, &db_for_start, export, &full, gcs);
            },
        );
    });
}

/// The body of "Export as Gem Cut Studio (.gcs)..." once the record is in hand: builds
/// the file, asks about concave tiers if the rebuild would lose them, then opens the
/// Save As dialog.
fn start_gcs_export(
    ui: &MainWindow,
    db_export: &Arc<Mutex<Database>>,
    export: LibraryExport,
    full: &FullDiagramRecord,
    gcs: Result<GcsExport, String>,
) {
    let gcs = match gcs {
        Ok(gcs) => gcs,
        Err(message) => {
            show_toast(ui, &message, MessageKind::Error);
            return;
        }
    };
    // A rebuilt `.gcs` has no place for concave tiers. It keeps the frosting, so only they can
    // be lost.
    let notice = loss_notice(concave_export_notice(full), None);
    let db_for_publish = Arc::clone(db_export);
    confirm_loss_then(ui, notice, move |ui| {
        if !still_selected(ui, &export.target) {
            return;
        }
        crate::gui::pickers::pick(
            ui,
            crate::gui::pickers::PickerRequest {
                kind: crate::gui::pickers::PickerKind::SaveNewFile,
                title: None,
                filters: vec![crate::gui::pickers::PickerFilter {
                    label: "Gem Cut Studio Design (.gcs)".to_string(),
                    extensions: vec!["gcs".to_string()],
                }],
                default_file_name: Some(export_file_name(&gcs.file_name)),
                start_at: Some(exports_folder()),
            },
            move |ui, dest_path| {
                if still_selected(ui, &export.target) {
                    finish_export_gcs(ui, export, &db_for_publish, gcs, dest_path);
                }
            },
        );
    });
}

/// What the library's `.gcs` export writes for one design.
#[derive(Debug)]
struct GcsExport {
    /// The file name the save dialog proposes.
    file_name: String,
    /// The file's bytes.
    bytes: Vec<u8>,
}

/// The `.gcs` file for a design without one of its own: written from the design-file attachment
/// ([`design_attachment_as_asc`]), with the frosting the library stored for it.
///
/// # Errors
///
/// A toast-ready message when the design has no design-file attachment (the
/// angle-table reconstruction has no mast distances, and a `.gcs` needs the
/// solid), when that attachment does not read or parse, or when the writer
/// refuses the schedule.
fn gcs_export_for_record(
    full: &FullDiagramRecord,
) -> Result<GcsExport, String> {
    let file = design_attachment_as_asc(full).unwrap_or_else(|| {
        Err(
            "This design has no attached .asc or .gem file, so its mast distances are unknown \
             and no .gcs can be built from it. Load it in the editor, solve it, and use Export \
             as Gem Cut Studio (.gcs) there."
                .to_string(),
        )
    })?;
    let schedule = pleochroma_formats::asc::parse_asc(&file.asc_text).map_err(|e| {
        format!(
            "The attached '{}' could not be read: {e}",
            file.asc_file_name
        )
    })?;
    // `.asc` cannot state frosting, so the stored rows supply it. An empty list writes the
    // same file as `to_gcs_string`.
    let frosting = pleochroma_vault::model::frosting::StoredTierFrosting::to_gcs(&full.frosting);
    let gcs = pleochroma_formats::gcs::to_gcs_string_with_frosting(&schedule, &frosting)
        .map_err(|e| format!("This design cannot be written as .gcs: {e}"))?;
    Ok(GcsExport {
        file_name: std::path::Path::new(&file.asc_file_name)
            .with_extension("gcs")
            .to_string_lossy()
            .into_owned(),
        bytes: gcs.into_bytes(),
    })
}

/// `full`'s design-file attachment, chosen by
/// `pleochroma_vault::local::design_attachment_position` (the first `.asc`, else `.gem`, else
/// `.gcs`), read as `.asc` text.
///
/// `None` when the record has no design-file attachment; `Some(Err)` (a ready
/// message naming the attachment) when a `.gem`/`.gcs` does not read.
fn design_attachment_as_asc(
    full: &pleochroma_vault::model::entry::FullDiagramRecord,
) -> Option<Result<local::DesignFileText, String>> {
    let (position, kind) =
        local::design_attachment_position(full.attached_files.iter().map(|f| f.name.as_str()))?;
    let attached = &full.attached_files[position];
    Some(
        local::design_file_to_asc_text(&attached.name, kind, &attached.content)
            .map_err(|e| format!("'{}': {e}", attached.name)),
    )
}

/// [`setup_export_gcs_callback`]'s picker continuation: publishes `export` at `dest_path`
/// (`None` is a cancelled picker, reported like the `.asc` export's). The destination is
/// approved here; the write runs on a worker (see [`publish_export`]).
fn finish_export_gcs(
    ui: &MainWindow,
    export: LibraryExport,
    db: &Arc<Mutex<Database>>,
    gcs: GcsExport,
    dest_path: Option<std::path::PathBuf>,
) {
    let Some(dest_path) = dest_path else {
        let msg = "Export cancelled.".to_string();
        status::set(ui, StatusOwner::Transfer, &msg);
        show_toast(ui, &msg, MessageKind::Info);
        return;
    };
    publish_export(ui, &dest_path, db, export, move || {
        Ok(gcs_built_export(gcs))
    });
}

/// The bytes of a `.gcs` export and the sentence that reports it.
fn gcs_built_export(export: GcsExport) -> BuiltExport {
    BuiltExport {
        bytes: export.bytes,
        success: Box::new(|dest| format!("Exported the design as a Gem Cut Studio file to {dest}.")),
    }
}

/// The picker continuation of [`setup_export_asc_callback`], split out to keep that function
/// under clippy's length lint. `dest_path` is `None` when the picker was cancelled.
fn finish_export_asc(
    ui: &MainWindow,
    export: LibraryExport,
    db: &Arc<Mutex<Database>>,
    full: FullDiagramRecord,
    dest_path: Option<std::path::PathBuf>,
) {
    let Some(dest_path) = dest_path else {
        let msg = "Export cancelled.".to_string();
        status::set(ui, StatusOwner::Transfer, &msg);
        show_toast(ui, &msg, MessageKind::Info);
        return;
    };
    // The conversion and the write run on a worker, after the destination is approved.
    publish_export(ui, &dest_path, db, export, move || {
        converted(|| build_asc_export(&full))
    });
}

/// The `.asc` an export of `full` writes, with the sentence that reports it: the stored
/// `.gem`/`.gcs` converted to cutting instructions, else the schedule rebuilt from the angle
/// table.
///
/// # Errors
///
/// A toast-ready message when the design file does not read, the record holds no schedule or
/// the writer refuses it.
fn build_asc_export(
    full: &pleochroma_vault::model::entry::FullDiagramRecord,
) -> Result<BuiltExport, String> {
    // No `.asc` of its own, but a `.gem`/`.gcs`: its converted cutting
    // instructions carry the real masts the angle-table reconstruction lacks.
    if let Some(converted) = design_attachment_as_asc(full) {
        let file =
            converted.map_err(|e| format!("This design's file could not be read: {e}"))?;
        return Ok(BuiltExport {
            bytes: file.asc_text.as_bytes().to_vec(),
            success: Box::new(|dest| {
                format!(
                    "Exported the cutting instructions converted from this design's .gem or .gcs \
                     file to {dest}."
                )
            }),
        });
    }

    let (flat_rows, concave_footnotes) = split_concave_rows(full);
    let input = local::ReconstructInput {
        title: &full.title,
        refractive_index: full.refractive_index.as_deref(),
        fallback_refractive_index: STAND_IN_REFRACTIVE_INDEX,
        index_gear: full.index_gear.as_deref(),
        symmetry_order: full.symmetry_order.as_deref(),
        mirror: full.mirror_symmetry,
        angle_settings: &flat_rows,
    };
    let (schedule, refractive_index_missing) = match local::reconstruct_asc_schedule_checked(&input)
    {
        Ok(Some(mut found)) => {
            found.schedule.footnotes.extend(concave_footnotes);
            (found.schedule, found.refractive_index_missing)
        }
        Ok(None) => {
            return Err("This design has no cutting instructions to export.".to_owned());
        }
        Err(e) => {
            return Err(format!(
                "This design's cutting instructions could not be read: {e}"
            ));
        }
    };

    let text = pleochroma_formats::asc::to_asc_string(&schedule)
        .map_err(|e| format!("The cutting instructions could not be written as .asc: {e}"))?;
    let index_note = if refractive_index_missing {
        format!(
            " This design has no refractive index; the file carries {STAND_IN_REFRACTIVE_INDEX}."
        )
    } else {
        String::new()
    };
    Ok(BuiltExport {
        bytes: text.as_bytes().to_vec(),
        success: Box::new(move |dest| {
            format!(
                "Exported cutting instructions rebuilt from the angle table to {dest}. Their mast \
                 distances are placeholders: see the RECONSTRUCTED note in the file.{index_note}"
            )
        }),
    })
}

/// The file name a library export proposes for `name`, under the editor's file name rule.
///
/// The basename is made safe before the extension goes back on. A name the start folder holds
/// already is numbered by the dialog, on its own thread. This is `pub` rather than
/// `pub(crate)`, as `clippy::redundant_pub_crate` prefers inside a private module.
pub fn export_file_name(name: &str) -> String {
    let (stem, extension) = name.rsplit_once('.').unwrap_or((name, ""));
    unused_file_name(stem, extension, |_| false)
}

/// The name "Export .asc" proposes for a design without an `.asc` of its own: that of its
/// converted `.gem`/`.gcs`, else its title.
fn asc_default_name(full: &pleochroma_vault::model::entry::FullDiagramRecord) -> String {
    let name =
        local::design_attachment_position(full.attached_files.iter().map(|f| f.name.as_str()))
            .map_or_else(
                || format!("{}.asc", full.title),
                |(position, _)| local::converted_asc_file_name(&full.attached_files[position].name),
            );
    export_file_name(&name)
}

#[cfg(test)]
mod tests;
