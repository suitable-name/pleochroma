//! What the planner and the main window say when "Open in Editor" opens or refuses a stone.

use super::{
    tests::{done, layout_of, memory_db, target_with, turned_pose},
    *,
};
use crate::{
    LibraryModel, MessageModel,
    bridge::library::source::LibrarySource,
    gui::{
        rough_plan::{
            host::{close_planner_window, host_for_test},
            view::release_meshes,
        },
        window_front::raised_windows,
    },
    settings::WorkerSettings,
};
use pleochroma_cut_core::rough_plan::{DesignPlacement, RoughBase, RoughModel};
use std::cell::RefCell;

/// The editor's own refusal comes on top when no library is wired.
const NOT_SELECTED: &str = "The library could not select this design, so it was not opened.";

#[test]
fn an_opened_stone_finds_the_main_window_in_front() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let (main, _host) = host_for_test(&memory_db());
        let seen = Rc::new(RefCell::new(Vec::new()));
        let store = Rc::clone(&seen);
        main.global::<LibraryModel>()
            .on_select_diagram(move |_id| *store.borrow_mut() = raised_windows());
        let target = target_with(turned_pose(), DesignPlacement::IDENTITY);
        open_in_main(&main, request_from(None, None, &target, None));
        assert_eq!(*seen.borrow(), ["MainWindow"]);
        assert_eq!(main.get_toast_message().as_str(), NOT_SELECTED);
        assert!(slint::ComponentHandle::window(&main).is_visible());
        close_planner_window();
    });
}

#[test]
fn every_refusal_before_the_hand_off_is_told_in_the_planner() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let (main, host) = host_for_test(&memory_db());
        slint::ComponentHandle::show(&host.window).expect("the planner shows");
        let planner = host.window.global::<MessageModel>();
        let told = |text: &str, kind: &str| {
            let shown = planner.get_text();
            assert!(shown.starts_with(text), "{shown} instead of {text}");
            assert_eq!(planner.get_kind().as_str(), kind, "{text}");
            planner.invoke_dismiss_newest();
        };
        host.session.borrow_mut().run.shown.layouts = vec![layout_of(&[9, 4, 9])];

        open_in_editor(&host, -1, 0);
        open_in_editor(&host, 0, -1);
        assert_eq!(planner.get_text().as_str(), "");

        *host.source.lock().expect("the source") =
            LibrarySource::Remote(WorkerSettings::default());
        open_in_editor(&host, 0, 0);
        told(LOCAL_LIBRARY_FIRST, "info");
        *host.source.lock().expect("the source") = LibrarySource::Local;

        open_in_editor(&host, 0, 7);
        told("This design has no stone to open.", "info");
        open_in_editor(&host, 0, 0);
        told(
            "These layouts have no rough model to take the piece from.",
            "error",
        );

        let block = |x_mm| {
            let base = RoughBase::Block {
                x_mm,
                y_mm: 8.0,
                z_mm: 6.0,
            };
            Some(RoughModel::new(base, Vec::new()))
        };
        host.session.borrow_mut().run.shown.plan_model = block(0.0);
        open_in_editor(&host, 0, 0);
        told("The rough's shape is not usable: ", "error");
        host.session.borrow_mut().run.shown.plan_model = block(10.0);
        release_meshes();
        open_in_editor(&host, 0, 0);
        told(DESIGN_UNREADABLE, "error");

        let picked = pick_stone(&host.session.borrow(), 0, 0).expect("picked");
        start_handoff(&host, picked, None, true);
        told("These layouts have no rough color.", "info");

        assert_eq!(main.get_toast_message().as_str(), "");
        assert_eq!(raised_windows(), [] as [&str; 0]);
        assert_eq!(host.session.borrow().view.handoff_seq, 0);
        close_planner_window();
    });
}

#[test]
fn an_overtaken_hand_off_tells_only_when_the_layouts_changed() {
    for (ticket, now, expected) in [
        ((3, 7), (3, 7), Overtaken::No),
        ((3, 7), (3, 8), Overtaken::ByNewerPress),
        ((3, 7), (4, 8), Overtaken::ByNewerPress),
        ((3, 7), (4, 7), Overtaken::ByNewLayouts),
    ] {
        assert_eq!(overtaken(ticket, now), expected, "{ticket:?} {now:?}");
    }
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let (_main, host) = host_for_test(&memory_db());
        slint::ComponentHandle::show(&host.window).expect("the planner shows");
        let planner = host.window.global::<MessageModel>();

        let first = next_ticket(&mut host.session.borrow_mut());
        let _second = next_ticket(&mut host.session.borrow_mut());
        finish_handoff(&host, first, Ok(done(None)));
        assert_eq!(planner.get_text().as_str(), "");

        let third = next_ticket(&mut host.session.borrow_mut());
        host.session.borrow_mut().run.generation += 1;
        finish_handoff(&host, third, Ok(done(None)));
        assert_eq!(planner.get_text().as_str(), SHOWN_ANEW);
        assert_eq!(planner.get_kind().as_str(), "info");
        close_planner_window();
    });
}
