//! The tier list's multi-select: Ctrl+click toggle and Shift+click range-select.

use std::{cell::RefCell, collections::BTreeSet, rc::Rc};

use slint::ComponentHandle;

use super::facet_overlay::{
    facet_map_from_aligned_solve, resubmit_facet_overlay, resubmit_facet_overlay_from_map,
};
use crate::{
    EditorModel, MainWindow, OptimizeModel,
    gui::{
        editor::{
            auto_solve,
            state::EditorState,
            view::{RowMarks, refresh_row_marks},
        },
        solid_preview::{facet_map::FacetMap, preview_state::FacetOverlay},
        tutorial_events::raise,
    },
};
use pleochroma_editor::guide::TIERS_MULTI_SELECTED;
use pleochroma_solid::preview::numbering_of_map;

/// Ticks or unticks `index` in `group`; `false` when there is nothing to do: no flat tier, or
/// it is so already.
fn set_tick(group: &mut BTreeSet<usize>, flat_tiers: usize, index: usize, ticked: bool) -> bool {
    if index >= flat_tiers {
        return false;
    }
    if ticked {
        group.insert(index)
    } else {
        group.remove(&index)
    }
}

/// Puts the tick of the flat tier `index` to `ticked` and shows the group when it changed.
fn set_ticked(ui: &MainWindow, state: &RefCell<EditorState>, index: usize, ticked: bool) {
    let changed = {
        let mut st = state.borrow_mut();
        let flat_tiers = st.design.tiers.len();
        set_tick(&mut st.multi_selected, flat_tiers, index, ticked)
    };
    if changed {
        push_multi_selection(ui, state);
    }
}

/// Registers the tier list's Ctrl+click (`toggle_multi_select`, one row in or out of
/// [`EditorState::multi_selected`]) and the row menu's `set_multi_select`; both show the group
/// ([`push_multi_selection`]).
/// It does not call [`refresh_editor_panel_stale`]: a highlight changes nothing in `Design`,
/// so the validation banner must not turn "Not solved".
pub(in crate::gui::editor) fn setup_toggle_multi_select_callback(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
) {
    // Wired from this call site, which already receives `state`.
    setup_select_tier_range_callback(ui, state);

    let ui_weak = ui.as_weak();
    ui.global::<EditorModel>().on_set_multi_select({
        let state = Rc::clone(state);
        let ui_weak = ui_weak.clone();
        move |index: i32, ticked: bool| {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            let Ok(index) = usize::try_from(index) else {
                return;
            };
            set_ticked(&ui, &state, index, ticked);
        }
    });

    let state = Rc::clone(state);
    ui.global::<EditorModel>()
        .on_toggle_multi_select(move |index: i32| {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            let Ok(index) = usize::try_from(index) else {
                return;
            };
            let ticked = state.borrow().multi_selected.contains(&index);
            set_ticked(&ui, &state, index, !ticked);
        });
}

/// Shows the group of `state` everywhere: the rows, the count, the facets on the stone, the
/// Optimize tab's "Only Selected Tiers" and the running guide. Call it with the state released:
/// the pushes run Slint code that borrows the state again.
pub(super) fn push_multi_selection(ui: &MainWindow, state: &RefCell<EditorState>) {
    let (marks, count, lit) = {
        let st = state.borrow();
        // The facet ids are built against the last solve's masts, and stamped with the
        // numbering of the map they came from. Without ids there is nothing of that map to
        // stamp: the overlay keeps the drawn numbering, and so whatever else is lit.
        let lit = auto_solve::preview_state().map(|preview_state| {
            let map = facet_map_from_aligned_solve(ui, &st.design);
            let facet_ids = group_facets(&map, &st.multi_selected);
            let numbering = (!facet_ids.is_empty()).then(|| numbering_of_map(&map));
            (preview_state, numbering, facet_ids)
        });
        (RowMarks::of(&st), st.multi_selected.len(), lit)
    };
    refresh_row_marks(ui, &marks);
    if let Some((preview_state, numbering, facet_ids)) = lit {
        let light = |overlay: &mut FacetOverlay| overlay.multi_selected = facet_ids;
        match numbering {
            Some(numbering) => {
                resubmit_facet_overlay_from_map(&preview_state, numbering, light);
            }
            None => resubmit_facet_overlay(&preview_state, light),
        }
    }
    ui.global::<OptimizeModel>().invoke_settings_edited();
    report_group(ui, count);
}

/// The ids of the facets of every tier in `group`, tier by tier, so the group is visible in 3D
/// too and not only as a row border.
fn group_facets(map: &FacetMap, group: &BTreeSet<usize>) -> Vec<u32> {
    group
        .iter()
        .flat_map(|&tier_index| map.facets_of_tier(tier_index).iter().copied())
        .collect()
}

/// Tells the running guide that a group of `count` tiers is now ticked, once it holds two or
/// more (the multi-select tutorial waits for that). Called with the editor state released, so
/// the guide can re-check its step straight away.
fn report_group(ui: &MainWindow, count: usize) {
    if count >= 2 {
        raise(ui, TIERS_MULTI_SELECTED);
    }
}

/// The tier list's Shift+click: replaces [`EditorState::multi_selected`] with every tier index
/// from the selection anchor (`EditorModel.selected_tier_index`) to `index`, both included.
/// Unlike Ctrl+click, which flips one row, Shift+click always replaces the whole set, as in
/// spreadsheets. The row handler (`tier_table_row.slint`) checks Shift before Ctrl.
///
/// No anchor yet (`selected_tier_index < 0` -- a brand-new design, before any row
/// has ever been selected) falls back to a single-row selection of `index`: there
/// is nothing sensible to range from.
///
/// Shows the new group through [`push_multi_selection`], as Ctrl+click and "Clear" do, and is
/// registered from [`setup_toggle_multi_select_callback`].
fn setup_select_tier_range_callback(ui: &MainWindow, state: &Rc<RefCell<EditorState>>) {
    let state = Rc::clone(state);
    let ui_weak = ui.as_weak();
    ui.global::<EditorModel>()
        .on_select_tier_range(move |index: i32| {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            let Ok(index) = usize::try_from(index) else {
                return;
            };
            // A selected CONCAVE row (a position past the flat tiers) is no anchor: the
            // multi-select group is a flat-tier selection, so the range starts at the
            // clicked row instead of sweeping across rows it cannot contain.
            let flat_count = state.borrow().design.tiers.len();
            let anchor = usize::try_from(ui.global::<EditorModel>().get_selected_tier_index())
                .ok()
                .filter(|&selected| selected < flat_count)
                .unwrap_or(index);
            let (lo, hi) = if anchor <= index {
                (anchor, index)
            } else {
                (index, anchor)
            };
            state.borrow_mut().multi_selected = (lo..=hi).collect();
            push_multi_selection(&ui, &state);
        });
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use pleochroma::geometry::meet_solver::MeetConstraint;
    use pleochroma_cut_core::{ConstraintTier, Edit};
    use pleochroma_cut_ui_units::{Calls, on_ui_thread};
    use pleochroma_solid::live_update::CutLimit;
    use slint::Model;

    use super::{
        super::{
            facet_overlay::facet_map_for_limit, tier_crud::setup_clear_multi_select_callback,
        },
        *,
    };
    use crate::{
        GuideModel,
        gui::{
            editor::{
                activity::ActivityRegistry,
                callbacks::test_window::{TestWindow, round_brilliant},
                state::{push_tiers, tier_items, tier_items_stale_with_last_solved},
            },
            solid_preview::facet_selection::{cached_overlay, note_drawn_numbering},
        },
    };

    /// Puts the rows of the window's design on the table and wires the three handlers.
    fn wired(window: &TestWindow) {
        let design = window.state.borrow().design.clone();
        push_tiers(
            &window.ui,
            tier_items(&design, design.effective_refractive_index()),
        );
        setup_toggle_multi_select_callback(&window.ui, &window.state);
        setup_clear_multi_select_callback(&window.ui, &window.state);
    }

    /// The tier indices of the rows the table marks.
    fn marked(window: &TestWindow) -> Vec<i32> {
        window
            .ui
            .global::<EditorModel>()
            .get_tiers()
            .iter()
            .filter(|row| row.multi_selected)
            .map(|row| row.index)
            .collect()
    }

    #[test]
    fn a_tick_is_set_and_not_toggled() {
        let mut group = BTreeSet::from([1, 2]);
        let rows: [(usize, bool, bool, &[usize]); 6] = [
            (1, false, true, &[2]),
            (1, false, false, &[2]),
            (4, true, true, &[2, 4]),
            (4, true, false, &[2, 4]),
            (5, true, false, &[2, 4]),
            (5, false, false, &[2, 4]),
        ];
        for (index, ticked, changed, after) in rows {
            assert_eq!(set_tick(&mut group, 5, index, ticked), changed, "{index} {ticked}");
            assert_eq!(group.iter().copied().collect::<Vec<_>>(), after);
        }
    }

    #[test]
    fn the_tick_callbacks_change_the_group_and_the_rows() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            let state = Rc::new(RefCell::new(EditorState::fresh()));
            for index in 0..3 {
                let tier = ConstraintTier {
                    angle_deg: -40.0,
                    name: format!("P{index}"),
                    indices: Vec::new(),
                    constraint: MeetConstraint::ScaleReference(0.5),
                    imported_meet: None,
                    original_notes: None,
                    detached: Vec::new(),
                };
                state
                    .borrow_mut()
                    .apply(Edit::AddTier { index, tier })
                    .expect("a tier adds");
            }
            let rows = tier_items_stale_with_last_solved(
                &state.borrow().design,
                1.54,
                None,
                &BTreeSet::new(),
            );
            push_tiers(&ui, rows);
            setup_toggle_multi_select_callback(&ui, &state);
            let told = Calls::<()>::default();
            let sink = told.sink();
            ui.global::<OptimizeModel>()
                .on_settings_edited(move || sink(()));
            let model = ui.global::<EditorModel>();
            let count = || model.get_multi_selected_count();

            model.invoke_set_multi_select(1, true);
            assert_eq!(count(), 1);
            assert!(model.get_tiers().row_data(1).expect("row 1").multi_selected);
            model.invoke_set_multi_select(1, true);
            assert_eq!(count(), 1);
            model.invoke_set_multi_select(-1, true);
            assert_eq!(count(), 1);
            model.invoke_set_multi_select(9, true);
            assert_eq!(count(), 1);
            model.invoke_set_multi_select(1, false);
            assert_eq!(count(), 0);
            model.invoke_toggle_multi_select(0);
            assert_eq!(count(), 1);
            assert_eq!(told.take().len(), 3);
            crate::gui::window_local::release_all();
        });
    }

    #[test]
    fn every_change_of_the_group_is_told_everywhere() {
        on_ui_thread(|| {
            crate::gui::window_local::release_all();
            let window = TestWindow::on(round_brilliant());
            wired(&window);
            // Each note says whether the state was free when the Optimize tab was told.
            let told = Rc::new(RefCell::new(Vec::new()));
            window.ui.global::<OptimizeModel>().on_settings_edited({
                let (told, state) = (Rc::clone(&told), Rc::clone(&window.state));
                move || {
                    let free = state.try_borrow_mut().is_ok();
                    told.borrow_mut().push(free);
                }
            });
            let events = Rc::new(Cell::new(0_usize));
            let guide = window.ui.global::<GuideModel>();
            guide.set_open(true);
            guide.on_event({
                let events = Rc::clone(&events);
                move |name| {
                    if name.as_str() == TIERS_MULTI_SELECTED {
                        events.set(events.get() + 1);
                    }
                }
            });
            let model = window.ui.global::<EditorModel>();
            let seen = || (model.get_multi_selected_count(), marked(&window));

            model.invoke_toggle_multi_select(1);
            assert_eq!(seen(), (1, vec![1]));
            model.invoke_toggle_multi_select(2);
            assert_eq!(seen(), (2, vec![1, 2]));
            model.invoke_toggle_multi_select(2);
            assert_eq!(seen(), (1, vec![1]));
            model.invoke_toggle_multi_select(-1);
            assert_eq!(seen(), (1, vec![1]));
            model.set_selected_tier_index(0);
            model.invoke_select_tier_range(2);
            assert_eq!(seen(), (3, vec![0, 1, 2]));
            model.invoke_clear_multi_select();
            assert_eq!(seen(), (0, Vec::new()));
            model.invoke_clear_multi_select();
            assert_eq!(seen(), (0, Vec::new()));

            assert_eq!(*told.borrow(), [true; 5]);
            assert_eq!(events.get(), 2);
            crate::gui::window_local::release_all();
        });
    }

    #[test]
    fn a_group_without_facet_ids_keeps_the_hovered_facet() {
        on_ui_thread(|| {
            crate::gui::window_local::release_all();
            let window = TestWindow::on(round_brilliant());
            wired(&window);
            auto_solve::init(
                &window.preview_state,
                &window.solid_last_solved,
                &window.render_ctx,
                &ActivityRegistry::new(&window.ui),
            );
            // No solve is cached, so the editor's own facet map numbers nothing.
            note_drawn_numbering(1);
            resubmit_facet_overlay(&window.preview_state, |overlay| overlay.hovered = Some(3));
            let model = window.ui.global::<EditorModel>();
            let kept = || {
                let overlay = cached_overlay();
                assert_eq!(overlay.multi_selected, [] as [u32; 0]);
                (overlay.hovered, overlay.numbering)
            };

            model.invoke_toggle_multi_select(1);
            assert_eq!(kept(), (Some(3), Some(1)));
            model.invoke_clear_multi_select();
            assert_eq!(kept(), (Some(3), Some(1)));
            crate::gui::window_local::release_all();
        });
    }

    #[test]
    fn ticking_one_by_one_and_a_range_give_the_same_group() {
        on_ui_thread(|| {
            crate::gui::window_local::release_all();
            let window = TestWindow::on(round_brilliant());
            wired(&window);
            auto_solve::init(
                &window.preview_state,
                &window.solid_last_solved,
                &window.render_ctx,
                &ActivityRegistry::new(&window.ui),
            );
            let design = window.state.borrow().design.clone();
            let solved = design.solve().expect("the design solves");
            let map = facet_map_for_limit(&design, &solved, CutLimit::Finished);
            let model = window.ui.global::<EditorModel>();
            let seen = || {
                let group = window.state.borrow().multi_selected.clone();
                let facets = group_facets(&map, &group);
                (group, marked(&window), facets)
            };
            let range = |anchor: i32, to: i32| {
                model.invoke_clear_multi_select();
                model.set_selected_tier_index(anchor);
                model.invoke_select_tier_range(to);
                seen()
            };

            for row in 0..3 {
                model.invoke_toggle_multi_select(row);
            }
            let ticked = seen();
            let facets: Vec<u32> = (0..3)
                .flat_map(|tier| map.facets_of_tier(tier).to_vec())
                .collect();
            assert_ne!(facets, [] as [u32; 0]);
            assert_eq!(
                ticked,
                (BTreeSet::from([0, 1, 2]), vec![0, 1, 2], facets)
            );
            assert_eq!(range(0, 2), ticked);
            assert_eq!(range(2, 0), ticked);

            // No anchor, and the place of a concave row behind the flat tiers.
            let flat_count = i32::try_from(design.tiers.len()).expect("a few tiers");
            for anchor in [-1, flat_count] {
                let (group, rows, _) = range(anchor, 1);
                assert_eq!((group, rows), (BTreeSet::from([1]), vec![1]), "{anchor}");
            }

            assert_eq!(group_facets(&map, &BTreeSet::new()), [] as [u32; 0]);
            assert_eq!(group_facets(&FacetMap::default(), &ticked.0), [] as [u32; 0]);
            crate::gui::window_local::release_all();
        });
    }
}
