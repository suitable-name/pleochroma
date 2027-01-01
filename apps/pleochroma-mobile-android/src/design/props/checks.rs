//! The Checks tab: the verdict, the findings with their fixes, the proportions and the
//! preform fields.
//!
//! A fix is planned on a background queue (planning solves candidate designs) and applied on
//! the UI thread as one undoable edit, unless the design moved on meanwhile.
//!
//! A removal asks its question on its row before it is planned. The snap to meet points is
//! planned first: its question names the facets it would cut away, which only planning finds,
//! so the planned fix waits behind the shell's dialog ([`DIALOG_FIX_CONFIRM`]) and is applied
//! only when the user agrees. A refused plan shows its sentence as a toast instead.

use std::{
    cell::RefCell,
    panic::{AssertUnwindSafe, catch_unwind},
};

use pleochroma_mobile_core::{
    app_state::AppState,
    design_props::{
        ChecksView, PlannedFix, ProportionRow, WarningRow, apply_planned_fix, checks, fix_request,
    },
    tasks::BackgroundQueue,
};
use slint::{ComponentHandle, ModelRc, VecModel};

use super::{HANDLE, Pushed, bind1, string_model};
use crate::{
    AppWindow, ProportionItem, PropsModel, Shell, WarningItem,
    design::{Shared, after_edit, refresh},
    push::toast,
};

/// The dialog id of a planned fix's question (the snap to meet points). The Checks tab owns
/// the shell's ids 5000-5099 (`design::dialog_owner`).
const DIALOG_FIX_CONFIRM: i32 = 5001;

thread_local! {
    /// The planned fix waiting behind [`DIALOG_FIX_CONFIRM`].
    static PENDING_FIX: RefCell<Option<PlannedFix>> = const { RefCell::new(None) };
    /// Where fixes are planned, made at the first use.
    static FIXES: RefCell<Option<BackgroundQueue>> = const { RefCell::new(None) };
}

/// Connects the Checks tab's callbacks.
pub(super) fn wire(window: &AppWindow, state: &Shared) {
    let props = window.global::<PropsModel>();
    props.on_fix_warning(bind1(window, state, fix_warning));
    props.on_show_warning(bind1(window, state, show_warning));
}

/// The Fix button of finding `index` was pressed: plan on a worker, then apply.
fn fix_warning(window: &AppWindow, state: &Shared, index: i32) {
    let Ok(index) = usize::try_from(index) else {
        return;
    };
    let request = fix_request(&state.borrow(), index);
    match request {
        Err(message) => toast::show(window, &message),
        Ok(request) => {
            let weak = window.as_weak();
            let job = move || {
                let outcome = planned(move || request.plan());
                let queued = weak.upgrade_in_event_loop(move |window| finish_fix(&window, outcome));
                if queued.is_err() {
                    tracing::warn!("a planned fix could not be handed back to the UI thread");
                }
            };
            FIXES.with(|fixes| {
                fixes
                    .borrow_mut()
                    .get_or_insert_with(|| BackgroundQueue::new("design-fix"))
                    .submit(job);
            });
        }
    }
}

/// The planned fix, or a sentence; a panic of the planner is a sentence too.
fn planned<T>(plan: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    catch_unwind(AssertUnwindSafe(plan)).unwrap_or_else(|_| {
        Err("The fix could not be worked out. The design is unchanged.".to_owned())
    })
}

/// Drops the queue the fixes are planned on.
pub(super) fn shutdown() {
    let queue = FIXES.with(|fixes| fixes.borrow_mut().take());
    drop(queue);
}

/// The planner's answer, back on the UI thread: a refusal is a toast; a plan that carries a
/// question waits behind the shell's dialog; any other plan is applied when it still fits the
/// design.
fn finish_fix(window: &AppWindow, planned: Result<PlannedFix, String>) {
    let Some(state) = HANDLE.with(|handle| handle.borrow().clone()) else {
        return;
    };
    let planned = match planned {
        Ok(planned) => planned,
        Err(message) => {
            toast::show(window, &message);
            return;
        }
    };
    if let Some(question) = planned.question() {
        PENDING_FIX.with(|slot| *slot.borrow_mut() = Some(planned));
        window.global::<Shell>().invoke_show_dialog(
            DIALOG_FIX_CONFIRM,
            question.title.into(),
            question.body.into(),
            question.confirm.into(),
            "Cancel".into(),
        );
        return;
    }
    apply(window, &state, planned);
}

/// Handles the answer to [`DIALOG_FIX_CONFIRM`]: the waiting fix is applied when the user
/// agreed and dropped otherwise. Returns false for any other dialog id.
pub(super) fn handle_dialog_result(
    window: &AppWindow,
    state: &Shared,
    id: i32,
    confirmed: bool,
) -> bool {
    if id != DIALOG_FIX_CONFIRM {
        return false;
    }
    let pending = PENDING_FIX.with(|slot| slot.borrow_mut().take());
    if let (true, Some(planned)) = (confirmed, pending) {
        apply(window, state, planned);
    }
    true
}

/// Applies `planned` as one undoable edit (refused when the design moved on since it was
/// planned, even while its question was open), then says what changed.
fn apply(window: &AppWindow, state: &Shared, planned: PlannedFix) {
    let applied = apply_planned_fix(&mut state.borrow_mut(), planned);
    match applied {
        Ok(applied) => {
            toast::show(window, &format!("{} Undo puts it back.", applied.message));
            after_edit(window, state);
        }
        Err(message) => toast::show(window, &message),
    }
}

/// "Show" on finding `index`: select its tier.
fn show_warning(window: &AppWindow, state: &Shared, index: i32) {
    let Ok(index) = usize::try_from(index) else {
        return;
    };
    let tier = {
        let app = state.borrow();
        checks(&app)
            .warnings
            .get(index)
            .and_then(|warning| warning.tier)
    };
    if let Some(tier) = tier {
        state.borrow_mut().selected_tier = Some(tier);
        refresh(window, state);
    }
}

/// The Slint row of a finding.
fn warning_item(row: &WarningRow) -> WarningItem {
    WarningItem {
        text: row.text.as_str().into(),
        level: row.level,
        tier: row
            .tier
            .and_then(|tier| i32::try_from(tier).ok())
            .unwrap_or(-1),
        fix_label: row.fix_label.clone().unwrap_or_default().into(),
        fix_hint: row.fix_hint.clone().unwrap_or_default().into(),
        confirm: row.confirm.clone().unwrap_or_default().into(),
    }
}

/// The Slint row of a proportion.
fn proportion_item(row: &ProportionRow) -> ProportionItem {
    ProportionItem {
        label: row.label.as_str().into(),
        value: row.value.as_str().into(),
        level: row.level,
        reason: row.reason.as_str().into(),
    }
}

/// Pushes the Checks tab. The verdict (the Design page's peek bar reads it) is written on
/// every push; the lists and the preform fields only when they changed.
pub(super) fn push(props: &PropsModel, state: &AppState, pushed: &mut Pushed) {
    let view = checks(state);
    props.set_verdict_text(view.verdict_text.as_str().into());
    props.set_verdict_level(view.verdict_level);
    if pushed.checks.as_ref() == Some(&view) {
        return;
    }
    push_changes(props, &view, pushed.checks.as_ref());
    pushed.checks = Some(view);
}

/// Writes what differs between `view` and the `was` pushed before it.
fn push_changes(props: &PropsModel, view: &ChecksView, was: Option<&ChecksView>) {
    props.set_checks_ready(view.ready);
    props.set_checks_note(view.note.as_str().into());
    if was.is_none_or(|old| old.warnings != view.warnings) {
        let items: Vec<WarningItem> = view.warnings.iter().map(warning_item).collect();
        props.set_warnings(ModelRc::new(VecModel::from(items)));
    }
    if was.is_none_or(|old| old.proportions != view.proportions) {
        let items: Vec<ProportionItem> = view.proportions.iter().map(proportion_item).collect();
        props.set_proportions(ModelRc::new(VecModel::from(items)));
    }
    if was.is_none_or(|old| old.yield_lines != view.yield_lines) {
        props.set_yield_lines(string_model(view.yield_lines.clone()));
    }

    let form = &view.preform;
    let old = was.map(|old| &old.preform);
    props.set_preform_shape(form.shape_label.as_str().into());
    props.set_preform_note(form.source_note.as_str().into());
    props.set_preform_editable(form.editable);
    props.set_preform_half_width_mm(form.half_width_mm.as_str().into());
    props.set_preform_depth_mm(form.depth_mm.as_str().into());
    if old.is_none_or(|old| old.half_width != form.half_width) {
        props.set_preform_half_width(form.half_width.as_str().into());
    }
    if old.is_none_or(|old| old.length_over_width != form.length_over_width) {
        props.set_preform_length_width(form.length_over_width.as_str().into());
    }
    if old.is_none_or(|old| old.depth != form.depth) {
        props.set_preform_depth(form.depth.as_str().into());
    }
    if old.is_none_or(|old| old.girdle_mm != form.girdle_mm) {
        props.set_preform_girdle_mm(form.girdle_mm.as_str().into());
    }
    if old.is_none_or(|old| old.specific_gravity != form.specific_gravity) {
        props.set_preform_sg(form.specific_gravity.as_str().into());
    }
}

#[cfg(test)]
mod tests {
    use super::planned;

    #[test]
    fn a_fix_that_cannot_be_planned_says_so() {
        assert_eq!(
            planned::<u8>(|| Err("x".to_owned())),
            Err("x".to_owned())
        );
        assert_eq!(
            planned::<u8>(|| panic!("deliberate")),
            Err("The fix could not be worked out. The design is unchanged.".to_owned())
        );
        assert_eq!(planned(|| Ok(7_u8)), Ok(7));
    }
}
