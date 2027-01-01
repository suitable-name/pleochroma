//! Admission and mast filing for frames that reach the window thread.

use super::{SlintSolidSink, publish::{StonePublish, publish_stone}, push_committed_rows, store_solved};
use crate::{
    MainWindow, SolidPreviewModel,
    gui::{
        editor::{self, SolvedPanel},
        solid_preview::{
            facet_selection,
            preview_state::{
                FacetOwners, PICTURE_FAILED_TEXT, PictureFailure, PictureSubject, PictureToken,
                SolidPreviewState, Verdict,
            },
        },
    },
};
use pleochroma::geometry::meet_solver::SolvedTier;
use slint::ComponentHandle as _;
use std::sync::{Arc, Mutex};

/// Shows that the picture asked for could not be made: the stone on screen is dimmed and named
/// as old, no click edits it and its drag handles go. A failure of a picture that is not on
/// screen any more changes nothing.
pub(super) fn land_failure(
    ui: &MainWindow,
    preview_state: &SolidPreviewState,
    failure: PictureFailure,
) {
    if preview_state.verdict_of(failure.token) != Verdict::Show {
        return;
    }
    let model = ui.global::<SolidPreviewModel>();
    model.set_status(PICTURE_FAILED_TEXT.into());
    model.set_picture_outdated(true);
    facet_selection::note_drawn_held_over(true);
    editor::on_solid_picture_failed(ui);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Landing {
    Show,
    File,
    Drop,
}

pub(super) const fn landing_of(verdict: Verdict, planned: bool) -> Landing {
    match verdict {
        Verdict::Show => Landing::Show,
        Verdict::FileOnly if planned => Landing::File,
        Verdict::FileOnly | Verdict::Drop => Landing::Drop,
    }
}

pub(super) fn frame_landing(
    preview_state: &Mutex<std::sync::Weak<SolidPreviewState>>,
    cached_generation: u64,
    (planned, generation, token): (bool, u64, PictureToken),
) -> Landing {
    let preview_picture = matches!(token.subject, PictureSubject::Preview { .. });
    if !preview_picture
        && frame_is_superseded(planned, editor::generation_now(generation), cached_generation)
    {
        return Landing::Drop;
    }
    let verdict = preview_state
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .upgrade()
        .map_or(Verdict::Drop, |state| {
            if !preview_picture && state.frame_is_behind_floor(planned, generation) {
                Verdict::Drop
            } else {
                state.verdict_of(token)
            }
        });
    landing_of(verdict, planned)
}

/// The owner table of a frame of `subject` as the window keeps it. A preview's facets belong to
/// the previewed design, whose tier rows are not the table's, so a click there selects nothing.
pub(super) fn owners_to_keep(subject: PictureSubject, owners: Arc<FacetOwners>) -> Arc<FacetOwners> {
    if matches!(subject, PictureSubject::Preview { .. }) {
        Arc::default()
    } else {
        owners
    }
}

pub(super) const fn plan_is_filed(replaced: bool, superseded: bool, committed: bool) -> bool {
    !replaced && !superseded && committed
}

/// Whether a landed frame is an out-of-order PLANNED frame: its own `generation` is behind
/// the `solid_last_solved` watermark (`cached_generation`), so it must not replace anything
/// on screen.
///
/// A camera-follow frame (`planned == false`) is never superseded. Its `generation` is the
/// worker's last planned one carried forward, so it trails the watermark after the editor's
/// `push_viewport_after_background_solve`, which writes the cache and sends only a
/// `Reproject` (see `PreviewFrame::planned`). It must still redraw.
pub(super) const fn frame_is_superseded(
    planned: bool,
    generation: u64,
    cached_generation: u64,
) -> bool {
    planned && generation < cached_generation
}

/// Whether a landed frame's masts may be filed in the shared `solid_last_solved` cache, and
/// pushed to the tier table, under the frame's `generation`: only a PLANNED frame that is not
/// behind the watermark (`superseded`).
///
/// A camera-follow frame (`Reproject`/`UpdateFacetOverlay`) carries the worker's last masts
/// under its last planned generation. After an `Unsolvable` plan that generation has no masts
/// of its own, so filing them would make `gui::editor::finished_stone` accept the new angles
/// on the old masts. A generation that solved has already filed its masts from its planned
/// frame, so a camera-follow frame only ever repeats them.
pub(in crate::gui) const fn frame_files_masts(planned: bool, superseded: bool) -> bool {
    planned && !superseded
}

/// Whether the findings of the plan of `generation` belong to a design replaced wholesale
/// since its generation is behind the floor.
pub(super) fn findings_are_stale(
    preview_state: &Mutex<std::sync::Weak<SolidPreviewState>>,
    generation: u64,
) -> bool {
    preview_state
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .upgrade()
        .is_some_and(|state| state.frame_is_behind_floor(true, generation))
}

/// What a landed frame says about its stone: the solved tiers, the panel built from them and
/// the provisional planes.
pub(super) type FrameMasts<'a> = (
    Option<Vec<SolvedTier>>,
    Option<Box<SolvedPanel>>,
    &'a [(glam::Vec3, f32)],
);

/// Pushes and files what a landed frame says about its solved masts: the tier rows of a
/// committed frame that files masts (`files_masts`, [`frame_files_masts`]), the masts
/// themselves under the frame's own `generation` (an `Unsolvable` plan carries none, and a
/// camera-follow frame only repeats the worker's last masts), and a provisional frame's planes
/// for the Slice tool, after its masts: redraws that reproject the committed planes would
/// otherwise draw the committed stone over the provisional facet. Split out of
/// [`SlintSolidSink::apply`] to keep it short.
pub(super) fn file_frame_masts(
    ui: &MainWindow,
    sink: &SlintSolidSink,
    (committed, files_masts, generation): (bool, bool, u64),
    (solved, panel, planes): FrameMasts<'_>,
) {
    if committed
        && files_masts
        && let Some(masts) = solved.as_ref()
    {
        push_committed_rows(ui, &sink.render_ctx, generation, masts, panel);
    }
    if files_masts && let Some(masts) = solved {
        store_solved(committed, editor::generation_now(generation), masts, &sink.last_solved);
        // A solve lands without a new design identity.
        if committed {
            crate::gui::material_reference::design_changed();
        }
    }
    if !committed {
        editor::note_provisional_frame_planes(generation, planes);
    }
}

/// Files a design plan's rows, masts and tracer geometry without changing the solid frame.
pub(super) fn file(
    ui: &MainWindow,
    sink: &SlintSolidSink,
    generation: u64,
    masts: FrameMasts<'_>,
    stone: &StonePublish<'_>,
) {
    file_frame_masts(ui, sink, (true, true, generation), masts);
    // This stone is not on screen, so it is not recorded as the picture's.
    let _ = publish_stone(stone, &sink.render_ctx, editor::generation_now(generation));
}

/// The highest generation whose masts the cache holds: the watermark behind which a planned
/// frame is out of order.
pub(super) fn solved_watermark(sink: &SlintSolidSink) -> u64 {
    sink.last_solved
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .as_ref()
        .map_or(0, |held| held.generation)
}
