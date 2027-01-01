//! Per-facet and tier-wide index-wheel editing: gear-tooth highlight, per-facet
//! Remove/Detach/Add, and tier-wide Rotate/Mirror.

use crate::gui::messages::MessageKind;
use std::{
    cell::RefCell,
    collections::BTreeSet,
    rc::Rc,
    sync::{Arc, Mutex},
};

use pleochroma_cut_core::EditError;
use pleochroma_editor::surface_finish::{FACET_POSITION_GONE, stored_facet_position};
use slint::ComponentHandle;

use crate::gui::solid_preview::facet_map::FacetMap;

use super::TierEditPorts;
use super::facet_overlay::{
    facet_map_from_aligned_solve, resubmit_facet_overlay, resubmit_facet_overlay_from_map,
};
use crate::{
    EditorModel, MainWindow,
    bridge::render_thread::RenderContext,
    gui::{
        editor::{
            BUSY_EDIT_TEXT, auto_solve,
            state::EditorState,
            view::{SolidLastSolved, refresh_editor_panel_stale, submit_preview_replan},
        },
        show_toast,
        solid_preview::preview_state::SolidPreviewState,
    },
};
use pleochroma_solid::preview::numbering_of_map;

/// Highlights every facet on a clicked index-wheel tooth. A negative tooth (nothing hit) clears
/// the highlight. This is the reverse of the forward lookup in
/// `setup_toggle_multi_select_callback`, which maps tier indices to facet ids via
/// `FacetMap::facets_of_tier`. Here one gear tooth maps to every facet that
/// `FacetMap::is_on_tooth` puts on it (a whole tooth; never a facet without an index), found by
/// scanning `0..FacetMap::facet_count()` in [`facets_on_tooth`]. The tint reuses
/// [`FacetOverlay::multi_selected`].
///
/// Wired to `EditorModel.highlight_tooth(int)` (declared in `ui/models/editor.slint`). A click
/// on the Diagram's index wheel calls it (`facet_selection::run_click`), and a click on the
/// background calls it with `-1`.
///
/// `pub(super)` since [`super::tier_list::setup_tier_list_callbacks`] is the one call site
/// that registers it.
pub(super) fn setup_highlight_tooth_callback(ui: &MainWindow, state: &Rc<RefCell<EditorState>>) {
    let state = Rc::clone(state);
    let ui_weak = ui.as_weak();
    ui.global::<EditorModel>()
        .on_highlight_tooth(move |tooth: i32| {
            let (Some(ui), Some(preview_state)) = (ui_weak.upgrade(), auto_solve::preview_state())
            else {
                return;
            };
            #[cfg(feature = "ui-harness")]
            crate::harness_support::note_tooth_highlight();
            let Ok(tooth) = u32::try_from(tooth) else {
                resubmit_facet_overlay(&preview_state, |overlay| overlay.multi_selected.clear());
                return;
            };
            let st = state.borrow();
            let facet_map = facet_map_from_aligned_solve(&ui, &st.design);
            let facet_ids = facets_on_tooth(&facet_map, tooth);
            // Stamped with the numbering of the map the ids came from.
            resubmit_facet_overlay_from_map(
                &preview_state,
                numbering_of_map(&facet_map),
                |overlay| {
                    overlay.multi_selected = facet_ids;
                },
            );
        });
}

/// The ids of the facets cut at the whole tooth `tooth` (`FacetMap::is_on_tooth`): a facet
/// without an index (the table, the culet, a preform plane) is never on a tooth, tooth 0 (or
/// the tooth count, which is the same tooth) included, and a fractional index is on none.
fn facets_on_tooth(facet_map: &FacetMap, tooth: u32) -> Vec<u32> {
    let facet_count = u32::try_from(facet_map.facet_count()).unwrap_or(u32::MAX);
    (0..facet_count)
        .filter(|&facet_id| facet_map.is_on_tooth(facet_id as usize, tooth))
        .collect()
}

/// The toast text for a per-facet Remove, Detach or Reattach that [`Design`] refused. A missing
/// position reports the same [`EditError`] shape as an out-of-range tier, but with an index that
/// is in range. Shown as is, that would read "tier index 0 out of range", so this names the tier
/// and the position instead. A real out-of-range tier keeps the error's own text.
///
/// [`Design`]: pleochroma_cut_core::Design
fn facet_edit_error_text(error: &EditError, position: f64) -> String {
    if error.index < error.tier_count {
        format!(
            "Tier #{} has no facet at index position {position}.",
            error.index + 1
        )
    } else {
        error.to_string()
    }
}

/// Per-facet "Remove" deletes one index-wheel occurrence from a tier via
/// [`Design::remove_orbit_member`]. Removing a member of a complete, non-detached orbit also
/// removes the rest of that orbit, so `symmetry_order` never misdescribes `indices`.
///
/// Wired to `EditorModel.facet_remove(int, float)` (declared in `ui/models/editor.slint`; tier
/// index, index-wheel position). The facet chips of
/// `ui/components/editor_inspector/tier_facets_section.slint` call it.
///
/// `pub(super)` for the same reason as [`setup_highlight_tooth_callback`].
pub(super) fn setup_facet_remove_callback(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    preview_state: &Arc<SolidPreviewState>,
    solid_last_solved: &SolidLastSolved,
) {
    let state = Rc::clone(state);
    let render_ctx = Arc::clone(render_ctx);
    let preview_state = Arc::clone(preview_state);
    let solid_last_solved = Arc::clone(solid_last_solved);
    let ui_weak = ui.as_weak();
    ui.global::<EditorModel>()
        .on_facet_remove(move |tier_index: i32, position: f32| {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            let Ok(tier_index) = usize::try_from(tier_index) else {
                return;
            };
            if !crate::gui::editor::drain_pending_edits(&ui) {
                return;
            }
            let mut st = state.borrow_mut();
            let Some(stored_position) = stored_facet_position(&st.design, tier_index, position)
            else {
                show_toast(&ui, FACET_POSITION_GONE, MessageKind::Error);
                return;
            };
            let position = stored_position;
            let edit = match st.design.remove_orbit_member(tier_index, position) {
                Ok(edit) => edit,
                Err(e) => {
                    show_toast(&ui, &facet_edit_error_text(&e, position), MessageKind::Error);
                    return;
                }
            };
            match st.apply(edit) {
                Ok(()) => {
                    refresh_editor_panel_stale(
                        &ui,
                        &render_ctx,
                        &st,
                        &BTreeSet::from([tier_index]),
                    );
                    submit_preview_replan(
                        &ui,
                        &render_ctx,
                        &preview_state,
                        &solid_last_solved,
                        &st,
                        BTreeSet::from([tier_index]),
                        false,
                    );
                }
                Err(e) => show_toast(&ui, &e.to_string(), MessageKind::Error),
            }
        });
}

/// Per-facet "Detach"/"Reattach" toggle for ONE index-wheel occurrence. It is the per-facet
/// counterpart of the tier row's whole-tier button, via
/// [`Design::detach_orbit_member`] and [`Design::reattach_orbit_member`]. The direction is
/// picked by whether `position` is already in the tier's `detached` list.
///
/// Wired to `EditorModel.facet_toggle_detach(int, float)` (declared in `ui/models/editor.slint`).
/// The facet chips of `ui/components/editor_inspector/tier_facets_section.slint` call it, as
/// they call [`setup_facet_remove_callback`].
///
/// `pub(super)` for the same reason as [`setup_highlight_tooth_callback`].
pub(super) fn setup_facet_toggle_detach_callback(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    preview_state: &Arc<SolidPreviewState>,
    solid_last_solved: &SolidLastSolved,
) {
    let state = Rc::clone(state);
    let render_ctx = Arc::clone(render_ctx);
    let preview_state = Arc::clone(preview_state);
    let solid_last_solved = Arc::clone(solid_last_solved);
    let ui_weak = ui.as_weak();
    ui.global::<EditorModel>()
        .on_facet_toggle_detach(move |tier_index: i32, position: f32| {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            let Ok(tier_index) = usize::try_from(tier_index) else {
                return;
            };
            if !crate::gui::editor::drain_pending_edits(&ui) {
                return;
            }
            let mut st = state.borrow_mut();
            let Some(stored_position) = stored_facet_position(&st.design, tier_index, position)
            else {
                show_toast(&ui, FACET_POSITION_GONE, MessageKind::Error);
                return;
            };
            let position = stored_position;
            let Some(tier) = st.design.tiers.get(tier_index) else {
                return;
            };
            let edit_result = if tier.detached.contains(&position) {
                st.design.reattach_orbit_member(tier_index, position)
            } else {
                st.design.detach_orbit_member(tier_index, position)
            };
            let edit = match edit_result {
                Ok(edit) => edit,
                Err(e) => {
                    show_toast(&ui, &facet_edit_error_text(&e, position), MessageKind::Error);
                    return;
                }
            };
            match st.apply(edit) {
                Ok(()) => {
                    refresh_editor_panel_stale(
                        &ui,
                        &render_ctx,
                        &st,
                        &BTreeSet::from([tier_index]),
                    );
                    submit_preview_replan(
                        &ui,
                        &render_ctx,
                        &preview_state,
                        &solid_last_solved,
                        &st,
                        BTreeSet::from([tier_index]),
                        false,
                    );
                }
                Err(e) => show_toast(&ui, &e.to_string(), MessageKind::Error),
            }
        });
}

/// Per-facet "Add" adds one index-wheel occurrence to tier `tier` via
/// [`Design::add_orbit_member`]. The addition expands to the full symmetry orbit, so no
/// half-populated orbit unit is left behind. `position` is used as it was typed.
///
/// The edit behind the "+ Add" box of the Tier tab (`TierTableModel.add_facet`), drawn by
/// `ui/components/editor_inspector/tier_facets_section.slint`. Says whether the edit was made;
/// a refusal is on screen, except for a negative `tier`.
pub(in crate::gui::editor) fn add_facet(
    ui: &MainWindow,
    ports: &TierEditPorts,
    tier: i32,
    position: f64,
) -> bool {
    let Ok(tier_index) = usize::try_from(tier) else {
        return false;
    };
    if !crate::gui::editor::drain_pending_edits(ui) {
        return false;
    }
    let Ok(mut st) = ports.state.try_borrow_mut() else {
        show_toast(ui, BUSY_EDIT_TEXT, MessageKind::Warning);
        return false;
    };
    // A symmetry order that does not divide the gear puts the added facets between the
    // teeth of the index wheel; the sentence follows the edit.
    let step_warning = st.orbit_step_warning();
    match st
        .design
        .add_orbit_member(tier_index, position)
        .and_then(|edit| st.apply(edit))
    {
        Ok(()) => {
            if let Some(sentence) = step_warning {
                show_toast(ui, sentence, MessageKind::Warning);
            }
            refresh_tier(ui, ports, &st, tier_index);
            true
        }
        Err(error) => {
            show_toast(ui, &error.to_string(), MessageKind::Error);
            false
        }
    }
}

/// Pushes the panel and replans the preview after an edit of tier `tier_index`.
fn refresh_tier(ui: &MainWindow, ports: &TierEditPorts, st: &EditorState, tier_index: usize) {
    refresh_editor_panel_stale(ui, &ports.render_ctx, st, &BTreeSet::from([tier_index]));
    submit_preview_replan(
        ui,
        &ports.render_ctx,
        &ports.preview_state,
        &ports.solid_last_solved,
        st,
        BTreeSet::from([tier_index]),
        false,
    );
}

/// Tier-wide "Rotate" rotates every index-wheel position in tier `tier` (both `indices` and
/// `detached`) by `teeth` around the gear, via [`Design::rotate_indices`]. `teeth` is used as
/// it was typed, signed by the button.
///
/// The edit behind the Rotate Up and Rotate Down buttons beside the teeth box
/// (`TierTableModel.rotate_tier`), drawn by
/// `ui/components/editor_inspector/tier_facets_section.slint`. Says whether the edit was made;
/// a refusal is on screen, except for a negative `tier`.
pub(in crate::gui::editor) fn rotate_tier(
    ui: &MainWindow,
    ports: &TierEditPorts,
    tier: i32,
    teeth: f64,
) -> bool {
    let Ok(tier_index) = usize::try_from(tier) else {
        return false;
    };
    if !crate::gui::editor::drain_pending_edits(ui) {
        return false;
    }
    let Ok(mut st) = ports.state.try_borrow_mut() else {
        show_toast(ui, BUSY_EDIT_TEXT, MessageKind::Warning);
        return false;
    };
    match st
        .design
        .rotate_indices(tier_index, teeth)
        .and_then(|edit| st.apply(edit))
    {
        Ok(()) => {
            refresh_tier(ui, ports, &st, tier_index);
            true
        }
        Err(error) => {
            show_toast(ui, &error.to_string(), MessageKind::Error);
            false
        }
    }
}

/// Tier-wide "Mirror" mirrors every index-wheel position in
/// the tier at `tier_index` (both `indices` and `detached`) to the other side of the
/// symmetry axis, via [`Design::mirror_indices`].
///
/// Wired to `EditorModel.tier_mirror_indices(int)` (declared in `ui/models/editor.slint`). The
/// Mirror button of `ui/components/editor_inspector/tier_facets_section.slint` calls it.
///
/// `pub(super)` for the same reason as [`setup_highlight_tooth_callback`] above.
pub(super) fn setup_tier_mirror_indices_callback(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    preview_state: &Arc<SolidPreviewState>,
    solid_last_solved: &SolidLastSolved,
) {
    let state = Rc::clone(state);
    let render_ctx = Arc::clone(render_ctx);
    let preview_state = Arc::clone(preview_state);
    let solid_last_solved = Arc::clone(solid_last_solved);
    let ui_weak = ui.as_weak();
    ui.global::<EditorModel>()
        .on_tier_mirror_indices(move |tier_index: i32| {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            if !crate::gui::editor::drain_pending_edits(&ui) {
                return;
            }
            let Ok(tier_index) = usize::try_from(tier_index) else {
                return;
            };
            let mut st = state.borrow_mut();
            // Goes through the shared session (`EditorSession::mirror_indices`).
            match st.mirror_indices(tier_index) {
                Ok(_) => {
                    refresh_editor_panel_stale(
                        &ui,
                        &render_ctx,
                        &st,
                        &BTreeSet::from([tier_index]),
                    );
                    submit_preview_replan(
                        &ui,
                        &render_ctx,
                        &preview_state,
                        &solid_last_solved,
                        &st,
                        BTreeSet::from([tier_index]),
                        false,
                    );
                }
                Err(e) => show_toast(&ui, &e.to_string(), MessageKind::Error),
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma_cut_core::{AlignedMasts, Design};

    /// A click on tooth 0, written as the tooth count too, lights only the facets cut at that
    /// tooth: the table, the culet and the preform planes have no index and are never in it.
    #[test]
    fn tooth_zero_selects_only_facets_cut_at_that_tooth() {
        let design = Design::concave_fixture();
        let solved = design.solve().expect("the fixture solves");
        let masts = AlignedMasts::new(&design, &solved).expect("aligned");
        let map = FacetMap::from_design(&design, &masts);
        let teeth = design.meta.gear_teeth_abs();

        let mut any_tooth_has_facets = false;
        for tooth in 0..=teeth {
            let ids = facets_on_tooth(&map, tooth);
            any_tooth_has_facets |= !ids.is_empty();
            for id in ids {
                let position = map
                    .index_on_gear(id as usize)
                    .expect("a facet on a tooth has an index");
                assert!((position - f64::from(tooth % teeth)).abs() < 1e-6);
                assert!(map.tier_of(id as usize).is_some(), "no preform plane");
                assert!(!map.is_preform_facet(id as usize));
            }
        }
        assert!(any_tooth_has_facets, "the fixture has indexed facets");
        assert_eq!(
            facets_on_tooth(&map, 0),
            facets_on_tooth(&map, teeth),
            "the tooth count is tooth 0"
        );
        // Every facet without an index is on no tooth at all.
        let on_some: BTreeSet<u32> = (0..=teeth)
            .flat_map(|tooth| facets_on_tooth(&map, tooth))
            .collect();
        for id in 0..map.facet_count() {
            if map.index_on_gear(id).is_none() {
                assert!(!on_some.contains(&u32::try_from(id).expect("fits")));
            }
        }
    }

    #[test]
    fn a_missing_position_names_the_tier_and_the_position() {
        let error = EditError::at(0, 8);
        assert_eq!(
            facet_edit_error_text(&error, 24.0),
            "Tier #1 has no facet at index position 24."
        );
    }

    #[test]
    fn an_out_of_range_tier_keeps_the_errors_own_text() {
        let error = EditError::at(9, 8);
        assert_eq!(
            facet_edit_error_text(&error, 24.0),
            "tier index 9 out of range (the design has 8 tier(s))"
        );
    }
}
