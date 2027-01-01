//! Tests of the planner host: the stored inputs, answers, the material list, the design counts
//! and what closing would lose.

use super::*;

fn choice(name: &str) -> MaterialChoice {
    MaterialChoice {
        name: name.to_string(),
        specific_gravity: 3.0,
    }
}

#[test]
fn the_scan_plan_time_limit_is_the_one_stored_input() {
    use crate::settings::{SettingsFile, SettingsPersister};

    pleochroma_cut_ui_units::on_ui_thread(|| {
        let window = RoughPlannerWindow::new().expect("the planner window");
        let shown = || {
            let model = window.global::<RoughPlanModel>();
            (
                [
                    model.get_time_limit_secs(),
                    model.get_rough_x(),
                    model.get_rough_y(),
                    model.get_rough_z(),
                    model.get_kerf_mm(),
                ]
                .map(String::from),
                model.get_max_designs(),
            )
        };
        let filled = |limit: &str| ([limit, "", "", "", "0.30"].map(String::from), 1);

        fill_stored_inputs(&window);
        assert_eq!(shown(), filled("120"), "without a settings store");

        let folder = tempfile::tempdir().expect("a folder");
        let store = Arc::new(SettingsPersister::spawn(
            folder.path().join("settings.toml"),
            SettingsFile::default(),
        ));
        SettingsPersister::install_for_this_thread(&store);
        store.update(|file| file.settings.plan_time_limit_secs = 45);
        fill_stored_inputs(&window);
        assert_eq!(shown(), filled("45"), "the stored limit");
    });
}

#[test]
fn a_planner_that_cannot_open_reports_to_the_working_window() {
    use super::super::editor_link::tests::memory_db;
    use crate::{CompareWindow, MessageModel};

    pleochroma_cut_ui_units::on_ui_thread(|| {
        crate::gui::window_local::release_all();
        let main = MainWindow::new().expect("the main window is built");
        let other = CompareWindow::new().expect("the other window is built");
        messages::install(&other);
        other.show().expect("the other window is open");
        assert!(messages::seams::work_in("CompareWindow"));
        let _refused = crate::harness_support::refuse_next_window("RoughPlannerWindow");
        let source = Arc::new(Mutex::new(LibrarySource::Local));

        open_planner(&main, &memory_db(), &source, &ColorPresetMemo::default());

        let said = other.global::<MessageModel>();
        assert_eq!(said.get_text(), "Could not open the Rough Planner window.");
        assert_eq!(said.get_kind(), "error");
        assert!(!main.global::<MessageModel>().get_visible());
        with_host(|host| assert!(!host.window.global::<MessageModel>().get_visible()))
            .expect("the failed show keeps the host");
        close_planner_window();
        crate::gui::window_local::release_all();
    });
}

#[test]
fn an_answer_shows_in_the_planner_while_it_is_open() {
    use super::super::editor_link::tests::memory_db;
    use crate::MessageModel;

    pleochroma_cut_ui_units::on_ui_thread(|| {
        let (main, host) = host_for_test(&memory_db());
        ComponentHandle::show(&host.window).expect("the planner shows");
        answer(&host, "Text", MessageKind::Info);
        let planner = host.window.global::<MessageModel>();
        assert_eq!(planner.get_text().as_str(), "Text");
        assert_eq!(planner.get_kind().as_str(), "info");
        assert_eq!(main.get_toast_message().as_str(), "");
        close_planner_window();
    });
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let (main, host) = host_for_test(&memory_db());
        answer(&host, "Text", MessageKind::Info);
        assert_eq!(
            host.window.global::<MessageModel>().get_text().as_str(),
            ""
        );
        assert_eq!(main.get_toast_message().as_str(), "Text");
        close_planner_window();
    });
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let (main, host) = host_for_test(&memory_db());
        drop(main);
        answer(&host, "Text", MessageKind::Info);
        assert_eq!(
            host.window.global::<MessageModel>().get_text().as_str(),
            ""
        );
        close_planner_window();
    });
}

#[test]
fn closing_the_window_applies_what_can_be_applied() {
    use super::super::{editor_link::tests::memory_db, test_host};
    use slint::platform::WindowEvent;

    pleochroma_cut_ui_units::on_ui_thread(|| {
        let (_main, host) = host_for_test(&memory_db());
        test_host::sapphire(&host);
        test_host::block(&host, ["40", "30", "25"]);
        test_host::axis(&host, 10.0, 0.0);
        let model = host.window.global::<RoughPlanModel>();
        let tilt = || {
            host.session
                .borrow()
                .history
                .model
                .orientation
                .map(|axis| axis.axis.tilt_deg())
        };

        host.window.show().expect("the planner shows");
        model.set_axis_tilt("25".into());
        host.window
            .window()
            .dispatch_event(WindowEvent::CloseRequested);
        assert!((tilt().expect("an axis") - 25.0).abs() < 1e-9);
        assert!(!host.window.window().is_visible());

        host.window.show().expect("the planner shows again");
        model.set_axis_tilt("abc".into());
        host.window
            .window()
            .dispatch_event(WindowEvent::CloseRequested);
        assert!((tilt().expect("an axis") - 25.0).abs() < 1e-9);
        assert!(!host.window.window().is_visible());
        assert_eq!(model.get_axis_tilt().as_str(), "abc");
        assert_eq!(model.get_refused_field().as_str(), "axis-tilt");
        close_planner_window();
    });
}

#[test]
fn a_late_material_list_leaves_a_running_plan_alone() {
    use super::super::editor_link::tests::memory_db;
    use slint::Model as _;

    pleochroma_cut_ui_units::on_ui_thread(|| {
        let (_main, host) = host_for_test(&memory_db());
        apply_choices(&host, built_in_choices());
        let mut a = built_in_choices();
        a.push(choice("Mine"));
        let model = host.window.global::<RoughPlanModel>();
        let picked = || {
            let index = usize::try_from(model.get_material_index()).expect("picked");
            host.session.borrow().choices[index].name.clone()
        };
        let before = picked();

        model.set_running(true);
        let materials = model.get_materials();
        let index = model.get_material_index();
        let revision = host.session.borrow().history.revision;
        choices_arrived(&host, a.clone());
        assert_eq!(model.get_materials(), materials);
        assert_eq!(model.get_material_index(), index);
        assert_eq!(host.session.borrow().history.revision, revision);

        run::leave_running(&host, 1.0);
        run_over(&host);
        assert_eq!(model.get_materials().row_count(), a.len());
        assert_eq!(picked(), before);
        assert!(host.session.borrow().history.revision > revision);

        let materials = model.get_materials();
        let revision = host.session.borrow().history.revision;
        run_over(&host);
        assert_eq!(model.get_materials(), materials);
        assert_eq!(host.session.borrow().history.revision, revision);
        close_planner_window();
    });
}

#[test]
fn the_material_picked_before_stays_selected_when_it_is_still_listed() {
    let choices = [choice("Corundum"), choice("Quartz"), choice("Beryl")];
    assert_eq!(selected_material_index(&choices, Some("Beryl")), 2);
    assert_eq!(selected_material_index(&choices, Some("Corundum")), 0);
}

#[test]
fn a_missing_material_falls_back_to_the_default_then_to_the_first() {
    let choices = [choice("Corundum"), choice("Quartz"), choice("Beryl")];
    assert_eq!(selected_material_index(&choices, Some("Gone")), 1);
    assert_eq!(selected_material_index(&choices, None), 1);
    let without_default = [choice("Corundum"), choice("Beryl")];
    assert_eq!(selected_material_index(&without_default, None), 0);
    assert_eq!(selected_material_index(&[], Some("Quartz")), 0);
}

#[test]
fn the_planner_counts_again_when_the_library_list_changed() {
    use super::super::editor_link::tests::memory_db;
    use crate::{LibraryModel, gui::library::search::FilterSnapshot};

    pleochroma_cut_ui_units::on_ui_thread(|| {
        let (main, host) = host_for_test(&memory_db());
        ComponentHandle::show(&host.window).expect("the planner shows");
        let model = host.window.global::<RoughPlanModel>();
        let library = main.global::<LibraryModel>();
        let landed = || {
            model.set_filter_count_text("5".into());
            let filter = FilterSnapshot::capture(&main);
            host.session.borrow_mut().count_watch.asked(filter);
        };
        let shown = || model.get_filter_count_text().to_string();

        landed();
        library.set_search_text("oval".into());
        crate::gui::rough_plan::library_list_changed();
        assert_eq!(shown(), "counting...");

        landed();
        crate::gui::rough_plan::library_list_changed();
        assert_eq!(shown(), "5", "the same filter");

        host.window.hide().expect("the planner hides");
        library.set_search_text("round".into());
        crate::gui::rough_plan::library_list_changed();
        assert_eq!(shown(), "5", "a hidden planner");

        close_planner_window();
        crate::gui::rough_plan::library_list_changed();
    });
}

#[test]
fn a_list_that_changed_during_a_run_is_counted_when_the_run_ends() {
    use super::super::editor_link::tests::memory_db;
    use crate::{LibraryModel, gui::library::search::FilterSnapshot};

    pleochroma_cut_ui_units::on_ui_thread(|| {
        let (main, host) = host_for_test(&memory_db());
        ComponentHandle::show(&host.window).expect("the planner shows");
        let model = host.window.global::<RoughPlanModel>();
        model.set_filter_count_text("5".into());
        let filter = FilterSnapshot::capture(&main);
        host.session.borrow_mut().count_watch.asked(filter);
        model.set_running(true);
        main.global::<LibraryModel>().set_search_text("oval".into());

        crate::gui::rough_plan::library_list_changed();
        assert_eq!(model.get_filter_count_text().as_str(), "5", "a plan runs");

        run::leave_running(&host, 1.0);
        run_over(&host);
        assert_eq!(model.get_filter_count_text().as_str(), "counting...");
        close_planner_window();
    });
}

#[test]
fn a_finished_search_tells_the_planner() {
    use super::super::editor_link::tests::memory_db;
    use crate::{
        LibraryModel,
        gui::library::{
            diagram_list::setup_search_and_filter_callbacks,
            search::{FetchedDiagramList, FilterSnapshot, apply_diagram_list_to_ui},
        },
    };

    pleochroma_cut_ui_units::on_ui_thread(|| {
        let db = memory_db();
        let (main, host) = host_for_test(&db);
        setup_search_and_filter_callbacks(&main, &db, &host.source);
        ComponentHandle::show(&host.window).expect("the planner shows");
        let model = host.window.global::<RoughPlanModel>();
        model.set_filter_count_text("5".into());
        let filter = FilterSnapshot::capture(&main);
        host.session.borrow_mut().count_watch.asked(filter);
        let questions = || host.session.borrow().count_question.current().number();
        let before = questions();
        let library = main.global::<LibraryModel>();
        library.set_search_text("oval".into());
        library.invoke_search_changed("oval".into());
        assert_eq!(questions(), before, "typing does not start a count");
        assert_eq!(model.get_filter_count_text().as_str(), "5");

        let publish_list = || apply_diagram_list_to_ui(
            &main,
            FetchedDiagramList {
                rows: Vec::new(),
                matched_count: 0,
                excluded_for_missing_curves: 0,
                marks_lost: false,
            },
        );
        publish_list();
        assert_eq!(questions(), before + 1, "arrival starts exactly one count");
        assert_eq!(model.get_filter_count_text().as_str(), "counting...");
        publish_list();
        assert_eq!(questions(), before + 1, "the same filter starts no other count");
        close_planner_window();
    });
}

#[test]
fn closing_warns_about_unsaved_results_and_a_running_plan() {
    let unsaved = |text: &str| Risk::Unsaved(text.to_owned());
    let running = Risk::Running("A rough plan is still running.".to_owned());
    assert_eq!(risk_message(0, false), [] as [Risk; 0]);
    assert_eq!(
        risk_message(3, false),
        [unsaved("The Rough Planner has 3 unsaved layouts.")]
    );
    assert_eq!(
        risk_message(1, false),
        [unsaved("The Rough Planner has 1 unsaved layout.")]
    );
    assert_eq!(risk_message(0, true), std::slice::from_ref(&running));
    assert_eq!(
        risk_message(10, true),
        [unsaved("The Rough Planner has 10 unsaved layouts."), running]
    );
}

#[test]
fn the_planner_host_does_not_exist_before_the_window_is_opened() {
    // No window in a unit test: the callbacks that reach for the host do nothing.
    assert!(with_host(|_| ()).is_none());
    assert_eq!(planner_work_at_risk(), [] as [Risk; 0]);
    let mut ran = false;
    on_host(|_| ran = true);
    on_idle_host(|_| ran = true);
    assert!(!ran);
    // A change of the exclusions made in the library window reaches no planner.
    crate::gui::rough_plan::exclusions_changed();
}
