//! Fetches, saves and (on an update) invalidates the stale cache of exactly one
//! mirrored design.

use crate::{
    options::{MirrorContent, MirrorCounts, MirrorOptions},
    transport::{Failure, LibraryTransport},
    wire::frosting_from_wire,
};
use pleochroma_net::library::{AngleSettingWire, DesignRecord, LibraryRequest, LibraryResponse};
use pleochroma_vault::{
    db::sqlite::Database,
    local::{
        DesignFileKind, design_attachment_position, inclusion_effects_of_bytes,
        is_native_design_name, native_design_attachment_position, surface_finish_of_bytes,
    },
    model::{
        angle::AngleSetting, detail::FacetingDiagramDetail, entry::FacetingDiagramEntry,
        file::AttachedFile,
        mirror::{MirrorState, MirroredRow},
        surface_finish::StoredSurfaceFinish,
    },
};
use std::sync::{Arc, Mutex, PoisonError};
use tracing::warn;

/// How [`sync_one_design`] handled exactly one design -- distinguishes an ordinary
/// save from the guards below, since only the former counts toward
/// [`MirrorCounts::new_count`]/[`MirrorCounts::updated_count`].
pub(super) enum SyncedDesign {
    /// `entry`/`detail`/mirror state were saved (new or updated) in this local entry.
    Saved(i64),
    /// This design's `url` already names a local row this sync has never mirrored --
    /// see [`sync_one_design`]'s own doc comment. Nothing was written locally.
    SkippedLocalConflict,
    /// The user deleted this design while its files were being fetched: the tombstone found
    /// under the write lock wins, so nothing was written. Counted in
    /// [`MirrorCounts::skipped_deleted`].
    SkippedDeleted,
    /// The design's design file is over [`MirrorOptions::max_attachment_bytes`] and
    /// [`MirrorOptions::skip_designs_over_cap`] is set. Nothing was written and no mirror
    /// state recorded. Counted in [`MirrorCounts::designs_skipped_too_large`].
    SkippedTooLarge,
}

impl SyncedDesign {
    /// The local entry that was written; `None` when nothing was.
    pub(super) const fn written(&self) -> Option<i64> {
        match self {
            Self::Saved(id) => Some(*id),
            Self::SkippedLocalConflict | Self::SkippedDeleted | Self::SkippedTooLarge => None,
        }
    }
}

/// Why a design was not copied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum DesignFailure {
    /// The design itself: a reply of another kind, an incomplete record or a failed save.
    Design,
    /// A request failed: what that says about the next ones, and the transport's words.
    Transport(Failure, String),
}

/// The reply to `request`, or what its failure says about the requests after it.
fn ask<T: LibraryTransport>(
    transport: &T,
    request: &LibraryRequest,
) -> Result<LibraryResponse, DesignFailure> {
    transport
        .request(request)
        .map_err(|error| DesignFailure::Transport(T::failure(&error), error.to_string()))
}

/// Fetches and saves exactly one design: `FetchDesign`, then every non-oversized
/// attachment's bytes, then one atomic local save of the row, its frosting, finish and
/// inclusion choice and its mirror record. All network I/O happens before the first local
/// write, so a failure partway through never touches the database.
///
/// # The local-row guard: never overwrite a local row
///
/// A remote design's `url` can match a local row that no mirror sync ever wrote, such as a
/// worker's own `local://` import or a hand-imported `.asc` on the same synthetic URL. Before
/// saving, [`is_unmirrored_local_row`] checks for such a row. If one exists it is left untouched,
/// and the result is [`SyncedDesign::SkippedLocalConflict`]. The check runs only when `is_new`:
/// otherwise `super::pass::run_mirror_sync` already found the mirror state, and it skips
/// tombstoned designs before calling this function.
///
/// # The tombstone re-check
///
/// The mirror state was read before the network I/O, which can take a long time. A design the
/// user deletes meanwhile has its state tombstoned by the delete, so for an update (`!is_new`) the
/// state is read again under the write lock; a tombstone there ends the design with
/// [`SyncedDesign::SkippedDeleted`] instead of re-creating it.
///
/// `Err` says whether the design or the connection failed; the design is retried on the next
/// sync.
pub(super) fn sync_one_design<T: LibraryTransport>(
    db: &Arc<Mutex<Database>>,
    transport: &T,
    source_id: &str,
    options: MirrorOptions,
    summary: &pleochroma_net::library::DesignSummary,
    is_new: bool,
    counts: &mut MirrorCounts,
) -> Result<SyncedDesign, DesignFailure> {
    let fetch = LibraryRequest::FetchDesign {
        entry_id: summary.entry_id,
    };
    let design = match ask(transport, &fetch)? {
        // The record of another design is the reply to another request: the session is out of
        // step, and saving it would put that design's data under this one's row.
        LibraryResponse::Design(d) if d.entry_id == summary.entry_id => *d,
        // A record with rows left out is never written: saving it would replace the local
        // design with a part of the remote one.
        LibraryResponse::IncompleteDesign { record, left_out } => {
            warn!(
                "Mirror sync: {} is not copied, the remote record is incomplete: {}",
                record.url,
                left_out.join("; ")
            );
            return Err(DesignFailure::Design);
        }
        _ => return Err(DesignFailure::Design),
    };

    if options.skip_designs_over_cap && design_file_exceeds(&design, options.max_attachment_bytes) {
        return Ok(SyncedDesign::SkippedTooLarge);
    }

    let attached_files = fetch_attachments(transport, &design, options, counts)?;
    let entry = FacetingDiagramEntry {
        title: design.title.clone(),
        url: design.url.clone(),
        design_id: design.design_id.clone().unwrap_or_default(),
    };
    let detail = build_detail(&design, attached_files, options.content);
    // What the design file states beside the rows: the surface finish and the inclusion and
    // play-of-color choice. Neither has a notation in `.asc` or on the library wire.
    let surface_finish = attached_surface_finish(&detail);
    let inclusion_effects = detail
        .attached_files
        .iter()
        .find(|file| is_native_design_name(&file.name))
        .and_then(|file| inclusion_effects_of_bytes(&file.content));
    let state = MirrorState {
        url: design.url.clone(),
        source_id: source_id.to_string(),
        summary_version: summary.version,
        design_version: design.version,
        deleted_locally: false,
    };

    let db = db.lock().unwrap_or_else(PoisonError::into_inner);

    // Local-row guard: never overwrite a local row this sync has never mirrored -- see this
    // function's own doc comment.
    if is_new && is_unmirrored_local_row(&db, &design.url) {
        warn!(
            "Mirror sync: leaving local entry ({}) untouched -- it was never mirrored \
             from this or any remote (local-row guard)",
            design.url
        );
        return Ok(SyncedDesign::SkippedLocalConflict);
    }

    // Tombstone re-check: the user may have deleted this design while its files were fetched.
    if !is_new && is_tombstoned(&db, &design.url) {
        return Ok(SyncedDesign::SkippedDeleted);
    }

    // One transaction for entry, detail, frosting, finish, inclusion choice and mirror record:
    // a failure between them must not leave a row without its record, which the local-row guard
    // above would then skip forever, and a reader must not see the new revision stamp with the
    // old frosting. The remote is authoritative, so a design that lost its frosting or finish
    // there loses it here too. A design that existed loses its cached pictures, curves, extents
    // and hull in that transaction. A failure of any part fails the design, which the next sync
    // retries.
    let mirrored = MirroredRow {
        surface_finish: &surface_finish,
        inclusion_effects: inclusion_effects.as_deref(),
        state: &state,
    };
    let id = db
        .save_design_with_frosting(
        &entry,
        &detail,
        &frosting_from_wire(&design.frosting),
        source_id,
        Some(&mirrored),
    )
    .map_err(|error| {
        warn!(
            "Mirror sync: failed to store {} ({error}); leaving it for the next sync",
            design.url
        );
        DesignFailure::Design
    })?;
    drop(db);

    Ok(SyncedDesign::Saved(id))
}

/// The surface finish the first design file among `detail`'s attached files states; empty when
/// there is none, or it states none (a design file larger than the attachment limit was never
/// fetched, so it reads as none as well).
fn attached_surface_finish(detail: &FacetingDiagramDetail) -> StoredSurfaceFinish {
    detail
        .attached_files
        .iter()
        .find(|file| is_native_design_name(&file.name))
        .map_or_default(|file| surface_finish_of_bytes(&file.content))
}

/// Whether `file_name` names a design file: a native `.psdd`, or a `.asc`, `.gem` or `.gcs`.
/// [`MirrorContent::DesignFilesOnly`] keeps exactly these attachments.
fn is_design_file_name(file_name: &str) -> bool {
    is_native_design_name(file_name) || DesignFileKind::from_file_name(file_name).is_some()
}

/// Whether the design file an editor would open from `design` (the native `.psdd`, else the
/// first `.asc`, `.gem` or `.gcs`) advertises a size over `cap`. `false` for a design with no
/// design file.
fn design_file_exceeds(design: &DesignRecord, cap: u64) -> bool {
    let names = design.attachments.iter().map(|meta| meta.name.as_str());
    native_design_attachment_position(names.clone())
        .or_else(|| design_attachment_position(names).map(|(position, _)| position))
        .is_some_and(|position| design.attachments[position].size > cap)
}

/// Fetches each attachment whose size is within `options.max_attachment_bytes` (and, with
/// [`MirrorContent::DesignFilesOnly`], that is a design file), and tallies skips, fetches and
/// bytes into `counts`.
fn fetch_attachments<T: LibraryTransport>(
    transport: &T,
    design: &DesignRecord,
    options: MirrorOptions,
    counts: &mut MirrorCounts,
) -> Result<Vec<AttachedFile>, DesignFailure> {
    let mut attached_files = Vec::with_capacity(design.attachments.len());
    for meta in &design.attachments {
        if options.content == MirrorContent::DesignFilesOnly && !is_design_file_name(&meta.name) {
            counts.attachments_skipped_by_content += 1;
            continue;
        }
        if meta.size > options.max_attachment_bytes {
            counts.attachments_skipped_too_large += 1;
            continue;
        }
        let fetch = LibraryRequest::FetchAttachment {
            attachment_id: meta.id,
        };
        match ask(transport, &fetch)? {
            LibraryResponse::Attachment { name, content } => {
                counts.attachment_bytes_fetched += content.len() as u64;
                counts.attachments_fetched += 1;
                attached_files.push(AttachedFile {
                    name,
                    url: meta.url.clone(),
                    content,
                });
            }
            LibraryResponse::NotFound => {
                // Vanished server-side between FetchDesign and FetchAttachment -- save
                // the rest of the design without this one file rather than failing it
                // outright.
            }
            _ => return Err(DesignFailure::Design),
        }
    }
    Ok(attached_files)
}

/// Builds the [`FacetingDiagramDetail`] that `save_diagram_detail` fully replaces the row with.
/// With [`MirrorContent::DesignFilesOnly`] the diagram image is left out.
fn build_detail(
    design: &DesignRecord,
    attached_files: Vec<AttachedFile>,
    content: MirrorContent,
) -> FacetingDiagramDetail {
    let angle_settings_table: Vec<AngleSetting> =
        design.angle_settings.iter().map(to_angle_setting).collect();
    let keep_image = content == MirrorContent::Everything;
    FacetingDiagramDetail {
        page_url: design.page_url.clone(),
        diagram_image_name: design.diagram_image_name.clone().filter(|_| keep_image),
        diagram_image_data: design.diagram_image_data.clone().filter(|_| keep_image),
        angle_settings_table,
        attached_files,
        competition_diagram: design.competition_diagram.clone(),
        lw_ratio: design.lw_ratio.clone(),
        refractive_index: design.refractive_index.clone(),
        index_gear: design.index_gear.clone(),
        volume: design.volume.clone(),
        facets_count: design.facets_count.clone(),
        shape: design.shape.clone(),
        designer_info: design.designer_info.clone(),
        // These eight fields must be mapped: `save_diagram_detail` replaces the whole detail
        // row, so an unmapped field would be blanked on every sync.
        hw_ratio: design.hw_ratio.clone(),
        tw_ratio: design.tw_ratio.clone(),
        uw_ratio: design.uw_ratio.clone(),
        pw_ratio: design.pw_ratio.clone(),
        cw_ratio: design.cw_ratio.clone(),
        symmetry_order: design.symmetry_order.clone(),
        mirror_symmetry: design.mirror_symmetry,
        designer: design.designer.clone(),
        // Same reason as the fields above. Every `FacetingDiagramDetail` field is set here.
        source_citation: design.source_citation.clone(),
        pdf_file: design.pdf_file.clone(),
        gem_file: design.gem_file.clone(),
        shape_category: design.shape_category.clone(),
        // The record states both counts, as the worker read them from the design.
        concave_tiers: design.concave_tiers,
        concave_facets: design.concave_facets,
    }
}

/// Whether `url` names a local row that no mirror sync wrote (no `library_mirror_state` entry).
/// A brand-new URL and a previously mirrored row both return `false`.
fn is_unmirrored_local_row(db: &Database, url: &str) -> bool {
    let Ok(Some(_)) = db.diagram_entry_id_for_url(url) else {
        return false;
    };
    db.get_mirror_state(url).ok().flatten().is_none()
}

/// Whether `url`'s mirror state is a tombstone (the user deleted the design locally). An
/// unreadable or missing state is not one.
fn is_tombstoned(db: &Database, url: &str) -> bool {
    matches!(db.get_mirror_state(url), Ok(Some(state)) if state.deleted_locally)
}

fn to_angle_setting(a: &AngleSettingWire) -> AngleSetting {
    AngleSetting {
        order_index: a.order_index,
        facet: a.facet.clone(),
        angle: a.angle.clone(),
        index: a.index.clone(),
        notes: a.notes.clone(),
        tool: a.tool.clone(),
        tool_line: a.tool_line.clone(),
    }
}
