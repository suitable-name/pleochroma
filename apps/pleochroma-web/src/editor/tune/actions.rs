//! The Tune view's answers to `TuneModel`'s callbacks.
//!
//! Every change of an angle goes through the edit path the tier table and the Angle Sweep dialog
//! use, so each is one undo step and the tiers that follow a relation follow in the same step:
//! the nudge buttons and the angle box through `EditorSession::set_tier_angle_from_text` (what
//! the tier table's angle cell does), a click on the chart, Jump to Best and Revert This Tier
//! through `pleochroma_editor::sweep::apply_sweep_angle` (what "Use This Angle" does).
//!
//! No handler holds the hub across an edit: it reads what it needs from the hub, lets go, edits,
//! then tells the hub what happened and shows it with [`tick`].

use super::{Target, is_tunable, push, redraw_sweep, stop_running, target_of, tick, with_hub};
use crate::{
    AppWindow, GuideModel, TuneModel,
    app::{
        Ctx,
        push::{MessageKind, show_message},
    },
    editor::edit::{Dirty, finish_edit, with_app},
};
use pleochroma_cut_core::TierId;
use pleochroma_editor::{
    guide::solving_events as events,
    retarget::plan::tier_display_name,
    session::InlineAngle,
    sweep::{SweepRow, apply_sweep_angle, nudged_angle},
    trials::TrialOrigin,
    tune_view::{
        self, ACCEPT_NOT_RECORDED, ANGLE_EPSILON_DEG, Basis, CHART_NOT_READY, NO_BASELINE,
        NO_BASELINE_TIER, NO_CHANGE, NO_STONE, TIER_AT_BASELINE, TIER_AT_BEST, accepted_text,
        angle_field, back_text, baseline_angles, basis_is_current, jump_target,
        listed_tier, next_untuned, now_text, readout, row_at, step_target,
    },
};
use pleochroma_web_core::{
    rows::{driven_refusal, with_followers},
    tier_text::{ANGLE_DROPPED, hold_angle},
};
use slint::ComponentHandle as _;

/// Registers the callbacks of `TuneModel`.
pub(super) fn wire(ui: &AppWindow, ctx: &Ctx) {
    let model = ui.global::<TuneModel>();
    let c = ctx.clone();
    model.on_select_tier(move |index| select_tier(&c, index));
    let c = ctx.clone();
    model.on_step_tier(move |position, delta| step_tier(&c, position, delta));
    let c = ctx.clone();
    model.on_move_tier(move |tier, direction| reorder(&c, tier, direction));
    let c = ctx.clone();
    model.on_nudge(move |delta| nudge(&c, f64::from(delta)));
    let c = ctx.clone();
    model.on_angle_entered(move || {
        let _ = settle_angle(&c);
    });
    model.on_angle_typed(|text| angle_typed(text.as_str()));
    let c = ctx.clone();
    model.on_jump_to_best(move || jump_to_best(&c));
    let c = ctx.clone();
    model.on_figure_changed(move || figure_changed(&c));
    let c = ctx.clone();
    model.on_toggle_metric(move |index| toggle_metric(&c, index));
    let c = ctx.clone();
    model.on_chart_hover(move |fraction| chart_hover(&c, fraction));
    let c = ctx.clone();
    model.on_chart_clicked(move |fraction| chart_clicked(&c, fraction));
    let c = ctx.clone();
    model.on_pair_chosen(move |index| pair_chosen(&c, index));
    let c = ctx.clone();
    model.on_redraw(move || redraw(&c));
    let c = ctx.clone();
    model.on_accept(move || accept(&c));
    let c = ctx.clone();
    model.on_revert_tier(move || revert_tier(&c));
    let c = ctx.clone();
    model.on_next_tier(move || next_tier(&c));
    let c = ctx.clone();
    model.on_set_baseline(move || {
        if crate::editor::settle_typed(&c) {
            crate::editor::baseline::set_from_design_now(&c);
        }
    });
}

/// The picked tier of the list as it stands, when there is one.
fn selected() -> Option<usize> {
    with_hub(|hub| hub.selected.filter(|&tier| is_tunable(&hub.infos, tier))).flatten()
}

/// The design epoch and generation the editor holds now, when it holds a design.
fn current_revision(ctx: &Ctx) -> Option<(u64, u64)> {
    let app = ctx.state.try_borrow().ok()?;
    Some((
        app.design_epoch,
        app.design.as_ref()?.session.current_generation(),
    ))
}

/// The tier every action of the panel acts on: the picked tier of the list on screen, only
/// while that list was built from the design the editor holds now (same epoch and generation,
/// so the same tiers under the same positions).
///
/// A list that is behind is rebuilt and the action is refused: its draft, its row and its
/// Pair With entry were made for another design, and are never carried over by position.
fn displayed_tier(ctx: &Ctx) -> Option<usize> {
    let listed = with_hub(|hub| hub.list_key.map(|key| (key.epoch, key.generation))).flatten();
    if listed.is_none() || listed != current_revision(ctx) {
        tick(ctx);
        return None;
    }
    selected()
}

/// Applies the angle that is typed and not entered yet. `false`: it was refused and a message says why.
pub(in crate::editor) fn settle_angle(ctx: &Ctx) -> bool {
    let held = with_hub(|hub| {
        hub.angle
            .held()
            .map(|(owner, text)| (owner.clone(), text.to_owned()))
    })
    .flatten();
    let Some((owner, text)) = held else {
        return true;
    };
    let target = {
        let Ok(app) = ctx.state.try_borrow() else {
            return true;
        };
        let Some(state) = app.design.as_ref() else {
            return true;
        };
        target_of(&owner, app.design_epoch, &state.session.design)
    };
    let position = match target {
        Target::OtherDesign => {
            let _ = with_hub(|hub| hub.angle.discard());
            return true;
        }
        Target::TierGone => {
            let _ = with_hub(|hub| hub.angle.discard());
            show_message(ctx, MessageKind::Info, ANGLE_DROPPED);
            return true;
        }
        Target::Tier(position) => position,
    };
    let taken = apply_text(ctx, position, &text);
    let _ = with_hub(|hub| {
        // A refused text stays; its reason was shown by `apply_text`.
        let _ = hub.angle.settle(|_, _| {
            if taken {
                Ok(())
            } else {
                Err(String::new())
            }
        });
    });
    refresh(ctx);
    taken
}

/// A keystroke in the angle box.
fn angle_typed(text: &str) {
    let _ = with_hub(|hub| {
        if let Some(owner) = hub.angle_owner.clone() {
            hold_angle(&mut hub.angle, owner, text);
        }
    });
}

/// A row click or Next Tier selects the same design tier in all views.
pub(super) fn select_tier(ctx: &Ctx, index: i32) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    if !ui.global::<TuneModel>().get_chosen() || !ui.global::<GuideModel>().invoke_allows_advanced()
    {
        return;
    }
    if !settle_angle(ctx) {
        return;
    }
    let Some(current) = current_revision(ctx) else {
        return;
    };
    // A reorder or delete can happen before a rebuild. Refuse that old row instead of selecting
    // whichever tier now happens to occupy its previous design index.
    let valid = with_hub(|hub| {
        let listed_revision = hub.list_key.map(|key| (key.epoch, key.generation));
        listed_tier(&hub.infos, index)
            .is_some_and(|tier| listed_revision == Some(current) && is_tunable(&hub.infos, tier))
    })
    .unwrap_or(false);
    if !valid {
        tick(ctx);
        return;
    }
    crate::editor::selection::select(ctx, index);
    tick(ctx);
}

/// An arrow key on the row at `position`: picks the next tier that can be tuned in that
/// direction.
fn step_tier(ctx: &Ctx, position: i32, delta: i32) {
    let Ok(position) = usize::try_from(position) else {
        return;
    };
    let target = with_hub(|hub| {
        step_target(&hub.order, position, delta, &|tier| {
            is_tunable(&hub.infos, tier)
        })
    })
    .flatten();
    if let Some(tier) = target.and_then(|tier| i32::try_from(tier).ok()) {
        select_tier(ctx, tier);
    }
}

/// Up or Dn on a row: moves the tier one place in the order the session keeps.
fn reorder(ctx: &Ctx, tier: i32, direction: i32) {
    let Ok(tier) = usize::try_from(tier) else {
        return;
    };
    let moved = with_hub(|hub| hub.move_in_order(tier, direction < 0)).unwrap_or(false);
    if moved {
        tick(ctx);
    }
}

/// A nudge button: the shown angle changes by `delta_deg`.
fn nudge(ctx: &Ctx, delta_deg: f64) {
    if !settle_angle(ctx) {
        return;
    }
    let Some(tier) = displayed_tier(ctx) else {
        return;
    };
    let current = ctx.state.try_borrow().ok().and_then(|app| {
        app.design.as_ref().and_then(|state| {
            state
                .session
                .design
                .tiers
                .get(tier)
                .map(|found| found.angle_deg.abs())
        })
    });
    let Some(current) = current else {
        return;
    };
    match nudged_angle(current, delta_deg) {
        Ok(wanted) => {
            let _ = apply_text(ctx, tier, &angle_field(wanted));
        }
        Err(message) => show_message(
            ctx,
            MessageKind::Info,
            &format!("{} {message}", name_of(ctx, tier)),
        ),
    }
}

/// Pushes the picked tier's panel again: the angle box shows the tier's angle, or the text
/// still held, and the list follows.
fn refresh(ctx: &Ctx) {
    let _ = with_hub(|hub| hub.dirty = true);
    tick(ctx);
}

/// Sets `tier`'s angle from text the way the tier table's angle cell does: one undo step.
///
/// Returns whether the text was taken: the angle changed or already was that angle. A refused
/// text, a driven tier and a missing tier return `false`.
fn apply_text(ctx: &Ctx, tier: usize, text: &str) -> bool {
    let refusal = (!text.trim_start().starts_with('='))
        .then(|| {
            ctx.state.try_borrow().ok().and_then(|app| {
                app.design
                    .as_ref()
                    .and_then(|state| driven_refusal(&state.session.design, tier))
            })
        })
        .flatten();
    if let Some(message) = refusal {
        show_message(ctx, MessageKind::Info, &message);
        refresh(ctx);
        return false;
    }
    let result = with_app(ctx, |app| {
        Some(
            app.design
                .as_mut()?
                .session
                .set_tier_angle_from_text(tier, text),
        )
    });
    let taken = match result {
        None | Some(Ok(InlineAngle::Missing)) => false,
        Some(Ok(InlineAngle::NoChange)) => {
            show_message(ctx, MessageKind::Info, NO_CHANGE);
            true
        }
        Some(Ok(InlineAngle::Applied(_))) => {
            finish_edit(ctx, Dirty::one(tier));
            crate::editor::guide::raise(ctx, events::TUNE_NUDGED);
            true
        }
        Some(Err(message)) => {
            show_message(ctx, MessageKind::Error, &message);
            false
        }
    };
    refresh(ctx);
    taken
}

/// Sets tier `tier`'s angle to `angle_deg` (signed, as the tier stores it) as one undo step.
/// `true` when the angle changed.
fn apply_signed(ctx: &Ctx, tier: usize, angle_deg: f64) -> bool {
    let applied = with_app(ctx, |app| {
        let state = app.design.as_mut()?;
        let outcome = apply_sweep_angle(&mut state.session, tier, angle_deg);
        let dirty = with_followers(&state.session.design, [tier]);
        Some((outcome, dirty))
    });
    match applied {
        Some((Ok(Some(_)), dirty)) => {
            finish_edit(ctx, Dirty::Tiers(dirty));
            refresh(ctx);
            true
        }
        Some((Ok(None), _)) => {
            show_message(ctx, MessageKind::Info, NO_CHANGE);
            refresh(ctx);
            false
        }
        Some((Err(error), _)) => {
            show_message(ctx, MessageKind::Error, &error.to_string());
            refresh(ctx);
            false
        }
        None => false,
    }
}

/// The name a person reads for tier `tier` of the open design.
fn name_of(ctx: &Ctx, tier: usize) -> String {
    ctx.state.try_borrow().map_or_else(
        |_| format!("Tier {}", tier + 1),
        |app| {
            app.design.as_ref().map_or_else(
                || format!("Tier {}", tier + 1),
                |state| tier_display_name(&state.session.design, tier),
            )
        },
    )
}

/// The stable ID of the tier at design position `tier` now.
fn tier_id_of(ctx: &Ctx, tier: usize) -> Option<TierId> {
    ctx.state.try_borrow().ok().and_then(|app| {
        app.design
            .as_ref()
            .and_then(|state| state.session.design.tier_id_at(tier))
    })
}

/// The drawn sweep's rows and the figure shown, but only while the chart is the one for the
/// design now (not stale, not still drawing).
fn fresh_rows(ui: &AppWindow) -> Option<(Vec<SweepRow>, usize)> {
    let model = ui.global::<TuneModel>();
    if model.get_sweep_state() != 2 || model.get_sweep_stale() {
        return None;
    }
    let figure = push::figure_of(&model);
    with_hub(|hub| hub.shown.as_ref().map(|(_, outcome)| outcome.rows.clone()))
        .flatten()
        .map(|rows| (rows, figure))
}

/// The chart's rows, the figure shown and the angle the tier has now, but only while the chart
/// is a sweep of the design as it is now (every input but this tier's angle, checked at the
/// action and not as the last tick saw it): the one gate of Jump to Best and a chart click.
/// Says why when the chart is not usable.
fn chart_for_now(ui: &AppWindow, ctx: &Ctx, tier: usize) -> Option<(Vec<SweepRow>, usize, f64)> {
    let Some((rows, figure)) = fresh_rows(ui) else {
        show_message(ctx, MessageKind::Info, CHART_NOT_READY);
        return None;
    };
    let shown = with_hub(|hub| hub.shown.as_ref().map(|(basis, _)| basis.clone())).flatten();
    let now = {
        let Ok(app) = ctx.state.try_borrow() else {
            return None;
        };
        let state = app.design.as_ref()?;
        let design = &state.session.design;
        (
            Basis::of(design, app.design_epoch, tier),
            design.tiers.get(tier).map(|found| found.angle_deg),
        )
    };
    let (basis, Some(current)) = now else {
        return None;
    };
    if !basis_is_current(shown.as_ref(), &basis) {
        show_message(ctx, MessageKind::Info, CHART_NOT_READY);
        return None;
    }
    Some((rows, figure, current))
}

/// Jump to Best: sets the best angle of the chart.
fn jump_to_best(ctx: &Ctx) {
    if !settle_angle(ctx) {
        return;
    }
    let Some(tier) = displayed_tier(ctx) else {
        return;
    };
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let Some((rows, figure, current)) = chart_for_now(&ui, ctx, tier) else {
        return;
    };
    match jump_target(&rows, figure, current) {
        Some(angle) => {
            if apply_signed(ctx, tier, angle) {
                show_message(
                    ctx,
                    MessageKind::Success,
                    &now_text(&name_of(ctx, tier), angle),
                );
            }
        }
        None => show_message(ctx, MessageKind::Info, TIER_AT_BEST),
    }
}

/// Re-present the completed rows only: no tick, worker, cache or design mutation.
fn toggle_metric(ctx: &Ctx, index: i32) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let Some((rows, visible, hover)) = with_hub(|hub| {
        if !hub.visible_metrics.toggle(index) {
            return None;
        }
        hub.dirty = true;
        let rows = hub
            .shown
            .as_ref()
            .map_or_else(Vec::new, |(_, outcome)| outcome.rows.clone());
        Some((rows, hub.visible_metrics, hub.hover))
    })
    .flatten() else {
        return;
    };
    let model = ui.global::<TuneModel>();
    let figure = push::figure_of(&model);
    push::push_metrics(&ui, &rows, visible);
    model.set_readout_text(readout(&rows, figure, hover, visible).into());
    tick(ctx);
}

/// The pointer moved over the chart (`fraction` across the plot, negative when it left).
fn chart_hover(ctx: &Ctx, fraction: f32) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let hover = if fraction >= 0.0 {
        with_hub(|hub| {
            hub.shown
                .as_ref()
                .and_then(|(_, outcome)| row_at(&outcome.rows, fraction))
        })
        .flatten()
    } else {
        None
    };
    let model = ui.global::<TuneModel>();
    let figure = push::figure_of(&model);
    let text = with_hub(|hub| {
        hub.hover = hover;
        let visible = hub.visible_metrics;
        hub.shown.as_ref().map(|(_, outcome)| {
            (
                push::hover_x(&outcome.rows, hover),
                readout(&outcome.rows, figure, hover, visible),
            )
        })
    })
    .flatten();
    if let Some((x, text)) = text {
        model.set_hover_x(x);
        model.set_readout_text(text.into());
    }
}

/// A click on the chart: the angle under the pointer becomes the tier's angle (one undo step).
fn chart_clicked(ctx: &Ctx, fraction: f32) {
    if !settle_angle(ctx) {
        return;
    }
    let Some(tier) = displayed_tier(ctx) else {
        return;
    };
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    // The same gate as Jump to Best: a click on a chart of an older design applies nothing.
    let Some((rows, _figure, _current)) = chart_for_now(&ui, ctx, tier) else {
        return;
    };
    let Some(row) = row_at(&rows, fraction).and_then(|index| rows.get(index)) else {
        return;
    };
    if !row.is_valid() {
        show_message(ctx, MessageKind::Info, NO_STONE);
        return;
    }
    let angle = row.angle_deg;
    if apply_signed(ctx, tier, angle) {
        show_message(
            ctx,
            MessageKind::Success,
            &now_text(&name_of(ctx, tier), angle),
        );
    }
}

/// Pair With: the Angle Sweep dialog in Two Tiers mode, this tier across and `index` (an entry
/// after the combo's heading) down.
fn pair_chosen(ctx: &Ctx, index: i32) {
    // The partner by its ID first: a typed relation can take a tier out of the list.
    let partner = usize::try_from(index)
        .ok()
        .and_then(|index| with_hub(|hub| hub.partners.get(index).copied()).flatten())
        .and_then(|position| tier_id_of(ctx, position));
    // The combo goes back to its heading, ready for the next choice.
    if let Some(ui) = ctx.ui.upgrade() {
        ui.global::<TuneModel>().set_pair_index(0);
    }
    if !settle_angle(ctx) {
        return;
    }
    // A list that is behind is rebuilt, and its entries are not this one's.
    let tier = displayed_tier(ctx);
    let partner = partner.and_then(|id| {
        ctx.state.try_borrow().ok().and_then(|app| {
            app.design
                .as_ref()
                .and_then(|state| state.session.design.index_of_tier_id(id))
        })
    });
    if let (Some(tier), Some(partner)) = (tier, partner) {
        crate::editor::sweep::open_two_tier_prefilled(ctx, tier, partner);
    }
}

/// Draw the mini sweep again: what was drawn is dropped, the timer starts a new one.
fn redraw(ctx: &Ctx) {
    stop_running();
    redraw_sweep(ctx);
}

/// The figure combo changed: the chart is presented again on the new objective.
fn figure_changed(ctx: &Ctx) {
    let _ = with_hub(|hub| hub.dirty = true);
    tick(ctx);
}

/// Accept: commits a typed angle that was not entered yet, keeps the design as it is now as a
/// trial and ticks the tier. `false` (nothing accepted) when the list is behind the design,
/// the typed angle is refused or no trial was recorded. When no trial can be recorded,
/// nothing typed is applied either.
fn accept(ctx: &Ctx) -> bool {
    if !crate::editor::trials::can_record() {
        show_message(ctx, MessageKind::Warning, ACCEPT_NOT_RECORDED);
        return false;
    }
    // A trial holds the whole design, so everything typed goes in first, the angle box too.
    if !crate::editor::settle_typed(ctx) {
        return false;
    }
    let Some(tier) = displayed_tier(ctx) else {
        return false;
    };
    let trial = crate::editor::trials::record_trial(ctx, TrialOrigin::Tune, None);
    let Some(id) = tier_id_of(ctx, tier) else {
        return false;
    };
    let ticked = with_hub(|hub| {
        let ticked = tune_view::accept(&mut hub.accepted, id, trial);
        hub.dirty |= ticked.is_ok();
        ticked
    });
    match ticked {
        Some(Ok(())) => {}
        Some(Err(sentence)) => {
            show_message(ctx, MessageKind::Warning, sentence);
            return false;
        }
        None => return false,
    }
    show_message(
        ctx,
        MessageKind::Success,
        &accepted_text(&name_of(ctx, tier)),
    );
    tick(ctx);
    crate::editor::guide::raise(ctx, events::TUNE_ACCEPTED);
    true
}

/// Revert This Tier: the tier goes back to the angle it has in the Baseline (one undo step).
fn revert_tier(ctx: &Ctx) {
    if !settle_angle(ctx) {
        return;
    }
    let Some(tier) = displayed_tier(ctx) else {
        return;
    };
    let Some((_, snapshot)) = crate::editor::baseline::current() else {
        show_message(ctx, MessageKind::Info, NO_BASELINE);
        return;
    };
    let target = {
        let Ok(app) = ctx.state.try_borrow() else {
            return;
        };
        let Some(state) = app.design.as_ref() else {
            return;
        };
        baseline_angles(&snapshot.design, &state.session.design)
            .get(tier)
            .copied()
            .flatten()
    };
    let Some(target) = target else {
        show_message(ctx, MessageKind::Info, NO_BASELINE_TIER);
        return;
    };
    let now = ctx.state.try_borrow().ok().and_then(|app| {
        app.design.as_ref().and_then(|state| {
            state
                .session
                .design
                .tiers
                .get(tier)
                .map(|found| found.angle_deg)
        })
    });
    if now.is_some_and(|now| (now - target).abs() <= ANGLE_EPSILON_DEG) {
        show_message(ctx, MessageKind::Info, TIER_AT_BASELINE);
        return;
    }
    // The acceptance is cleared before the edit refreshes the list, so the redraw shows the
    // reverted angle and the cleared tick together; a refused edit gives it back.
    let id = tier_id_of(ctx, tier);
    let was_accepted =
        id.is_some_and(|id| with_hub(|hub| hub.accepted.remove(&id)).unwrap_or(false));
    let applied = apply_signed(ctx, tier, target);
    if !applied
        && was_accepted
        && let Some(id) = id
    {
        let _ = with_hub(|hub| {
            hub.accepted.insert(id);
        });
        refresh(ctx);
    }
    if applied {
        show_message(
            ctx,
            MessageKind::Success,
            &back_text(&name_of(ctx, tier), target),
        );
    }
}

/// Next Tier: picks the next tier that is not accepted yet.
fn next_tier(ctx: &Ctx) {
    if !settle_angle(ctx) {
        return;
    }
    let next = with_hub(|hub| {
        next_untuned(
            &hub.order,
            hub.selected,
            &|tier| is_tunable(&hub.infos, tier),
            &hub.accepted_at,
        )
    })
    .flatten();
    if let Some(next) = next.and_then(|tier| i32::try_from(tier).ok()) {
        select_tier(ctx, next);
    }
}
