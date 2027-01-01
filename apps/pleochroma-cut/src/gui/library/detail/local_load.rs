//! Builds the detail pane and 3D viewport from a design in the LOCAL database.
//!
//! `LibraryModel.requested_entry_id` is set at the click, when the selection callback starts
//! the load; `selected_entry_id` (the card highlight, Load Selected and the planner's
//! open-in-editor) follows when the metadata commit lands.
//!
//! [`load_diagram_detail`] hands each load to the window's [`DetailLoader`], so clicking
//! through many rows never starts many threads and no load ever runs on the window thread.
//! Between each pair of stages a load asks its turn whether a newer one has overtaken it, and
//! an overtaken load posts nothing more; what it posted lands only while its request is still
//! the pane's. The stages:
//!
//! 1. everything from the library in one read snapshot: the pane's data (no attachment or
//!    image bytes) and the record with its design files, since the design file is an
//!    attachment;
//! 2. the pane, posted to the event loop;
//! 3. the plane resolution, which parses and solves the design file;
//! 4. the stone, posted to the event loop.
//!
//! Stage 3 cannot be cancelled once started (`resolve_catalogue_planes_with_frosting` takes
//! no cancel control), so its result is dropped if stale instead.

use super::{
    loader::{Answer, DetailLoader, load_failed},
    planes::{ResolvedStone, show_resolved_stone},
    shared::{
        catalogue_material_guess, format_optional_proportion, library_item, sides_from_rows,
        standard_codes,
    },
    target::DetailRequest,
};
use crate::{
    AngleItem, DiagramDetailData, FileItem, LibraryModel, MainWindow, SolidPreviewModel,
    bridge::render_thread::RenderContext,
    gui::{
        editor::CataloguePlanes, latest_worker::Turn, library::read_access::with_read_db,
        render::camera_lighting::resubmit_at_current_pose,
        solid_preview::preview_state::SolidPreviewState, thread_start::refusal_sentence,
        view_modes::EditViewMode,
    },
};
use anyhow::Context as _;
use pleochroma_vault::{
    db::sqlite::Database,
    model::{
        damaged::left_out_notice,
        entry::{FullDiagramMeta, FullDiagramRecord},
    },
};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use std::sync::{Arc, Mutex, PoisonError};
use tracing::error;

/// Everything one load reads from the database, in one snapshot over a read-only connection
/// on the load worker. For the pane no attachment or image bytes are read: `meta` carries
/// each attachment's name and size only.
struct DetailFetch {
    meta: FullDiagramMeta,
    revision: Option<i64>,
    /// Whether the design has a diagram image (the image itself is never read here).
    has_image: bool,
    shape_options: Vec<SharedString>,
    shape_index: i32,
    /// `Database::get_preview_material`: reads only the `preview_material` column,
    /// never the two cached preview PNGs.
    preview_material: Option<String>,
    /// Title of the design this one was derived from, when one is recorded.
    derived_from_title: Option<String>,
    /// The record with its design files, or why it could not be read. The pane still shows
    /// the rows that are good then.
    record: Result<FullDiagramRecord, String>,
}

/// The record of `entry_id` with the design files among its attachments, the only ones the
/// stone is built from.
fn read_record(db: &Database, entry_id: i64) -> anyhow::Result<Option<FullDiagramRecord>> {
    db.get_diagram_with_design_files(entry_id)
}

/// Reads all of `entry_id` that a load needs from `db`; `Ok(None)` when the row is gone. The
/// caller holds a read snapshot, so every part comes from one state of the library.
fn fetch_detail(db: &Database, entry_id: i64) -> anyhow::Result<Option<DetailFetch>> {
    fetch_detail_with(db, entry_id, || {})
}

/// [`fetch_detail`], calling `after_meta` right after the first read.
fn fetch_detail_with(
    db: &Database,
    entry_id: i64,
    after_meta: impl FnOnce(),
) -> anyhow::Result<Option<DetailFetch>> {
    // The metadata comes first: the revision read is an error for a missing row.
    let Some((meta, has_image)) = db.get_diagram_full_meta_lite(entry_id)? else {
        return Ok(None);
    };
    after_meta();
    let revision = db.entry_updated_at(entry_id)?;
    let (shape_options, shape_index) =
        crate::gui::library::local::build_shape_picker_options(db, meta.shape.as_deref());
    let preview_material = db.get_preview_material(entry_id).ok().flatten();
    // `None` and errors both mean no recorded source.
    let derived_from_title =
        db.get_derived_from_title(entry_id)
            .ok()
            .flatten()
            .map(|(_, title)| {
                // A link no stamp of this catalogue proved (an older file, or a link made before
                // proofs were kept) is shown as such.
                if db.derived_from_is_verified(entry_id).unwrap_or(false) {
                    title
                } else {
                    format!("{title} (link not verified)")
                }
            });
    let record = read_record(db, entry_id)
        .and_then(|record| record.context("the design has no record"))
        .map_err(|e| format!("the design could not be read: {e}"));
    Ok(Some(DetailFetch {
        meta,
        revision,
        has_image,
        shape_options,
        shape_index,
        preview_material,
        derived_from_title,
        record,
    }))
}

/// The answer of the library read as the load goes on: the data, or the sentence that ends it.
fn read_outcome(found: anyhow::Result<Option<DetailFetch>>) -> Result<DetailFetch, String> {
    match found {
        Ok(Some(fetched)) => Ok(fetched),
        Ok(None) => Err("Design details were not found.".to_owned()),
        Err(e) => {
            error!("Failed to fetch diagram full detail: {:?}", e);
            Err(format!("Could not load the design details: {e}"))
        }
    }
}

/// Sets the shape picker's options and current index and the derived-from note.
///
/// The shape picker is local-only and recomputed on every open, so it matches this design.
/// The derived-from note is a status message.
fn push_shape_picker_and_origin(
    ui: &MainWindow,
    shape_options: Vec<SharedString>,
    shape_index: i32,
    derived_from_title: Option<String>,
) {
    ui.global::<LibraryModel>()
        .set_shape_picker_options(ModelRc::new(VecModel::from(shape_options)));
    ui.global::<LibraryModel>()
        .set_shape_picker_current_index(shape_index);
    if let Some(title) = derived_from_title {
        crate::gui::library::status::set(
            ui,
            crate::gui::library::status::StatusOwner::Detail,
            format!("Derived from: {title}"),
        );
    }
}

/// The detail pane's header fields for `full`.
fn detail_data(full: &FullDiagramMeta, has_image: bool) -> DiagramDetailData {
    DiagramDetailData {
        id: i32::try_from(full.entry_id).unwrap_or(i32::MAX),
        title: full.title.clone().into(),
        url: full.url.clone().into(),
        designer: full.designer_info.clone().unwrap_or_default().into(),
        shape: full.shape.clone().unwrap_or_default().into(),
        gear: full.index_gear.clone().unwrap_or_default().into(),
        facets: full.facets_count.clone().unwrap_or_default().into(),
        lw_ratio: format_optional_proportion(full.lw_ratio.as_deref()).into(),
        material_guess: catalogue_material_guess(full.refractive_index.as_deref()).into(),
        ri: full.refractive_index.clone().unwrap_or_default().into(),
        volume: format_optional_proportion(full.volume.as_deref()).into(),
        competition: full.competition_diagram.clone().unwrap_or_default().into(),
        image_name: full.diagram_image_name.clone().unwrap_or_default().into(),
        has_image,
        // A locally imported design's `url` is a synthetic `local://` id, not a web page.
        // This gates "Open on Web" and "Copy Link" in `detail_header.slint`.
        is_local: full.url.starts_with("local://"),
        hw_ratio: format_optional_proportion(full.hw_ratio.as_deref()).into(),
        cw_ratio: format_optional_proportion(full.cw_ratio.as_deref()).into(),
        pw_ratio: format_optional_proportion(full.pw_ratio.as_deref()).into(),
    }
}

/// The angle table's rows for `full`, in the order of `full.angle_settings`, which is
/// sorted by `order_idx`. Sides come from each row's facet, angle and index.
fn angle_items(full: &FullDiagramMeta) -> Vec<AngleItem> {
    let sides = sides_from_rows(
        full.angle_settings
            .iter()
            .map(|a| (a.facet.as_str(), a.angle.as_str(), a.index.as_str())),
    );
    let labels: Vec<(&str, &str)> = full
        .angle_settings
        .iter()
        .map(|a| (a.facet.as_str(), a.index.as_str()))
        .collect();
    let codes = standard_codes(&labels, &sides);
    full.angle_settings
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

/// The attachment list's rows for `full`.
fn file_items(full: &FullDiagramMeta) -> Vec<FileItem> {
    full.attached_files
        .iter()
        // `f.size` is the byte count (SQL `length(content)`).
        .map(|f| {
            let bytes = u64::try_from(f.size).unwrap_or(0);
            super::shared::file_item(f.id, &f.name, &f.url, bytes)
        })
        .collect()
}

/// Everything one load needs, owned: the worker thread runs it.
pub(super) struct LocalLoad {
    pub(super) entry_id: i64,
    pub(super) db: Arc<Mutex<Database>>,
    pub(super) render_ctx: Arc<Mutex<RenderContext>>,
    pub(super) preview_state: Arc<SolidPreviewState>,
    pub(super) answer: Answer,
}

/// Loads one design from the LOCAL database into the detail pane, angle table, attachment
/// list and, once resolved, the 3D viewport. Returns at once. The stages run on the load
/// worker and are applied on the event loop, unless a later click supersedes them. A worker
/// thread that cannot start is told in the pane, and the next click tries again.
pub(super) fn load_diagram_detail(
    ui: &MainWindow,
    loader: &DetailLoader,
    db_mutex: &Arc<Mutex<Database>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    preview_state: &Arc<SolidPreviewState>,
    entry_id: i64,
) {
    let target = DetailRequest::begin(ui, entry_id);
    let load = LocalLoad {
        entry_id,
        db: Arc::clone(db_mutex),
        render_ctx: Arc::clone(render_ctx),
        preview_state: Arc::clone(preview_state),
        answer: Answer::new(ui, target),
    };
    // A load that this one replaced is dropped: its request is no longer the pane's.
    if let Err(refused) = loader.submit_local(load) {
        let sentence = refusal_sentence("The design could not be loaded", &refused.error);
        load_failed(ui, target, &sentence);
    }
}

/// The four stages of one load; each returns silently as soon as the load is overtaken.
pub(super) fn run(load: LocalLoad, turn: &Turn) {
    let LocalLoad {
        entry_id,
        db,
        render_ctx,
        preview_state,
        answer,
    } = load;
    if turn.superseded() {
        return;
    }

    // Stage 1: everything from the library, over a read-only connection and in one snapshot.
    // The shared writer lock is only the fallback for `:memory:`.
    let found = with_read_db(&db, |db| {
        db.in_read_snapshot(|db| fetch_detail(db, entry_id))
    })
    .flatten();
    // The rest needs no database, so let the library handle go before the long work begins. A
    // scan or a shutdown waiting for the library then never waits on this thread's copy.
    drop(db);
    if turn.superseded() {
        return;
    }
    let mut fetched = match read_outcome(found) {
        Ok(fetched) => fetched,
        Err(sentence) => {
            answer.fail(sentence);
            return;
        }
    };
    // What the plane resolution needs from the pane's data, kept before it moves to the
    // event loop.
    let record = std::mem::replace(&mut fetched.record, Err(String::new()));
    let refractive_index = fetched.meta.refractive_index.clone();
    let preview_material = fetched.preview_material.clone();

    // Stage 2: the pane.
    answer
        .clone()
        .post(move |ui, target| apply_metadata(ui, target, fetched));
    if turn.superseded() {
        return;
    }

    // Stage 3: parse and solve. A design file that fails to read or solve is not an error,
    // since [`crate::gui::editor::resolve_catalogue_planes`] falls back to the angle table.
    // Only a panic or an unreadable record is.
    let planes = resolve_planes(record);
    if turn.superseded() {
        return;
    }

    // Stage 4: the stone.
    // A design file that fails to read or solve falls back to the angle table, the same
    // resolution the preview and tilt batches use, so the viewport and the cached thumbnails
    // show the same geometry.
    let stone = planes.map(|(planes, frosted)| ResolvedStone {
        planes,
        frosted,
        refractive_index,
        preview_material,
    });
    answer.post(move |ui, target| {
        draw_stone(ui, &render_ctx, &preview_state, target, stone);
    });
}

/// The planes of `record` with the indices of the frosted ones, or why there are none. A
/// panic of the resolver becomes its text.
fn resolve_planes(
    record: Result<FullDiagramRecord, String>,
) -> Result<(CataloguePlanes, Vec<u32>), String> {
    record.and_then(|record| {
        crate::gui::background::guarded("resolving the planes of a library design", || {
            crate::gui::editor::resolve_catalogue_planes_with_frosting(&record)
        })
    })
}

/// Fills the detail pane, angle table, attachment list and shape picker from `fetched`, on
/// the UI thread.
fn apply_metadata(ui: &MainWindow, target: DetailRequest, fetched: DetailFetch) {
    let DetailFetch {
        meta,
        revision,
        has_image,
        shape_options,
        shape_index,
        preview_material: _,
        derived_from_title,
        record: _,
    } = fetched;
    ui.global::<LibraryModel>()
        .set_current_detail(detail_data(&meta, has_image));
    ui.global::<LibraryModel>()
        .set_current_angles(ModelRc::new(VecModel::from(angle_items(&meta))));
    ui.global::<LibraryModel>()
        .set_current_files(ModelRc::new(VecModel::from(file_items(&meta))));
    ui.global::<LibraryModel>()
        .set_detail_frosted_tiers(i32::try_from(meta.frosting.len()).unwrap_or(i32::MAX));
    let notice = left_out_notice(&meta.damaged);
    target.install(ui, &super::target::local_revision(revision));
    if let Ok(id) = i32::try_from(target.entry_id) {
        super::target::announce_install(ui, id);
    }

    // Shape picker and derived-from note.
    push_shape_picker_and_origin(ui, shape_options, shape_index, derived_from_title);
    // Last, so that it is the line the pane shows.
    if let Some(notice) = notice {
        crate::gui::library::status::set(
            ui,
            crate::gui::library::status::StatusOwner::Detail,
            notice,
        );
    }
}

/// Draws `stone` on the UI thread.
fn draw_stone(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    preview_state: &SolidPreviewState,
    target: DetailRequest,
    stone: Result<ResolvedStone, String>,
) {
    let drawn = stone.is_ok();
    show_resolved_stone(ui, render_ctx, target, stone);
    if drawn {
        request_solid_redraw(ui, render_ctx, preview_state);
    }
}

/// Draws the picture's solid layer again at the same view, since the planes behind it have
/// changed. Does nothing, and locks nothing, when the view mode shows no solid layer.
pub(super) fn request_solid_redraw(
    ui: &MainWindow,
    render_ctx: &Mutex<RenderContext>,
    preview_state: &SolidPreviewState,
) {
    let mode = ui.global::<SolidPreviewModel>().get_view_mode();
    if !EditViewMode::from_raw(mode).draws_solid_layer() {
        return;
    }
    let ctx = render_ctx.lock().unwrap_or_else(PoisonError::into_inner);
    resubmit_at_current_pose(ui, &ctx, preview_state);
}

#[cfg(test)]
mod tests;
