//! The detail page's actions: opening, stepping and closing it, and the one end of every action
//! that changes the shown cards or the selection.
//!
//! Whether the page is open is [`PanelState::detail_open`] and what is folded on it is
//! [`PanelState::page`], so both windows show the same page.

use super::{
    detail,
    state::{PanelState, with_panel},
    view,
};
use crate::{MainWindow, PathsAlone, PathsModel, PathsSection};
use pleochroma_editor::explore_view::move_selection;
use slint::ComponentHandle;

/// `PathsModel.mode` of a gallery that covers the picture and the dock (the narrow stack).
const COVER: i32 = 1;
/// `PathsModel.mode` of a gallery that fills the whole slot of the picture.
const WHOLE_SLOT: i32 = 2;

/// Whether the gallery hides the picture in `mode`.
const fn covers_the_picture(mode: i32) -> bool {
    matches!(mode, COVER | WHOLE_SLOT)
}

/// Shows the picture alone when the gallery covers it; nothing in split mode, in the window or
/// closed.
pub(super) fn show_picture_alone(ui: &MainWindow, why: PathsAlone, text: &str) {
    let model = ui.global::<PathsModel>();
    if covers_the_picture(model.get_mode()) {
        model.set_alone(why);
        model.set_alone_text(text.into());
    } else {
        model.set_alone(PathsAlone::No);
    }
}

/// "Back to Paths": the gallery stands over the picture again.
pub(super) fn back_to_paths(ui: &MainWindow) {
    ui.global::<PathsModel>().set_alone(PathsAlone::No);
}

/// Ends the bar when it stands for `what`.
pub(super) fn end_alone(ui: &MainWindow, what: PathsAlone) {
    if ui.global::<PathsModel>().get_alone() == what {
        back_to_paths(ui);
    }
}

/// "More": the page of a card. A card that does not exist changes nothing.
pub(super) fn open_detail(ui: &MainWindow, card: i32) {
    if detail::path_for_card(card).is_none() {
        return;
    }
    with_panel(|panel| {
        if let Some(level) = panel.level_mut() {
            level.selected = card;
        }
        panel.detail_open = true;
    });
    cards_changed(ui, false);
}

/// "‹" and "›" on the page: `step` is -1 or 1.
pub(super) fn step_detail(ui: &MainWindow, step: i32) {
    let Some(now) = detail::selected() else {
        return;
    };
    let next = move_selection(i32::try_from(now.card).unwrap_or(-1), now.count, step);
    with_panel(|panel| {
        if let Some(level) = panel.level_mut() {
            level.selected = next;
        }
    });
    cards_changed(ui, false);
}

/// "‹ All Paths": the grid again.
pub(super) fn close_detail(ui: &MainWindow) {
    with_panel(|panel| panel.detail_open = false);
    view::push_all(ui);
}

/// A section's head or the move types link was pressed.
pub(super) fn toggle_section(ui: &MainWindow, section: PathsSection) {
    with_panel(|panel| panel.page.toggle(section));
    view::push_all(ui);
}

/// A segment of the rock maps was picked.
pub(super) fn pick_map_layer(ui: &MainWindow, layer: i32) {
    with_panel(|panel| panel.page.map_layer = layer);
    view::push_all(ui);
}

/// The Tilt Average Range changed: an open page is averaged again.
pub(super) fn range_changed(ui: &MainWindow) {
    cards_changed(ui, true);
}

/// The end of every action that changes the shown cards (`cards`) or the selection alone.
pub(super) fn cards_changed(ui: &MainWindow, cards: bool) {
    if with_panel(PanelState::page_follows) {
        detail::fill(ui);
    }
    if cards {
        view::push_all(ui);
    } else {
        view::push_selection(ui);
    }
}

/// Tests of what the panel refuses, marks and shows alone.
#[cfg(test)]
mod refusal_tests;

#[cfg(test)]
mod tests {
    use super::{
        super::{
            actions::store_result,
            detail::{Part, land},
            light_changed, pictures, pop_out_into,
            staged::{PathsBench, path, result},
            state::{MapPair, PanelState, with_panel},
            view,
        },
        range_changed,
    };
    use crate::{
        MainWindow, PathsModel, PathsSection, ViewportModel,
        bridge::render_thread::RenderContext, gui::editor::state::EditorState,
    };
    use pleochroma::optics::materials::GemMaterial;
    use pleochroma_cut_core::{
        History,
        explore::{ExploreResult, MoveFamily},
    };
    use pleochroma_cut_ui_units::on_ui_thread;
    use pleochroma_editor::{
        EditorSession,
        explore_view::{
            SheetChangeRowView, SheetChangeTag,
            text::{STALE_TEXT, family_title},
        },
    };
    use slint::{ComponentHandle, Model, ModelRc};

    #[test]
    fn the_light_offers_new_pictures_and_takes_the_offer_back() {
        on_ui_thread(|| {
            let bench = PathsBench::new();
            let model = bench.ui.global::<PathsModel>();
            let offered = || model.get_can_refresh_pictures();
            let changed = || bench.quietly(light_changed);

            changed();
            assert!(!offered(), "no shown level");

            // The picture worker is refused, which offers them at once.
            bench.show(1, false);
            assert!(offered());

            pictures::clear();
            changed();
            assert!(!offered());

            RenderContext::lock(&bench.render_ctx).exposure *= 2.0;
            changed();
            assert!(offered());
            changed();
            assert!(offered());

            RenderContext::lock(&bench.render_ctx).exposure /= 2.0;
            changed();
            assert!(!offered());
        });
    }

    /// The main window's own state a callback of the other window must leave alone.
    fn own_state(ui: &MainWindow) -> (bool, bool, bool, String, bool) {
        let main = ui.global::<PathsModel>();
        (
            main.get_active(),
            main.get_run_card_open(),
            main.get_changes_open(),
            main.get_seeds_text().to_string(),
            main.get_keep_meet_points(),
        )
    }

    #[test]
    fn a_click_in_the_window_leaves_the_main_windows_own_state_alone() {
        on_ui_thread(|| {
            let bench = PathsBench::new();
            bench.show(3, false);
            let main = bench.ui.global::<PathsModel>();
            main.set_active(true);
            bench.quietly(|_| main.invoke_pop_out());
            let window = view::window().expect("Pop Out made the window");
            let other = window.global::<PathsModel>();
            main.set_active(false);
            main.set_run_card_open(true);
            main.set_changes_open(false);
            main.set_seeds_text("7".into());
            main.set_keep_meet_points(false);
            other.set_seeds_text("9".into());
            let mine = own_state(&bench.ui);
            let cols = main.get_grid_cols();

            bench.quietly(|_| other.invoke_select(1));
            assert_eq!(own_state(&bench.ui), mine);
            bench.quietly(|_| other.invoke_dismiss(2));
            assert_eq!(own_state(&bench.ui), mine);
            bench.quietly(|_| other.invoke_grid_shape_changed(2));
            assert_eq!(own_state(&bench.ui), mine);
            assert_eq!(main.get_selected(), 1);
            assert_eq!(other.get_selected(), 1);
            assert_eq!(other.get_grid_cols(), 2);
            assert_eq!(main.get_grid_cols(), cols);

            main.set_size(2);
            bench.quietly(|_| main.invoke_size_picked());
            assert_eq!(main.get_seeds_text().as_str(), "");
            assert_eq!(other.get_seeds_text().as_str(), "9");
        });
    }

    /// Whether both instances read the maps folded as `open` says, on the second map layer.
    fn both_hold(bench: &PathsBench, open: bool) {
        let window = view::window().expect("the Paths window exists");
        for model in [
            bench.ui.global::<PathsModel>(),
            window.global::<PathsModel>(),
        ] {
            assert_eq!(model.get_detail_maps_open(), open);
            assert_eq!(model.get_map_layer(), 1);
        }
    }

    /// Whether both instances read the list of the move types as `open` says.
    fn both_list(bench: &PathsBench, open: bool) {
        let window = view::window().expect("the Paths window exists");
        assert_eq!(bench.ui.global::<PathsModel>().get_tried_open(), open);
        assert_eq!(window.global::<PathsModel>().get_tried_open(), open);
    }

    /// Files a first-level result of `paths` paths.
    fn land_result(bench: &PathsBench, paths: u32) {
        let pending = bench.pending();
        let found = ExploreResult {
            paths: (1..=paths)
                .map(|id| path(id, (*pending.design).clone()))
                .collect(),
            ..result()
        };
        bench.quietly(|ui| store_result(ui, &pending, found, GemMaterial::diamond(), 1.0));
    }

    #[test]
    fn a_fold_and_a_map_choice_hold_in_both_windows() {
        on_ui_thread(|| {
            let bench = PathsBench::new();
            bench.show(2, false);
            let main = bench.ui.global::<PathsModel>();
            bench.quietly(|_| main.invoke_pop_out());
            let window = view::window().expect("Pop Out made the window");
            let other = window.global::<PathsModel>();

            bench.quietly(|_| other.invoke_toggle_section(PathsSection::Maps));
            bench.quietly(|_| other.invoke_pick_map_layer(1));
            both_hold(&bench, false);
            bench.quietly(|_| main.invoke_form_edited());
            both_hold(&bench, false);
            with_panel(PanelState::drop_result);
            bench.show(2, false);
            both_hold(&bench, false);

            land_result(&bench, 3);
            both_list(&bench, false);
            both_hold(&bench, false);
            land_result(&bench, 2);
            both_list(&bench, true);
        });
    }

    /// Whether both instances of `PathsModel` hold the flag and the counter expected.
    fn both_read(bench: &PathsBench, open: bool, counter: &str) {
        let window = view::window().expect("the Paths window exists");
        for model in [
            bench.ui.global::<PathsModel>(),
            window.global::<PathsModel>(),
        ] {
            assert_eq!(model.get_detail_open(), open);
            if open {
                assert_eq!(model.get_detail_counter().as_str(), counter);
            }
        }
        assert_eq!(with_panel(|panel| panel.detail_open), open);
    }

    /// The selected card of the shown level.
    fn selected() -> i32 {
        with_panel(|panel| panel.level().map_or(-1, |level| level.selected))
    }

    #[test]
    fn the_page_is_open_in_both_windows_or_in_none() {
        on_ui_thread(|| {
            let bench = PathsBench::new();
            bench.show(2, false);
            bench.quietly(|ui| ui.global::<PathsModel>().invoke_pop_out());
            let window = view::window().expect("Pop Out made the window");
            let other = window.global::<PathsModel>();

            bench.quietly(|_| other.invoke_open_detail(0));
            both_read(&bench, true, "1 of 2");

            bench.quietly(|ui| ui.global::<PathsModel>().invoke_select(1));
            both_read(&bench, true, "2 of 2");

            // "›" stays at the last card, "‹" moves back.
            bench.quietly(|_| other.invoke_next_path());
            both_read(&bench, true, "2 of 2");
            bench.quietly(|_| other.invoke_previous_path());
            both_read(&bench, true, "1 of 2");
            bench.quietly(|_| other.invoke_next_path());

            bench.quietly(|_| other.invoke_close_detail());
            both_read(&bench, false, "");
            assert_eq!(selected(), 1);

            bench.quietly(|ui| ui.global::<PathsModel>().invoke_open_detail(7));
            both_read(&bench, false, "");
            assert_eq!(selected(), 1);

            // Without a selected card there is nothing to step from.
            with_panel(|panel| {
                if let Some(level) = panel.level_mut() {
                    level.selected = -1;
                }
            });
            bench.quietly(|_| other.invoke_next_path());
            assert_eq!(selected(), -1);
        });
    }

    #[test]
    fn a_changed_tilt_range_refills_an_open_page_only() {
        on_ui_thread(|| {
            let bench = PathsBench::new();
            bench.show(2, false);
            bench.quietly(|ui| ui.global::<PathsModel>().invoke_pop_out());
            let window = view::window().expect("Pop Out made the window");
            let other = window.global::<PathsModel>();
            bench.quietly(|_| other.invoke_open_detail(0));

            other.set_detail_groups(ModelRc::default());
            bench.quietly(range_changed);
            let groups = other.get_detail_groups();
            let first = groups.row_data(0).expect("the page was filled again");
            assert_eq!(first.title.as_str(), "Table up");

            bench.quietly(|_| other.invoke_close_detail());
            other.set_detail_groups(ModelRc::default());
            bench.quietly(range_changed);
            assert_eq!(other.get_detail_groups().row_count(), 0);
        });
    }

    /// The path's "Brilliance" in the page's "Table up" group: whose body the page holds.
    fn shown(ui: &MainWindow) -> String {
        let groups = ui.global::<PathsModel>().get_detail_groups();
        let group = groups
            .iter()
            .find(|group| group.title.as_str() == "Table up")
            .expect("the Table up group");
        let row = group
            .rows
            .iter()
            .find(|row| row.label.as_str() == "Brilliance")
            .expect("the Brilliance row");
        row.path.to_string()
    }

    /// Whether the page's flag is closed in the model and in the panel.
    fn page_is_closed(ui: &MainWindow) {
        assert!(!ui.global::<PathsModel>().get_detail_open());
        assert!(!with_panel(|panel| panel.detail_open));
    }

    #[test]
    fn the_page_shows_the_path_its_title_names() {
        on_ui_thread(|| {
            let bench = PathsBench::new();
            bench.show(3, false);
            let model = bench.ui.global::<PathsModel>();
            bench.quietly(|_| model.invoke_open_detail(1));

            bench.quietly(|_| model.invoke_dismiss(1));
            assert_eq!(model.get_detail_counter().as_str(), "2 of 2");
            assert!(shown(&bench.ui).starts_with("83"), "{}", shown(&bench.ui));
            let card = usize::try_from(model.get_selected()).expect("a card is selected");
            let card = model.get_cards().row_data(card).expect("the selected card");
            assert_eq!(model.get_map_path_label(), card.title);

            bench.quietly(|_| model.invoke_show_dismissed());
            assert_eq!(model.get_detail_counter().as_str(), "3 of 3");
            assert!(shown(&bench.ui).starts_with("83"), "{}", shown(&bench.ui));

            bench.show(3, true);
            bench.quietly(|_| model.invoke_open_detail(0));
            bench.quietly(|_| model.invoke_breadcrumb_start());
            page_is_closed(&bench.ui);
            assert!(model.get_breadcrumb().is_empty());

            bench.show(2, false);
            bench.quietly(|_| model.invoke_open_detail(0));
            bench.quietly(|_| model.invoke_dismiss(0));
            assert!(model.get_detail_open());
            assert!(shown(&bench.ui).starts_with("82"), "{}", shown(&bench.ui));
            bench.quietly(|_| model.invoke_dismiss(0));
            page_is_closed(&bench.ui);
            bench.quietly(|_| model.invoke_show_dismissed());
            page_is_closed(&bench.ui);
            assert_eq!(model.get_cards().row_count(), 2);
        });
    }

    /// Tells the panel which design is open now, as `design_moved::announce` does.
    fn moved(bench: &PathsBench) {
        let design = bench.state.borrow().current_design_id();
        bench.quietly(|ui| super::super::design_moved(ui, &design));
    }

    /// Nudges one angle of the open design.
    fn nudge(bench: &PathsBench) {
        let answer = bench.state.borrow_mut().nudge_angles(&[2], 0.5);
        assert!(answer.is_ok(), "the nudge was refused");
    }

    /// Reads the facts of a result made for the open design (`stale` false) or for an earlier
    /// one.
    fn expect_facts(ui: &MainWindow, stale: bool, step: &str) {
        let model = ui.global::<PathsModel>();
        let (title, column, name, label) = if stale {
            (
                "Your design at the run",
                "AT THE RUN",
                "your design at the run",
                "Your design at the run",
            )
        } else {
            (
                "Your design now",
                "YOUR DESIGN",
                "your design",
                "Your design",
            )
        };
        assert_eq!(model.get_stale(), stale, "{step}");
        let refusal = if stale { STALE_TEXT } else { "" };
        assert_eq!(model.get_refusal().as_str(), refusal, "{step}");
        assert_eq!(model.get_base_tile().title.as_str(), title, "{step}");
        assert_eq!(model.get_base_column().as_str(), column, "{step}");
        assert_eq!(model.get_base_name().as_str(), name, "{step}");
        assert_eq!(model.get_map_base_label().as_str(), label, "{step}");
        assert_eq!(model.get_has_sensing(), !stale, "{step}");
        assert_eq!(model.get_cards().row_count(), 2, "{step}");
    }

    #[test]
    fn a_stale_result_is_marked_and_current_again_after_undo() {
        on_ui_thread(|| {
            let bench = PathsBench::new();
            bench.show(2, false);
            moved(&bench);
            expect_facts(&bench.ui, false, "as run");

            nudge(&bench);
            moved(&bench);
            expect_facts(&bench.ui, true, "after the nudge");
            moved(&bench);
            expect_facts(&bench.ui, true, "told twice");
            // A run in flight holds the look at the path it goes on from, not at the open design.
            with_panel(|panel| panel.run_base = Some(PathsBench::base()));
            moved(&bench);
            expect_facts(&bench.ui, true, "with a run in flight");
            with_panel(|panel| panel.run_base = None);

            let undone = bench.state.borrow_mut().undo();
            assert!(matches!(undone, Ok(Some(_))), "nothing was undone");
            moved(&bench);
            expect_facts(&bench.ui, false, "after Undo");

            open_another(&bench);
            moved(&bench);
            let model = bench.ui.global::<PathsModel>();
            assert!(!model.get_has_result());
            assert!(!model.get_gallery_open());
            assert!(!model.get_stale());
        });
    }

    /// Puts another document over the bench's design.
    fn open_another(bench: &PathsBench) {
        let design = bench.state.borrow().design.clone();
        let other = EditorState::fresh_from_session(EditorSession::with_history(
            design,
            History::new(),
        ));
        bench.state.borrow_mut().replace_wholesale(other);
    }

    #[test]
    fn another_document_drops_the_result_even_as_the_first_thing_told() {
        on_ui_thread(|| {
            let bench = PathsBench::new();
            bench.show(2, false);
            open_another(&bench);
            moved(&bench);
            assert!(!bench.ui.global::<PathsModel>().get_has_result());
        });
    }

    #[test]
    fn a_second_call_for_the_same_design_keeps_the_current_look() {
        on_ui_thread(|| {
            let bench = PathsBench::new();
            moved(&bench);
            let generation = bench.state.borrow().current_generation();
            let base = PathsBench::base();
            bench.quietly(|ui| super::super::sense_run::store(ui, generation, base));
            let model = bench.ui.global::<ViewportModel>();
            let shown = model.get_center_reflection_pct();
            assert!(shown >= 0.0, "{shown}");

            moved(&bench);
            assert_eq!(model.get_center_reflection_pct().to_bits(), shown.to_bits());
        });
    }

    #[test]
    fn a_further_level_never_calls_the_path_your_design() {
        on_ui_thread(|| {
            let bench = PathsBench::new();
            bench.show(2, true);
            let from = family_title(MoveFamily::Culet);
            let wanted = [
                format!("The path before: {from}"),
                "PATH BEFORE".to_owned(),
                "the path before".to_owned(),
                "The path before".to_owned(),
                "The path before, rocked 10\u{b0}".to_owned(),
                format!("Of the path before: {from}."),
            ];
            let model = bench.ui.global::<PathsModel>();
            let read = || {
                [
                    model.get_base_tile().title,
                    model.get_base_column(),
                    model.get_base_name(),
                    model.get_map_base_label(),
                    model.get_hover_label(),
                    model.get_sensing_note(),
                ]
                .map(|text| text.to_string())
            };
            moved(&bench);
            assert_eq!(read(), wanted);
            assert!(!model.get_stale());

            nudge(&bench);
            moved(&bench);
            assert_eq!(read(), wanted);
            assert!(model.get_stale());
            assert_eq!(model.get_refusal().as_str(), STALE_TEXT);

            bench.show(2, false);
            assert_eq!(model.get_sensing_note().as_str(), "");
        });
    }

    /// The answer of the page's worker for path `path_id`: one sheet row and two maps.
    fn answer(ui: &MainWindow, run_id: u64, path_id: u32) {
        let row = SheetChangeRowView {
            tag: SheetChangeTag::Changed,
            order: 3,
            code: "P4".to_owned(),
            name: "Pavilion".to_owned(),
            from: "40.75\u{b0} 0".to_owned(),
            to: "41.00\u{b0} 0".to_owned(),
            meets: "Meet P1".to_owned(),
        };
        land(ui, run_id, path_id, Part::Sheet(vec![row]));
        land(ui, run_id, path_id, Part::Maps(MapPair::flat(255)));
    }

    #[test]
    fn the_first_pop_out_shows_the_open_page_complete() {
        on_ui_thread(|| {
            let bench = PathsBench::new();
            bench.show(2, false);
            let main = bench.ui.global::<PathsModel>();
            bench.quietly(|_| main.invoke_open_detail(0));
            let run_id = with_panel(|panel| panel.detail.run_id);
            answer(&bench.ui, run_id, 1);
            assert!(view::window().is_none());
            // A refused start gave its marks back; a running worker leaves them set.
            with_panel(|panel| {
                panel.detail.plan(1, true);
            });

            let fault = crate::harness_support::refuse_next_thread("paths-detail");
            main.invoke_pop_out();
            let reached = fault.reached();
            let _ = fault.withdraw();
            assert!(!reached, "no worker was asked again");

            let window = view::window().expect("Pop Out made the window");
            let other = window.global::<PathsModel>();
            assert!(other.get_detail_open());
            assert_eq!(other.get_detail_counter().as_str(), "1 of 2");
            assert_eq!(
                other.get_detail_groups().row_count(),
                main.get_detail_groups().row_count()
            );
            assert_eq!(
                other.get_detail_regions().row_count(),
                main.get_detail_regions().row_count()
            );
            assert_eq!(
                other.get_detail_sheet().row_count(),
                main.get_detail_sheet().row_count()
            );
            assert_eq!(
                other.get_detail_steps().row_count(),
                main.get_detail_steps().row_count()
            );
            assert_eq!(other.get_map_path_static().size().width, 256);
            assert!(main.get_popped_out() && main.get_gallery_open());
        });
    }

    #[test]
    fn popping_out_without_a_page_and_twice_changes_nothing_else() {
        on_ui_thread(|| {
            let bench = PathsBench::new();
            bench.show(2, false);
            let main = bench.ui.global::<PathsModel>();

            pop_out_into(&bench.ui, None);
            assert_eq!(
                bench.ui.get_toast_message().as_str(),
                "The Paths window could not be opened."
            );
            assert!(!main.get_popped_out());

            bench.quietly(|_| main.invoke_pop_out());
            assert!(main.get_popped_out());
            let window = view::window().expect("Pop Out made the window");
            window
                .global::<PathsModel>()
                .set_footer_text("marker".into());
            bench.quietly(|_| main.invoke_dock());
            assert!(!main.get_popped_out());
            bench.quietly(|_| main.invoke_pop_out());
            assert!(main.get_popped_out());
            assert!(!main.get_detail_open());
            let again = view::window().expect("the window is kept");
            assert!(!again.global::<PathsModel>().get_detail_open());
            assert_eq!(
                again.global::<PathsModel>().get_footer_text().as_str(),
                "marker"
            );
        });
    }
}
