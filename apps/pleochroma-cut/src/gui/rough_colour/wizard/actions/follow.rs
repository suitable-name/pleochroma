//! How the window follows the planner, the Locate window and the color stored with the plan.

use super::{
    Host, load_stored, push_all, set_error, set_status, settle::settled, settle_typed, spawn_job,
    steps,
};
use crate::{
    gui::rough_colour::wizard::{
        question::Question,
        state::{LocateFacts, LocateOffer, PlanSync, RestoreSummary, RestoredColour, StoredOffer},
        view_model,
    },
    settings::SettingsPersister,
};
use pleochroma::optics::chromophore::ChromophoreCatalogue;
use pleochroma_cut_core::rough_plan::locate::RigProfile;
use slint::ComponentHandle as _;
use std::rc::Rc;

/// Why the fit and the zones are gone when the planner shows another plan.
const PLAN_REPLACED: &str =
    "The Rough Planner now shows another plan, so the fit and zones of the earlier plan were cleared.";

/// Takes the typed numbers before a change that comes from another window. A text that is
/// refused is told and stays in its field, and the change goes on.
fn take_typed(host: &Rc<Host>) {
    if let Err(sentence) = settle_typed(host) {
        set_error(host, &sentence);
    }
}

/// Reads the planner's rough, the locate window's alignment and the stored rigs again. `reason`
/// says why work is cleared now; it stays on the error line.
pub fn refresh_from_planner(host: &Rc<Host>, reason: Option<&'static str>) {
    take_typed(host);
    let context = (host.link.context)();
    host.state.borrow_mut().take_context(context);
    follow_locate(host);
    {
        let mut state = host.state.borrow_mut();
        let settled = steps::settle(state.step, &state.facts());
        state.step = settled;
    }
    if view_model_host_names_needed() {
        let mut names = vec!["Unknown".to_owned()];
        names.extend(
            ChromophoreCatalogue::global()
                .hosts
                .iter()
                .map(|h| h.name.clone()),
        );
        host.window
            .set_host_names(slint::ModelRc::new(slint::VecModel::from(
                names
                    .into_iter()
                    .map(slint::SharedString::from)
                    .collect::<Vec<_>>(),
            )));
    }
    begin_restore(host, reason);
    push_all(host);
}

/// Reads the stored color of the saved plan the planner shows, while its offer is due: the
/// cached working-resolution photos, the zones and the fit report come back, so Compare and
/// Accept work without the original photos. Nothing already worked on is replaced. A `reason`
/// is shown at once and stands before whatever the job then says.
fn begin_restore(host: &Rc<Host>, reason: Option<&'static str>) {
    if let Some(reason) = reason {
        set_error(host, reason);
    }
    let due = host.state.borrow_mut().restore_due();
    let Some(plan_id) = due else {
        return;
    };
    let vault = host.link.vault.clone();
    spawn_job(
        host,
        "Loading the stored rough color...",
        move |cancel, _| load_stored(&vault, plan_id, &cancel),
        move |host, result| restore_done(host, reason, result),
    );
}

/// Takes the answer of the restore job, which settles the offer. With a `reason` everything goes
/// to the error line, because work was cleared.
pub(in crate::gui::rough_colour::wizard) fn restore_done(
    host: &Rc<Host>,
    reason: Option<&'static str>,
    result: Result<Option<RestoredColour>, String>,
) {
    host.state.borrow_mut().stored_offer = if result.is_ok() {
        StoredOffer::Settled
    } else {
        StoredOffer::OnRequest
    };
    match result {
        Ok(None) => {
            if let Some(reason) = reason {
                set_error(host, reason);
            }
        }
        Ok(Some(restored)) => {
            let summary = {
                let mut state = host.state.borrow_mut();
                let summary = state.adopt_restored(restored);
                let settled = steps::settle(state.step, &state.facts());
                state.step = settled;
                summary
            };
            show_restored(host, reason, &summary);
        }
        Err(message) => set_error(host, &with_reason(reason, &message)),
    }
    push_all(host);
}

/// Says what came back: on the status line, or on the error line when work was cleared or a part
/// could not be used.
fn show_restored(host: &Host, reason: Option<&str>, summary: &RestoreSummary) {
    if reason.is_none() && summary.problems.is_empty() {
        set_status(host, &summary.sentence());
    } else {
        set_error(host, &with_reason(reason, &summary.sentence()));
    }
}

/// `text` behind the reason, when there is one.
fn with_reason(reason: Option<&str>, text: &str) -> String {
    reason.map_or_else(|| text.to_owned(), |reason| format!("{reason} {text}"))
}

const fn view_model_host_names_needed() -> bool {
    crate::gui::zoning_ui::host_picker_visible()
}

/// Takes the planner's live saved-plan facts: a plan saved while the window is open gives Accept
/// its plan id without closing and reopening the window. Mesh, rig and alignment changes are not
/// taken here (see [`refresh_from_planner`]). Another plan clears the work of the earlier one,
/// settles the step and reads the new plan's color.
pub(super) fn sync_plan_id(host: &Rc<Host>) -> PlanSync {
    let synced = (host.link.context)().map_or(PlanSync::Unchanged, |live| {
        host.state.borrow_mut().adopt_plan_id(&live)
    });
    if synced == PlanSync::Replaced {
        {
            let mut state = host.state.borrow_mut();
            let settled = steps::settle(state.step, &state.facts());
            state.step = settled;
        }
        begin_restore(host, Some(PLAN_REPLACED));
    }
    synced
}

/// The Rough Planner saved, renamed or detached the plan (the planner's push,
/// `colour_link::source_changed`).
///
/// The window takes the plan id at once and redraws, so Accept is enabled and the sentence is
/// right without a click on a step. Nothing changes when the saved plan is not the rough the
/// wizard shows.
pub fn plan_saved(host: &Rc<Host>) {
    take_typed(host);
    // A save rewrites the plan row and carries the color and the photos over. Accept reads the
    // stored data on its worker and compares those only, so nothing is read here. A save under
    // another plan is found by the sync below and forgets the loaded color.
    if let Some(loaded) = host.state.borrow_mut().loaded_colour.as_mut() {
        loaded.plan_saved = true;
    }
    sync_plan_id(host);
    push_all(host);
}

/// "Reload Stored Color": reads the plan's data again. The window's work is dropped only when
/// the data has arrived.
pub(super) fn reload_stored(host: &Rc<Host>) {
    let due = host.state.borrow().reload_due();
    let Some(plan_id) = due else {
        return;
    };
    set_error(host, "");
    let vault = host.link.vault.clone();
    spawn_job(
        host,
        "Loading the stored rough color...",
        move |cancel, _| load_stored(&vault, plan_id, &cancel),
        reload_done,
    );
    push_all(host);
}

/// Takes the answer of the reload job.
fn reload_done(host: &Rc<Host>, answer: Result<Option<RestoredColour>, String>) {
    let taken = host.state.borrow_mut().take_reload(answer);
    match taken {
        Ok(Some(summary)) => show_restored(host, None, &summary),
        Ok(None) => set_status(host, "This saved plan holds no rough color."),
        Err(message) => set_error(host, &message),
    }
    push_all(host);
}

/// A pick in the rig list. The rig in use changes nothing; another one asks first when work
/// would go that is stored nowhere. The list is pushed before this returns.
pub(super) fn select_rig(host: &Rc<Host>, index: i32) {
    // A number typed without Enter goes into the state before the rig can drop anything.
    if !settled(host) {
        view_model::push_rig(host);
        return;
    }
    let picked = {
        let state = host.state.borrow();
        usize::try_from(index)
            .ok()
            .filter(|&i| state.rig_index != Some(i))
            .and_then(|i| state.rigs.get(i))
            .map(|rig| (rig.name.clone(), state.rig_work_at_risk()))
    };
    let Some((name, at_risk)) = picked else {
        view_model::push_rig(host);
        return;
    };
    if at_risk {
        host.state.borrow_mut().question = Some(Question::ChangeRig { name });
        view_model::push_question(host);
        view_model::push_rig(host);
        return;
    }
    host.state.borrow_mut().pick_rig(&name);
    push_all(host);
}

fn stored_rigs() -> Vec<RigProfile> {
    SettingsPersister::installed_for_this_thread()
        .map_or_default(|persister| persister.snapshot().rig_profiles)
}

/// Looks at the rigs and the alignment as they are now.
fn follow_locate(host: &Rc<Host>) {
    let facts = LocateFacts {
        rigs: stored_rigs(),
        alignment: (host.link.alignment)(),
    };
    follow_facts(host, facts);
}

/// Takes `facts`, asks about them, or notes that a running step has to end first. Pushes
/// nothing.
fn follow_facts(host: &Rc<Host>, facts: LocateFacts) {
    let mut state = host.state.borrow_mut();
    if state.job.is_some() {
        state.locate_waiting = true;
        return;
    }
    if state.offer_locate(&facts) == LocateOffer::Ask {
        // It replaces any open question: that one acts on a rig list that is out of date.
        state.question = Some(Question::TakeLocate(Box::new(facts)));
    } else if matches!(state.question, Some(Question::TakeLocate(_))) {
        state.question = None;
    }
}

/// The Locate window or the rig editor changed a rig or the alignment.
pub fn locate_changed(host: &Rc<Host>) {
    // A hidden window reads everything when it is opened again.
    if !host.window.window().is_visible() {
        return;
    }
    take_typed(host);
    follow_locate(host);
    push_all(host);
}

/// The running step has ended: what waited for it happens now.
pub fn window_free(host: &Rc<Host>) {
    let waiting = std::mem::take(&mut host.state.borrow_mut().locate_waiting);
    if waiting {
        locate_changed(host);
    }
    begin_restore(host, None);
}

#[cfg(test)]
mod tests;
