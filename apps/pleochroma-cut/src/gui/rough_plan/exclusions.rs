//! The designs the planner leaves out: reading the list from the library database,
//! showing it in the window, and the Exclude and Restore actions.
//!
//! The mark itself lives in the library database (`Database::set_planner_excluded`); the
//! session keeps the list as last read. The window mirrors it in three places: the
//! "Excluded designs" list under the candidate choice, the Exclude pill on every design
//! row of the results, and the two design counts (whose query reads the marks itself).
//!
//! The database lock is never waited on from the UI thread (it may be held for seconds by an
//! import or a search): every read and write is a job for the exclusion thread ([`jobs`]),
//! and the window shows an answer when it arrives ([`apply_answer`]).

mod jobs;

pub(super) use self::jobs::ExclusionWorker;
use self::jobs::{Answer, Change, Job};
use super::{
    counts::{is_remote, refresh_counts},
    host::{Host, on_host},
    saved::{announce, show_error, show_status},
};
use crate::{RoughPlanModel, RoughPlanStoneGroup, gui::messages::MessageKind};
use pleochroma_editor::rough_planner::{
    exclusions::{change_message, display_order},
    results::to_i32,
};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::{
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
};

/// Shown when the exclusions are changed while a remote library is active: the marks
/// belong to the local library.
const REMOTE_REFUSAL: &str = "Switch to the local library to change which designs are planned.";

/// Shown when a change is asked for while the one before it is still being saved.
pub(super) const SAVING_MESSAGE: &str =
    "The last change to the excluded designs is still being saved. Try again in a moment.";

/// Registers the Exclude, Restore and Restore all callbacks on the planner window.
pub(super) fn setup_callbacks(host: &Rc<Host>) {
    let model = host.window.global::<RoughPlanModel>();
    model.on_toggle_exclude(|entry_id| on_host(|host| toggle(host, entry_id)));
    model.on_restore_excluded(|entry_id| on_host(|host| restore(host, entry_id)));
    model.on_restore_all_excluded(|| on_host(restore_all));
}

/// Shows `excluded`, the designs the library has marked: the list under the candidate
/// choice, its count and the Exclude pills of the rows on screen.
fn show_list(host: &Rc<Host>, excluded: BTreeMap<i64, String>) {
    let (ids, names): (Vec<i32>, Vec<SharedString>) = display_order(&excluded)
        .into_iter()
        .map(|(id, title)| (id, SharedString::from(title)))
        .unzip();
    host.session.borrow_mut().excluded = excluded;
    let model = host.window.global::<RoughPlanModel>();
    model.set_excluded_count(to_i32(ids.len()));
    model.set_excluded_ids(ModelRc::new(VecModel::from(ids)));
    model.set_excluded_names(ModelRc::new(VecModel::from(names)));
    sync_row_flags(host);
}

/// Asks the exclusion thread to read the excluded designs from the library; they are shown
/// when the answer arrives ([`apply_answer`]). On a database error the message is shown then
/// and the list stays as it was. Never waits for the database.
pub(super) fn reload(host: &Rc<Host>) {
    host.exclusions.submit(Job::Read);
}

/// Asks for fresh design counts, unless a plan runs (it has its candidate designs already).
/// The counts read the marks themselves, on their own thread.
fn recount(host: &Rc<Host>) {
    if host.window.global::<RoughPlanModel>().get_running() {
        return;
    }
    if let Some(main) = host.main.upgrade() {
        refresh_counts(&main, host);
    }
}

/// The exclusions changed, here or in the library window: the list and the row flags are
/// read again and, unless a plan runs, so are the design counts.
pub(super) fn changed(host: &Rc<Host>) {
    reload(host);
    recount(host);
}

/// Applies what the exclusion thread found: the list as the library holds it after the job
/// and, for a write, its outcome. Runs on the UI thread, in the order of the jobs.
///
/// A failed write shows its error (and the list the library still has); a successful one
/// asks for fresh counts and says what changed. A list that could not be read shows its
/// error and leaves the list as it was, unless the write's error is the one to show.
fn apply_answer(host: &Rc<Host>, answer: Answer) {
    let Answer { write, listed } = answer;
    if write.is_some() {
        host.exclusions.write_answered();
    }
    let write_failed = matches!(write, Some(Err(_)));
    match listed {
        Ok(list) => show_list(host, list),
        Err(message) if !write_failed => show_error(host, &message),
        Err(_) => {}
    }
    match write {
        None => {}
        Some(Err(message)) => show_error(host, &message),
        Some(Ok(change)) => {
            recount(host);
            let message = change_message(&change, &host.session.borrow().excluded);
            announce(host, &message, MessageKind::Success);
        }
    }
}

/// Sets the `excluded` flag of every design group in `groups` to whether the group's
/// design is in `excluded`. A group that already shows the right flag is not written.
fn flag_groups(groups: &ModelRc<RoughPlanStoneGroup>, excluded: &BTreeSet<i64>) {
    for index in 0..groups.row_count() {
        let Some(mut group) = groups.row_data(index) else {
            continue;
        };
        let flag = excluded.contains(&i64::from(group.entry_id));
        if group.excluded != flag {
            group.excluded = flag;
            groups.set_row_data(index, group);
        }
    }
}

/// Brings the Exclude pill of every design row of the results on screen in line with the
/// session's list of excluded designs.
pub(super) fn sync_row_flags(host: &Rc<Host>) {
    let excluded: BTreeSet<i64> = host.session.borrow().excluded.keys().copied().collect();
    let results = host.window.global::<RoughPlanModel>().get_results();
    for index in 0..results.row_count() {
        if let Some(row) = results.row_data(index) {
            flag_groups(&row.groups, &excluded);
        }
    }
}

/// Whether the exclusions may change now. A remote library is refused with a message (the
/// marks belong to the local library); a running plan is refused quietly (it works on the
/// designs it started with); a change that comes while the one before it is still being
/// saved is refused with a note (it would be worked out from a list that is about to change).
fn may_change(host: &Rc<Host>) -> bool {
    if is_remote(&host.source) {
        show_error(host, REMOTE_REFUSAL);
        return false;
    }
    if host.window.global::<RoughPlanModel>().get_running() {
        return false;
    }
    if host.exclusions.writes_pending() {
        show_status(host, SAVING_MESSAGE);
        return false;
    }
    true
}

/// Asks the exclusion thread to mark (`excluded`) or unmark `ids` in the library; the
/// window shows the outcome when the answer arrives ([`apply_answer`]).
fn request_write(host: &Rc<Host>, ids: Vec<i64>, excluded: bool, change: Change) {
    let job = Job::Write {
        ids,
        excluded,
        change,
    };
    host.exclusions.submit(job);
}

/// The title to call design `id` by: the library's when it is excluded, else the one the
/// results on screen carry for it, else its number.
fn title_of(host: &Host, id: i64) -> String {
    let session = host.session.borrow();
    session
        .excluded
        .get(&id)
        .or_else(|| session.run.shown.titles.get(&id))
        .cloned()
        .unwrap_or_else(|| format!("Design #{id}"))
}

/// Excludes or restores one design; the answer says so ([`change_message`]).
fn set_excluded(host: &Rc<Host>, id: i64, excluded: bool) {
    let before = title_of(host, id);
    request_write(
        host,
        vec![id],
        excluded,
        Change::One {
            id,
            before,
            excluded,
        },
    );
}

/// `RoughPlanModel.toggle_exclude`: excludes design `entry_id`, or restores it when it is
/// excluded already.
fn toggle(host: &Rc<Host>, entry_id: i32) {
    if !may_change(host) {
        return;
    }
    let id = i64::from(entry_id);
    let excluded = !host.session.borrow().excluded.contains_key(&id);
    set_excluded(host, id, excluded);
}

/// `RoughPlanModel.restore_excluded`: takes design `entry_id` back into the planner.
fn restore(host: &Rc<Host>, entry_id: i32) {
    if may_change(host) {
        set_excluded(host, i64::from(entry_id), false);
    }
}

/// `RoughPlanModel.restore_all_excluded`: takes every excluded design back into the
/// planner.
fn restore_all(host: &Rc<Host>) {
    if !may_change(host) {
        return;
    }
    let ids: Vec<i64> = host.session.borrow().excluded.keys().copied().collect();
    if !ids.is_empty() {
        request_write(host, ids, false, Change::All);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn group(entry_id: i32, excluded: bool) -> RoughPlanStoneGroup {
        RoughPlanStoneGroup {
            entry_id,
            excluded,
            ..RoughPlanStoneGroup::default()
        }
    }

    fn flags(groups: &ModelRc<RoughPlanStoneGroup>) -> Vec<(i32, bool)> {
        (0..groups.row_count())
            .filter_map(|index| groups.row_data(index))
            .map(|group| (group.entry_id, group.excluded))
            .collect()
    }

    #[test]
    fn the_row_flags_follow_the_excluded_set_both_ways() {
        let groups = ModelRc::new(VecModel::from(vec![
            group(1, false),
            group(2, true),
            group(3, false),
            group(4, true),
        ]));
        let excluded = BTreeSet::from([1, 4, 99]);
        flag_groups(&groups, &excluded);
        assert_eq!(
            flags(&groups),
            vec![(1, true), (2, false), (3, false), (4, true)]
        );
        // Nothing excluded: every flag clears.
        flag_groups(&groups, &BTreeSet::new());
        assert!(flags(&groups).iter().all(|&(_, flag)| !flag));
    }

    #[test]
    fn a_row_that_already_shows_the_right_flag_is_not_written() {
        use std::cell::Cell;

        /// A model that counts the writes it gets.
        struct Counting {
            inner: VecModel<RoughPlanStoneGroup>,
            writes: Rc<Cell<usize>>,
        }
        impl Model for Counting {
            type Data = RoughPlanStoneGroup;
            fn row_count(&self) -> usize {
                self.inner.row_count()
            }
            fn row_data(&self, row: usize) -> Option<Self::Data> {
                self.inner.row_data(row)
            }
            fn set_row_data(&self, row: usize, data: Self::Data) {
                self.writes.set(self.writes.get() + 1);
                self.inner.set_row_data(row, data);
            }
            fn model_tracker(&self) -> &dyn slint::ModelTracker {
                self.inner.model_tracker()
            }
        }

        let writes = Rc::new(Cell::new(0));
        let groups = ModelRc::new(Counting {
            inner: VecModel::from(vec![group(1, true), group(2, false)]),
            writes: Rc::clone(&writes),
        });
        flag_groups(&groups, &BTreeSet::from([1]));
        assert_eq!(writes.get(), 0, "both rows were right already");
        flag_groups(&groups, &BTreeSet::from([2]));
        assert_eq!(writes.get(), 2, "both rows flipped");
    }
}
