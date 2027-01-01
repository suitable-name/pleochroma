//! Links out of the planner window: into the design library and into the manual.
//!
//! - a design name in a layout, and **Show in Library** in the menu of its card, select
//!   that design in the main window's library; the planner stays open;
//! - **Show in Library** of a layout narrows the library to its designs, the one under
//!   the list to the designs of all layouts; a banner says where the narrowing comes from;
//! - the help button opens the manual chapter on planning a rough.
//!
//! None of the library links works while a remote library is active: the ids belong to
//! the local database.

use crate::gui::messages::MessageKind;
use super::{
    colour_link::saved_plan,
    counts::{is_remote, refresh_counts},
    host::{Host, answer, on_host},
};
use crate::{
    LibraryModel, MainWindow, RoughPlanModel,
    bridge::library::source::LibrarySource,
    gui::{
        library::{local::refresh_after_library_change, search::FilterSnapshot},
        window_front,
    },
};
use pleochroma_editor::rough_planner::{
    library_link::{HELP_FALLBACK, label_for_all, label_for_result, narrowed_label},
    results::local_design_ids,
};
use pleochroma_vault::db::sqlite::Database;
use slint::{ComponentHandle, ModelRc, VecModel};
use std::{
    rc::Rc,
    sync::{Arc, Mutex},
};
use tracing::debug;

/// Registers the library link callbacks and the help button on the planner window.
pub(super) fn setup_link_callbacks(host: &Rc<Host>) {
    let model = host.window.global::<RoughPlanModel>();
    model.on_select_design(|entry_id| on_host(|host| select_from_planner(host, entry_id)));
    model.on_show_result_in_library(|index| on_host(|host| show_result_in_library(host, index)));
    model.on_show_all_in_library(|| on_host(show_all_in_library));
    model.on_open_help(|| on_host(open_help));
}

/// `RoughPlanModel.select_design` of the planner window. A remote library has no local
/// designs to select, so the click does nothing there.
fn select_from_planner(host: &Rc<Host>, entry_id: i32) {
    if is_remote(&host.source) {
        return;
    }
    if let Some(main) = host.main.upgrade() {
        // The planner is a separate window and may be covering the library.
        window_front::bring_main_forward(&main);
        select_design(&main, i64::from(entry_id));
    }
}

/// Selects a design in the main library by its catalogue entry ID.
///
/// Dispatches to `LibraryModel.invoke_select_diagram`, opening the design's detail pane
/// in the main window while keeping the rough planner window open and interactive. An id
/// beyond the library's `int` range cannot be a library entry and is ignored.
pub fn select_design(main: &MainWindow, entry_id: i64) {
    if let Ok(id) = i32::try_from(entry_id) {
        main.global::<LibraryModel>().invoke_select_diagram(id);
    } else {
        debug!("Rough planner: design {entry_id} is beyond the library's id range");
    }
}

/// The ids as the library's `int` filter holds them, sorted and without duplicates. An
/// id beyond `i32` cannot be a library entry; it is skipped (and logged).
fn filter_ids(ids: &[i64]) -> Vec<i32> {
    let mut out: Vec<i32> = ids
        .iter()
        .filter_map(|&id| {
            i32::try_from(id)
                .inspect_err(|_| debug!("Rough planner: design {id} is beyond the id range"))
                .ok()
        })
        .collect();
    out.sort_unstable();
    out.dedup();
    out
}

/// Sets the library panel's filter to the given design ids with a banner `label`.
///
/// The library's own search text and filters keep applying on top of the ids; when any
/// is active the banner says so, because the library can then show fewer designs than
/// the banner counts.
///
/// Returns `false`, changing nothing, when no id is left to show (an empty filter would
/// show the whole library under a banner that says otherwise). Brings the main window
/// forward first when there is something to show.
pub fn show_designs_in_library(
    main: &MainWindow,
    db: &Arc<Mutex<Database>>,
    source: &Arc<Mutex<LibrarySource>>,
    ids: &[i64],
    label: String,
) -> bool {
    let id_items = filter_ids(ids);
    if id_items.is_empty() {
        return false;
    }
    window_front::bring_main_forward(main);
    let label = if FilterSnapshot::capture(main).narrows_beside_ids() {
        narrowed_label(&label)
    } else {
        label
    };
    let model = main.global::<LibraryModel>();
    model.set_recent_import_filter(ModelRc::new(VecModel::from(id_items)));
    model.set_id_filter_label(label.into());
    refresh_after_library_change(main, db, source);
    true
}

/// The library ids a link shows and the banner that names them.
struct LinkTarget {
    ids: Vec<i64>,
    label: String,
}

/// The ids and banner for result row `index`.
fn target_of_result(host: &Host, index: usize) -> Option<LinkTarget> {
    let session = host.session.borrow();
    let run = &session.run;
    let layout = run.shown.layouts.get(index)?;
    let ids = local_design_ids([layout], &run.shown.statuses);
    let plan = saved_plan(&session);
    let name = plan.as_ref().map(|(_, name)| name.as_str());
    let label = label_for_result(name, index + 1, ids.len());
    Some(LinkTarget { ids, label })
}

/// The ids and banner for all shown results.
fn target_of_all(host: &Host) -> Option<LinkTarget> {
    let session = host.session.borrow();
    let run = &session.run;
    if run.shown.layouts.is_empty() {
        return None;
    }
    let ids = local_design_ids(&run.shown.layouts, &run.shown.statuses);
    let plan = saved_plan(&session);
    let name = plan.as_ref().map(|(_, name)| name.as_str());
    let label = label_for_all(name, run.shown.layouts.len(), ids.len());
    Some(LinkTarget { ids, label })
}

/// Applies a link target: filters the library to it, or says why that is not possible.
fn apply_target(host: &Host, target: Option<LinkTarget>) {
    if is_remote(&host.source) {
        return;
    }
    let (Some(target), Some(main)) = (target, host.main.upgrade()) else {
        return;
    };
    let shown = show_designs_in_library(&main, &host.db, &host.source, &target.ids, target.label);
    if !shown {
        answer(
            host,
            "None of these designs is in the library.",
            MessageKind::Info,
        );
        return;
    }
    // A tutorial step may wait for the designs of the results to be shown in the library.
    crate::gui::tutorial_events::raise(
        &main,
        pleochroma_editor::guide::viewing_events::ROUGH_SHOWN_IN_LIBRARY,
    );
    if !host.window.global::<RoughPlanModel>().get_running() {
        // "Current library filter" now means exactly these designs; its count follows.
        refresh_counts(&main, host);
    }
}

/// `RoughPlanModel.show_result_in_library`.
fn show_result_in_library(host: &Rc<Host>, index: i32) {
    if let Ok(index) = usize::try_from(index) {
        apply_target(host, target_of_result(host, index));
    }
}

/// `RoughPlanModel.show_all_in_library`.
fn show_all_in_library(host: &Rc<Host>) {
    apply_target(host, target_of_all(host));
}

/// `RoughPlanModel.open_help`: opens the chapter "Planning a rough" in the help window
/// (`gui::help`), which has the manual built in. If the help window cannot be opened, a
/// short help text goes to the view's hint line and a toast says why.
fn open_help(host: &Rc<Host>) {
    let Some(main) = host.main.upgrade() else {
        host.window
            .global::<RoughPlanModel>()
            .set_view_hint(HELP_FALLBACK.into());
        return;
    };
    if let Err(message) =
        crate::gui::help::open_topic(&main, crate::gui::help::topics::ROUGH_PLANNER)
    {
        help_failed(host, &message);
    }
}

/// The help window did not open: the hint line holds the short help and the planner says why.
fn help_failed(host: &Host, message: &str) {
    host.window
        .global::<RoughPlanModel>()
        .set_view_hint(HELP_FALLBACK.into());
    answer(host, message, MessageKind::Error);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        MessageModel,
        gui::{
            rough_plan::{
                editor_link::tests::memory_db,
                host::{close_planner_window, host_for_test},
                run::{DesignStatus, ResultsSource},
                saved::{
                    fixtures::{plain_block, sample_layout},
                    tests_db::library as saved_library,
                },
            },
            window_front::raised_windows,
        },
        settings::WorkerSettings,
    };
    use slint::Model;
    use std::{cell::RefCell, collections::BTreeMap};

    #[test]
    fn a_link_names_the_saved_plan_of_the_layouts() {
        pleochroma_cut_ui_units::on_ui_thread(|| {
            let (_main, host) = host_for_test(&memory_db());
            {
                let mut session = host.session.borrow_mut();
                session.run.shown.layouts = vec![sample_layout()];
                session.run.shown.source = ResultsSource::Planned;
                session
                    .saved
                    .bind_for_test(&saved_library(), 9, "Aqua", plain_block());
            }
            let label = || target_of_all(&host).expect("a target").label;
            assert_eq!(label(), label_for_all(Some("Aqua"), 1, 2));
            host.session.borrow_mut().run.shown.source = ResultsSource::Detached;
            assert_eq!(label(), label_for_all(None, 1, 2));
            close_planner_window();
        });
    }

    #[test]
    fn a_design_link_raises_the_main_window_before_it_selects() {
        pleochroma_cut_ui_units::on_ui_thread(|| {
            let (main, host) = host_for_test(&memory_db());
            let seen = Rc::new(RefCell::new(Vec::new()));
            let store = Rc::clone(&seen);
            main.global::<LibraryModel>()
                .on_select_diagram(move |id| {
                    store.borrow_mut().push((id, raised_windows().len()));
                });
            host.session.borrow_mut().run.shown.layouts = vec![sample_layout()];

            select_from_planner(&host, 2);
            assert_eq!(raised_windows(), ["MainWindow"]);
            assert_eq!(*seen.borrow(), [(2, 1)]);

            show_all_in_library(&host);
            assert_eq!(raised_windows().len(), 2);
            let model = main.global::<LibraryModel>();
            let label = label_for_all(None, 1, 2);
            assert_eq!(model.get_id_filter_label().as_str(), label);
            let ids: Vec<i32> = model.get_recent_import_filter().iter().collect();
            assert_eq!(ids, [1, 2]);

            let nothing =
                show_designs_in_library(&main, &host.db, &host.source, &[], "x".to_string());
            assert!(!nothing);
            assert_eq!(raised_windows().len(), 2);
            assert_eq!(model.get_id_filter_label().as_str(), label);

            *host.source.lock().expect("the source") =
                LibrarySource::Remote(WorkerSettings::default());
            select_from_planner(&host, 1);
            assert_eq!(raised_windows().len(), 2);
            assert_eq!(seen.borrow().len(), 1);

            *host.source.lock().expect("the source") = LibrarySource::Local;
            // A shown window keeps itself alive, so it is closed before its handle goes.
            main.hide().expect("the main window hides");
            drop(main);
            select_from_planner(&host, 1);
            assert_eq!(raised_windows(), ["MainWindow", "MainWindow"]);
            close_planner_window();
        });
    }

    #[test]
    fn a_library_link_that_shows_nothing_says_so_in_the_planner() {
        pleochroma_cut_ui_units::on_ui_thread(|| {
            let (main, host) = host_for_test(&memory_db());
            slint::ComponentHandle::show(&host.window).expect("the planner shows");
            let planner = host.window.global::<MessageModel>();
            let hint = || host.window.global::<RoughPlanModel>().get_view_hint();
            {
                let mut session = host.session.borrow_mut();
                session.run.shown.layouts = vec![sample_layout()];
                session.run.shown.statuses =
                    BTreeMap::from([(1, DesignStatus::Deleted), (2, DesignStatus::Deleted)]);
            }

            show_all_in_library(&host);
            assert_eq!(
                planner.get_text().as_str(),
                "None of these designs is in the library."
            );
            assert_eq!(planner.get_kind().as_str(), "info");
            assert_eq!(raised_windows(), [] as [&str; 0]);
            planner.invoke_dismiss_newest();

            show_result_in_library(&host, 5);
            show_result_in_library(&host, -1);
            assert_eq!(planner.get_text().as_str(), "");

            host.session.borrow_mut().run.shown.layouts = Vec::new();
            show_all_in_library(&host);
            assert_eq!(planner.get_text().as_str(), "");

            host.session.borrow_mut().run.shown.layouts = vec![sample_layout()];
            *host.source.lock().expect("the source") =
                LibrarySource::Remote(WorkerSettings::default());
            show_all_in_library(&host);
            assert_eq!(planner.get_text().as_str(), "");
            *host.source.lock().expect("the source") = LibrarySource::Local;

            help_failed(&host, "No window.");
            assert_eq!(planner.get_text().as_str(), "No window.");
            assert_eq!(planner.get_kind().as_str(), "error");
            assert_eq!(hint().as_str(), HELP_FALLBACK);
            planner.invoke_dismiss_newest();
            assert_eq!(main.get_toast_message().as_str(), "");

            host.window
                .global::<RoughPlanModel>()
                .set_view_hint("".into());
            drop(main);
            open_help(&host);
            assert_eq!(hint().as_str(), HELP_FALLBACK);
            assert_eq!(planner.get_text().as_str(), "");
            close_planner_window();
        });
    }

    #[test]
    fn a_successful_link_counts_again_only_when_no_plan_runs() {
        pleochroma_cut_ui_units::on_ui_thread(|| {
            let (_main, host) = host_for_test(&memory_db());
            let model = host.window.global::<RoughPlanModel>();
            host.session.borrow_mut().run.shown.layouts = vec![sample_layout()];
            model.set_filter_count(7);
            model.set_running(true);
            show_all_in_library(&host);
            assert_eq!(model.get_filter_count(), 7);
            model.set_running(false);
            show_all_in_library(&host);
            assert_eq!(model.get_filter_count(), -1);
            close_planner_window();
        });
    }

    #[test]
    fn each_library_link_shows_what_it_names() {
        pleochroma_cut_ui_units::on_ui_thread(|| {
            let (main, host) = host_for_test(&memory_db());
            let mut one = sample_layout();
            for stone in &mut one.stones {
                stone.entry_id = 1;
            }
            host.session.borrow_mut().run.shown.layouts = vec![sample_layout(), one];
            let library = main.global::<LibraryModel>();
            let selected = Rc::new(RefCell::new(Vec::new()));
            let store = Rc::clone(&selected);
            library.on_select_diagram(move |id| store.borrow_mut().push(id));
            let model = host.window.global::<RoughPlanModel>();
            let shown = || {
                (
                    library.get_id_filter_label().to_string(),
                    library.get_recent_import_filter().iter().collect::<Vec<i32>>(),
                )
            };

            model.invoke_show_result_in_library(0);
            assert_eq!(shown(), (label_for_result(None, 1, 2), vec![1, 2]));

            model.invoke_show_result_in_library(1);
            let second = (label_for_result(None, 2, 1), vec![1]);
            assert_eq!(shown(), second);

            model.invoke_show_result_in_library(2);
            model.invoke_show_result_in_library(-1);
            assert_eq!(shown(), second);

            library.set_search_text("oval".into());
            model.invoke_show_result_in_library(0);
            let narrowed = (narrowed_label(&label_for_result(None, 1, 2)), vec![1, 2]);
            assert_eq!(shown(), narrowed);

            model.invoke_select_design(2);
            assert_eq!(shown(), narrowed);
            assert_eq!(*selected.borrow(), [2]);
            close_planner_window();
        });
    }

    #[test]
    fn ids_beyond_i32_are_skipped_and_the_rest_is_sorted_and_deduplicated() {
        let big = i64::from(i32::MAX) + 1;
        assert_eq!(filter_ids(&[5, big, 3, 5, -1]), vec![-1, 3, 5]);
        assert_eq!(filter_ids(&[big]), Vec::<i32>::new());
        assert_eq!(filter_ids(&[]), Vec::<i32>::new());
    }
}
