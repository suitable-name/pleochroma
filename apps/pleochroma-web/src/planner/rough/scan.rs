//! The 3D Scan card of the Rough card: picking an OBJ, STL or PLY file, reading it on the
//! planner lane of the Worker (`RoughJob::ImportMesh`), installing the rough, the import report
//! and the card fields, a refused file, and reading the same file again in another unit.
//!
//! The parsers, the size check and the report are `pleochroma_cut_core::rough_plan::mesh_io`;
//! the records of the scans and the refused file are `rough_planner::scan_reports`, which the
//! desktop uses too. A refused mesh is told in a block of its own (with the unit hint `mesh_io`
//! gives), beside the report of the scan that is still the rough.

use super::{
    super::{settle::settle_or_say, steps, with_state},
    MeshJob, begin_mesh_job, busy, end_mesh_job, mesh_progress_hook, resync,
};
use crate::{AppWindow, RoughFinding, RoughPlanModel, app::Ctx, io::picker, planner::mailbox};
use pleochroma_cut_core::rough_plan::{
    RoughBase,
    mesh_io::{ImportReport, MeshUnit, ScanImport, ScanLayers, count_cavities},
    shape::hull,
};
use pleochroma_editor::rough_planner::{
    cuts::fmt_num,
    scan_reports::{ScanRecord, switches_of},
    texts::group_thousands,
};
use pleochroma_web_core::solve::rough::{RoughAnswer, RoughJob};
use slint::{ComponentHandle, ModelRc, VecModel};
use std::{fmt::Write as _, sync::Arc};

/// The filter label of the mesh picker.
const MESH_FILTER_LABEL: &str = "Mesh (OBJ, STL, PLY)";
/// The file extensions the mesh picker offers.
const MESH_EXTENSIONS: [&str; 3] = ["obj", "stl", "ply"];
/// The busy line while a mesh file is read.
const READING_SCAN_TEXT: &str = "Reading the mesh file...";
/// Shown when Re-read is asked for with no scan file remembered.
const NO_SCAN_FILE_MESSAGE: &str =
    "There is no scan file to read again. Choose Replace Scan to pick one.";
/// The largest mesh file the planner reads, in bytes (64 MB).
pub(super) const MAX_MESH_FILE_BYTES: u64 = 64 * 1024 * 1024;

/// The mesh file of a scan: kept so Re-read and a unit change can read it again without the
/// picker.
#[derive(Clone)]
pub(super) struct ScanFile {
    name: String,
    /// `None` once the bytes of an older scan were let go: the card still names the file, but
    /// it cannot be read again.
    bytes: Option<Vec<u8>>,
}

/// How many imported scans keep their file's bytes (a file may be 64 MB).
const KEPT_SCAN_FILES: usize = 4;

/// `bytes` megabytes as the text the messages use ("64 MB", "120.5 MB").
fn megabytes(bytes: u64) -> String {
    fmt_num(bytes as f64 / (1024.0 * 1024.0), 1)
}

/// Fails when a file of `len` bytes is more than `max_bytes`.
pub(super) fn check_file_size(len: u64, max_bytes: u64) -> Option<String> {
    if len > max_bytes {
        Some(format!(
            "the file is {} MB, and the planner reads mesh files up to {} MB. \
             Reduce the number of triangles in a mesh tool first.",
            megabytes(len),
            megabytes(max_bytes)
        ))
    } else {
        None
    }
}

/// The 3D Scan tile and Choose File: picks an OBJ, STL or PLY file, then reads it in the unit
/// chosen in the card. A dismissed picker changes nothing.
pub(super) fn import_obj(ctx: &Ctx) {
    if busy() || !settle_or_say(ctx) {
        return;
    }
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let unit = MeshUnit::from_index(ui.global::<RoughPlanModel>().get_mesh_unit_index());
    let c = ctx.clone();
    picker::pick_bytes(ctx, MESH_FILTER_LABEL, &MESH_EXTENSIONS, move |picked| {
        let Some((name, bytes)) = picked else {
            return;
        };
        start_import(&c, name, bytes, unit);
    });
}

/// The File units box of the card (and Re-read): reads the remembered scan file again in the
/// unit at position `unit_index` of the unit list.
pub(super) fn rescan_units(ctx: &Ctx, unit_index: i32) {
    if busy() || !settle_or_say(ctx) {
        return;
    }
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let unit = MeshUnit::from_index(unit_index);
    let file = with_state(|state| {
        let base = state.history.model.base;
        let (file, _) = state.shape.scans.file(&base)?;
        Some((file.name.clone(), file.bytes.clone()?))
    });
    let Some((name, bytes)) = file else {
        ui.global::<RoughPlanModel>()
            .set_error_text(NO_SCAN_FILE_MESSAGE.into());
        return;
    };
    ui.global::<RoughPlanModel>()
        .set_mesh_unit_index(unit_position(unit));
    start_import(ctx, name, bytes, unit);
}

/// Reads the mesh file `bytes` (its numbers in `unit`) on the planner Worker and, when it is
/// ready, makes its mesh (or, failing that, its convex hull) the rough as one undo step.
fn start_import(ctx: &Ctx, name: String, bytes: Vec<u8>, unit: MeshUnit) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    if let Some(message) = check_file_size(
        u64::try_from(bytes.len()).unwrap_or(u64::MAX),
        MAX_MESH_FILE_BYTES,
    ) {
        scan_refused(&ui, name, bytes, unit, &message);
        return;
    }
    ui.global::<RoughPlanModel>().set_error_text("".into());
    let epoch = begin_mesh_job(&ui, MeshJob::ReadScan, READING_SCAN_TEXT);
    let hook = mesh_progress_hook(ctx, epoch);
    let kept_name = name;
    let kept_bytes = bytes.clone();
    mailbox::send(
        ctx,
        RoughJob::ImportMesh {
            bytes,
            unit,
            inclusion_of: None,
        },
        Some(hook),
        move |ctx, answer| {
            let Some(ui) = ctx.ui.upgrade() else {
                return;
            };
            if !end_mesh_job(&ui, epoch) {
                return;
            }
            let model = ui.global::<RoughPlanModel>();
            match answer {
                Ok(RoughAnswer::Imported(Ok(scan))) => {
                    install_scan(ctx, &ui, &model, kept_name, kept_bytes, unit, scan);
                }
                Ok(RoughAnswer::Imported(Err(message))) => {
                    scan_refused(&ui, kept_name, kept_bytes, unit, &message);
                }
                Ok(_) => model.set_error_text(
                    "Mesh import failed: the planner worker answered a different request.".into(),
                ),
                Err(error) => {
                    model.set_error_text(format!("Mesh import failed: {error}").into());
                }
            }
        },
    );
}

/// Installs an imported scan: its report and layers, the card's defaults for the view layers,
/// the unit box and the new base as one undo step; a note from the import goes on the status
/// line in the warning color.
fn install_scan(
    ctx: &Ctx,
    ui: &AppWindow,
    model: &RoughPlanModel<'_>,
    name: String,
    bytes: Vec<u8>,
    unit: MeshUnit,
    scan: ScanImport,
) {
    let ScanImport {
        base,
        note,
        report,
        layers,
    } = scan;
    model.set_mesh_unit_index(unit_position(unit));
    with_state(|state| {
        state.shape.scans.install(ScanRecord {
            file: Some(ScanFile {
                name,
                bytes: Some(bytes),
            }),
            unit,
            report,
            layers: Arc::new(layers),
        });
        for file in state.shape.scans.old_files(KEPT_SCAN_FILES) {
            file.bytes = None;
        }
        state.history.replace_base(base);
    });
    let level = i32::from(note.is_some());
    model.set_status_text(note.unwrap_or_default().into());
    model.set_status_level(level);
    resync(ctx, ui, true);
}

/// A refused file: a block of its own says so, with the reason (and `mesh_io`'s unit hint), the
/// file is kept for another unit to be tried, and neither the rough nor the reports change.
fn scan_refused(ui: &AppWindow, name: String, bytes: Vec<u8>, unit: MeshUnit, message: &str) {
    with_state(|state| {
        let file = ScanFile {
            name,
            bytes: Some(bytes),
        };
        let model = state.history.model.clone();
        state
            .shape
            .scans
            .refuse(file, unit, message.to_owned(), model);
    });
    ui.global::<RoughPlanModel>()
        .set_error_text(format!("Mesh import failed: {message}").into());
    sync(ui);
    steps::push_steps(ui);
}

/// Dismiss on the refused file's block: the message goes, the rough and its report stay.
pub(super) fn dismiss_refusal(ui: &AppWindow) {
    with_state(|state| state.shape.scans.dismiss());
    sync(ui);
}

/// The position of `unit` in the window's unit box.
fn unit_position(unit: MeshUnit) -> i32 {
    MeshUnit::ALL
        .iter()
        .position(|&candidate| candidate == unit)
        .map_or(0, |index| i32::try_from(index).unwrap_or(0))
}

/// "48,212 triangles · 1 cavity"; cavities are told only when there are some, and nothing is
/// said of a rough with no triangles to count.
fn stats_text(triangles: usize, cavities: usize) -> String {
    if triangles == 0 {
        return String::new();
    }
    let mut text = format!(
        "{} triangle{}",
        group_thousands(triangles),
        if triangles == 1 { "" } else { "s" }
    );
    if cavities > 0 {
        let _ = write!(
            text,
            " \u{b7} {cavities} cavit{}",
            if cavities == 1 { "y" } else { "ies" }
        );
    }
    text
}

/// "30.1 × 58.7 × 21.4 mm", the bounding box.
fn size_text(extents: [f64; 3]) -> String {
    format!(
        "{:.1} \u{d7} {:.1} \u{d7} {:.1} mm",
        extents[0], extents[1], extents[2]
    )
}

/// The weight check of the window as one more finding, when it says something.
fn weight_finding(model: &RoughPlanModel<'_>) -> Option<RoughFinding> {
    let text = model.get_weight_check_text();
    if text.is_empty() {
        return None;
    }
    let level = match model.get_weight_check_level() {
        1 => 0,
        2 => 2,
        3 => 3,
        _ => return None,
    };
    Some(RoughFinding {
        level,
        text,
        detail: model.get_model_text(),
        has_place: false,
    })
}

/// Tells the window whether a scan file is being read and whether the scan card is shown.
pub(super) fn push_state(ui: &AppWindow) {
    let (reading, shown) = with_state(|state| {
        let reading = state.shape.mesh_job == Some(MeshJob::ReadScan);
        let base = state.history.model.base;
        (reading, state.shape.scans.card_shown(&base, reading))
    });
    let model = ui.global::<RoughPlanModel>();
    model.set_scan_reading(reading);
    model.set_scan_card_shown(shown);
}

/// Pushes the scan card's fields into the window: the refused file, then the file, the figures,
/// the verdict and the findings (the weight check last) of the record of the rough.
pub(super) fn push(ui: &AppWindow) {
    push_state(ui);
    let model = ui.global::<RoughPlanModel>();
    let (refused_file, refused_text, shown, can_reread) = with_state(|state| {
        let base = state.history.model.base;
        let scans = &state.shape.scans;
        let (refused_file, refused_text) = scans
            .refusal()
            .map_or_default(|(file, reason)| (file.name.clone(), reason.to_owned()));
        let shown = scans.record_of(&base).map(|record| {
            let report = &record.report;
            (
                record
                    .file
                    .as_ref()
                    .map_or_default(|file| file.name.clone()),
                stats_text(report.triangles, report.cavities),
                size_text(base.bounding_box_extents()),
                report.verdict.index(),
                report.verdict_text.clone(),
                report.findings.clone(),
            )
        });
        let can_reread = scans
            .file(&base)
            .is_some_and(|(file, _)| file.bytes.is_some());
        (refused_file, refused_text, shown, can_reread)
    });
    model.set_scan_refusal_file(refused_file.into());
    model.set_scan_refusal_text(refused_text.into());
    model.set_scan_can_reread(can_reread);
    let Some((file, stats, size, verdict, verdict_text, findings)) = shown else {
        model.set_scan_file("".into());
        model.set_scan_stats("".into());
        model.set_scan_size_text("".into());
        model.set_scan_verdict(-1);
        model.set_scan_verdict_text("".into());
        model.set_scan_findings(ModelRc::new(VecModel::from(Vec::<RoughFinding>::new())));
        return;
    };
    let mut rows: Vec<RoughFinding> = findings
        .into_iter()
        .map(|finding| RoughFinding {
            level: finding.level,
            text: finding.text.into(),
            detail: finding.detail.into(),
            has_place: finding.place.is_some(),
        })
        .collect();
    rows.extend(weight_finding(&model));
    model.set_scan_file(file.into());
    model.set_scan_stats(stats.into());
    model.set_scan_size_text(size.into());
    model.set_scan_verdict(verdict);
    model.set_scan_verdict_text(verdict_text.into());
    model.set_scan_findings(ModelRc::new(VecModel::from(rows)));
}

/// The rough, or what is known of its scan, changed: the card follows.
///
/// A scan this page never read (a saved plan's) gets the report of a saved plan and has no
/// file to read again. The refused file's block stays until Dismiss, a successful import or a
/// change of the rough. The layer switches are set when another scan is shown, the unit box
/// when another file is.
pub(super) fn sync(ui: &AppWindow) {
    let base = with_state(|state| state.history.model.base);
    if let RoughBase::Hull { id, .. } = base
        && with_state(|state| state.shape.scans.record_of(&base).is_none())
    {
        let (report, layers) = saved_report(base, id);
        with_state(|state| {
            state.shape.scans.keep(ScanRecord {
                file: None,
                unit: MeshUnit::Millimetre,
                report,
                layers: Arc::new(layers),
            });
        });
    }
    let (followed, (problems, outline), unit) = with_state(|state| {
        let followed = state.shape.scans.follow(&state.history.model);
        (
            followed,
            switches_of(state.shape.scans.record_of(&base)),
            state.shape.scans.unit_shown(&base),
        )
    });
    let model = ui.global::<RoughPlanModel>();
    if followed.scan {
        model.set_show_problems(problems);
        model.set_show_outline(outline);
    }
    if followed.file
        && let Some(unit) = unit
    {
        model.set_mesh_unit_index(unit_position(unit));
    }
    push(ui);
}

/// The saved-plan report and the layers of hull `id` in `base`: the hull's mesh gives the
/// triangle and cavity counts.
fn saved_report(base: RoughBase, id: u64) -> (ImportReport, ScanLayers) {
    let mesh = hull::mesh(id);
    let planes = base.to_halfspaces(false).map_or(0, |planes| planes.len());
    let (triangles, cavities) = mesh.as_ref().map_or((0, 0), |mesh| {
        (
            mesh.triangles().len(),
            count_cavities(mesh.vertices(), mesh.triangles()),
        )
    });
    (
        ImportReport::saved(mesh.is_some(), planes, triangles, cavities),
        ScanLayers::outline_only(&base),
    )
}
