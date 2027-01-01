//! The Angle Sweep dialog's Two Tiers mode.
//!
//! Covers the controls that no other state reaches: the Across and Down tier combos, the heat
//! map's focus, the Figure combo, "Outline the Best Cells", "Use These Angles" and
//! "Refine Around This", and the tilt question's "Run Anyway" and "Cancel".
//!
//! Why they were unreached: the one-tier states of `states_dialogs.rs` never leave One Tier, and
//! the heat map, the figure choice and the use or refine buttons need a finished sweep. The tilt
//! question appears only for a long sweep with the tilt averages on, which no state asked for.
//!
//! The two click-through states below open the dialog in Two Tiers with the smallest grid the form
//! accepts (the design's own angles and the step below them: two angles per tier, four pairs), so
//! the pass can leave "Run" enabled; the second one has the sweep finished and a usable pair
//! selected. The tilt question needs a form of 289 pairs, so it has a scenario of its own that
//! answers it both ways and stops the sweep the second answer starts.

use super::{
    super::{
        Piece,
        editor::{Card, template_design},
        existing_install,
    },
    common,
    overlay_states::{Base, NONE, Scope, State, state, edit_tab, to_mark},
    state_pieces,
};
use crate::support::{
    Ctx, HarnessApp,
    app::{pump, wait_until},
    driving,
    effects::Credit,
    reach,
};
use pleochroma_cut::{SweepModel, harness_routes::control::Control};
use slint::{ComponentHandle, Model, SharedString};
use std::time::Duration;
use uiprobe::AccessibleRole;

/// How long the four-pair sweep and the stop of the tilt sweep may take, in seconds.
const SWEEP_WAIT_SECS: u64 = 90;

/// The pieces of this file: the two click-through states and the tilt question.
pub fn pieces() -> Vec<Piece> {
    let mut all = state_pieces("dialogs-sweep-two-tiers", existing_install, two_tier_states);
    all.push(Piece::new(
        "dialogs_sweep_tilt_question",
        existing_install,
        tilt_question,
    ));
    all.push(Piece::new(
        "dialogs_sweep_used_point_is_not_offered_again",
        existing_install,
        used_point_is_not_offered_again,
    ));
    all
}

/// A One Tier sweep of three angles; a usable row is selected (Use is
/// enabled), "Use This Angle" applies it, and the same point, now the design's own angle, no
/// longer offers Use (the pointer state is derived again from the results after the apply).
fn used_point_is_not_offered_again(ctx: &mut Ctx<'_>) {
    if !template_design(ctx, Card::First) {
        return;
    }
    edit_tab(ctx.app);
    let ui = ctx.app.ui().clone_strong();
    let sweep = ui.global::<SweepModel>();
    sweep.invoke_open_dialog();
    pump(300);
    if !ctx.expect(
        sweep.get_dialog_open(),
        "sweep-use-once",
        "Angle Sweep: its open flag is false after the normal open route",
    ) {
        return;
    }
    // One degree up to the tier's own angle, the middle of the wider default range.
    let range = one_degree_range(&sweep.get_from_text(), &sweep.get_to_text());
    let (low, high) = range.unwrap_or_default();
    let from: f64 = low.trim().parse().unwrap_or(30.0);
    sweep.set_from_text(low);
    sweep.set_to_text(high);
    sweep.set_step_text("0.5".into());
    sweep.invoke_form_changed();
    pump(100);
    if !ctx.expect(
        sweep.get_form_ok(),
        "sweep-use-once",
        "the half-degree One Tier form cannot run",
    ) {
        sweep.set_dialog_open(false);
        return;
    }
    sweep.invoke_run();
    let finished = wait_until(Duration::from_secs(SWEEP_WAIT_SECS), || {
        sweep.get_has_results() && !sweep.get_running()
    });
    let usable = sweep
        .get_rows()
        .iter()
        .position(|row| row.is_valid && !row.is_current)
        .and_then(|row| i32::try_from(row).ok());
    if !ctx.expect(
        finished && usable.is_some(),
        "sweep-use-once",
        "the three-angle sweep ended without a usable row other than the current angle",
    ) {
        sweep.set_dialog_open(false);
        return;
    }
    if let Some(row) = usable {
        sweep.invoke_select_row(row);
    }
    pump(150);
    ctx.expect(
        sweep.get_selected_usable(),
        "sweep-use-once",
        "a valid row other than the current angle did not enable Use",
    );
    // The combo shows another tier by the time Use is pressed: the swept one is still edited.
    let angles = || {
        pleochroma_cut::harness_support::editor_tiers().map_or_default(|(_, tiers)| {
            tiers.iter().map(|tier| tier.angle_deg).collect::<Vec<_>>()
        })
    };
    let before = angles();
    sweep.set_tier_index(i32::from(sweep.get_tier_index() == 0));
    sweep.invoke_use_selected();
    pump(300);
    let edited: Vec<(f64, f64)> = before
        .iter()
        .zip(angles())
        .filter(|(old, new)| (**old - *new).abs() > 1e-9)
        .map(|(&old, new)| (old.abs(), new.abs()))
        .collect();
    ctx.expect(
        matches!(edited[..], [(old, new)] if (old - new).abs() <= 1.5
            && (from - 1e-6..=from + 1.0 + 1e-6).contains(&new)),
        "sweep-use-once",
        format!("Use changed {edited:?} (old, new); one tier inside the swept range expected"),
    );
    ctx.expect(
        !sweep.get_selected_usable(),
        "sweep-use-once",
        "Use stayed enabled on the point that was just applied (selected_usable is still true)",
    );
    // A second Use cannot repeat the edit.
    let applied = pleochroma_cut::harness_support::editor_generation();
    sweep.invoke_use_selected();
    pump(300);
    ctx.expect(
        applied.is_some() && pleochroma_cut::harness_support::editor_generation() == applied,
        "sweep-use-once",
        "a second Use edited the design again",
    );
    if sweep.get_dialog_open() {
        sweep.set_dialog_open(false);
        pump(150);
    }
    ctx.check_health("Angle Sweep after Use");
}

fn two_tier_states() -> Vec<State> {
    vec![
        state(
            "Angle sweep, Two Tiers form",
            Base::Design,
            Scope::Component("SweepDialog"),
            NONE,
            |a| {
                to_mark(a, Control::named("Down Tier to Sweep"), open_small_form)
            },
        ),
        state(
            "Angle sweep, Two Tiers finished sweep",
            Base::Design,
            Scope::Component("SweepDialog"),
            NONE,
            |a| {
                to_mark(a, Control::named("Use These Angles"), finished_sweep)
            },
        ),
    ]
}

/// The range of one tier as the smallest grid: from one degree below the middle of the default
/// range (the tier's own angle) to the middle, `None` when the fields do not read as numbers.
fn one_degree_range(
    from: &SharedString,
    to: &SharedString,
) -> Option<(SharedString, SharedString)> {
    let low: f64 = from.trim().parse().ok()?;
    let high: f64 = to.trim().parse().ok()?;
    let centre = f64::midpoint(low, high);
    Some((
        format!("{:.2}", centre - 1.0).into(),
        format!("{centre:.2}").into(),
    ))
}

/// Opens the Angle Sweep dialog over the Design place, switches it to Two Tiers and narrows both
/// tiers to two angles each (step 1).
///
/// # Errors
///
/// The dialog did not open, the fields hold no numbers, the mode did not switch or the narrowed
/// form cannot run.
fn open_small_form(a: &HarnessApp) -> Result<(), String> {
    edit_tab(a);
    let sweep = a.ui().global::<SweepModel>();
    sweep.invoke_open_dialog();
    pump(300);
    common::require(sweep.get_dialog_open(), "the Angle Sweep dialog did not open")?;
    // The pill's own two steps: the mode, then the callback that fills the form.
    sweep.set_mode(1);
    sweep.invoke_mode_changed();
    pump(200);
    let across = one_degree_range(&sweep.get_from_text(), &sweep.get_to_text());
    let down = one_degree_range(&sweep.get_from_b_text(), &sweep.get_to_b_text());
    let (Some((from_a, to_a)), Some((from_b, to_b))) = (across, down) else {
        return Err("the sweep's range fields hold no numbers".to_owned());
    };
    sweep.set_from_text(from_a);
    sweep.set_to_text(to_a);
    sweep.set_step_text("1".into());
    sweep.set_from_b_text(from_b);
    sweep.set_to_b_text(to_b);
    sweep.set_step_b_text("1".into());
    sweep.invoke_form_changed_2d();
    pump(100);
    common::require(sweep.get_mode() == 1, "the dialog did not switch to Two Tiers")?;
    common::require(sweep.get_form_ok_2d(), "the narrowed Two Tiers form cannot run")
}

/// The form of [`open_small_form`], the sweep run to its end and a pair the design is not at
/// selected on the heat map (so "Use These Angles" and "Refine Around This" are enabled).
///
/// # Errors
///
/// The form cannot run, the sweep does not end or no quarter of the map holds a usable pair.
fn finished_sweep(a: &HarnessApp) -> Result<(), String> {
    open_small_form(a)?;
    let sweep = a.ui().global::<SweepModel>();
    sweep.invoke_run_2d();
    reach(
        "the Two Tiers sweep has ended",
        Duration::from_secs(SWEEP_WAIT_SECS),
        || sweep.get_has_results_2d() && !sweep.get_running(),
    )?;
    // A click on the map selects the pair under it; the pair the design is at, and a pair that
    // gives no stone, cannot be used, so the four quarters are tried in turn.
    for (x, y) in [(0.2, 0.2), (0.8, 0.2), (0.2, 0.8), (0.8, 0.8)] {
        sweep.invoke_heat_pointer(x, y, 1);
        pump(100);
        if sweep.get_cells_usable() {
            break;
        }
    }
    pump(250);
    common::require(
        sweep.get_cells_usable(),
        "no quarter of the map holds a usable pair",
    )
}

/// A form of 289 angle pairs with the tilt averages on: Run asks first. "Cancel" drops the
/// question; Run again and "Run Anyway" starts the sweep, which is stopped with the Run button's
/// own Cancel (the cells finished so far still arrive).
fn tilt_question(ctx: &mut Ctx<'_>) {
    if !template_design(ctx, Card::First) {
        return;
    }
    edit_tab(ctx.app);
    let ui = ctx.app.ui().clone_strong();
    let sweep = ui.global::<SweepModel>();
    sweep.invoke_open_dialog();
    pump(300);
    if !ctx.expect(
        sweep.get_dialog_open(),
        "overlay-opens",
        "Angle Sweep: its open flag is false after the normal open route",
    ) {
        return;
    }
    sweep.set_mode(1);
    sweep.invoke_mode_changed();
    pump(200);
    // The default ranges are four degrees wide; a quarter-degree step makes 17 x 17 pairs.
    sweep.set_step_text("0.25".into());
    sweep.set_step_b_text("0.25".into());
    sweep.set_tilt_average(true);
    sweep.invoke_form_changed_2d();
    pump(100);
    if !ctx.expect(
        sweep.get_mode() == 1 && sweep.get_form_ok_2d(),
        "sweep-tilt-question",
        format!(
            "the quarter-degree Two Tiers form with tilt averages cannot run: {}",
            sweep.get_cells_summary()
        ),
    ) {
        sweep.set_dialog_open(false);
        return;
    }

    cancel_tilt_question(ctx, &sweep);

    // Second answer: Run Anyway starts the sweep; the Run button's Cancel stops it.
    sweep.invoke_run_2d();
    pump(200);
    let asked_again = !sweep.get_confirm_tilt_text().is_empty();
    let started = if asked_again {
        sweep_button(ctx, "Run Anyway")
    } else {
        None
    };
    pump(200);
    let running =
        started.is_some() && sweep.get_confirm_tilt_text().is_empty() && sweep.get_running();
    ctx.expect(
        running,
        "sweep-tilt-question",
        "Run Anyway did not start the sweep with tilt averages",
    );
    if let Some(credit) = started {
        credit.judge(running);
    }
    let cancel = if sweep.get_running() {
        sweep_button(ctx, "Cancel")
    } else {
        None
    };
    if cancel.is_none() && sweep.get_running() {
        sweep.invoke_cancel();
    }
    let stopped = wait_until(Duration::from_secs(SWEEP_WAIT_SECS), || {
        !sweep.get_running()
    });
    if let Some(credit) = cancel {
        credit.judge(stopped);
    }
    ctx.expect(
        stopped,
        "sweep-tilt-question",
        "the Two Tiers sweep did not stop after Cancel",
    );
    ctx.press("Escape");
    pump(200);
    if sweep.get_dialog_open() {
        sweep.set_dialog_open(false);
        pump(150);
    }
    ctx.check_health("Angle Sweep tilt question answered both ways");
}

/// Cancels the first tilt question and checks that no sweep starts.
fn cancel_tilt_question(ctx: &mut Ctx<'_>, sweep: &SweepModel<'_>) {
    sweep.invoke_run_2d();
    pump(200);
    let asked = !sweep.get_confirm_tilt_text().is_empty();
    ctx.expect(
        asked && !sweep.get_running(),
        "sweep-tilt-question",
        "Run on 289 pairs with tilt averages did not ask before starting",
    );
    let reason = ctx
        .app
        .main_view()
        .root
        .query_descendants()
        .match_accessible_role(AccessibleRole::Button)
        .find_all()
        .into_iter()
        .find(|button| button.accessible_label().as_deref() == Some("Run"))
        .and_then(|button| button.accessible_description());
    ctx.expect(
        reason.as_deref() == Some("Answer the question below first."),
        "sweep-tilt-question",
        format!("Run under the question says {reason:?}"),
    );
    let cancelled = if asked {
        sweep_button(ctx, "Cancel")
    } else {
        None
    };
    pump(200);
    let dropped =
        cancelled.is_some() && sweep.get_confirm_tilt_text().is_empty() && !sweep.get_running();
    ctx.expect(
        dropped,
        "sweep-tilt-question",
        "the question's Cancel did not drop the question or it started the sweep",
    );
    if let Some(credit) = cancelled {
        credit.judge(dropped);
    }
}

/// Presses `label` in the sweep dialog; a button that cannot be pressed is a finding.
fn sweep_button(ctx: &mut Ctx<'_>, label: &str) -> Option<Credit> {
    let button = Control::named(label).inside_component("SweepDialog");
    match driving::press(ctx.app, button) {
        Ok(credit) => Some(credit),
        Err(why) => {
            ctx.expect(false, "sweep-tilt-question", why);
            None
        }
    }
}
