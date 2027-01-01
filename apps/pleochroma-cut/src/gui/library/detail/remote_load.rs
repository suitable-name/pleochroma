//! Builds the detail pane and 3D viewport from a design fetched off a REMOTE
//! worker's library.
//!
//! [`load_diagram_detail_remote`] hands each load to the window's [`DetailLoader`], whose
//! remote worker runs [`run`]. One connection serves the whole load, and a newer selection ends
//! the request that is running. The stages:
//!
//! 1. the record (`FetchDesign`);
//! 2. the pane, posted to the event loop: header, angle table and file list;
//! 3. the design file, fetched and checked against the record's revision, for the picture;
//!    every other attached file is fetched only on export;
//! 4. the plane resolution, which parses and solves the design file;
//! 5. the stone, posted to the event loop.

use super::{
    loader::{Answer, DetailLoader, load_failed},
    local_load::request_solid_redraw,
    planes::{ResolvedStone, show_resolved_stone},
    shared::{
        catalogue_material_guess, file_item, format_optional_proportion, library_item,
        sides_from_rows, standard_codes,
    },
    target::DetailRequest,
};
use crate::{
    AngleItem, DiagramDetailData, FileItem, LibraryModel, MainWindow,
    bridge::{
        library::{
            client::{LibraryClientError, LibrarySession},
            source::LibrarySource,
        },
        render_thread::RenderContext,
    },
    gui::{
        editor::resolve_catalogue_planes_with_frosting, latest_worker::Turn,
        library::remote::client_refusal,
        solid_preview::preview_state::SolidPreviewState, thread_start::refusal_sentence,
    },
    settings::WorkerSettings,
};
use pleochroma_library_mirror::MirrorHandle;
use pleochroma_net::library::{DesignRecord, LibraryRequest, LibraryResponse};
use pleochroma_vault::{
    local::{design_attachment_position, native_design_attachment_position},
    model::{
        angle::AngleSetting, damaged::left_out_notice, entry::FullDiagramRecord,
        file::AttachedFile, frosting::StoredTierFrosting,
    },
};
use slint::{ComponentHandle, ModelRc, VecModel};
use std::sync::{Arc, Mutex, PoisonError};
use tracing::error;

/// Everything one remote load needs, owned: the remote worker thread runs it.
pub(super) struct RemoteLoad {
    pub(super) answer: Answer,
    pub(super) worker: WorkerSettings,
    /// The window's library source, read again when a part of the load lands.
    pub(super) source: Arc<Mutex<LibrarySource>>,
    pub(super) render_ctx: Arc<Mutex<RenderContext>>,
    pub(super) preview_state: Arc<SolidPreviewState>,
}

/// One request of a load over its connection.
type Ask<'a> = &'a dyn Fn(&LibraryRequest) -> Result<LibraryResponse, LibraryClientError>;

/// What a load hands to the window.
enum Landing {
    /// The record, for the pane.
    Table(Box<DesignRecord>),
    /// A record with damaged rows left out: shown, never drawn or opened.
    Incomplete {
        record: Box<DesignRecord>,
        left_out: Vec<String>,
    },
    /// The stone of the record.
    Stone(Box<ResolvedStone>),
    /// The load ends with this sentence.
    Failed(String),
}

/// The design file of a remote record, fetched and checked against the record's revision.
#[derive(Debug)]
enum DesignFile {
    /// The record lists none.
    None,
    /// The bytes belong to the record's revision.
    Checked(AttachedFile),
    /// The record is another one by now.
    Changed,
    /// It could not be fetched or checked; the sentence says why.
    Unavailable(String),
}

/// Where a landed stone is drawn.
struct Picture<'a> {
    render_ctx: &'a Arc<Mutex<RenderContext>>,
    preview_state: &'a Arc<SolidPreviewState>,
}

/// The remote counterpart of `super::local_load::load_diagram_detail`: returns at once, and the
/// stages run on the remote load worker. A worker thread that cannot start is told in the pane,
/// and the next click tries again.
///
/// [`FileItem::size_str`] uses the advertised attachment size. The library protocol never sends
/// attachment bytes in a `FetchDesign` reply.
///
/// # Staleness guard
///
/// A part of the load that arrives after the selection moved on, or after the library switched
/// to local or to another remote, is dropped. Otherwise a stale remote id could reach the
/// local-database callbacks, which act on the library source. See [`reply_is_current`].
pub(super) fn load_diagram_detail_remote(
    ui: &MainWindow,
    loader: &DetailLoader,
    worker: WorkerSettings,
    render_ctx: &Arc<Mutex<RenderContext>>,
    preview_state: &Arc<SolidPreviewState>,
    source: Arc<Mutex<LibrarySource>>,
    entry_id: i64,
) {
    let target = DetailRequest::begin(ui, entry_id);
    let load = RemoteLoad {
        answer: Answer::new(ui, target),
        worker,
        source,
        render_ctx: Arc::clone(render_ctx),
        preview_state: Arc::clone(preview_state),
    };
    // A load that this one replaced is dropped: its request is no longer the pane's.
    if let Err(refused) = loader.submit_remote(load) {
        let sentence = refusal_sentence("The design could not be loaded", &refused.error);
        load_failed(ui, target, &sentence);
    }
}

/// One load: one connection for all of it, which the flag of `turn` ends, then the stages.
pub(super) fn run(load: RemoteLoad, turn: &Turn) {
    let RemoteLoad {
        answer,
        worker,
        source,
        render_ctx,
        preview_state,
    } = load;
    let asked = LibrarySource::Remote(worker.clone());
    let session = LibrarySession::new(worker, MirrorHandle::from(turn.shared()));
    run_stages(
        answer.entry_id(),
        &|request: &LibraryRequest| session.request(request),
        &|| turn.superseded(),
        &mut |landing| {
            let asked = asked.clone();
            let source = Arc::clone(&source);
            let render_ctx = Arc::clone(&render_ctx);
            let preview_state = Arc::clone(&preview_state);
            answer.clone().post(move |ui, target| {
                let now = source
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .clone();
                let picture = Picture {
                    render_ctx: &render_ctx,
                    preview_state: &preview_state,
                };
                apply_landing(ui, target, &asked, &now, landing, &picture);
            });
        },
    );
}

/// The stages of one load. Each returns silently once `superseded` says so, and the error of a
/// request that the newer selection ended is no failure.
fn run_stages(
    entry_id: i64,
    ask: Ask<'_>,
    superseded: &dyn Fn() -> bool,
    land: &mut dyn FnMut(Landing),
) {
    if superseded() {
        return;
    }
    let first = ask(&LibraryRequest::FetchDesign { entry_id });
    if superseded() {
        return;
    }
    let record = match first {
        Ok(LibraryResponse::Design(record)) if record.entry_id == entry_id => record,
        other => {
            land(without_design(entry_id, other));
            return;
        }
    };
    land(Landing::Table(record.clone()));
    if superseded() {
        return;
    }
    let Some(design_file) = fetch_design_file(&record, ask, superseded) else {
        return;
    };
    let (file, why) = match design_file {
        DesignFile::None => (None, None),
        DesignFile::Checked(file) => (Some(file), None),
        DesignFile::Unavailable(why) => (None, Some(why)),
        DesignFile::Changed => {
            land(Landing::Failed(
                "The remote design changed while loading. Select it again to refresh.".to_owned(),
            ));
            return;
        }
    };
    if superseded() {
        return;
    }
    let (mut planes, frosted) =
        resolve_catalogue_planes_with_frosting(&full_record(&record, file));
    if let Some(why) = why {
        // The reason the file was not used leads the resolver's own notice.
        let own = planes.recovery_notice.take();
        let notices: Vec<String> = std::iter::once(why).chain(own).collect();
        planes.recovery_notice = Some(notices.join(" "));
    }
    if superseded() {
        return;
    }
    land(Landing::Stone(Box::new(ResolvedStone {
        planes,
        frosted,
        refractive_index: record.refractive_index.clone(),
        preview_material: record.preview_material.clone(),
    })));
}

/// How a first answer that is not the asked design ends the load.
fn without_design(
    entry_id: i64,
    answer: Result<LibraryResponse, LibraryClientError>,
) -> Landing {
    match answer {
        Ok(LibraryResponse::IncompleteDesign { record, left_out })
            if record.entry_id == entry_id =>
        {
            Landing::Incomplete { record, left_out }
        }
        Ok(LibraryResponse::NotFound) => {
            Landing::Failed("This design is no longer in the remote library.".to_owned())
        }
        Ok(_) => Landing::Failed("The remote library gave an unexpected answer.".to_owned()),
        Err(e) => {
            error!("Remote FetchDesign failed: {e}");
            Landing::Failed(client_refusal(&e))
        }
    }
}

/// Fetches the design file of `record` and checks that the record is still the same. `None`:
/// the load is superseded.
fn fetch_design_file(
    record: &DesignRecord,
    ask: Ask<'_>,
    superseded: &dyn Fn() -> bool,
) -> Option<DesignFile> {
    let names = || record.attachments.iter().map(|file| file.name.as_str());
    let position = native_design_attachment_position(names())
        .or_else(|| design_attachment_position(names()).map(|(index, _)| index));
    let Some(attachment) = position.and_then(|index| record.attachments.get(index)) else {
        return Some(DesignFile::None);
    };
    if record.version == [0; 32] {
        return Some(DesignFile::Unavailable(
            "The remote library states no revision for this design, so its design file cannot \
             be checked."
                .to_owned(),
        ));
    }
    let name = &attachment.name;
    let fetched = ask(&LibraryRequest::FetchAttachment {
        attachment_id: attachment.id,
    });
    if superseded() {
        return None;
    }
    let content = match fetched {
        Ok(LibraryResponse::Attachment { name: got, content }) if got == *name => content,
        Ok(LibraryResponse::Attachment { .. } | LibraryResponse::NotFound) => {
            return Some(DesignFile::Changed);
        }
        Ok(_) => {
            return Some(DesignFile::Unavailable(format!(
                "The design file '{name}' could not be fetched: the remote library gave an \
                 unexpected answer."
            )));
        }
        Err(e) => return Some(design_file_refusal(name, "fetched", &e)),
    };
    let checked = ask(&LibraryRequest::FetchDesign {
        entry_id: record.entry_id,
    });
    if superseded() {
        return None;
    }
    Some(match checked {
        Ok(LibraryResponse::Design(now))
            if now.entry_id == record.entry_id
                && now.url == record.url
                && now.version == record.version =>
        {
            DesignFile::Checked(AttachedFile {
                name: name.clone(),
                url: attachment.url.clone(),
                content,
            })
        }
        Ok(
            LibraryResponse::Design(_)
            | LibraryResponse::IncompleteDesign { .. }
            | LibraryResponse::NotFound,
        ) => DesignFile::Changed,
        Ok(_) => DesignFile::Unavailable(format!(
            "The design file '{name}' could not be checked: the remote library gave an \
             unexpected answer."
        )),
        Err(e) => design_file_refusal(name, "checked", &e),
    })
}

/// Names the unavailable file before retaining the remote request's own reason.
fn design_file_refusal(name: &str, action: &str, error: &LibraryClientError) -> DesignFile {
    let why = client_refusal(error);
    let end = if why.ends_with(['.', '!', '?']) { "" } else { "." };
    DesignFile::Unavailable(format!(
        "The design file '{name}' could not be {action}: {why}{end}"
    ))
}

/// Applies `landing` while its request is still the pane's and the library is still the one it
/// was asked of.
fn apply_landing(
    ui: &MainWindow,
    target: DetailRequest,
    asked: &LibrarySource,
    now: &LibrarySource,
    landing: Landing,
    picture: &Picture<'_>,
) {
    if !reply_is_current(target.is_current(ui), asked, now) {
        return;
    }
    match landing {
        Landing::Table(record) => {
            apply_record_table(ui, &record);
            target.install(ui, &super::target::remote_revision(&record.version));
            if let Ok(id) = i32::try_from(record.entry_id) {
                super::target::announce_install(ui, id);
            }
        }
        Landing::Incomplete { record, left_out } => {
            show_incomplete_record(ui, &record, &left_out, target);
        }
        Landing::Stone(stone) => {
            show_resolved_stone(ui, picture.render_ctx, target, Ok(*stone));
            // The planes arrive asynchronously, so this is where the redraw must happen, or the
            // previous design's raster stays up.
            request_solid_redraw(ui, picture.render_ctx, picture.preview_state);
        }
        Landing::Failed(sentence) => load_failed(ui, target, &sentence),
    }
}

/// Shows the metadata, angle table and file list of a record that leaves damaged rows out, and
/// says so. No 3D view is built and the design is not opened: both take the whole design.
fn show_incomplete_record(
    ui: &MainWindow,
    record: &DesignRecord,
    left_out: &[String],
    request: super::target::DetailRequest,
) {
    crate::gui::editor::planned_stone::selection_failed(ui, request.entry_id);
    apply_record_table(ui, record);
    let model = ui.global::<LibraryModel>();
    model.set_detail_geometry_failed(true);
    model.set_detail_geometry_status("The 3D preview is unavailable.".into());
    if let Some(notice) = left_out_notice(left_out) {
        detail_status(ui, &notice);
    }
    request.install(ui, &super::target::remote_revision(&record.version));
}

/// Writes the detail's own status line; a search or start-up message is left alone.
fn detail_status(ui: &MainWindow, text: &str) {
    crate::gui::library::status::set(ui, crate::gui::library::status::StatusOwner::Detail, text);
}

/// Whether a remote-detail reply may still be applied to the UI. It may not once a newer
/// request has superseded it, or once the active library source differs from
/// `request_source`, even if `seq` is still current. This is a pure function, so both stale
/// cases are unit-tested below without a network or event loop.
#[must_use]
fn reply_is_current(
    seq_is_current: bool,
    request_source: &LibrarySource,
    current_source: &LibrarySource,
) -> bool {
    seq_is_current && request_source == current_source
}

/// The detail header's data for `record`, as the remote route shows it.
fn diagram_detail_data(record: &DesignRecord) -> DiagramDetailData {
    let is_local = record.url.starts_with("local://");
    DiagramDetailData {
        id: i32::try_from(record.entry_id).unwrap_or(i32::MAX),
        title: record.title.clone().into(),
        url: record.url.clone().into(),
        designer: record.designer_info.clone().unwrap_or_default().into(),
        shape: record.shape.clone().unwrap_or_default().into(),
        gear: record.index_gear.clone().unwrap_or_default().into(),
        facets: record.facets_count.clone().unwrap_or_default().into(),
        lw_ratio: format_optional_proportion(record.lw_ratio.as_deref()).into(),
        material_guess: catalogue_material_guess(record.refractive_index.as_deref()).into(),
        ri: record.refractive_index.clone().unwrap_or_default().into(),
        volume: format_optional_proportion(record.volume.as_deref()).into(),
        competition: record
            .competition_diagram
            .clone()
            .unwrap_or_default()
            .into(),
        image_name: record.diagram_image_name.clone().unwrap_or_default().into(),
        has_image: record.diagram_image_data.is_some(),
        is_local,
        // Formatted as on the local path, via [`format_optional_proportion`]. The chips
        // are shown for remote designs but not editable: `detail_header.slint` gates
        // editing on `detail.is_local`.
        hw_ratio: format_optional_proportion(record.hw_ratio.as_deref()).into(),
        cw_ratio: format_optional_proportion(record.cw_ratio.as_deref()).into(),
        pw_ratio: format_optional_proportion(record.pw_ratio.as_deref()).into(),
    }
}

/// The wire record `record` as a stored one, with `files` as its attached files.
pub(in crate::gui::library) fn full_record(
    record: &DesignRecord,
    files: impl IntoIterator<Item = AttachedFile>,
) -> FullDiagramRecord {
    FullDiagramRecord {
        entry_id: record.entry_id,
        title: record.title.clone(),
        url: record.url.clone(),
        design_id: record.design_id.clone(),
        page_url: record.page_url.clone(),
        diagram_image_name: None,
        diagram_image_data: None,
        competition_diagram: record.competition_diagram.clone(),
        lw_ratio: record.lw_ratio.clone(),
        refractive_index: record.refractive_index.clone(),
        index_gear: record.index_gear.clone(),
        volume: record.volume.clone(),
        facets_count: record.facets_count.clone(),
        shape: record.shape.clone(),
        designer_info: record.designer_info.clone(),
        hw_ratio: record.hw_ratio.clone(),
        tw_ratio: record.tw_ratio.clone(),
        uw_ratio: record.uw_ratio.clone(),
        pw_ratio: record.pw_ratio.clone(),
        cw_ratio: record.cw_ratio.clone(),
        symmetry_order: record.symmetry_order.clone(),
        mirror_symmetry: record.mirror_symmetry,
        designer: record.designer.clone(),
        source_citation: record.source_citation.clone(),
        pdf_file: record.pdf_file.clone(),
        gem_file: record.gem_file.clone(),
        shape_category: record.shape_category.clone(),
        angle_settings: record
            .angle_settings
            .iter()
            .map(|row| AngleSetting {
                order_index: row.order_index,
                facet: row.facet.clone(),
                angle: row.angle.clone(),
                index: row.index.clone(),
                notes: row.notes.clone(),
                tool: row.tool.clone(),
                tool_line: row.tool_line.clone(),
            })
            .collect(),
        attached_files: files.into_iter().collect(),
        frosting: record
            .frosting
            .iter()
            .map(|row| StoredTierFrosting {
                tier: row.tier,
                facets: row.facets.clone(),
            })
            .collect(),
        hand_edits: pleochroma_vault::model::FieldSet::default(),
        file_fields: pleochroma_vault::model::FieldSet::default(),
    }
}

/// Writes the header, angle table and file list of `record`.
fn apply_record_table(ui: &MainWindow, record: &DesignRecord) {
    ui.global::<LibraryModel>()
        .set_current_detail(diagram_detail_data(record));
    // Provenance is local-catalogue only, so remote designs get no "Derived from" note.

    ui.global::<LibraryModel>()
        .set_current_angles(ModelRc::new(VecModel::from(record_angles(record))));

    let file_items: Vec<FileItem> = record
        .attachments
        .iter()
        .map(|f| file_item(f.id, &f.name, &f.url, f.size))
        .collect();
    ui.global::<LibraryModel>()
        .set_current_files(ModelRc::new(VecModel::from(file_items)));
    ui.global::<LibraryModel>()
        .set_detail_frosted_tiers(i32::try_from(record.frosting.len()).unwrap_or(i32::MAX));
}

fn record_angles(record: &DesignRecord) -> Vec<AngleItem> {
    // The local path derives the sides the same way (see `angle_items` in `local_load.rs`):
    // `sides_from_rows` is shared, so both paths agree on a design's sides.
    let sides = sides_from_rows(
        record
            .angle_settings
            .iter()
            .map(|a| (a.facet.as_str(), a.angle.as_str(), a.index.as_str())),
    );
    let labels: Vec<(&str, &str)> = record
        .angle_settings
        .iter()
        .map(|a| (a.facet.as_str(), a.index.as_str()))
        .collect();
    let codes = standard_codes(&labels, &sides);
    record
        .angle_settings
        .iter()
        .zip(sides)
        .zip(codes)
        .map(|((a, side), code)| {
            library_item(
                a.order_index,
                side,
                &code,
                (
                    a.facet.as_str(),
                    a.angle.as_str(),
                    a.index.as_str(),
                    a.notes.as_str(),
                    a.tool_line.as_deref(),
                ),
            )
        })
        .collect()
}

#[cfg(test)]
mod tests;
