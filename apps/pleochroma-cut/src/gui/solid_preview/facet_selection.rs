//! The facet highlight and the selected facet, shared by the Solid and the Diagram views.
//!
//! Both views draw the same [`FacetOverlay`] (hovered facet, clicked facet, multi-selected
//! tiers, slice tier and drag followers) and use the same "last clicked facet" as the
//! manipulation handles' anchor. The state lives here, below `gui::editor`, so the Diagram
//! view's callbacks update the same state as the Solid view's. What a click does is decided
//! and run here too ([`click_action`], [`run_click`]).
//!
//! # Merge, never replace
//!
//! [`SolidPreviewState::request_facet_overlay`] replaces the whole overlay. Each writer
//! therefore changes its own field of the cached copy and resubmits the merged whole
//! ([`resubmit_facet_overlay`]), so no writer wipes another's fields. The clicked facet is
//! not a writer's field: every overlay that goes out takes it from the pick
//! ([`selected_facet_id`]).

mod click;

use super::preview_state::{FacetOverlay, FacetOwners, SolidPreviewState};
use crate::{EditorModel, MainWindow, SolidPreviewModel};
pub use click::{ClickAction, ClickContext, ClickHit, click_action, click_context, run_click};
use pleochroma_cut_core::design::TierRef;
use pleochroma_solid::live_update::CutTiers;
use slint::{ComponentHandle, Model};
use std::sync::Arc;

/// The tier table's row counts right now, as `(flat, concave)`.
///
/// A click's facet owner is checked and positioned against them
/// ([`FacetOwners::table_position`]). Read from the table itself, so a stale frame (drawn
/// before an edit changed the tier counts) can never select a row that is not there.
#[must_use]
pub fn tier_row_counts(ui: &MainWindow) -> (usize, usize) {
    let concave = ui
        .global::<EditorModel>()
        .get_tiers()
        .iter()
        .filter(|row| row.kind == 1)
        .count();
    let total = ui.global::<EditorModel>().get_tiers().row_count();
    (total - concave, concave)
}

/// Whether the tier owning `facet_id`, flat or concave, is one the Cut slider's LIVE cut
/// hides.
///
/// `live` is the tiers the slider shows now (`None`: the finished stone, which hides none).
/// The frame on screen may still show the tier while its replan is behind the slider; a
/// click on it resolves against a stone that does not match the cut, and is ignored.
#[must_use]
pub fn owner_is_cut_away(owners: &FacetOwners, facet_id: u32, live: Option<&CutTiers>) -> bool {
    let Some(cut) = live else {
        return false;
    };
    let id = facet_id as usize;
    let flat = owners.flat.get(id).copied().flatten().map(TierRef::Flat);
    let concave = || owners.concave.get(id).copied().flatten().map(TierRef::Concave);
    flat.or_else(concave).is_some_and(|tier| cut.hides(tier))
}

/// The facet clicked last, with what it was read from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PickedFacet {
    id: u32,
    /// The facet numbering of the frame the click was read from.
    numbering: u64,
    /// The tier-table row the click selected (`None`: a facet without a tier).
    row: Option<usize>,
}

crate::gui::window_local::window_local! {
    /// The last [`FacetOverlay`] submitted to the solid preview's worker thread.
    /// UI-thread-only, like every other piece of Slint-adjacent state.
    static FACET_OVERLAY: FacetOverlay, holds: |_| false;

    /// The facet numbering of the frame on screen ([`note_drawn_numbering`]): the stamp the
    /// overlay and the outlines carry. UI-thread-only.
    static DRAWN_NUMBERING: Option<u64>, holds: |_| false;

    /// The last clicked facet of either view. The manipulation handles sit on it. It says
    /// what is lit on screen, so it keeps nothing of the window alive. UI-thread-only.
    static PICKED_FACET: Option<PickedFacet>, holds: |_| false;

    /// Which flat tiers the frame on screen contains when the Cut slider has the stone cut
    /// back (`None`: the finished stone) -- see [`note_drawn_tiers`]. UI-thread-only.
    static DRAWN_TIERS: Option<Arc<Vec<bool>>>, holds: |_| false;

    /// Whether the frame on screen is held over ([`note_drawn_held_over`]): a stone that is
    /// not what the design says, so no editing pick or handle may act on it. UI-thread-only.
    static DRAWN_HELD_OVER: bool, holds: |_| false;

    /// Whether the frame on screen is a preview of another design ([`note_drawn_preview`]).
    /// UI-thread-only.
    static DRAWN_PREVIEW: bool, holds: |_| false;
}

/// The overlay as it last went out.
#[cfg(any(test, feature = "ui-harness"))]
pub(crate) fn cached_overlay() -> FacetOverlay {
    FACET_OVERLAY.with(Clone::clone)
}

/// Makes `hovered` the hovered facet of `overlay`; every other field stays.
pub const fn apply_hover(overlay: &mut FacetOverlay, hovered: Option<u32>) {
    overlay.hovered = hovered;
}

/// The id of `pick` on a stone numbered `numbering`; `None` under another numbering and
/// before the first frame.
const fn pick_under(pick: Option<PickedFacet>, numbering: Option<u64>) -> Option<u32> {
    match (pick, numbering) {
        (Some(pick), Some(numbering)) if pick.numbering == numbering => Some(pick.id),
        _ => None,
    }
}

fn picked_under(numbering: Option<u64>) -> Option<u32> {
    pick_under(PICKED_FACET.with(|pick| *pick), numbering)
}

/// Mutates the cached [`FacetOverlay`] via `mutate`, then resubmits the merged whole.
///
/// The one place every overlay-touching callback goes through, so the merge-then-resubmit
/// sequence is never duplicated or done slightly differently at two call sites.
///
/// The overlay is stamped with the numbering of the frame on screen ([`drawn_numbering`]),
/// which is the frame the facet ids are read from. Ids left over from an older numbering
/// are dropped first ([`reseat_overlay`]), so a stale id is never re-stamped as current;
/// the worker then applies the overlay only to a stone numbered the same way.
pub fn resubmit_facet_overlay(
    preview_state: &SolidPreviewState,
    mutate: impl FnOnce(&mut FacetOverlay),
) {
    merge_and_submit(preview_state, Stamp::Drawn, mutate);
}

/// [`resubmit_facet_overlay`] for ids computed from a [`FacetMap`] of the editor's own.
///
/// The map comes from the editor's aligned solve, not from the frame on screen, so the overlay
/// carries the numbering of that map (`numbering` is [`numbering_of_map`] of it), not the
/// drawn one.
///
/// The worker draws it only on a stone numbered the same way, so ids from a map that is not
/// the drawn one are dropped instead of lighting other facets. Ids already held under another
/// numbering are dropped first.
///
/// [`FacetMap`]: pleochroma_solid::facet_map::FacetMap
/// [`numbering_of_map`]: pleochroma_solid::preview::numbering_of_map
pub fn resubmit_facet_overlay_from_map(
    preview_state: &SolidPreviewState,
    numbering: u64,
    mutate: impl FnOnce(&mut FacetOverlay),
) {
    merge_and_submit(preview_state, Stamp::Map(numbering), mutate);
}

/// [`resubmit_facet_overlay`] for ids that belong to the NEXT frame, not the one on screen.
///
/// The Slice tool's provisional tier is numbered by the stone about to be drawn, whose
/// numbering the desktop only learns when that frame lands. The overlay and outlines go
/// out unstamped, so they are drawn on it.
pub fn resubmit_facet_overlay_for_next_frame(
    preview_state: &SolidPreviewState,
    mutate: impl FnOnce(&mut FacetOverlay),
) {
    merge_and_submit(preview_state, Stamp::Unstamped, mutate);
}

/// What an overlay going out is stamped with.
#[derive(Debug, Clone, Copy)]
enum Stamp {
    /// The numbering of the frame on screen: the ids were read from it.
    Drawn,
    /// The numbering of the facet map the ids were computed from.
    Map(u64),
    /// None: the ids belong to a frame not drawn yet.
    Unstamped,
}

fn merge_and_submit(
    preview_state: &SolidPreviewState,
    stamp: Stamp,
    mutate: impl FnOnce(&mut FacetOverlay),
) {
    let overlay = FACET_OVERLAY.with_mut(|overlay| {
        let target = match stamp {
            Stamp::Map(numbering) => Some(numbering),
            Stamp::Drawn | Stamp::Unstamped => drawn_numbering(),
        };
        reseat_overlay(overlay, target);
        mutate(overlay);
        overlay.selected_facet = picked_under(target);
        if matches!(stamp, Stamp::Unstamped) {
            overlay.numbering = None;
        }
        overlay.clone()
    });
    // The two outlines a replan would otherwise wipe are also handed to the worker's
    // draw step directly (`SolidPreviewState::set_outlines`), with the same stamp.
    preview_state.set_outlines(&overlay.provisional, &overlay.moved, overlay.numbering);
    preview_state.request_facet_overlay(overlay);
}

/// Whether `overlay`'s ids were read from a numbering other than `current`.
///
/// An unstamped overlay (`None`) is never stale: nothing says what it was read from.
#[must_use]
pub fn overlay_is_stale(overlay: &FacetOverlay, current: Option<u64>) -> bool {
    overlay.numbering.is_some() && overlay.numbering != current
}

/// Brings `overlay` to `current`: ids read from another numbering are dropped (they name
/// other facets now), then the overlay carries the `current` stamp.
pub fn reseat_overlay(overlay: &mut FacetOverlay, current: Option<u64>) {
    if overlay_is_stale(overlay, current) {
        *overlay = FacetOverlay::default();
    }
    overlay.numbering = current;
}

/// Makes `facet` the hovered facet via [`resubmit_facet_overlay`], unless it already is.
///
/// Compared against the cached overlay, which holds what the worker last received from here.
/// A pointer moving within one facet, or across the background beside it, changes nothing on
/// screen, so it must not re-raster the whole view.
pub fn set_hovered_facet(preview_state: &SolidPreviewState, facet: Option<u32>) {
    let current = drawn_numbering();
    let cached_hover = FACET_OVERLAY.with(|overlay| {
        // A hover read from another numbering is gone, so the same id is a new hover.
        if overlay_is_stale(overlay, current) {
            None
        } else {
            overlay.hovered
        }
    });
    if cached_hover == facet {
        return;
    }
    resubmit_facet_overlay(preview_state, |overlay| apply_hover(overlay, facet));
}

/// A click landed on `facet` (either view), which selected the tier-table row `row`.
///
/// It becomes the clicked facet, in the overlay and as the handles' anchor
/// ([`selected_facet_id`]). Before the first frame there is nothing to pick.
pub fn select_clicked_facet(preview_state: &SolidPreviewState, facet: u32, row: Option<usize>) {
    if let Some(numbering) = drawn_numbering() {
        PICKED_FACET.set(Some(PickedFacet {
            id: facet,
            numbering,
            row,
        }));
    }
    resubmit_facet_overlay(preview_state, |_| {});
}

/// A click missed every facet: nothing is clicked or hovered any more.
pub fn clear_clicked_facet(preview_state: &SolidPreviewState) {
    PICKED_FACET.set(None);
    resubmit_facet_overlay(preview_state, |overlay| apply_hover(overlay, None));
}

/// Drops the pick unless it selected `row`, and puts its light out. Says whether it dropped
/// one.
pub fn drop_pick_of_another_row(preview_state: &SolidPreviewState, row: Option<usize>) -> bool {
    let dropped = PICKED_FACET.with_mut(|pick| {
        let other = pick.is_some_and(|pick| pick.row != row);
        if other {
            *pick = None;
        }
        other
    });
    if dropped {
        resubmit_facet_overlay(preview_state, |_| {});
    }
    dropped
}

/// Empties the readout of both views.
pub fn clear_readout(ui: &MainWindow) {
    let model = ui.global::<SolidPreviewModel>();
    model.set_hover_text("".into());
    model.set_diagram_hover_text("".into());
}

/// The tier table's selection moved: a pick of another row ends, and the readout with it
/// (with the arrow keys the pointer can rest beside the stone, and nothing else refreshes
/// it).
pub fn follow_selected_row(ui: &MainWindow, preview_state: &SolidPreviewState) {
    let row = usize::try_from(ui.global::<EditorModel>().get_selected_tier_index()).ok();
    if drop_pick_of_another_row(preview_state, row) {
        clear_readout(ui);
    }
}

/// The design was replaced as a whole. The picture on screen is still the old one until the
/// new design's first frame lands, so nothing picked on it may act.
pub fn forget_document() {
    PICKED_FACET.set(None);
    FACET_OVERLAY.set(FacetOverlay::default());
    note_drawn_held_over(true);
}

/// The facet clicked last, while the stone on screen is numbered as it was at the click.
#[must_use]
pub fn selected_facet_id() -> Option<u32> {
    picked_under(drawn_numbering())
}

/// The sink records which flat tiers the frame it just stored contains
/// (`FrameGeometry::visible_tiers`; `None` for the finished stone).
///
/// The facet ids of a frame number the facets of exactly those tiers, so a facet map that
/// turns a tier into facet ids for an outline must be built for the same set
/// ([`drawn_tiers`]): under a cutting-order cut of a design with concave tiers the drawn
/// planes are not a prefix of the finished stone's, and the finished stone's numbering
/// would light the wrong facets.
pub fn note_drawn_tiers(tiers: Option<Arc<Vec<bool>>>) {
    DRAWN_TIERS.set(tiers);
}

/// The sink records the facet numbering of the frame it just stored
/// (`PreviewFrame::numbering`).
pub fn note_drawn_numbering(numbering: u64) {
    DRAWN_NUMBERING.set(Some(numbering));
}

/// The facet numbering of the frame on screen (`None` before the first frame).
#[must_use]
pub fn drawn_numbering() -> Option<u64> {
    DRAWN_NUMBERING.with(|numbering| *numbering)
}

/// The sink records whether the frame it just stored is held over (`PreviewFrame::held_over`).
pub fn note_drawn_held_over(held_over: bool) {
    DRAWN_HELD_OVER.set(held_over);
}

/// Whether the frame on screen is held over: editing picks and handles are off while it is.
#[must_use]
pub fn drawn_held_over() -> bool {
    DRAWN_HELD_OVER.with(|held_over| *held_over)
}

/// The sink records whether the frame it just stored is a preview of another design.
pub fn note_drawn_preview(preview: bool) {
    DRAWN_PREVIEW.set(preview);
}

/// Whether the frame on screen is a preview: no handles are drawn while it is.
#[must_use]
pub fn drawn_is_preview() -> bool {
    DRAWN_PREVIEW.with(|preview| *preview)
}

/// The tiers of the frame on screen, as last recorded by [`note_drawn_tiers`].
#[must_use]
pub fn drawn_tiers() -> Option<Arc<Vec<bool>>> {
    DRAWN_TIERS.with(Clone::clone)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::solid_preview::preview_state::NullSink;

    /// An overlay with something in every field.
    fn busy() -> FacetOverlay {
        FacetOverlay {
            hovered: Some(1),
            selected_facet: Some(2),
            multi_selected: vec![3, 4],
            provisional: vec![5],
            moved: vec![6, 7],
            numbering: None,
        }
    }

    #[test]
    fn a_hover_keeps_the_clicked_facet_the_multi_select_and_both_outlines() {
        let mut merged = busy();
        apply_hover(&mut merged, Some(9));
        assert_eq!(merged.hovered, Some(9));
        assert_eq!(merged.selected_facet, Some(2));
        assert_eq!(merged.multi_selected, vec![3, 4]);
        assert_eq!(merged.provisional, vec![5]);
        assert_eq!(merged.moved, vec![6, 7]);
        apply_hover(&mut merged, None);
        assert_eq!(
            merged.selected_facet,
            Some(2),
            "leaving a facet keeps the click"
        );
    }

    #[test]
    fn a_click_keeps_the_hover_the_multi_select_and_both_outlines() {
        let state = preview_state();
        note_drawn_numbering(1);
        resubmit_facet_overlay(&state, |overlay| {
            overlay.multi_selected = vec![3, 4];
            overlay.provisional = vec![5];
            overlay.moved = vec![6, 7];
        });
        set_hovered_facet(&state, Some(1));

        select_clicked_facet(&state, 8, None);

        assert_eq!(
            sent(),
            FacetOverlay {
                selected_facet: Some(8),
                numbering: Some(1),
                ..busy()
            }
        );
    }

    #[test]
    fn merging_into_an_empty_overlay_changes_one_field() {
        let mut hovered = FacetOverlay::default();
        apply_hover(&mut hovered, Some(3));
        assert_eq!(
            hovered,
            FacetOverlay {
                hovered: Some(3),
                ..FacetOverlay::default()
            }
        );
    }

    #[test]
    fn an_overlay_read_from_an_older_numbering_is_dropped_not_restamped() {
        let mut overlay = busy();
        overlay.numbering = Some(10);
        // The stone was renumbered: the ids name other facets now.
        assert!(overlay_is_stale(&overlay, Some(11)));
        reseat_overlay(&mut overlay, Some(11));
        assert_eq!(
            overlay,
            FacetOverlay {
                numbering: Some(11),
                ..FacetOverlay::default()
            },
            "nothing read from the old numbering survives under the new stamp"
        );
    }

    #[test]
    fn an_overlay_of_an_unchanged_numbering_stays() {
        let mut overlay = busy();
        overlay.numbering = Some(10);
        assert!(!overlay_is_stale(&overlay, Some(10)));
        reseat_overlay(&mut overlay, Some(10));
        assert_eq!(overlay.hovered, Some(1));
        assert_eq!(overlay.selected_facet, Some(2));
        assert_eq!(overlay.multi_selected, vec![3, 4]);
        assert_eq!(overlay.provisional, vec![5]);
        assert_eq!(overlay.moved, vec![6, 7]);
        assert_eq!(overlay.numbering, Some(10));
    }

    #[test]
    fn an_unstamped_overlay_is_never_stale_and_takes_the_current_stamp() {
        let mut overlay = busy();
        assert!(!overlay_is_stale(&overlay, Some(11)));
        reseat_overlay(&mut overlay, Some(11));
        assert_eq!(overlay.hovered, Some(1));
        assert_eq!(overlay.numbering, Some(11));
    }

    #[test]
    fn the_numbering_on_screen_is_remembered() {
        note_drawn_numbering(7);
        assert_eq!(drawn_numbering(), Some(7));
        note_drawn_numbering(8);
        assert_eq!(drawn_numbering(), Some(8));
    }

    /// A click on a facet of a tier the cut hides is ignored; a drawn tier, a tierless facet
    /// and the finished stone (no cut) are not.
    #[test]
    fn a_facet_of_a_tier_the_cut_hides_is_cut_away() {
        let owners = FacetOwners {
            flat: vec![Some(0), Some(1), None, None],
            concave: vec![None, None, None, Some(0)],
        };
        let cut = |concave: bool| CutTiers {
            flat: vec![true, false],
            concave: vec![concave],
        };
        let live = cut(false);
        assert!(!owner_is_cut_away(&owners, 0, Some(&live)));
        assert!(owner_is_cut_away(&owners, 1, Some(&live)));
        assert!(!owner_is_cut_away(&owners, 2, Some(&live)));
        assert!(
            !owner_is_cut_away(&owners, 1, None),
            "the finished stone hides none"
        );
        assert!(!owner_is_cut_away(&owners, 9, Some(&live)), "no such facet");
        assert!(owner_is_cut_away(&owners, 3, Some(&cut(false))));
        assert!(!owner_is_cut_away(&owners, 3, Some(&cut(true))));
        assert!(!owner_is_cut_away(&owners, 3, None));

        // The frame on screen still shows tier 1 (drawn), the live cut hides it: ignored.
        note_drawn_tiers(Some(Arc::new(vec![true, true])));
        assert!(owner_is_cut_away(&owners, 1, Some(&live)));
        note_drawn_tiers(None);
    }

    #[test]
    fn the_drawn_tiers_are_remembered_until_the_next_frame_replaces_them() {
        note_drawn_tiers(None);
        assert_eq!(drawn_tiers(), None);
        note_drawn_tiers(Some(Arc::new(vec![true, false, true])));
        assert_eq!(drawn_tiers().as_deref(), Some(&vec![true, false, true]));
        note_drawn_tiers(None);
        assert_eq!(drawn_tiers(), None, "a finished frame forgets the cut");
    }

    fn preview_state() -> Arc<SolidPreviewState> {
        SolidPreviewState::new(Arc::new(NullSink))
    }

    /// The overlay as it last went out.
    fn sent() -> FacetOverlay {
        FACET_OVERLAY.with(Clone::clone)
    }

    #[test]
    fn a_picked_facet_is_no_pick_on_a_stone_numbered_otherwise() {
        let state = preview_state();
        note_drawn_numbering(1);
        select_clicked_facet(&state, 20, Some(2));
        assert_eq!(selected_facet_id(), Some(20));
        note_drawn_numbering(2);
        assert_eq!(selected_facet_id(), None);
        note_drawn_numbering(1);
        assert_eq!(selected_facet_id(), Some(20));

        let pick = Some(PickedFacet {
            id: 20,
            numbering: 1,
            row: None,
        });
        assert_eq!(pick_under(None, Some(1)), None);
        assert_eq!(pick_under(pick, Some(1)), Some(20));
        assert_eq!(pick_under(pick, Some(2)), None);
        assert_eq!(pick_under(pick, None), None);
    }

    #[test]
    fn a_click_before_any_frame_picks_nothing() {
        let state = preview_state();
        assert_eq!(drawn_numbering(), None);
        select_clicked_facet(&state, 20, Some(2));
        assert_eq!(selected_facet_id(), None);
        note_drawn_numbering(1);
        assert_eq!(selected_facet_id(), None);
    }

    #[test]
    fn selecting_another_tier_drops_the_pick_and_its_highlight() {
        let state = preview_state();
        // (the row of the pick, `None` for no pick; the row selected; whether it is dropped)
        let cases = [
            (Some(Some(2)), Some(2), false),
            (Some(Some(2)), Some(3), true),
            (Some(Some(2)), None, true),
            (Some(None), None, false),
            (Some(None), Some(0), true),
            (None, Some(3), false),
        ];
        for (pick, selected, dropped) in cases {
            note_drawn_numbering(1);
            clear_clicked_facet(&state);
            resubmit_facet_overlay(&state, |overlay| overlay.multi_selected = vec![7, 8]);
            if let Some(row) = pick {
                select_clicked_facet(&state, 20, row);
            }
            let case = format!("{pick:?} -> {selected:?}");
            assert_eq!(
                drop_pick_of_another_row(&state, selected),
                dropped,
                "{case}"
            );
            let kept = (pick.is_some() && !dropped).then_some(20);
            assert_eq!(selected_facet_id(), kept, "{case}");
            assert_eq!(sent().selected_facet, kept, "{case}");
            assert_eq!(sent().multi_selected, vec![7, 8], "{case}");
        }
    }

    #[test]
    fn the_highlight_and_the_pick_are_one_value() {
        let state = preview_state();
        note_drawn_numbering(1);
        resubmit_facet_overlay(&state, |overlay| {
            overlay.multi_selected = vec![7];
            overlay.provisional = vec![5];
            overlay.moved = vec![6];
        });
        select_clicked_facet(&state, 20, None);

        set_hovered_facet(&state, Some(5));
        let overlay = sent();
        assert_eq!(
            (overlay.selected_facet, overlay.hovered),
            (Some(20), Some(5))
        );
        assert_eq!(overlay.multi_selected, vec![7]);
        assert_eq!(overlay.provisional, vec![5]);
        assert_eq!(overlay.moved, vec![6]);

        resubmit_facet_overlay_from_map(&state, 1, |_| {});
        assert_eq!(sent().selected_facet, Some(20));

        resubmit_facet_overlay_for_next_frame(&state, |overlay| overlay.provisional = vec![3]);
        let overlay = sent();
        assert_eq!(overlay.selected_facet, Some(20));
        assert_eq!(overlay.provisional, vec![3]);
        assert_eq!(overlay.numbering, None);

        clear_clicked_facet(&state);
        let overlay = sent();
        assert_eq!((overlay.selected_facet, overlay.hovered), (None, None));
        assert_eq!(overlay.multi_selected, vec![7]);
        assert_eq!(overlay.moved, vec![6]);

        set_hovered_facet(&state, Some(6));
        let overlay = sent();
        assert_eq!((overlay.selected_facet, overlay.hovered), (None, Some(6)));

        select_clicked_facet(&state, 20, None);
        resubmit_facet_overlay_from_map(&state, 9, |_| {});
        let overlay = sent();
        assert_eq!(overlay.selected_facet, None, "the pick is of numbering 1");
        assert_eq!(overlay.numbering, Some(9));
        assert_eq!(overlay.multi_selected, [] as [u32; 0]);
        assert!(overlay.provisional.is_empty() && overlay.moved.is_empty());

        note_drawn_numbering(2);
        set_hovered_facet(&state, Some(4));
        let overlay = sent();
        assert_eq!((overlay.selected_facet, overlay.hovered), (None, Some(4)));
    }

    #[test]
    fn another_row_empties_the_readout_of_both_views() {
        pleochroma_cut_ui_units::on_ui_thread(|| {
            let ui = MainWindow::new().expect("the main window builds");
            let state = preview_state();
            let editor = ui.global::<EditorModel>();
            let model = ui.global::<SolidPreviewModel>();
            let write_texts = || {
                model.set_hover_text("a".into());
                model.set_diagram_hover_text("b".into());
            };
            let texts = || {
                (
                    model.get_hover_text().to_string(),
                    model.get_diagram_hover_text().to_string(),
                )
            };
            let written = ("a".to_string(), "b".to_string());
            let empty = (String::new(), String::new());

            note_drawn_numbering(1);
            write_texts();
            select_clicked_facet(&state, 20, Some(2));
            editor.set_selected_tier_index(2);
            follow_selected_row(&ui, &state);
            assert_eq!(texts(), written);
            assert_eq!(selected_facet_id(), Some(20));

            editor.set_selected_tier_index(3);
            follow_selected_row(&ui, &state);
            assert_eq!(texts(), empty);
            assert_eq!(selected_facet_id(), None);

            write_texts();
            editor.set_selected_tier_index(1);
            follow_selected_row(&ui, &state);
            assert_eq!(texts(), written);

            select_clicked_facet(&state, 20, Some(1));
            editor.set_selected_tier_index(-1);
            follow_selected_row(&ui, &state);
            assert_eq!(texts(), empty);
            assert_eq!(selected_facet_id(), None);
        });
    }

    #[test]
    fn a_forgotten_document_leaves_no_highlight() {
        let state = preview_state();
        note_drawn_numbering(1);
        resubmit_facet_overlay(&state, |overlay| overlay.multi_selected = vec![7]);
        select_clicked_facet(&state, 20, Some(2));
        forget_document();
        let overlay = sent();
        assert_eq!((overlay.selected_facet, overlay.hovered), (None, None));
        assert_eq!(overlay.multi_selected, [] as [u32; 0]);

        set_hovered_facet(&state, Some(1));
        let overlay = sent();
        assert_eq!((overlay.selected_facet, overlay.hovered), (None, Some(1)));
        assert_eq!(overlay.multi_selected, [] as [u32; 0]);
    }
}
