//! The web's reading of a lesson step's stage: the view tab and inspector tab the window shows
//! for "Show Me Where", the History view and the Optimize view the stage starts on, and the
//! stage's Keep the Design's Look switch.

use super::{apply_history_view, apply_keep_look, judge, with};
use crate::{
    AppModel, AppWindow, GuideModel, InspectorModel, OptimizeModel, PathsModel, TuneModel,
};
use pleochroma_editor::guide::{Guide, stage_for};
use slint::ComponentHandle;

/// The Optimize tab's view now: 2 when the Paths view is active, 1 when Tune is the chosen view
/// (`TuneModel.chosen`), else 0 (Search). The desktop's `ui_views` rule.
pub(super) fn optimize_view_now(ui: &AppWindow) -> i32 {
    if ui.global::<PathsModel>().get_active() {
        2
    } else {
        i32::from(ui.global::<TuneModel>().get_chosen())
    }
}

/// Applies the Optimize tab's view that step `index` of `guide` stages, when another view is
/// showing.
pub(super) fn apply_optimize_view(ui: &AppWindow, guide: &Guide, index: usize) {
    let Some(view) = stage_for(guide, index).optimize_view else {
        return;
    };
    let view = judge::optimize_view_index(view);
    if optimize_view_now(ui) != view {
        ui.global::<OptimizeModel>().invoke_view_picked(view);
    }
}

/// The running lesson and the index of its current step, when a lesson is open.
pub(super) fn current_lesson(ui: &AppWindow) -> Option<(Guide, usize)> {
    let model = ui.global::<GuideModel>();
    if !model.get_open() {
        return None;
    }
    let index = usize::try_from(model.get_step_index()).ok()?;
    with(|rt| rt.active.clone().map(|guide| (guide, index)))
}

/// What the window shows of the current step's stage.
fn shown_of(ui: &AppWindow) -> judge::Shown {
    let inspector = ui.global::<InspectorModel>();
    judge::Shown {
        view_tab: ui.global::<AppModel>().get_view_tab(),
        inspector_tab: inspector.get_tab(),
        inspector_collapsed: inspector.get_collapsed(),
    }
}

/// What the current step asks of the window, if a lesson is open.
pub(super) fn current_wanted(ui: &AppWindow) -> Option<judge::Wanted> {
    let model = ui.global::<GuideModel>();
    if !model.get_open() {
        return None;
    }
    let index = usize::try_from(model.get_step_index()).ok()?;
    with(|rt| rt.active.as_ref().map(|guide| judge::wanted(guide, index)))
}

/// Tells `GuideModel` whether the window shows the tabs the current step needs, and what
/// "Show Me Where" would do.
pub(super) fn check_stage_alignment(ui: &AppWindow) {
    let Some(wanted) = current_wanted(ui) else {
        return;
    };
    let model = ui.global::<GuideModel>();
    match judge::mismatch(&wanted, &shown_of(ui)) {
        Some(hint) => {
            model.set_stage_hint(hint.into());
            model.set_stage_mismatched(true);
        }
        None => model.set_stage_mismatched(false),
    }
}

/// "Show Me Where": switches to the view tab and the inspector tab the current step needs.
pub(super) fn apply_stage(ui: &AppWindow) {
    let Some(wanted) = current_wanted(ui) else {
        return;
    };
    let (view, inspector) = judge::moves(&wanted, &shown_of(ui));
    if let Some(tab) = view {
        let app_model = ui.global::<AppModel>();
        app_model.set_view_tab(tab);
        app_model.invoke_view_tab_changed(tab);
    }
    if wanted.inspector_tab.is_some() {
        let model = ui.global::<InspectorModel>();
        if let Some(tab) = inspector {
            model.set_tab(tab);
        }
        model.set_collapsed(false);
    }
    apply_keep_look(ui, wanted);
    if let Some(view) = wanted.history_view {
        apply_history_view(ui, view);
    }
    if let Some((guide, index)) = current_lesson(ui) {
        apply_optimize_view(ui, &guide, index);
    }
    check_stage_alignment(ui);
}
