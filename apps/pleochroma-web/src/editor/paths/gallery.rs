//! The gallery of Design Paths in the browser: opening and closing it, moving the selection
//! and the detail page, dismissing and restoring cards, the library entry the open design has,
//! and the pictures of the cards and the "Your design now" tile (the solid stand-ins, then the
//! traced pictures that replace them).
//!
//! The gallery view is `ui/editor/paths_gallery.slint`, drawn over the main view area while
//! `PathsModel.gallery-open` is set. Its grid is a virtualized `ListView`: Rust builds the rows
//! (`PathsModel.grid-rows`) for the column count the gallery reports through
//! `grid_shape_changed`.
//!
//! The pictures start as Solid stand-ins drawn with the Solid view's own planner
//! (`pleochroma_solid::preview::view::plan_job`) at [`SOLID_EDGE`] from the masts the run
//! returned (`StoredRun.base_masts` and `StoredRun.path_masts`): once at the face-up pose and
//! once at the card's `rocked_pose`, with the base design at the same rocked pose for the hover
//! swap. Traced pictures ([`super::traced`]) replace them one by one; each tile is tagged with
//! `PICTURE_TRACING_TAG` until all its pictures are traced, and with `PICTURE_FAILED_TAG` when
//! its design has no pictures (no masts). One set is kept per run.

use super::{
    detail, push,
    state::{Runtime, StoredRun, end_preview, with_rt},
};
use crate::{
    PathsGridRow, PathsModel, PathsPictures, PathsRowKind, app::Ctx, render::stills::PicKind,
};
use pleochroma::{
    color::{
        ColorSpace,
        metrics::{PROFILE_AZIMUTHS_DEG, small_tilt::small_tilt_camera},
    },
    geometry::meet_solver::SolvedTier,
    optics::{
        materials::GemMaterial,
        raytracer::{DEFAULT_POSE, camera::FACE_UP_PITCH},
    },
    render_setup::encode_png_with_icc,
};
use pleochroma_cut_core::Design;
use pleochroma_editor::explore_view::{
    RockedPose,
    figures::SOLID_EDGE,
    move_selection, rocked_pose, selection_after_dismiss, selection_after_restore,
    text::{PICTURE_FAILED_TAG, PICTURE_TRACING_TAG},
    visible_indices,
};
use pleochroma_solid::preview::{
    CameraPose, PreviewPipeline, ViewMode,
    view::{ReplanBasis, ReplanInputs, plan_job},
};
use slint::{
    ComponentHandle, Image, Model as _, ModelRc, Rgba8Pixel, SharedPixelBuffer, SharedString,
    VecModel,
};
use std::sync::Arc;

/// The rows of the gallery's grid: card rows of `cols` items in order, then one trailing row
/// when it carries "Show dismissed" or "What Was Tried".
pub(super) fn rebuild_grid(model: &PathsModel<'_>, cols: i32) {
    let columns = cols.max(1);
    let cols = usize::try_from(columns).unwrap_or(1);
    let items = model.get_cards().row_count() + usize::from(model.get_has_base());
    let has_result = model.get_has_result();
    let dismissed_link = has_result && model.get_dismissed_count() > 0;
    let tried_card = has_result && !model.get_tried_line().is_empty();
    let mut rows = Vec::with_capacity(items / cols + 2);
    let mut first = 0;
    while first < items {
        let count = cols.min(items - first);
        rows.push(PathsGridRow {
            kind: PathsRowKind::Cards,
            first: slint_int(first),
            count: slint_int(count),
            dismissed: false,
            tried: false,
        });
        first += count;
    }
    if dismissed_link || tried_card {
        rows.push(PathsGridRow {
            kind: PathsRowKind::Tail,
            first: slint_int(items),
            count: 0,
            dismissed: dismissed_link,
            tried: tried_card,
        });
    }
    model.set_grid_cols(columns);
    model.set_grid_rows(ModelRc::new(VecModel::from(rows)));
}

/// A count as the model's `int`.
fn slint_int(value: usize) -> i32 {
    i32::try_from(value).unwrap_or(i32::MAX)
}

/// The gallery reported its column count (or what decides the rows): builds them again.
pub(super) fn grid_shape_changed(ctx: &Ctx, cols: i32) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    rebuild_grid(&ui.global::<PathsModel>(), cols);
}

/// One rendered picture: the Slint image and, for a card's face-up picture, its PNG for a
/// variant's thumbnail.
#[derive(Clone, Default)]
struct Picture {
    image: Image,
    png: Option<Vec<u8>>,
}

/// The pictures of one run.
///
/// The solid stand-ins of the base tile and the cards in place, which traced pictures replace
/// one by one, and which pictures came traced.
pub(super) struct PictureSet {
    /// The number of the run the pictures belong to.
    pub run_id: u64,
    /// Whether a traced picture failed, so that "Refresh Pictures" is offered to try again.
    pub render_failed: bool,
    /// Whether the pictures wait for a light; the light watch starts them.
    pub waiting: bool,
    /// The "Your design now" tile's pictures.
    pub base: PathsPictures,
    /// The cards' pictures, by the result's path index.
    pub cards: Vec<PathsPictures>,
    /// The face-up PNG of each path (same index): the stand-in's, then the traced picture's.
    pub face_pngs: Vec<Option<Vec<u8>>>,
    /// Which of the base tile's pictures came traced: face-up, rocked.
    base_traced: [bool; 2],
    /// Which of the base tile's pictures could not be made (its design has no masts).
    base_failed: [bool; 2],
    /// Which of each card's pictures came traced, by path index: face-up, rocked and the base
    /// design at the card's rocked pose.
    cards_traced: Vec<[bool; 3]>,
    /// Which of each card's pictures could not be made (the path's design has no masts, or for
    /// the hover swap the base design has none); by path index, the same slots.
    cards_failed: Vec<[bool; 3]>,
}

impl PictureSet {
    /// Draws the stand-in pictures of `run` from its returned masts.
    fn make(run: &StoredRun, custom: &[GemMaterial]) -> Self {
        let base_masts = run
            .base_masts
            .as_deref()
            .filter(|masts| !masts.is_empty() && masts.len() == run.design.tiers.len());
        let base_face = base_masts
            .and_then(|masts| render_picture(&run.design, masts, face_pose(), custom, false));
        let base_rocked = base_masts.and_then(|masts| {
            render_picture(
                &run.design,
                masts,
                tilted_pose(RockedPose::FIRST),
                custom,
                false,
            )
        });
        let base = pictures_of(base_face.as_ref(), base_rocked.as_ref(), None);
        let mut cards = Vec::with_capacity(run.result.paths.len());
        let mut face_pngs = Vec::with_capacity(run.result.paths.len());
        let mut cards_failed = Vec::with_capacity(run.result.paths.len());
        for (index, path) in run.result.paths.iter().enumerate() {
            let pose = rocked_pose(&path.base_figures, &path.figures);
            let masts = run
                .path_masts
                .get(index)
                .and_then(Option::as_ref)
                .filter(|masts| !masts.is_empty() && masts.len() == path.design.tiers.len());
            let face = masts
                .and_then(|masts| render_picture(&path.design, masts, face_pose(), custom, true));
            let rocked = masts.and_then(|masts| {
                render_picture(&path.design, masts, tilted_pose(pose), custom, false)
            });
            let base_rocked = base_masts.and_then(|masts| {
                render_picture(&run.design, masts, tilted_pose(pose), custom, false)
            });
            // A path whose design does not solve keeps the base design's stand-in.
            let face = face.or_else(|| base_face.clone());
            let rocked = rocked.or_else(|| base_rocked.clone());
            let png = face.as_ref().and_then(|picture| picture.png.clone());
            cards_failed.push([masts.is_none(); 3]);
            cards.push(pictures_of(
                face.as_ref(),
                rocked.as_ref(),
                base_rocked.as_ref(),
            ));
            face_pngs.push(png);
        }
        let cards_traced = vec![[false; 3]; cards.len()];
        let mut set = Self {
            run_id: run.id,
            render_failed: false,
            waiting: false,
            base,
            cards,
            face_pngs,
            base_traced: [false; 2],
            base_failed: [base_masts.is_none(); 2],
            cards_traced,
            cards_failed,
        };
        set.update_tags();
        set
    }

    /// Sets each tile's tag from which of its pictures came traced and which could not be made.
    fn update_tags(&mut self) {
        self.base.tag = tile_tag(&self.base_traced, &self.base_failed);
        for (index, card) in self.cards.iter_mut().enumerate() {
            let traced = self.cards_traced.get(index).copied().unwrap_or([false; 3]);
            let failed = self.cards_failed.get(index).copied().unwrap_or([false; 3]);
            card.tag = tile_tag(&traced, &failed);
        }
    }

    /// The base tile's pictures still to trace (face-up, rocked); `false` for a picture that
    /// already landed or could not be made.
    pub(super) fn base_missing(&self) -> [bool; 2] {
        missing_slots(&self.base_traced, &self.base_failed)
    }

    /// The card pictures still to trace (face-up, rocked, the base at the rocked pose);
    /// `false` for a picture that already landed or could not be made.
    pub(super) fn card_missing(&self, path_index: usize) -> [bool; 3] {
        let Some(traced) = self.cards_traced.get(path_index) else {
            return [false; 3];
        };
        let failed = self
            .cards_failed
            .get(path_index)
            .copied()
            .unwrap_or([false; 3]);
        missing_slots(traced, &failed)
    }

    /// Records that the base tile's picture in `slot` (face-up, rocked) cannot be made; `true`
    /// when that changed the tile.
    pub(super) fn fail_base(&mut self, slot: usize) -> bool {
        if slot >= self.base_failed.len() || self.base_failed[slot] {
            return false;
        }
        self.base_failed[slot] = true;
        self.base.tag = tile_tag(&self.base_traced, &self.base_failed);
        true
    }

    /// The traced picture of the base tile in `slot` failed: the stand-in stays. `true` when
    /// that changed the tile.
    pub(super) fn render_failed_base(&mut self, slot: usize) -> bool {
        let changed = self.fail_base(slot);
        self.render_failed |= changed;
        changed
    }

    /// [`Self::render_failed_base`] for the card of the path at `path_index`.
    pub(super) fn render_failed_card(&mut self, path_index: usize, slot: usize) -> bool {
        let changed = self.fail_card(path_index, slot);
        self.render_failed |= changed;
        changed
    }

    /// Settles every picture that has not landed as failed.
    pub(super) fn render_failed_all(&mut self) {
        for slot in 0..2 {
            self.render_failed_base(slot);
        }
        for path_index in 0..self.cards.len() {
            for slot in 0..3 {
                self.render_failed_card(path_index, slot);
            }
        }
    }

    /// Records that the card's picture in `slot` (face-up, rocked, the base at the rocked
    /// pose) cannot be made; `true` when that changed the tile.
    pub(super) fn fail_card(&mut self, path_index: usize, slot: usize) -> bool {
        let Some(failed) = self.cards_failed.get_mut(path_index) else {
            return false;
        };
        if slot >= failed.len() || failed[slot] {
            return false;
        }
        failed[slot] = true;
        let traced = self
            .cards_traced
            .get(path_index)
            .copied()
            .unwrap_or([false; 3]);
        if let Some(card) = self.cards.get_mut(path_index) {
            card.tag = tile_tag(&traced, failed);
        }
        true
    }

    /// Puts the base tile's traced picture of `kind` in place of its stand-in and updates the
    /// tile's tag; `true` when the picture was new.
    pub(super) fn set_base_picture(&mut self, kind: PicKind, image: Image) -> bool {
        let slot = match kind {
            PicKind::FaceUp => 0,
            PicKind::Rocked => 1,
            PicKind::BaseRocked => return false,
        };
        if self.base_traced[slot] {
            return false;
        }
        self.base_traced[slot] = true;
        if slot == 0 {
            self.base.face = image;
        } else {
            self.base.rocked = image;
        }
        self.base.tag = tile_tag(&self.base_traced, &self.base_failed);
        true
    }

    /// Puts the traced picture of the path at `path_index` in place of its stand-in and
    /// updates the tile's tag and (for a face-up picture) the path's PNG thumbnail.
    ///
    /// `true` when the picture was new.
    pub(super) fn set_card_picture(
        &mut self,
        path_index: usize,
        kind: PicKind,
        image: Image,
    ) -> bool {
        let Some(traced) = self.cards_traced.get_mut(path_index) else {
            return false;
        };
        let Some(card) = self.cards.get_mut(path_index) else {
            return false;
        };
        let slot = match kind {
            PicKind::FaceUp => 0,
            PicKind::Rocked => 1,
            PicKind::BaseRocked => 2,
        };
        if traced[slot] {
            return false;
        }
        traced[slot] = true;
        match slot {
            0 => {
                if let Some(buffer) = image.to_rgba8()
                    && let Ok(png) = encode_png_with_icc(
                        buffer.as_bytes(),
                        buffer.width(),
                        buffer.height(),
                        ColorSpace::Srgb,
                    )
                    && let Some(entry) = self.face_pngs.get_mut(path_index)
                {
                    *entry = Some(png);
                }
                card.face = image;
            }
            1 => card.rocked = image,
            _ => card.base_rocked = image,
        }
        let failed = self
            .cards_failed
            .get(path_index)
            .copied()
            .unwrap_or([false; 3]);
        card.tag = tile_tag(traced, &failed);
        true
    }
}

/// Whether each picture slot is still to trace: neither traced nor failed.
fn missing_slots<const N: usize>(traced: &[bool; N], failed: &[bool; N]) -> [bool; N] {
    std::array::from_fn(|slot| !traced[slot] && !failed[slot])
}

/// The tag of a tile whose pictures are `traced` or `failed` (one flag per picture, same
/// slots): empty once every picture came traced, the desktop's failure note once every picture
/// is settled with one that could not be made, else the tracing tag.
fn tile_tag(traced: &[bool], failed: &[bool]) -> SharedString {
    if traced.iter().all(|done| *done) {
        SharedString::new()
    } else if traced
        .iter()
        .zip(failed)
        .all(|(done, failed)| *done || *failed)
    {
        SharedString::from(PICTURE_FAILED_TAG)
    } else {
        SharedString::from(PICTURE_TRACING_TAG)
    }
}

/// Keeps [`Runtime::pictures`] for the shown run, drawing its stand-ins once per run.
pub(super) fn ensure_pictures(rt: &mut Runtime, custom: &[GemMaterial]) {
    let Some(level) = rt.levels.last() else {
        rt.pictures = None;
        return;
    };
    if rt
        .pictures
        .as_ref()
        .is_some_and(|set| set.run_id == level.run.id)
    {
        return;
    }
    rt.pictures = Some(PictureSet::make(&level.run, custom));
}

/// The camera of the face-up picture: straight overhead, the table toward the camera.
const fn face_pose() -> CameraPose {
    CameraPose {
        roll: 0.0,
        yaw: DEFAULT_POSE.yaw,
        pitch: FACE_UP_PITCH,
        distance: DEFAULT_POSE.distance,
        pan: [0.0, 0.0],
    }
}

/// The camera of a rocked pose: the profile axis' azimuth tilted by the pose's angle, as the
/// tilt profile poses the stone.
fn tilted_pose(pose: RockedPose) -> CameraPose {
    let azimuth = usize::try_from(pose.axis)
        .ok()
        .and_then(|index| PROFILE_AZIMUTHS_DEG.get(index))
        .copied()
        .unwrap_or(0.0);
    let (yaw, pitch) = small_tilt_camera(azimuth, pose.tilt_deg as f32);
    CameraPose {
        roll: 0.0,
        yaw,
        pitch,
        distance: DEFAULT_POSE.distance,
        pan: [0.0, 0.0],
    }
}

/// The Solid raster of `design` (solved as `masts`) at [`SOLID_EDGE`] from `camera`, as a Slint
/// image; `png` also encodes it as PNG. `None` when the masts do not belong to the design, the
/// stone does not close, or the raster size is refused.
fn render_picture(
    design: &Design,
    masts: &[SolvedTier],
    camera: CameraPose,
    custom: &[GemMaterial],
    png: bool,
) -> Option<Picture> {
    if masts.len() != design.tiers.len() {
        return None;
    }
    let job = plan_job(ReplanInputs {
        design: Arc::new(design.clone()),
        generation: 0,
        basis: ReplanBasis::Current {
            masts: masts.to_vec(),
        },
        camera,
        size: (SOLID_EDGE, SOLID_EDGE),
        selected_tier: None,
        custom_materials: custom,
        view_mode: ViewMode::Solid,
        tint_preform: false,
        enlarged_panel: None,
        cut_steps: None,
    });
    let mut pipeline = PreviewPipeline::new();
    let frame = pipeline.replan(job)?;
    if !frame.has_solid {
        return None;
    }
    let (width, height) = pipeline.size();
    let rgba = pipeline.solid_rgba();
    let expected = usize::try_from(width).ok()? * usize::try_from(height).ok()? * 4;
    if rgba.len() != expected {
        return None;
    }
    let mut buffer = SharedPixelBuffer::<Rgba8Pixel>::new(width, height);
    buffer.make_mut_bytes().copy_from_slice(rgba);
    let image = Image::from_rgba8(buffer);
    let png = if png {
        encode_png_with_icc(rgba, width, height, ColorSpace::Srgb).ok()
    } else {
        None
    };
    Some(Picture { image, png })
}

/// The pictures of one tile, tagged as still being traced; `None` leaves that picture empty.
fn pictures_of(
    face: Option<&Picture>,
    rocked: Option<&Picture>,
    base_rocked: Option<&Picture>,
) -> PathsPictures {
    let image = |picture: Option<&Picture>| {
        picture.map_or_else(Image::default, |picture| picture.image.clone())
    };
    PathsPictures {
        face: image(face),
        rocked: image(rocked),
        base_rocked: image(base_rocked),
        tag: SharedString::from(PICTURE_TRACING_TAG),
    }
}

/// Ends a preview if one is on the stone: clears the runtime's previewed path and takes the
/// candidate off the Solid view.
pub(super) fn stop_preview(ctx: &Ctx) {
    if with_rt(end_preview) {
        crate::views::end_candidate(ctx);
    }
}

/// "Gallery": opens the gallery over the main view area.
pub(super) fn open_gallery(ctx: &Ctx) {
    if let Some(ui) = ctx.ui.upgrade() {
        ui.global::<PathsModel>().set_gallery_open(true);
    }
    push::push_all(ctx);
    // Pictures still missing (the queue was cancelled when the gallery last closed) start again.
    super::traced::start_pictures(ctx);
}

/// "Close" in the gallery header: the gallery goes and a preview ends with it.
pub(super) fn close_gallery(ctx: &Ctx) {
    stop_preview(ctx);
    crate::render::stills::cancel_all(ctx);
    with_rt(|rt| {
        if let Some(set) = rt.pictures.as_mut() {
            set.waiting = false;
        }
    });
    if let Some(ui) = ctx.ui.upgrade() {
        let model = ui.global::<PathsModel>();
        model.set_gallery_open(false);
        model.set_preview_alone(false);
    }
    push::push_all(ctx);
}

/// A path row or card was selected.
pub(super) fn select(ctx: &Ctx, card: i32) {
    with_rt(|rt| {
        if let Some(level) = rt.levels.last_mut() {
            level.selected = card;
        }
        rt.detail_maps.retry_failed();
    });
    push::push_all(ctx);
}

/// "‹" on the detail page: the previous shown path.
pub(super) fn previous_path(ctx: &Ctx) {
    step_path(ctx, -1);
}

/// "›" on the detail page: the next shown path.
pub(super) fn next_path(ctx: &Ctx) {
    step_path(ctx, 1);
}

/// Moves the selection on the detail page by `step` (-1 or 1), keeping it among the shown
/// paths, and pushes the page again.
fn step_path(ctx: &Ctx, step: i32) {
    let Some((card, count)) = with_rt(|rt| {
        detail::selected(rt)
            .map(|selected| (i32::try_from(selected.card).unwrap_or(-1), selected.count))
    }) else {
        return;
    };
    let next = move_selection(card, count, step);
    with_rt(|rt| {
        if let Some(level) = rt.levels.last_mut() {
            level.selected = next;
        }
        rt.detail_maps.retry_failed();
    });
    push::push_all(ctx);
}

/// "Dismiss": takes the card out of this level and moves the selection; a preview of it ends.
pub(super) fn dismiss(ctx: &Ctx, card: i32) {
    let Some(selected) = with_rt(|rt| detail::path_for_card(rt, card)) else {
        return;
    };
    let id = selected.run.result.paths[selected.path_index].id;
    if with_rt(|rt| rt.previewed) == Some(id) {
        stop_preview(ctx);
    }
    with_rt(|rt| {
        if let Some(level) = rt.levels.last_mut() {
            let shown: Vec<u32> = visible_indices(&level.run.result, &level.dismissed)
                .into_iter()
                .filter_map(|index| level.run.result.paths.get(index))
                .map(|path| path.id.0)
                .collect();
            level.selected = selection_after_dismiss(&shown, level.selected, id.0);
            level.dismissed.insert(id.0);
        }
    });
    // The dismissed card is skipped: the pictures still to come are queued again without it.
    crate::render::stills::cancel_all(ctx);
    push::push_all(ctx);
    super::traced::start_pictures(ctx);
}

/// "Show dismissed (n)": brings the dismissed paths of this level back, the selection staying on
/// its path.
pub(super) fn show_dismissed(ctx: &Ctx) {
    with_rt(|rt| {
        if let Some(level) = rt.levels.last_mut() {
            let shown: Vec<u32> = visible_indices(&level.run.result, &level.dismissed)
                .into_iter()
                .filter_map(|index| level.run.result.paths.get(index))
                .map(|path| path.id.0)
                .collect();
            let all: Vec<u32> = level
                .run
                .result
                .paths
                .iter()
                .map(|path| path.id.0)
                .collect();
            level.selected = selection_after_restore(&shown, &all, level.selected);
            level.dismissed.clear();
        }
    });
    push::push_all(ctx);
    super::traced::start_pictures(ctx);
}

/// "Explore Again Without Meet Points": the option off, then a new run.
pub(super) fn explore_again_without_meet_points(ctx: &Ctx) {
    if let Some(ui) = ctx.ui.upgrade() {
        ui.global::<PathsModel>().set_keep_meet_points(false);
    }
    super::run::explore_again(ctx);
}

/// The id of the open design (`metadata.id`; empty without a design).
fn open_design_id(ctx: &Ctx) -> Option<String> {
    ctx.state
        .try_borrow()
        .ok()?
        .design
        .as_ref()
        .map(|design| design.metadata.id.clone())
}

/// The open design was opened from the library or saved to it: its entry id is remembered.
pub fn library_entry_present(ctx: &Ctx) {
    let id = open_design_id(ctx).filter(|id| !id.is_empty());
    with_rt(|rt| rt.library_entry = id);
    push::push_all(ctx);
}

/// The open design's library entry was deleted: forget its entry id.
pub fn library_entry_gone(ctx: &Ctx) {
    let id = open_design_id(ctx);
    with_rt(|rt| {
        if let Some(id) = &id
            && rt.library_entry.as_deref() == Some(id.as_str())
        {
            rt.library_entry = None;
        }
    });
    push::push_all(ctx);
}
