//! The Tune view's answers to `TuneModel`'s callbacks.
//!
//! Every change of an angle goes through the edit path the tier table and the Angle Sweep dialog
//! use, so each is one undo step and the tiers that follow a relation follow in the same step:
//! the nudge buttons and the angle box through `set_tier_angle_from_text` (what the tier
//! table's angle cell does), a click on the chart, Jump to Best and Revert This Tier through
//! `pleochroma_editor::sweep::apply_sweep_angle` (what "Use This Angle" does).
//!
//! No handler holds the hub across an edit: it reads what it needs from the hub, lets go, edits,
//! then tells the hub what happened and shows it with [`tick_now`].
//!
//! Every action settles queued edits and typed text first (`drain_pending_edits`); only
//! [`accept`] asks one question before, whether a trial can be recorded. The angle box
//! is a typed field: its commit callback, [`commit_angle`], settles the queued edits only.

use super::{
    Deps, handles, is_tunable, mini_sweep, present::push_hover, selection, tick_now, with_hub,
};
use crate::{
    MainWindow, TuneModel,
    gui::{
        editor::{
            BUSY_EDIT_TEXT,
            callbacks::snapshot_for_compare,
            relation_ui::refresh_with_followers,
            state::EditorState,
            sweep::open_two_tier_prefilled,
            trials::{self, TrialOrigin},
        },
        messages::MessageKind,
        show_toast,
        tutorial_events::raise,
    },
};
use pleochroma_cut_core::{Design, TierId};
use pleochroma_editor::{
    guide::solving_events as events,
    retarget::plan::tier_display_name,
    session::InlineAngle,
    sweep::{SweepRow, apply_sweep_angle, nudged_angle},
    tune_view::{
        self, ACCEPT_NOT_RECORDED, ANGLE_EPSILON_DEG, CHART_NOT_READY, EDITOR_BUSY, FIGURES,
        NO_BASELINE, NO_BASELINE_TIER, NO_CHANGE, NO_STONE, TIER_AT_BASELINE, TIER_AT_BEST, TIER_GONE, Visibility, accepted_text,
        angle_display, angle_field, back_text, baseline_angles, basis_is_current, jump_target,
        next_untuned, now_text, readout, row_at, tunable_at,
    },
};
use slint::{ComponentHandle, SharedString};
use std::{cell::RefCell, sync::atomic::Ordering};

#[cfg(test)]
mod tests;

/// Registers the callbacks; each finds the window and the editor through the hub.
pub(super) fn wire(ui: &MainWindow) {
    let model = ui.global::<TuneModel>();
    model.on_mode_changed(|| {
        let _ = with_hub(|hub| {
            hub.dirty = true;
            hub.hover = None;
        });
        tick_now();
        selection::select_initial();
    });
    model.on_select_tier(|identity: SharedString| {
        let _ = selection::select_tier(identity.as_str());
    });
    model.on_step_tier(|identity, delta| {
        handles().is_some_and(|_| selection::step_tier(identity.as_str(), delta))
    });
    model.on_move_tier(|identity, direction| {
        act(|_ui, _deps| reorder(identity.as_str(), direction));
    });
    model.on_nudge(|delta| act(|ui, deps| nudge(&ui, &deps, f64::from(delta))));
    model.on_commit_angle(|identity, text| {
        handles().map_or_else(SharedString::new, |(ui, deps)| {
            commit_angle(&ui, &deps, identity.as_str(), text.as_str()).into()
        })
    });
    model.on_jump_to_best(|| act(|ui, deps| jump_to_best(&ui, &deps)));
    model.on_figure_changed(|| {
        act(|_ui, _deps| {
            let _ = with_hub(|hub| hub.dirty = true);
            tick_now();
        });
    });
    model.on_metric_toggled(|index| act(|ui, _deps| toggle_metric(&ui, index)));
    model.on_chart_hover(|fraction| act(|ui, _deps| chart_hover(&ui, fraction)));
    model.on_chart_clicked(|fraction| act(|ui, deps| chart_clicked(&ui, &deps, fraction)));
    model.on_pair_chosen(|index| act(|ui, deps| pair_chosen(&ui, &deps, index)));
    model.on_redraw(|| act(|_ui, _deps| redraw()));
    model.on_accept(|| handles().is_some_and(|(ui, deps)| accept(&ui, &deps)));
    model.on_revert_tier(|| act(|ui, deps| revert_tier(&ui, &deps)));
    model.on_next_tier(|| act(|_ui, _deps| next_tier()));
}

/// Runs `action` with the window and the editor's handles, when both are there.
fn act(action: impl FnOnce(MainWindow, std::rc::Rc<Deps>)) {
    if let Some((ui, deps)) = handles() {
        action(ui, deps);
    }
}

/// A tier the hub names, in the design as it is at this moment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Picked {
    id: TierId,
    at: usize,
}

/// What became of a tier the hub names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Found {
    Nothing,
    Busy,
    Gone,
    At(Picked),
}

impl Found {
    /// What the cutter is told; `None` when there is nothing to say.
    const fn why_not(&self) -> Option<&'static str> {
        match self {
            Self::Busy => Some(EDITOR_BUSY),
            Self::Gone => Some(TIER_GONE),
            Self::Nothing | Self::At(_) => None,
        }
    }
}

/// Where `id` is now: `open` is the epoch of the open design, `listed` the hub's. `None` for
/// another design, a tier that is gone and one that cannot be tuned.
fn position_in(design: &Design, open: u64, listed: u64, id: TierId) -> Option<usize> {
    if open != listed {
        return None;
    }
    design
        .index_of_tier_id(id)
        .filter(|&at| tunable_at(design, at))
}

/// Looks the tier `id`, listed for the design of epoch `listed`, up in the design now.
fn find_in(state: &RefCell<EditorState>, listed: u64, id: Option<TierId>) -> Found {
    let Some(id) = id else {
        return Found::Nothing;
    };
    let Ok(state) = state.try_borrow() else {
        return Found::Busy;
    };
    let open = state.design_epoch.load(Ordering::Relaxed);
    position_in(&state.design, open, listed, id)
        .map_or(Found::Gone, |at| Found::At(Picked { id, at }))
}

/// Tells the cutter why `found` is no tier to act on, when there is something to say.
fn tell_why_not(ui: &MainWindow, found: &Found) {
    if let Some(message) = found.why_not() {
        show_toast(ui, message, MessageKind::Info);
    }
}

/// The picked tier, or `None` after it was said why there is none.
fn picked_now(ui: &MainWindow, deps: &Deps) -> Option<Picked> {
    let (picked, listed) = with_hub(|hub| (hub.picked, hub.epoch))?;
    let found = find_in(&deps.state, listed, picked);
    if let Found::At(picked) = found {
        return Some(picked);
    }
    tell_why_not(ui, &found);
    None
}

/// Up or Down on a row: moves the tier one place in the order the session keeps.
fn reorder(identity: &str, direction: i32) {
    let _ = with_hub(|hub| {
        let at = hub
            .infos
            .iter()
            .map(|info| info.index)
            .find(|&tier| hub.identity_at(tier).as_deref() == Some(identity));
        if let Some(at) = at {
            let _ = hub.move_in_order(at, direction < 0);
        }
    });
    tick_now();
}

/// A nudge button: the shown angle changes by `delta_deg`.
fn nudge(ui: &MainWindow, deps: &Deps, delta_deg: f64) {
    if !crate::gui::editor::drain_pending_edits(ui) {
        return;
    }
    let Some(Picked { at: tier, .. }) = picked_now(ui, deps) else {
        return;
    };
    let Ok(state) = deps.state.try_borrow() else {
        show_toast(ui, EDITOR_BUSY, MessageKind::Info);
        return;
    };
    let Some(current) = state
        .design
        .tiers
        .get(tier)
        .map(|found| found.angle_deg.abs())
    else {
        return;
    };
    drop(state);
    match nudged_angle(current, delta_deg) {
        Ok(wanted) => match set_angle(ui, deps, tier, &angle_field(wanted)) {
            Ok(InlineAngle::Applied(_)) => {}
            Ok(InlineAngle::NoChange) => show_toast(ui, NO_CHANGE, MessageKind::Info),
            Ok(InlineAngle::Missing) => show_toast(ui, TIER_GONE, MessageKind::Info),
            Err(error) => show_toast(ui, &error, MessageKind::Error),
        },
        Err(message) => show_toast(ui, &format!("{} {message}", name_of(deps, tier)), MessageKind::Info),
    }
}

/// Sets tier `at`'s angle from text the way the tier table's angle cell does: one undo step.
/// Shows no message.
///
/// # Errors
///
/// The sentence for a refused text, or [`BUSY_EDIT_TEXT`] while the editor is held.
fn set_angle(ui: &MainWindow, deps: &Deps, at: usize, text: &str) -> Result<InlineAngle, String> {
    let set = {
        let Ok(mut state) = deps.state.try_borrow_mut() else {
            return Err(BUSY_EDIT_TEXT.to_owned());
        };
        let set = state.set_tier_angle_from_text(at, text);
        if matches!(set, Ok(InlineAngle::Applied(_))) {
            refresh_with_followers(
                ui,
                &deps.render_ctx,
                &deps.preview_state,
                &deps.solid_last_solved,
                &state,
                [at],
            );
        }
        set
    };
    // The editor is free again.
    let _ = with_hub(|hub| hub.dirty = true);
    tick_now();
    if matches!(set, Ok(InlineAngle::Applied(_))) {
        // The Tune lesson waits for a nudge.
        raise(ui, events::TUNE_NUDGED);
    }
    set
}

/// The angle box's commit: applies `text` to the tier of `identity`. "" when it is applied or
/// unchanged, else the sentence that says why not. Shows no message.
fn commit_angle(ui: &MainWindow, deps: &Deps, identity: &str, text: &str) -> String {
    if !crate::gui::editor::drain_queued_edits(ui) {
        return BUSY_EDIT_TEXT.to_owned();
    }
    let at = {
        let Ok(state) = deps.state.try_borrow() else {
            return BUSY_EDIT_TEXT.to_owned();
        };
        selection::selectable(&state, identity)
    };
    let Some(at) = at else {
        return TIER_GONE.to_owned();
    };
    commit_answer(set_angle(ui, deps, at, text))
}

/// What the commit answers for the outcome of [`set_angle`].
fn commit_answer(set: Result<InlineAngle, String>) -> String {
    match set {
        Ok(InlineAngle::Applied(_) | InlineAngle::NoChange) => String::new(),
        Ok(InlineAngle::Missing) => TIER_GONE.to_owned(),
        Err(sentence) => sentence,
    }
}

/// What the design has in the angle box for the tier of `identity`; `None` when the tier is gone
/// or follows a relation now.
pub(in crate::gui::editor) fn saved_angle(ui: &MainWindow, identity: &str) -> Option<SharedString> {
    let shown = ui.global::<TuneModel>().get_angle_text();
    match handles() {
        Some((_, deps)) => saved_angle_in(&deps.state, identity, shown),
        // The hub is in use: the same as a held editor.
        None => Some(shown),
    }
}

/// [`saved_angle`] over the editor `state`. A held editor answers `shown`, the box's text:
/// `None` would say the tier is gone.
fn saved_angle_in(
    state: &RefCell<EditorState>,
    identity: &str,
    shown: SharedString,
) -> Option<SharedString> {
    let Ok(state) = state.try_borrow() else {
        return Some(shown);
    };
    let at = selection::selectable(&state, identity)?;
    state
        .design
        .tiers
        .get(at)
        .map(|tier| angle_display(tier.angle_deg).into())
}

/// Sets tier `tier`'s angle to `angle_deg` (signed, as the tier stores it) as one undo step.
/// `true` when the angle changed.
fn apply_signed(ui: &MainWindow, deps: &Deps, tier: usize, angle_deg: f64) -> bool {
    let Ok(mut state) = deps.state.try_borrow_mut() else {
        show_toast(ui, EDITOR_BUSY, MessageKind::Info);
        return false;
    };
    match apply_sweep_angle(&mut state, tier, angle_deg) {
        Ok(Some(_)) => {
            refresh_with_followers(
                ui,
                &deps.render_ctx,
                &deps.preview_state,
                &deps.solid_last_solved,
                &state,
                [tier],
            );
            drop(state);
            let _ = with_hub(|hub| hub.dirty = true);
            tick_now();
            true
        }
        Ok(None) => {
            drop(state);
            show_toast(ui, NO_CHANGE, MessageKind::Info);
            false
        }
        Err(error) => {
            drop(state);
            show_toast(ui, &error.to_string(), MessageKind::Error);
            false
        }
    }
}

/// The name a person reads for tier `tier` of the open design.
fn name_of(deps: &Deps, tier: usize) -> String {
    deps.state.try_borrow().map_or_else(
        |_| format!("Tier {}", tier + 1),
        |state| tier_display_name(&state.design, tier),
    )
}

/// The drawn sweep's rows and the figure shown, but only while the chart is the one for the
/// design now (not stale, not still drawing).
fn fresh_rows(ui: &MainWindow) -> Option<(Vec<SweepRow>, usize)> {
    let model = ui.global::<TuneModel>();
    if model.get_sweep_state() != 2 || model.get_sweep_stale() {
        return None;
    }
    let figure = usize::try_from(model.get_figure_index())
        .unwrap_or(0)
        .min(FIGURES.len() - 1);
    with_hub(|hub| hub.shown.as_ref().map(|(_, outcome)| outcome.rows.clone()))
        .flatten()
        .map(|rows| (rows, figure))
}

/// The chart's rows, the figure shown and the angle the tier has now, but only while the chart
/// is a sweep of the design as it is NOW (every input but this tier's angle, checked at the
/// action and not as the last tick saw it): the one gate of Jump to Best and a chart click.
/// Says why in a toast when the chart is not usable.
fn chart_for_now(ui: &MainWindow, deps: &Deps, tier: usize) -> Option<(Vec<SweepRow>, usize, f64)> {
    let Some((rows, figure)) = fresh_rows(ui) else {
        show_toast(ui, CHART_NOT_READY, MessageKind::Info);
        return None;
    };
    let shown = with_hub(|hub| hub.shown.as_ref().map(|(basis, _)| basis.clone())).flatten();
    let now = deps.state.try_borrow().ok().map(|state| {
        (
            mini_sweep::basis_now(
                &state.design,
                state.design_epoch.load(Ordering::Relaxed),
                tier,
            ),
            state.design.tiers.get(tier).map(|found| found.angle_deg),
        )
    });
    let (basis, Some(current)) = now? else {
        return None;
    };
    if !basis_is_current(shown.as_ref(), &basis) {
        show_toast(ui, CHART_NOT_READY, MessageKind::Info);
        return None;
    }
    Some((rows, figure, current))
}

/// Jump to Best: sets the best angle of the chart.
fn jump_to_best(ui: &MainWindow, deps: &Deps) {
    if !crate::gui::editor::drain_pending_edits(ui) {
        return;
    }
    let Some(Picked { at: tier, .. }) = picked_now(ui, deps) else {
        return;
    };
    let Some((rows, figure, current)) = chart_for_now(ui, deps, tier) else {
        return;
    };
    match jump_target(&rows, figure, current) {
        Some(angle) => {
            if apply_signed(ui, deps, tier, angle) {
                show_toast(ui, &now_text(&name_of(deps, tier), angle), MessageKind::Success);
            }
        }
        None => show_toast(ui, TIER_AT_BEST, MessageKind::Info),
    }
}

/// Re-present the completed rows only: no tick, worker, cache or design mutation.
fn toggle_metric(ui: &MainWindow, index: i32) {
    let _ = with_hub(|hub| {
        if !hub.toggle_curve(index) {
            return;
        }
        let rows = hub
            .shown
            .as_ref()
            .map_or(&[][..], |(_, outcome)| outcome.rows.as_slice());
        super::metrics::push(ui, rows, hub.visible_metrics);
        let figure = usize::try_from(ui.global::<TuneModel>().get_figure_index())
            .unwrap_or(0)
            .min(FIGURES.len() - 1);
        ui.global::<TuneModel>()
            .set_readout_text(readout(rows, figure, hub.hover, hub.visible_metrics).into());
    });
}

/// What the pointer at `fraction` across the plot reads: the row under it (`None` once it
/// left, or over a gap where a sample is missing) and the sentence under the chart.
fn hover_of(
    rows: &[SweepRow],
    figure: usize,
    fraction: f32,
    visible: Visibility,
) -> (Option<usize>, String) {
    let hover = (fraction >= 0.0).then(|| row_at(rows, fraction)).flatten();
    (hover, readout(rows, figure, hover, visible))
}

/// The pointer moved over the chart (`fraction` across the plot, negative when it left).
fn chart_hover(ui: &MainWindow, fraction: f32) {
    let model = ui.global::<TuneModel>();
    let figure = usize::try_from(model.get_figure_index())
        .unwrap_or(0)
        .min(FIGURES.len() - 1);
    let text = with_hub(|hub| {
        let Some((_, outcome)) = &hub.shown else {
            hub.hover = None;
            return None;
        };
        let (hover, text) = hover_of(&outcome.rows, figure, fraction, hub.visible_metrics);
        hub.hover = hover;
        push_hover(ui, &outcome.rows, hover);
        Some(text)
    })
    .flatten();
    if let Some(text) = text {
        model.set_readout_text(text.into());
    }
}

/// A click on the chart: the angle under the pointer becomes the tier's angle (one undo step).
fn chart_clicked(ui: &MainWindow, deps: &Deps, fraction: f32) {
    if !crate::gui::editor::drain_pending_edits(ui) {
        return;
    }
    let Some(Picked { at: tier, .. }) = picked_now(ui, deps) else {
        return;
    };
    // The same gate as Jump to Best: a click on a chart of an older design applies nothing.
    let Some((rows, _figure, _current)) = chart_for_now(ui, deps, tier) else {
        return;
    };
    let Some(row) = row_at(&rows, fraction).and_then(|index| rows.get(index)) else {
        return;
    };
    if !row.is_valid() {
        show_toast(ui, NO_STONE, MessageKind::Info);
        return;
    }
    let angle = row.angle_deg;
    if apply_signed(ui, deps, tier, angle) {
        show_toast(ui, &now_text(&name_of(deps, tier), angle), MessageKind::Success);
    }
}

/// Pair With: the Angle Sweep dialog in Two Tiers mode, this tier across and `index` (an entry
/// after the combo's heading) down.
fn pair_chosen(ui: &MainWindow, deps: &Deps, index: i32) {
    // Read first: settling can rebuild the hub, and the entry would name another tier.
    let (partner, listed) = with_hub(|hub| (hub.partner(index), hub.epoch)).unwrap_or((None, 0));
    // The combo goes back to its heading, ready for the next choice.
    ui.global::<TuneModel>().set_pair_index(0);
    if !crate::gui::editor::drain_pending_edits(ui) {
        return;
    }
    let Some(picked) = picked_now(ui, deps) else {
        return;
    };
    let other = find_in(&deps.state, listed, partner);
    if let Found::At(other) = other {
        open_two_tier_prefilled(ui, picked.at, other.at);
    } else {
        tell_why_not(ui, &other);
    }
}

/// Draw the mini sweep again: what was drawn is dropped, the timer starts a new one.
fn redraw() {
    let _ = with_hub(|hub| {
        hub.forget_sweeps();
    });
    tick_now();
}

/// Accept: enters a typed angle that was not entered yet, keeps the design as it is now as a
/// trial and ticks the tier. `false` (nothing accepted) when the typed angle is refused or no
/// trial was recorded.
///
/// Whether a trial can be recorded is asked before the typed angle is entered: a refused Accept
/// changes nothing.
fn accept(ui: &MainWindow, deps: &Deps) -> bool {
    if !trials::can_record() {
        show_toast(ui, ACCEPT_NOT_RECORDED, MessageKind::Warning);
        return false;
    }
    if !crate::gui::editor::drain_pending_edits(ui) {
        return false;
    }
    let Some(Picked { id, at: tier }) = picked_now(ui, deps) else {
        return false;
    };
    let trial = {
        let Ok(state) = deps.state.try_borrow() else {
            show_toast(ui, EDITOR_BUSY, MessageKind::Info);
            return false;
        };
        // Accept makes no edit of its own: nothing to tell the edit watch.
        trials::record_trial(ui, &state, TrialOrigin::Tune, None)
    };
    let ticked = with_hub(|hub| {
        let ticked = tune_view::accept(&mut hub.accepted, id, trial);
        hub.dirty |= ticked.is_ok();
        ticked
    });
    match ticked {
        Some(Ok(())) => {}
        Some(Err(sentence)) => {
            show_toast(ui, sentence, MessageKind::Warning);
            return false;
        }
        None => return false,
    }
    show_toast(ui, &accepted_text(&name_of(deps, tier)), MessageKind::Success);
    tick_now();
    raise(ui, events::TUNE_ACCEPTED);
    true
}

/// Lends the set of accepted tiers to a closure.
type AcceptedAccess<'a> = &'a dyn Fn(&mut dyn FnMut(&mut std::collections::BTreeSet<TierId>));

/// Runs `edit` (the revert's angle change) with the acceptance of tier `id` taken away first,
/// so the redraw the edit causes shows the reverted angle and the cleared tick together; an
/// edit that is refused gives the acceptance back. `access` lends the
/// accepted set; it is asked once before and, after a refusal, once after the edit, never during
/// it (the edit reads the hub itself). Returns whether the edit was applied.
fn revert_with_acceptance(
    access: AcceptedAccess<'_>,
    id: Option<TierId>,
    edit: impl FnOnce() -> bool,
) -> bool {
    let mut was_accepted = false;
    access(&mut |accepted| was_accepted = id.is_some_and(|id| accepted.remove(&id)));
    let applied = edit();
    if !applied && was_accepted {
        access(&mut |accepted| accepted.extend(id));
    }
    applied
}

/// Revert This Tier: the tier goes back to the angle it has in the Baseline (one undo step).
fn revert_tier(ui: &MainWindow, deps: &Deps) {
    if !crate::gui::editor::drain_pending_edits(ui) {
        return;
    }
    let Some(Picked { id, at: tier }) = picked_now(ui, deps) else {
        return;
    };
    let Some((before, _label)) = snapshot_for_compare() else {
        show_toast(ui, NO_BASELINE, MessageKind::Info);
        return;
    };
    let target = {
        let Ok(state) = deps.state.try_borrow() else {
            show_toast(ui, EDITOR_BUSY, MessageKind::Info);
            return;
        };
        baseline_angles(&before, &state.design)
            .get(tier)
            .copied()
            .flatten()
    };
    let Some(target) = target else {
        show_toast(ui, NO_BASELINE_TIER, MessageKind::Info);
        return;
    };
    let now = deps
        .state
        .try_borrow()
        .ok()
        .and_then(|state| state.design.tiers.get(tier).map(|found| found.angle_deg));
    if now.is_some_and(|now| (now - target).abs() <= ANGLE_EPSILON_DEG) {
        show_toast(ui, TIER_AT_BASELINE, MessageKind::Info);
        return;
    }
    // The acceptance is cleared BEFORE the edit refreshes the table, so the redraw shows the
    // reverted angle and the cleared tick together; a refused edit
    // gives it back.
    let applied = revert_with_acceptance(
        &|visit: &mut dyn FnMut(&mut std::collections::BTreeSet<TierId>)| {
            let _ = with_hub(|hub| visit(&mut hub.accepted));
        },
        Some(id),
        || apply_signed(ui, deps, tier, target),
    );
    if applied {
        show_toast(ui, &back_text(&name_of(deps, tier), target), MessageKind::Success);
    }
}

/// Next Tier: picks the next tier that is not accepted yet.
fn next_tier() {
    let next = with_hub(|hub| {
        let infos = &hub.infos;
        let next = next_untuned(
            &hub.order,
            hub.selected,
            &|tier| is_tunable(infos, tier),
            &hub.accepted_at,
        )?;
        hub.identity_at(next)
    })
    .flatten();
    if let Some(identity) = next {
        let _ = selection::select_tier(&identity);
    }
}
