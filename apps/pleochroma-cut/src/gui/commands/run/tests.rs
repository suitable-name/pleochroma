//! Where the commands take the cutter: the place, the side panel, the tabs and the tier table.

use std::{cell::RefCell, rc::Rc};

use slint::{ComponentHandle, ModelRc, VecModel};

use super::{
    PANE_TIER_EDITOR, TAB_3D, TAB_CUTTING, add_break_facets, add_culet_facets, add_tier,
    delete_selected_tier, duplicate_selected_tier, install_navigation, merge_selected_tier,
    move_selected_tier, show_history_view, show_inspector_tab, show_variants,
    split_selected_tier, toggle_side_panel,
};
use crate::{
    EditorModel, EditorTierItem, GuideAllow, GuideModel, GuideStepData, MainWindow,
    ParametersModel, PathBuilderModel, VariantsModel,
};
use pleochroma_cut_ui_units::{Calls, on_ui_thread, pump};
use pleochroma_editor::guide::{HistoryView, InspectorTab};

/// One way into a state, or one step, by name.
type Step = (&'static str, fn(&MainWindow));

/// The app's window with the navigation answered and three tier rows.
fn navigating() -> MainWindow {
    let ui = MainWindow::new().expect("the window is built");
    install_navigation(&ui);
    ui.global::<EditorModel>()
        .set_tiers(ModelRc::new(VecModel::from(vec![
            EditorTierItem::default(),
            EditorTierItem::default(),
            EditorTierItem::default(),
        ])));
    ui.global::<EditorModel>()
        .set_tier_form_identities(ModelRc::new(VecModel::from(vec![
            "first".into(),
            "second".into(),
            "third".into(),
        ])));
    ui
}

#[test]
fn showing_a_tier_brings_the_panel_the_tab_and_the_table_up() {
    on_ui_thread(|| {
        let ui = navigating();
        let editor = ui.global::<EditorModel>();
        let panel = ui.global::<ParametersModel>();
        let starts: [Step; 5] = [
            ("Stone", |ui| {
                ui.global::<ParametersModel>().invoke_show_panel(1);
            }),
            ("Render", |ui| {
                ui.global::<ParametersModel>().invoke_show_panel(3);
            }),
            ("folded", |ui| {
                ui.global::<ParametersModel>().invoke_collapse();
            }),
            ("Cutting Instructions", |ui| ui.set_active_tab(TAB_CUTTING)),
            ("History, folded", |ui| {
                let editor = ui.global::<EditorModel>();
                editor.set_inspector_tab(InspectorTab::History.index());
                editor.set_inspector_collapsed(true);
                editor.set_tier_table_collapsed(true);
            }),
        ];
        for (name, start) in starts {
            editor.set_selected_tier_index(0);
            start(&ui);
            editor.invoke_show_tier(2);
            assert_eq!(ui.get_active_tab(), TAB_3D, "{name}");
            assert!(panel.get_open(), "{name}");
            assert_eq!(panel.get_panel_tab(), 0, "{name}");
            assert_eq!(editor.get_selected_tier_index(), 2, "{name}");
            assert_eq!(editor.get_tier_reveal_identity().as_str(), "third", "{name}");
            assert_eq!(editor.get_inspector_tab(), 0, "{name}");
            assert!(!editor.get_inspector_collapsed(), "{name}");
            assert!(!editor.get_tier_table_collapsed(), "{name}");
            assert_eq!(editor.get_pane_request(), PANE_TIER_EDITOR, "{name}");
        }
    });
}

#[test]
fn a_locked_form_shows_the_table_and_a_locked_table_nothing() {
    on_ui_thread(|| {
        let ui = navigating();
        let editor = ui.global::<EditorModel>();
        let panel = ui.global::<ParametersModel>();
        let guide = ui.global::<GuideModel>();
        let history = InspectorTab::History.index();
        for (tier_form, tier_table) in [(true, true), (false, true), (false, false)] {
            let step = GuideStepData {
                allow: GuideAllow {
                    tier_form,
                    tier_table,
                    ..GuideAllow::default()
                },
                ..GuideStepData::default()
            };
            guide.set_steps(ModelRc::new(VecModel::from(vec![step])));
            guide.set_open(true);
            ui.set_active_tab(TAB_CUTTING);
            editor.set_selected_tier_index(0);
            editor.set_inspector_tab(history);
            editor.set_tier_table_collapsed(true);
            panel.invoke_show_panel(1);

            editor.invoke_show_tier(1);

            assert_eq!(ui.get_active_tab(), TAB_3D);
            assert_eq!(editor.get_selected_tier_index(), 1);
            let shown = (
                editor.get_inspector_tab(),
                editor.get_tier_table_collapsed(),
                panel.get_panel_tab(),
            );
            let expected = match (tier_form, tier_table) {
                (true, _) => (0, false, 0),
                (false, true) => (history, false, 0),
                (false, false) => (history, true, 1),
            };
            assert_eq!(shown, expected, "{tier_form} {tier_table}");
            let reveal = if tier_form || tier_table { "second" } else { "" };
            assert_eq!(editor.get_tier_reveal_identity().as_str(), reveal);
        }
    });
}

#[test]
fn the_navigation_helpers_show_the_tiers_tab() {
    on_ui_thread(|| {
        let ui = navigating();
        let editor = ui.global::<EditorModel>();
        let panel = ui.global::<ParametersModel>();
        let calls = Rc::new(RefCell::new(Vec::new()));
        editor.on_duplicate_tier({
            let calls = Rc::clone(&calls);
            move |row| calls.borrow_mut().push(("duplicate", row, 0))
        });
        editor.on_remove_tier({
            let calls = Rc::clone(&calls);
            move |row| calls.borrow_mut().push(("remove", row, 0))
        });
        editor.on_move_tier({
            let calls = Rc::clone(&calls);
            move |row, step| calls.borrow_mut().push(("move", row, step))
        });
        editor.set_selected_tier_index(1);
        let steps: [Step; 5] = [
            ("form", |ui| {
                ui.global::<EditorModel>().invoke_show_tier_form();
            }),
            ("duplicate", duplicate_selected_tier),
            ("delete", delete_selected_tier),
            ("move", |ui| move_selected_tier(ui, -1)),
            ("preform", |ui| {
                show_inspector_tab(ui, InspectorTab::Preform);
            }),
        ];
        for (name, step) in steps {
            panel.invoke_show_panel(2);
            step(&ui);
            assert_eq!(panel.get_panel_tab(), 0, "{name}");
        }
        assert_eq!(
            *calls.borrow(),
            [("duplicate", 1, 0), ("remove", 1, 0), ("move", 1, -1)]
        );
        assert_eq!(editor.get_inspector_tab(), 1);

        calls.borrow_mut().clear();
        editor.set_selected_tier_index(-1);
        panel.invoke_show_panel(2);
        duplicate_selected_tier(&ui);
        delete_selected_tier(&ui);
        move_selected_tier(&ui, -1);
        assert!(calls.borrow().is_empty());
        assert_eq!(panel.get_panel_tab(), 2);
    });
}

#[test]
fn showing_the_design_hands_the_picture_back_in_the_next_turn() {
    on_ui_thread(|| {
        let ui = navigating();
        let entered = Calls::<()>::default();
        let sink = entered.sink();
        ui.on_edit_view_entered(move || sink(()));
        let editor = ui.global::<EditorModel>();

        editor.invoke_show_tier(1);
        assert_eq!(entered.take().len(), 0);
        pump(1);
        assert_eq!(entered.take().len(), 1);

        editor.invoke_show_tier(1);
        ui.set_active_tab(TAB_CUTTING);
        pump(1);
        assert_eq!(entered.take().len(), 0);
    });
}

#[test]
fn a_shown_tier_is_a_pick_of_the_cutter() {
    on_ui_thread(|| {
        let ui = navigating();
        let editor = ui.global::<EditorModel>();
        editor.set_selected_tier_index(0);
        editor.set_user_pick_serial(5);
        for (row, serial, identity) in [(2, 6, "third"), (2, 6, "third"), (1, 7, "second")] {
            editor.set_tier_reveal_identity("".into());
            editor.invoke_show_tier(row);
            assert_eq!(editor.get_user_pick_serial(), serial);
            assert_eq!(editor.get_selected_tier_index(), row);
            assert_eq!(editor.get_tier_reveal_identity().as_str(), identity);
        }
    });
}

#[test]
fn the_palette_opens_the_window_as_the_menu_does() {
    on_ui_thread(|| {
        let ui = navigating();
        let editor = ui.global::<EditorModel>();
        let panel = ui.global::<ParametersModel>();
        let opened = Rc::new(RefCell::new(Vec::new()));
        ui.global::<PathBuilderModel>().on_builder_open({
            let opened = Rc::clone(&opened);
            move |kind, row| opened.borrow_mut().push((kind, row))
        });
        editor.set_selected_tier_index(2);
        let pane = editor.get_pane_request();
        let commands: [fn(&MainWindow); 4] = [
            add_culet_facets,
            add_break_facets,
            split_selected_tier,
            merge_selected_tier,
        ];
        for command in commands {
            panel.invoke_show_panel(2);
            editor.set_tier_table_collapsed(true);
            command(&ui);
            assert_eq!(panel.get_panel_tab(), 0);
            assert!(!editor.get_tier_table_collapsed());
            assert_eq!(editor.get_pane_request(), pane);
        }
        editor.set_selected_tier_index(-1);
        split_selected_tier(&ui);
        merge_selected_tier(&ui);
        assert_eq!(*opened.borrow(), [(1, -1), (2, -1), (3, 2), (4, 2)]);
    });
}

#[test]
fn one_function_opens_a_history_view() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let editor = ui.global::<EditorModel>();
        let variants = ui.global::<VariantsModel>();
        editor.set_inspector_collapsed(true);
        ui.set_active_tab(TAB_CUTTING);

        show_history_view(&ui, HistoryView::Trials);
        assert_eq!(editor.get_inspector_tab(), 4);
        assert!(!editor.get_inspector_collapsed());
        assert_eq!(ui.get_active_tab(), TAB_3D);
        assert_eq!(variants.get_view(), 2);

        show_history_view(&ui, HistoryView::Steps);
        assert_eq!(variants.get_view(), 0);

        show_variants(&ui);
        assert_eq!(variants.get_view(), 1);
    });
}

#[test]
fn the_side_panel_key_goes_to_the_design_place_first() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let panel = ui.global::<ParametersModel>();
        ui.set_active_tab(TAB_CUTTING);
        panel.set_open(true);
        let tab = panel.get_panel_tab();

        toggle_side_panel(&ui);
        assert_eq!(ui.get_active_tab(), TAB_3D);
        assert!(panel.get_open());

        toggle_side_panel(&ui);
        assert!(!panel.get_open());

        toggle_side_panel(&ui);
        assert!(panel.get_open());
        assert_eq!(panel.get_panel_tab(), tab);
    });
}

#[test]
fn add_tier_only_asks_for_a_new_flat_tier_on_the_design_page() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let model = ui.global::<EditorModel>();
        model.set_selected_tier_index(2);
        ui.set_active_tab(TAB_CUTTING);

        add_tier(&ui);

        assert_eq!(model.get_new_tier_pulse(), 1);
        assert!(!model.get_new_tier_concave());
        assert_eq!(model.get_selected_tier_index(), -1);
        assert_eq!(ui.get_active_tab(), TAB_3D);
        assert!(!model.get_inspector_concave_mode());
    });
}
