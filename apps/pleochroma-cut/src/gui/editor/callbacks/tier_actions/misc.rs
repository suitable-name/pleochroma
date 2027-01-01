//! Small standalone callbacks (tier filter, anchor-explainer dismiss) and the
//! selection-index bookkeeping helpers shared across this module group.

use std::sync::{Arc, Mutex};

use slint::{ComponentHandle, ModelRc, SharedString};

use crate::{
    EditorModel, EditorTierItem, MainWindow,
    bridge::render_thread::RenderContext,
    gui::{
        editor::{
            state::{EditorState, tier_matches_filter},
            view::{SolidLastSolved, refresh_editor_panel_stale, submit_preview_replan},
        },
        model_sync::tracked_rows,
        solid_preview::preview_state::SolidPreviewState,
    },
};

/// The refresh after an edit of the stone's size (girdle width, preform): the rows whose masts
/// it can move lose their readings ([`pleochroma_cut_core::Design::tiers_moved_by_size`]), and
/// the picture is planned again.
pub(super) fn refresh_after_size_edit(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    preview_state: &Arc<SolidPreviewState>,
    solid_last_solved: &SolidLastSolved,
    st: &EditorState,
) {
    let moved = st.design.tiers_moved_by_size();
    refresh_editor_panel_stale(ui, render_ctx, st, &moved);
    submit_preview_replan(
        ui,
        render_ctx,
        preview_state,
        solid_last_solved,
        st,
        moved,
        false,
    );
}

/// The tier list's filter box asks Rust whether one row matches, because Slint's
/// `string` type has no substring test. A `pure` callback, so the table can call it
/// straight from a per-row binding.
pub(in crate::gui::editor) fn setup_tier_filter_callback(ui: &MainWindow) {
    ui.global::<EditorModel>().on_tier_matches_filter(
        |haystack: SharedString, filter: SharedString| tier_matches_filter(&haystack, &filter),
    );
    ui.global::<EditorModel>().on_tier_name_taken(
        |tiers: ModelRc<EditorTierItem>, name: SharedString| {
            tier_name_taken(&tracked_rows(&tiers), &name)
        },
    );
}

/// Whether one of `tiers` is already named `name` (any ASCII case; a `/`-joined tier name holds
/// several names, each one counts) -- the rule `parse_tier_form` refuses a save by.
fn tier_name_taken(tiers: &[EditorTierItem], name: &str) -> bool {
    let name = name.trim();
    !name.is_empty()
        && tiers.iter().any(|tier| {
            tier.name
                .split('/')
                .map(str::trim)
                .any(|existing| existing.eq_ignore_ascii_case(name))
        })
}

/// The anchor explainer card's "Got it" and "Don't show again" buttons. "Don't show again" also
/// persists the suppression (`state::anchor_explainer_suppress_permanently`, under the key
/// `"anchor_explainer"` in `AppSettings::suppressed_confirmations`), so
/// `state::should_open_anchor_explainer` never reopens the card.
pub(in crate::gui::editor) fn setup_anchor_explainer_dismiss_callback(ui: &MainWindow) {
    let ui_weak = ui.as_weak();
    ui.global::<EditorModel>()
        .on_anchor_explainer_dismiss(move |dont_show_again: bool| {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            ui.global::<EditorModel>().set_anchor_explainer_open(false);
            if dont_show_again {
                crate::gui::editor::state::anchor_explainer_suppress_permanently();
            }
        });
}

/// Bumps `EditorModel.form_reset_pulse`. A plain increment, not a flag, makes `EditorView`'s
/// watcher fire even when `selected_tier_index` is already `-1` and setting it again would raise
/// no `changed` (see `ui/models/editor.slint`). For the tier form only; another design is
/// announced by `design_moved`.
pub(super) fn bump_form_reset_pulse(ui: &MainWindow) {
    let pulse = ui.global::<EditorModel>().get_form_reset_pulse();
    ui.global::<EditorModel>()
        .set_form_reset_pulse(pulse.wrapping_add(1));
}

/// Adjusts `EditorModel.selected_tier_index` after [`Edit::RemoveTier`] removed the tier at
/// `removed_index`, which shifts every later tier down by one. A selection on the removed tier is
/// cleared, and [`bump_form_reset_pulse`] blanks the form even when it was already `-1`. A
/// selection past the removed tier moves down by one to follow its tier. Anything below it is
/// left alone.
pub(super) fn adjust_selection_after_remove(ui: &MainWindow, removed_index: i32) {
    let selected = ui.global::<EditorModel>().get_selected_tier_index();
    if selected == removed_index {
        ui.global::<EditorModel>().set_selected_tier_index(-1);
        bump_form_reset_pulse(ui);
    } else if selected > removed_index {
        ui.global::<EditorModel>()
            .set_selected_tier_index(selected - 1);
    }
}

/// Clamps `EditorModel.selected_tier_index` after an undo or redo to `tier_count`: the table
/// rows after the replay, flat plus concave tiers. Unlike [`adjust_selection_after_remove`], an
/// undo or redo can change the count by any amount, so there is no shift to preserve. An index
/// that no longer names a tier is cleared, with the same [`bump_form_reset_pulse`] guarantee.
///
/// An in-range selection needs no pulse: the no-solve panel refresh just before
/// (`view::refresh_editor_panel_stale`) already re-seeded the form from the replayed design.
pub(super) fn clamp_selection_to_tier_count(ui: &MainWindow, tier_count: usize) {
    let selected = ui.global::<EditorModel>().get_selected_tier_index();
    let out_of_range = usize::try_from(selected).is_ok_and(|index| index >= tier_count);
    if out_of_range {
        ui.global::<EditorModel>().set_selected_tier_index(-1);
        bump_form_reset_pulse(ui);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma_cut_ui_units::on_ui_thread;
    use slint::{Model, VecModel, private_unstable_api::re_exports::PropertyTracker};
    use std::rc::Rc;

    /// The tracker stands in for a binding: a rename in the same list marks it dirty.
    #[test]
    fn a_binding_that_asks_for_a_tier_name_hears_of_a_rename() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            setup_tier_filter_callback(&ui);
            let named = |name: &str| EditorTierItem {
                name: name.into(),
                ..EditorTierItem::default()
            };
            let rows = Rc::new(VecModel::from(vec![named("P1"), named("C1")]));
            let list = || ModelRc::from(Rc::clone(&rows));
            let tracker = Box::pin(<PropertyTracker>::default());
            let model = ui.global::<EditorModel>();
            let taken = || {
                tracker
                    .as_ref()
                    .evaluate(|| model.invoke_tier_name_taken(list(), "G1".into()))
            };

            assert!(!taken());
            rows.set_row_data(1, named("G1"));
            assert!(tracker.is_dirty());
            assert!(taken());
        });
    }

    #[test]
    fn a_tier_name_is_taken_in_any_case_and_inside_a_joined_name() {
        let rows = ["P1", "Table", "A / B"].map(|name| EditorTierItem {
            name: name.into(),
            ..EditorTierItem::default()
        });
        let cases = [
            ("table", true),
            (" Table ", true),
            ("B", true),
            ("a", true),
            ("C", false),
            ("", false),
            ("  ", false),
        ];
        for (name, taken) in cases {
            assert_eq!(tier_name_taken(&rows, name), taken, "{name:?}");
        }
        assert!(!tier_name_taken(&[], "Table"));
    }
}
