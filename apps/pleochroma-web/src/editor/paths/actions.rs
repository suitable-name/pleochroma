//! What the card buttons of the Design Paths gallery do: Preview, Apply and Apply up to Here,
//! Keep as Trial, Save as Variant..., Explore Further, Refresh Pictures and the panel Reset
//! helpers around them.
//!
//! Everything runs on the UI thread. Preview draws the candidate on the Solid tab
//! (`views::show_candidate`); Apply makes the path the open design as one undo step through
//! `EditorSession::try_apply_mapped` (relations folded in; the move can renumber tiers, so the
//! rows and views refresh with `Dirty::All`), with the design before and after kept as trials
//! carrying the run's figures.

use super::{
    detail::{self, Selected},
    gallery, push, run,
    state::with_rt,
};
use crate::{
    AppModel,
    app::{
        Ctx,
        push::{MessageKind, show_message},
    },
    editor::{
        compare::{self, CompareSide},
        edit::{Dirty, finish_edit, set_selection, with_app},
        guide::raise,
        trials,
    },
    views,
};
use pleochroma_cut_core::explore::PathFigures;
use pleochroma_editor::{
    compare_view::{origins::CURRENT_DESIGN_LABEL, session::CompareOrigin},
    explore_view::{
        Origin, figures_against_open, plan_apply, plan_apply_step, step_title,
        text::{
            GONE_TEXT, KEPT_AS_TRIAL_TEXT, PREVIEW_FAILED_TEXT, STALE_TEXT, applied_text,
            path_title, refused_text,
        },
    },
    guide::solving_events::PATHS_APPLIED,
    trials::{RunFigures, TrialOrigin, TrialPattern},
};
use pleochroma_web_core::views_state::PreviewNotice;
use slint::ComponentHandle;
use std::rc::Rc;

/// The Solid tab's index in `AppModel.view-tab`.
const SOLID_TAB: i32 = 1;

/// The figures of the design that was open when the chain of runs began.
fn open_figures() -> Option<PathFigures> {
    with_rt(|rt| {
        rt.levels
            .first()
            .map(|level| level.run.result.base.figures.clone())
    })
}

/// Hands a trial the figures of the run it came from.
fn set_trial_figures(number: Option<u32>, figures: RunFigures) {
    if let Some(number) = number {
        trials::set_pattern(number, TrialPattern::Run(Box::new(figures)));
    }
}

/// Whether the shown result describes the open design. When it
/// was not, says so with [`STALE_TEXT`] and returns `false`.
fn shown_result_is_of_open_document(ctx: &Ctx) -> bool {
    let fresh = run::current_origin(ctx).is_some_and(|origin| {
        with_rt(|rt| {
            rt.levels.last().is_some_and(|level| {
                level.origin.is_current(&origin)
            })
        })
    });
    if !fresh {
        show_message(ctx, MessageKind::Warning, STALE_TEXT);
    }
    fresh
}

/// "Preview" of a card, a toggle: starts drawing the path's design on the Solid tab from the
/// masts the run solved it with, or ends the preview when this path is already previewed.
pub(super) fn preview(ctx: &Ctx, card: i32) {
    let Some(selected) = with_rt(|rt| detail::path_for_card(rt, card)) else {
        return;
    };
    let path = &selected.run.result.paths[selected.path_index];
    let path_id = path.id;
    if with_rt(|rt| rt.previewed) == Some(path_id) {
        gallery::stop_preview(ctx);
        push::push_all(ctx);
        return;
    }
    let masts = selected
        .run
        .path_masts
        .get(selected.path_index)
        .and_then(Option::as_ref)
        .filter(|masts| !masts.is_empty() && masts.len() == path.design.tiers.len())
        .cloned();
    let Some(masts) = masts else {
        show_message(ctx, MessageKind::Error, PREVIEW_FAILED_TEXT);
        return;
    };
    if let Some(ui) = ctx.ui.upgrade() {
        let model = ui.global::<AppModel>();
        if model.get_view_tab() != SOLID_TAB {
            model.set_view_tab(SOLID_TAB);
            model.invoke_view_tab_changed(SOLID_TAB);
        }
    }
    views::show_candidate(
        ctx,
        Rc::new(path.design.clone()),
        masts,
        PreviewNotice::PathsPreviewed,
    );
    with_rt(|rt| rt.previewed = Some(path_id));
    push::push_all(ctx);
}

/// "Compare...": the open design and the path in the compare dialog, view only.
pub(super) fn compare(ctx: &Ctx, card: i32) {
    let Some(selected) = with_rt(|rt| detail::path_for_card(rt, card)) else {
        return;
    };
    let Some((open, origin, _, _)) = run::open_design(ctx) else {
        show_message(ctx, MessageKind::Warning, STALE_TEXT);
        return;
    };
    let path = &selected.run.result.paths[selected.path_index];
    // The run's masts are those of its base: they fit the open design only on the first level,
    // made for the design as it is now.
    let masts_fit = with_rt(|rt| {
        rt.levels.len() == 1
            && rt
                .levels
                .last()
                .is_some_and(|level| level.origin.is_current(&origin))
    });
    let open_masts = selected.run.base_masts.clone().filter(|masts| {
        masts_fit && !masts.is_empty() && masts.len() == open.tiers.len()
    });
    let path_masts = selected
        .run
        .path_masts
        .get(selected.path_index)
        .and_then(Option::as_ref)
        .filter(|masts| !masts.is_empty() && masts.len() == path.design.tiers.len())
        .cloned();
    let before = CompareSide {
        label: CURRENT_DESIGN_LABEL.to_owned(),
        design: Rc::new(open),
        solved: open_masts,
    };
    let after = CompareSide {
        label: detail::title_of(&selected),
        design: Rc::new(path.design.clone()),
        solved: path_masts,
    };
    compare::open_view_only(ctx, before, after, CompareOrigin::Variants, Vec::new());
}

/// Why an Apply did not happen.
enum ApplyFailure {
    /// The design moved since the run (or there is no design).
    Stale,
    /// The design refused the path; the sentence says why.
    Refused(String),
}

/// "Apply": makes the path of `card` the open design as one undo step.
pub(super) fn apply(ctx: &Ctx, card: i32) {
    let Some(selected) = with_rt(|rt| detail::path_for_card(rt, card)) else {
        return;
    };
    apply_selected(ctx, &selected, None);
}

/// "Apply up to Here": the design after step `step` (from 1) as one undo step.
pub(super) fn apply_step(ctx: &Ctx, card: i32, step: i32) {
    let Some(selected) = with_rt(|rt| detail::path_for_card(rt, card)) else {
        return;
    };
    let steps = selected.run.result.paths[selected.path_index].steps.len();
    match usize::try_from(step) {
        Ok(number) if (1..=steps).contains(&number) => {
            apply_selected(ctx, &selected, Some(number));
        }
        _ => show_message(ctx, MessageKind::Warning, GONE_TEXT),
    }
}

/// Applies the path of `selected`, or its design after step `step` (from 1, in range).
fn apply_selected(ctx: &Ctx, selected: &Selected, step: Option<usize>) {
    let Some((open, origin, _, _custom)) = run::open_design(ctx) else {
        show_message(ctx, MessageKind::Warning, STALE_TEXT);
        return;
    };
    let current = with_rt(|rt| {
        rt.levels.last().is_some_and(|level| {
            level.origin.is_current(&origin)
        })
    });
    if !current {
        show_message(ctx, MessageKind::Warning, STALE_TEXT);
        return;
    }
    let path = &selected.run.result.paths[selected.path_index];
    let planned = step.map_or_else(
        || plan_apply(&open, path),
        |number| plan_apply_step(&open, path, number),
    );
    let plan = match planned {
        Ok(plan) => plan,
        Err(error) => {
            show_message(ctx, MessageKind::Warning, &error.message());
            return;
        }
    };
    let held = trials::hold(ctx, plan.before_origin, None);
    let applied = with_app(ctx, |app| {
        let Some(state) = app.design.as_mut() else {
            return Err(ApplyFailure::Stale);
        };
        if !origin.is_current(&Origin::of(&state.session)) {
            return Err(ApplyFailure::Stale);
        }
        let flat_before = state.session.design.tiers.len();
        match state
            .session
            .try_apply_mapped(plan.edit.clone(), Some(&plan.label))
        {
            Ok((_change, renumbering)) => {
                let design = &state.session.design;
                let followed = app.selected_tier.and_then(|row| {
                    renumbering.map_table_row(
                        row,
                        flat_before,
                        design.tiers.len(),
                        design.concave_tiers.len(),
                    )
                });
                set_selection(app, followed);
                Ok(())
            }
            Err(error) => Err(ApplyFailure::Refused(error.to_string())),
        }
    });
    match applied {
        Ok(()) => {}
        Err(ApplyFailure::Stale) => {
            show_message(ctx, MessageKind::Warning, STALE_TEXT);
            return;
        }
        Err(ApplyFailure::Refused(error)) => {
            show_message(ctx, MessageKind::Error, &refused_text(&error));
            return;
        }
    }
    let open_design = open_figures();
    if let Some(held) = held
        && let Some(before) = trials::record_held(ctx, held)
        && let Some(open_design) = &open_design
    {
        set_trial_figures(Some(before), figures_against_open(open_design, open_design));
    }
    let after = trials::record_trial(ctx, plan.applied_origin, None);
    trials::own_edit_recorded(ctx);
    let applied_figures = step.map_or(Some(&path.figures), |number| {
        path.steps
            .get(number.saturating_sub(1))
            .and_then(|kept| kept.figures.as_ref())
    });
    if let Some(figures) = applied_figures
        && let Some(open_design) = &open_design
    {
        set_trial_figures(after, figures_against_open(figures, open_design));
    }
    gallery::stop_preview(ctx);
    finish_edit(ctx, Dirty::All);
    let title = step.map_or_else(
        || detail::title_of(selected),
        |number| step_title(path, number),
    );
    show_message(ctx, MessageKind::Success, &applied_text(&title));
    raise(ctx, PATHS_APPLIED);
}

/// "Keep as Trial": the path's design as a trial of the open document, with the run's figures.
pub(super) fn keep_as_trial(ctx: &Ctx, card: i32) {
    let Some(selected) = with_rt(|rt| detail::path_for_card(rt, card)) else {
        return;
    };
    if !shown_result_is_of_open_document(ctx) {
        return;
    }
    let path = &selected.run.result.paths[selected.path_index];
    let number = trials::record_design(
        ctx,
        path.design.clone(),
        None,
        TrialOrigin::PathCandidate,
        Some(detail::title_of(&selected)),
    );
    if let Some(open_design) = open_figures() {
        set_trial_figures(number, figures_against_open(&path.figures, &open_design));
    }
    show_message(ctx, MessageKind::Success, KEPT_AS_TRIAL_TEXT);
}

/// "Save as Variant...": the path's design as a named variant of the open design, kept in the
/// browser's library. The item is enabled whenever a design is open; the Variants module
/// chooses the name (or the next free "Variant N"), draws the picture and reports the result.
pub(super) fn save_as_variant(ctx: &Ctx, card: i32) {
    let Some(selected) = with_rt(|rt| detail::path_for_card(rt, card)) else {
        return;
    };
    if !shown_result_is_of_open_document(ctx) {
        return;
    }
    let path = &selected.run.result.paths[selected.path_index];
    let title = path_title(&path.chain, path.family);
    // The result is the open document's (checked above), so this is its epoch.
    let Some((_, _, design_epoch, _)) = run::open_design(ctx) else {
        return;
    };
    crate::editor::variants::save_design(
        ctx,
        path.design.clone(),
        Some(title.as_str()),
        "",
        design_epoch,
    );
}

/// "Explore Further" from a card: a new run from the path's design. A preview on the stone ends
/// before the run starts.
pub(super) fn explore_further(ctx: &Ctx, card: i32) {
    gallery::stop_preview(ctx);
    run::explore_further(ctx, card);
}

/// "Refresh Pictures": takes the 3D view's light again into the shown run and makes its
/// pictures anew under it. The figures and the run are not touched.
pub(super) fn refresh_pictures(ctx: &Ctx) {
    super::traced::refresh(ctx);
}
