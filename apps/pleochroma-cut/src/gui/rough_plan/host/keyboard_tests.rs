//! What the keyboard does in the wired planner window: the Escape ladder, and typing while a
//! plan ends.

use super::{close_planner_window, host_for_test};
use crate::{
    RoughPlanModel, RoughUi, SavedRoughPlanRow,
    gui::rough_plan::{editor_link::tests::memory_db, test_host},
};
use pleochroma_cut_ui_units::{Calls, keys, on_ui_thread, pump, type_text};
use slint::{ComponentHandle, ModelRc, VecModel};

#[test]
fn escape_leaves_one_thing_at_a_time() {
    on_ui_thread(|| {
        let (_main, host) = host_for_test(&memory_db());
        test_host::sapphire(&host);
        test_host::block(&host, ["40", "30", "25"]);
        let model = host.window.global::<RoughPlanModel>();
        let state = host.window.global::<RoughUi>();
        let cancelled = Calls::<()>::default();
        let sink = cancelled.sink();
        model.on_cancel(move || sink(()));
        host.window.show().expect("the planner shows");

        model.set_confirm_replace_open(true);
        model.set_confirm_overwrite_open(true);
        model.set_save_name_open(true);
        state.set_delete_id(7);
        model.set_face_from_view_armed(true);
        model.invoke_axis_pick_start(1);
        pump(150);

        let open = || {
            [
                model.get_confirm_replace_open(),
                model.get_confirm_overwrite_open(),
                model.get_save_name_open(),
                state.get_delete_id() == 7,
                model.get_face_from_view_armed(),
                model.get_axis_pick() == 1,
            ]
        };
        assert_eq!(open(), [true; 6]);
        for press in 1..=6 {
            keys(&host.window, "Escape");
            pump(150);
            let wanted: [bool; 6] = std::array::from_fn(|at| at >= press);
            assert_eq!(open(), wanted, "press {press}");
            assert!(host.window.window().is_visible(), "press {press} hid the planner");
        }

        model.set_running(true);
        keys(&host.window, "Escape");
        pump(150);
        assert_eq!(cancelled.take().len(), 1);
        assert!(host.window.window().is_visible(), "cancelling hid the planner");

        model.set_running(false);
        test_host::axis(&host, 10.0, 0.0);
        model.set_axis_tilt("25".into());
        keys(&host.window, "Escape");
        pump(150);
        assert_eq!(cancelled.take(), [] as [(); 0]);
        assert_eq!(open(), [false; 6]);
        assert!(!host.window.window().is_visible());
        let tilt = host
            .session
            .borrow()
            .history
            .model
            .orientation
            .expect("the rough keeps its axis")
            .axis
            .tilt_deg();
        assert!((tilt - 25.0).abs() < 1e-9, "Escape must settle the typed tilt");
        host.window.show().expect("the planner reopens");
        assert_eq!(model.get_axis_tilt().as_str(), "25");
        close_planner_window();
    });
}

#[test]
fn a_plan_that_ends_leaves_the_keyboard_where_it_is() {
    on_ui_thread(|| {
        let (_main, host) = host_for_test(&memory_db());
        let model = host.window.global::<RoughPlanModel>();
        let renamed = Calls::<(i32, String)>::default();
        let sink = renamed.sink();
        model.on_rename_saved(move |id, name| sink((id, name.to_string())));
        host.window.show().expect("the planner shows");
        model.set_results_tab(1);
        model.set_saved_plans(ModelRc::new(VecModel::from(vec![SavedRoughPlanRow {
            id: 7,
            name: "A".into(),
            ..SavedRoughPlanRow::default()
        }])));
        host.window.global::<RoughUi>().set_rename_id(7);
        pump(0);

        type_text(&host.window, "Aq");
        model.set_running(true);
        pump(0);
        model.set_running(false);
        pump(150);
        type_text(&host.window, "ua");
        keys(&host.window, "Return");
        assert_eq!(renamed.take(), [(7, "Aqua".to_string())]);
        close_planner_window();
    });
}
