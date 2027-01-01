//! The saved plans list: refreshing it, renaming and deleting entries.

use super::{
    MessageKind, RESULTS_TAB_SAVED, answer,
    naming::clean_plan_name,
    show_error, spawn_task,
    store::{self, ListedPlan, RenameRefusal},
};
use crate::{
    RoughPlanModel, RoughUi, SavedRoughPlanRow,
    gui::{
        model_sync::{kept_id, sync_rows},
        rough_plan::{colour_link, editing, host::Host, view},
    },
};
use slint::ComponentHandle;
use std::rc::Rc;
use tracing::warn;

/// The list row of a stored plan; `None` for an id a Slint `int` cannot hold.
fn row_of(plan: ListedPlan) -> Option<SavedRoughPlanRow> {
    let id = i32::try_from(plan.id)
        .inspect_err(|_| {
            warn!(
                "Rough planner: saved plan {} has an id too large to list",
                plan.id
            );
        })
        .ok()?;
    Some(SavedRoughPlanRow {
        id,
        name: plan.name.into(),
        summary: plan.summary.into(),
        date: plan.date.into(),
    })
}

/// Reloads the list from the database on a worker thread. Overlapping refreshes are
/// harmless: only the newest answer is shown.
pub(super) fn refresh_list(host: &Host) {
    let seq = {
        let mut session = host.session.borrow_mut();
        session.saved.list_seq += 1;
        session.saved.list_seq
    };
    spawn_task(
        host,
        "The saved plans could not be listed",
        store::list_saved,
        move |host, result| land_list(host, seq, result),
    );
}

/// The answer of the list request number `seq`; an older one than the newest is dropped.
pub(super) fn land_list(host: &Host, seq: u64, result: Result<Vec<ListedPlan>, String>) {
    if host.session.borrow().saved.list_seq != seq {
        return;
    }
    match result {
        Ok(plans) => show_list(host, plans.into_iter().filter_map(row_of).collect()),
        Err(message) => show_error(host, &message),
    }
}

/// Shows `rows` as the list, changing it in place so that a plan keeps its card (and with it the
/// keyboard and a typed name), and forgets what was open for a plan that is gone.
fn show_list(host: &Host, rows: Vec<SavedRoughPlanRow>) {
    let model = host.window.global::<RoughPlanModel>();
    sync_rows(
        &model.get_saved_plans(),
        rows,
        |row| row.id,
        |list| model.set_saved_plans(list),
    );
    let plans = model.get_saved_plans();
    let state = host.window.global::<RoughUi>();
    state.set_menu_id(kept_id(state.get_menu_id(), &plans, |row| row.id));
    state.set_rename_id(kept_id(state.get_rename_id(), &plans, |row| row.id));
    state.set_delete_id(kept_id(state.get_delete_id(), &plans, |row| row.id));
}

/// Says why plan `id` was not renamed: under its name field while that is open, else on the
/// error line. While the Saved Plans tab is not on screen neither place is drawn, so a message
/// says it too.
fn refuse_name(host: &Host, id: i64, sentence: &str) {
    let state = host.window.global::<RoughUi>();
    if i64::from(state.get_rename_id()) == id {
        state.set_rename_problem(sentence.into());
        state.set_rename_refusals(state.get_rename_refusals().wrapping_add(1));
    } else {
        show_error(host, sentence);
    }
    if host.window.global::<RoughPlanModel>().get_results_tab() != RESULTS_TAB_SAVED {
        answer(host, sentence, MessageKind::Warning);
    }
}

/// The plan on screen has a name in the session and in the banner above the results; both
/// follow a rename of that plan.
fn follow_rename(host: &Rc<Host>, id: i64, name: &str) {
    let (ours, banner) = {
        let mut session = host.session.borrow_mut();
        let ours = session.plan_renamed(id, name);
        (ours, session.run.banner())
    };
    if !ours {
        return;
    }
    let model = host.window.global::<RoughPlanModel>();
    if !model.get_loaded_banner().is_empty() {
        model.set_loaded_banner(banner.into());
    }
    colour_link::source_changed(host);
}

/// The end of a rename.
pub(super) fn land_rename(
    host: &Rc<Host>,
    id: i64,
    name: &str,
    result: Result<(), RenameRefusal>,
) {
    match result {
        Ok(()) => {
            follow_rename(host, id, name);
            refresh_list(host);
            let state = host.window.global::<RoughUi>();
            if i64::from(state.get_rename_id()) == id {
                state.set_rename_id(-1);
            }
        }
        // A plan that no longer exists must leave the list.
        Err(refusal @ RenameRefusal::Gone(_)) => {
            show_error(host, refusal.sentence());
            refresh_list(host);
        }
        Err(refusal) => refuse_name(host, id, refusal.sentence()),
    }
}

/// The end of a delete: `Ok(false)` says the plan was gone already.
pub(super) fn land_delete(host: &Rc<Host>, id: i64, result: Result<bool, String>) {
    match result {
        Ok(deleted) => {
            let lost = host.session.borrow_mut().plan_deleted(id);
            if lost {
                source_lost(host);
            }
            if !deleted {
                show_error(host, &store::gone_message(id));
            }
        }
        Err(message) => show_error(host, &message),
    }
    refresh_list(host);
}

/// The stored plan of the layouts on screen is gone: the window drops the banner and the
/// plan's rough color, and marks the layouts unsaved.
pub(super) fn source_lost(host: &Rc<Host>) {
    host.window
        .global::<RoughPlanModel>()
        .set_loaded_banner("".into());
    editing::push_history_flags(host);
    colour_link::source_changed(host);
    view::redraw_results(host);
}

/// `RoughPlanModel.rename_saved`.
pub(super) fn rename_saved(host: &Host, id: i64, new_name: &str) {
    host.window
        .global::<RoughUi>()
        .set_rename_problem("".into());
    let name = clean_plan_name(new_name);
    if name.is_empty() {
        refuse_name(host, id, "A saved plan needs a name.");
        return;
    }
    let stored_name = name.clone();
    spawn_task(
        host,
        "The plan could not be renamed",
        move |db| Ok(store::rename_saved(db, id, &stored_name)),
        move |host, result| {
            let answer = result.unwrap_or_else(|lost| Err(RenameRefusal::Failed(lost)));
            land_rename(host, id, &name, answer);
        },
    );
}

/// `RoughPlanModel.delete_saved` (the window asked for confirmation already).
pub(super) fn delete_saved(host: &Rc<Host>, id: i64) {
    spawn_task(
        host,
        "The plan could not be deleted",
        move |db| store::delete_saved(db, id),
        move |host, result| land_delete(host, id, result),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        MainWindow, MessageModel,
        gui::rough_plan::{
            editor_link::tests::memory_db,
            host::{close_planner_window, host_for_test},
        },
    };
    use pleochroma_cut_ui_units::on_ui_thread;
    use slint::Model as _;

    fn row(id: i32, name: &str) -> SavedRoughPlanRow {
        SavedRoughPlanRow {
            id,
            name: name.into(),
            ..SavedRoughPlanRow::default()
        }
    }

    fn open_state(host: &Host) -> (i32, i32, i32) {
        let state = host.window.global::<RoughUi>();
        (
            state.get_menu_id(),
            state.get_rename_id(),
            state.get_delete_id(),
        )
    }

    #[test]
    fn the_open_state_goes_with_its_plan() {
        on_ui_thread(|| {
            let (_main, host) = host_for_test(&memory_db());
            let model = host.window.global::<RoughPlanModel>();
            let state = host.window.global::<RoughUi>();
            show_list(&host, vec![row(7, "A"), row(9, "B")]);
            let kept = model.get_saved_plans();
            state.set_menu_id(9);
            state.set_rename_id(7);
            state.set_delete_id(9);

            show_list(&host, vec![row(11, "New"), row(7, "A"), row(9, "B")]);
            assert_eq!(open_state(&host), (9, 7, 9));
            assert!(model.get_saved_plans() == kept, "the same list object");
            assert_eq!(model.get_saved_plans().row_count(), 3);

            show_list(&host, vec![row(11, "New"), row(9, "B")]);
            assert_eq!(open_state(&host), (9, -1, 9));

            show_list(&host, Vec::new());
            assert_eq!(open_state(&host), (-1, -1, -1));
            close_planner_window();
        });
    }

    /// A planner on the Saved Plans tab with the plans 7 and 9, renaming plan 7.
    fn renaming() -> (MainWindow, Rc<Host>) {
        let (main, host) = host_for_test(&memory_db());
        show_list(&host, vec![row(7, "A"), row(9, "B")]);
        host.window
            .global::<RoughPlanModel>()
            .set_results_tab(RESULTS_TAB_SAVED);
        host.window.global::<RoughUi>().set_rename_id(7);
        (main, host)
    }

    /// The renamed id, the sentence under the field, the refusals and the error line.
    fn seen(host: &Host) -> (i32, String, i32, String) {
        let state = host.window.global::<RoughUi>();
        (
            state.get_rename_id(),
            state.get_rename_problem().to_string(),
            state.get_rename_refusals(),
            host.window
                .global::<RoughPlanModel>()
                .get_error_text()
                .to_string(),
        )
    }

    fn no_message(main: &MainWindow, host: &Host) {
        assert_eq!(main.get_toast_message().as_str(), "");
        assert_eq!(
            host.window.global::<MessageModel>().get_text().as_str(),
            ""
        );
    }

    const TAKEN: &str = "Another saved plan is called \"B\". Type another name, for example \
                         \"B (2)\".";

    /// What [`seen`] is expected to answer.
    fn own(id: i32, problem: &str, count: i32, error: &str) -> (i32, String, i32, String) {
        (id, problem.to_string(), count, error.to_string())
    }

    #[test]
    fn a_refused_new_name_stays_in_its_field() {
        const FAILED: &str = "The plan could not be renamed.";
        const GONE: &str = "The saved plan was removed.";
        const BLANK: &str = "A saved plan needs a name.";
        on_ui_thread(|| {
            let (main, host) = renaming();
            rename_saved(&host, 7, "   ");
            assert_eq!(seen(&host), own(7, BLANK, 1, ""));
            rename_saved(&host, 7, "   ");
            assert_eq!(seen(&host), own(7, BLANK, 2, ""));
            no_message(&main, &host);

            for (refusal, sentence) in [
                (RenameRefusal::Taken(TAKEN.into()), TAKEN),
                (RenameRefusal::Failed(FAILED.into()), FAILED),
            ] {
                let (main, host) = renaming();
                land_rename(&host, 7, "B", Err(refusal));
                assert_eq!(seen(&host), own(7, sentence, 1, ""));
                no_message(&main, &host);
            }

            let (main, host) = renaming();
            let listed = host.session.borrow().saved.list_seq;
            land_rename(&host, 7, "B", Err(RenameRefusal::Gone(GONE.into())));
            assert_eq!(seen(&host), own(7, "", 0, GONE));
            assert_eq!(host.session.borrow().saved.list_seq, listed + 1);
            no_message(&main, &host);
            close_planner_window();
        });
    }

    #[test]
    fn the_end_of_a_rename_closes_only_its_own_field() {
        on_ui_thread(|| {
            let (main, host) = renaming();
            let listed = host.session.borrow().saved.list_seq;
            land_rename(&host, 7, "B", Ok(()));
            assert_eq!(seen(&host), own(-1, "", 0, ""));
            assert_eq!(host.session.borrow().saved.list_seq, listed + 1);
            no_message(&main, &host);

            let (main, host) = renaming();
            host.window.global::<RoughUi>().set_rename_id(9);
            land_rename(&host, 7, "B", Ok(()));
            assert_eq!(seen(&host), own(9, "", 0, ""));
            no_message(&main, &host);

            let (main, host) = renaming();
            host.window.global::<RoughUi>().set_rename_id(9);
            land_rename(&host, 7, "B", Err(RenameRefusal::Taken(TAKEN.into())));
            assert_eq!(seen(&host), own(9, "", 0, TAKEN));
            no_message(&main, &host);

            let (_main, host) = renaming();
            host.window
                .global::<RoughPlanModel>()
                .set_results_tab(0);
            host.window.show().expect("the planner shows");
            land_rename(&host, 7, "B", Err(RenameRefusal::Taken(TAKEN.into())));
            assert_eq!(seen(&host), own(7, TAKEN, 1, ""));
            assert_eq!(
                host.window.global::<MessageModel>().get_text().as_str(),
                TAKEN
            );
            close_planner_window();
        });
    }
}
