//! Scenarios: the Tune view follows the tier table. The order the cutter gave stays with its
//! tiers when a tier is added above them, and Pair With opens the partner that was chosen even
//! while the list is still behind a move in the table. Its actions, and Restore in Trials, first
//! apply what is still waiting: a wheel nudge, an effect of the stone and a typed angle. A tier
//! whose sweep cannot be drawn says why at every pick, without a message. No sweep runs while
//! the view cannot be seen, and reading a material for a trial leaves the traced picture alone.

mod sweeps;
mod trials;

use super::{
    Scenario,
    editor::tier_angle,
    existing_install,
    design_helpers::{open_tier_form, text_field, type_into},
    trials_tune::kept_trials,
};
use crate::support::{
    Ctx, HarnessApp, SettingsSeed,
    app::{pump, wait_until},
    driving,
};
use pleochroma_cut::{
    EditorModel, HistoryModel, MainWindow, SettingsModel, SweepModel, TrialsModel, TuneModel,
    TuneTierRow, VariantsModel, harness_routes::control::Control, harness_support,
};
use pleochroma_editor::trials::CURRENT_TRIAL_TEXT;
use slint::{ComponentHandle, Model, SharedString, platform::Key};
use std::time::Duration;

pub(super) fn small_trace_seed() -> SettingsSeed {
    SettingsSeed::Raw(
        "[settings]\nrender_width = 64\nrender_height = 64\ntarget_samples = 8\n\
         max_bounces = 4\nquality_preset = \"custom\"\nlive_compute_target = \"LocalOnly\"\n\
         local_compute_target = \"Cpu\"\n\n[settings.update_check]\nenabled = false\n"
            .into(),
    )
}

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "a_tuning_order_survives_a_tier_added_above",
            seed: existing_install,
            run: a_tuning_order_survives_a_tier_added_above,
        },
        Scenario {
            name: "pair_with_opens_the_partner_that_was_chosen",
            seed: existing_install,
            run: pair_with_opens_the_partner_that_was_chosen,
        },
        Scenario {
            name: "a_wheel_nudge_and_a_tune_nudge_both_count",
            seed: existing_install,
            run: a_wheel_nudge_and_a_tune_nudge_both_count,
        },
        Scenario {
            name: "restore_brings_exactly_the_trial",
            seed: existing_install,
            run: restore_brings_exactly_the_trial,
        },
        Scenario {
            name: "a_typed_tune_angle_is_applied_first_and_never_guessed",
            seed: existing_install,
            run: a_typed_tune_angle_is_applied_first_and_never_guessed,
        },
        Scenario {
            name: "a_tier_that_cannot_be_swept_says_why",
            seed: existing_install,
            run: sweeps::a_tier_that_cannot_be_swept_says_why,
        },
        Scenario {
            name: "tune_rests_while_another_view_covers_it",
            seed: existing_install,
            run: sweeps::tune_rests_while_another_view_covers_it,
        },
        Scenario {
            name: "trials_measuring_a_pattern_keeps_the_picture",
            seed: small_trace_seed,
            run: trials::measuring_a_pattern_keeps_the_picture,
        },
        Scenario {
            name: "tune_nudge_keeps_the_rows_of_the_list",
            seed: existing_install,
            run: a_nudge_keeps_the_rows_of_the_tune_list,
        },
        Scenario {
            name: "the_wired_tune_view_keeps_the_keyboard",
            seed: existing_install,
            run: the_wired_tune_view_keeps_the_keyboard,
        },
    ]
}

/// Whether the focused element or one of its ancestors is of the component `kind`.
fn keyboard_in(ui: &MainWindow, kind: &str) -> bool {
    harness_support::focus_path(ui.window())
        .iter()
        .any(|name| name == kind)
}

/// Presses Tab until the keyboard is in a component of `kind`.
fn tab_into(ui: &MainWindow, kind: &str) -> bool {
    (0..TAB_LIMIT).any(|_| {
        driving::stroke(ui.window(), Key::Tab);
        keyboard_in(ui, kind)
    })
}

/// The picked Tune row's tier and the magnitude of its angle.
fn picked_tier(ui: &MainWindow) -> Option<(usize, f64)> {
    let found = ui
        .global::<TuneModel>()
        .get_tiers()
        .iter()
        .find(|row| row.selected)?;
    let tier = usize::try_from(found.tier).ok()?;
    Some((tier, magnitude(ui, tier)?))
}

fn the_wired_tune_view_keeps_the_keyboard(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_tune(ctx) else {
        return;
    };
    if pick_pavilion(ctx, &ui).is_none() {
        return;
    }
    if !ctx.expect(
        tab_into(&ui, "TuneTierRowView"),
        "tune-row-focus",
        "Tab does not reach the picked row",
    ) {
        return;
    }
    driving::stroke(ui.window(), Key::DownArrow);
    pump(500);
    let Some((tier, before)) = picked_tier(&ui) else {
        ctx.expect(false, "tune-picked", "no Tune row is picked");
        return;
    };

    // The angle box is the first stop with a field after the row; +0.1 follows it.
    if !ctx.expect(
        tab_into(&ui, "TypedField"),
        "tune-angle-box",
        "Tab does not reach the angle box",
    ) {
        return;
    }
    driving::stroke(ui.window(), Key::Tab);
    for _ in 0..2 {
        driving::stroke(ui.window(), " ");
        pump(500);
    }
    expect_angle(ctx, &ui, tier, before + 0.2, "tune-two-spaces");
    ctx.expect(
        !keyboard_in(&ui, "TuneTierRowView"),
        "tune-button-keeps-the-keyboard",
        "a row of the list took the keyboard",
    );

    // The same with Enter in the angle box.
    if !ctx.expect(
        tab_into(&ui, "TuneTierRowView"),
        "tune-row-again",
        "Tab does not come back to the picked row",
    ) {
        return;
    }
    driving::stroke(ui.window(), Key::DownArrow);
    pump(500);
    let Some((tier, before)) = picked_tier(&ui) else {
        ctx.expect(false, "tune-picked-again", "no Tune row is picked");
        return;
    };
    if !ctx.expect(
        tab_into(&ui, "TypedField"),
        "tune-angle-box-again",
        "Tab does not reach the angle box",
    ) {
        return;
    }
    let typed = type_into(ctx, text_field("Tune Angle"), &format!("{:.2}", before + 0.2));
    ctx.expect(typed, "tune-angle-typed", "the Tune Angle field was not found");
    driving::stroke(ui.window(), Key::Return);
    pump(500);
    expect_angle(ctx, &ui, tier, before + 0.2, "tune-enter");
    ctx.expect(
        !keyboard_in(&ui, "TuneTierRowView"),
        "tune-box-keeps-the-keyboard",
        "a row of the list took the keyboard",
    );
    ctx.check_health("tune keeps the keyboard");
}

/// How many times Tab is pressed at the longest to reach the picked Tune row.
const TAB_LIMIT: usize = 300;

fn focused_pavilion(app: &HarnessApp) -> bool {
    app.main_view()
        .root
        .query_descendants()
        .match_inherits("TuneTierRowView")
        .find_all()
        .into_iter()
        .any(|element| {
            element.accessible_item_selected() == Some(true)
                && element.accessible_label().is_some_and(|label| label.contains(" Pavilion Main,"))
                && harness_support::focus_is_in(app.ui().window(), &element)
        })
}

fn tier_order(tune: &TuneModel<'_>) -> Vec<SharedString> {
    tune.get_tiers().iter().map(|row| row.id).collect()
}

fn move_focused_row(ctx: &mut Ctx<'_>, key: Key, expected: &[SharedString], check: &str) -> bool {
    if !ctx.expect(focused_pavilion(ctx.app), check, "the picked Pavilion Main row lost focus") {
        return false;
    }
    let ui = ctx.app.ui().clone_strong();
    let tune = ui.global::<TuneModel>();
    driving::stroke_held(ui.window(), Key::Alt, key, driving::KEY_SETTLE_MS);
    let moved = wait_until(Duration::from_secs(10), || tier_order(&tune) == expected);
    ctx.expect(
        moved,
        check,
        format!("the Tune row order is {:?}, expected {expected:?}", tier_order(&tune)),
    )
}

fn a_nudge_keeps_the_rows_of_the_tune_list(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_tune(ctx) else {
        return;
    };
    if pick_pavilion(ctx, &ui).is_none() {
        return;
    }
    let tune = ui.global::<TuneModel>();
    let Some(picked) = row(&tune, "Pavilion Main") else {
        ctx.expect(false, "tune-pavilion-main", "the picked Pavilion Main row vanished");
        return;
    };
    let tiers = tune.get_tiers();
    let pair_names = tune.get_pair_names();
    let start = tier_order(&tune);
    let next = start.iter().position(|id| id == &picked.id)
        .filter(|&at| picked.selected && picked.can_down && at + 1 < start.len());
    let Some(at) = next else {
        ctx.expect(false, "tune-row-order", "Pavilion Main cannot move down in this fixture");
        return;
    };
    let reached = focused_pavilion(ctx.app) || (0..TAB_LIMIT).any(|_| {
        driving::stroke(ui.window(), Key::Tab);
        focused_pavilion(ctx.app)
    });
    if !ctx.expect(reached, "tune-row-reached", "Tab does not reach the picked Pavilion Main row") {
        return;
    }
    let mut moved_down = start.clone();
    moved_down.swap(at, at + 1);
    if !move_focused_row(ctx, Key::DownArrow, &moved_down, "tune-first-move") {
        return;
    }

    let plus = Control::named("+0.1").inside_component("TuneTab");
    let credit = match driving::scroll_to(ctx.app, "EditorView", plus)
        .and_then(|()| driving::press(ctx.app, plus))
    {
        Ok(credit) => credit,
        Err(why) => {
            ctx.expect(false, "tune-plus-button", why);
            return;
        }
    };
    let nudged = wait_until(Duration::from_secs(10), || {
        row(&tune, "Pavilion Main").is_some_and(|row| row.id == picked.id && row.angle != picked.angle)
    });
    credit.judge(nudged);
    ctx.expect(nudged, "tune-nudged", "the picked row's angle did not change");
    ctx.expect(
        tune.get_tiers() == tiers && tune.get_pair_names() == pair_names,
        "tune-lists-kept",
        "the nudge replaced a list",
    );

    if move_focused_row(ctx, Key::UpArrow, &start, "tune-keyboard-on-the-row") {
        move_focused_row(ctx, Key::DownArrow, &moved_down, "tune-keyboard-after-a-move");
    }
    ctx.expect(
        tune.get_tiers() == tiers && tune.get_pair_names() == pair_names,
        "tune-list-kept-through-a-move",
        "the move replaced a list",
    );
    ctx.check_health("tune rows kept through a nudge");
}

/// The Tune view open on the template brilliant; `None` when the setup failed.
fn open_tune(ctx: &mut Ctx<'_>) -> Option<MainWindow> {
    let ui = open_tier_form(ctx)?;
    ctx.wait_for("the first solve ends", Duration::from_secs(30), || {
        !ui.global::<EditorModel>().get_solve_running()
    });
    ui.global::<EditorModel>().set_inspector_tab(2);
    let tune = ui.global::<TuneModel>();
    tune.set_active(true);
    tune.invoke_mode_changed();
    pump(600);
    Some(ui)
}

/// The Tune row of the tier called `name`.
fn row(tune: &TuneModel<'_>, name: &str) -> Option<TuneTierRow> {
    let tiers = tune.get_tiers();
    (0..tiers.row_count())
        .filter_map(|i| tiers.row_data(i))
        .find(|row| row.name == name)
}

/// The name of the first tier the Tune view lists.
fn first_name(tune: &TuneModel<'_>) -> Option<String> {
    tune.get_tiers()
        .row_data(0)
        .map(|row| row.name.to_string())
}

fn a_tuning_order_survives_a_tier_added_above(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_tune(ctx) else {
        return;
    };
    let tune = ui.global::<TuneModel>();
    let Some(crown) = row(&tune, "Crown Main") else {
        ctx.expect(false, "tune-crown-main", "the Tune view lists no Crown Main");
        return;
    };
    tune.invoke_move_tier(crown.id.clone(), -1);
    pump(400);
    ctx.expect(
        first_name(&tune).as_deref() == Some("Crown Main"),
        "tune-crown-first",
        format!("the first row is {:?}", first_name(&tune)),
    );
    // A copy of the first tier goes in above Crown Main, so its position moves.
    ui.global::<EditorModel>().invoke_duplicate_tier(0);
    let moved = wait_until(Duration::from_secs(10), || {
        row(&tune, "Crown Main").is_some_and(|row| row.tier != crown.tier)
    });
    ctx.expect(moved, "tune-list-follows", "the Tune list did not follow");
    ctx.expect(
        first_name(&tune).as_deref() == Some("Crown Main"),
        "tune-order-after-add",
        format!("the first row is {:?}", first_name(&tune)),
    );
    ui.global::<EditorModel>().invoke_undo();
    let back = wait_until(Duration::from_secs(10), || {
        row(&tune, "Crown Main").is_some_and(|row| row.tier == crown.tier)
    });
    ctx.expect(back, "tune-list-follows-undo", "the Tune list did not follow");
    ctx.expect(
        first_name(&tune).as_deref() == Some("Crown Main"),
        "tune-order-after-undo",
        format!("the first row is {:?}", first_name(&tune)),
    );
    ctx.check_health("tune order survives an added tier");
}

/// Picks Pavilion Main in Tune: its tier row and the magnitude of its angle.
fn pick_pavilion(ctx: &mut Ctx<'_>, ui: &MainWindow) -> Option<(usize, f64)> {
    let tune = ui.global::<TuneModel>();
    let picked = row(&tune, "Pavilion Main").and_then(|found| {
        tune.invoke_select_tier(found.id);
        pump(500);
        usize::try_from(found.tier).ok()
    });
    let picked = picked.and_then(|tier| Some((tier, magnitude(ui, tier)?)));
    ctx.expect(
        picked.is_some(),
        "tune-pavilion-main",
        "the Tune view lists no Pavilion Main",
    );
    picked
}

/// The magnitude of tier `tier`'s angle.
fn magnitude(ui: &MainWindow, tier: usize) -> Option<f64> {
    tier_angle(ui, tier).parse::<f64>().ok().map(f64::abs)
}

/// Waits until tier `tier`'s angle has the magnitude `wanted`, and reports `check` if not.
fn expect_angle(ctx: &mut Ctx<'_>, ui: &MainWindow, tier: usize, wanted: f64, check: &str) {
    let there = wait_until(Duration::from_secs(10), || {
        magnitude(ui, tier).is_some_and(|angle| (angle - wanted).abs() < 1e-6)
    });
    ctx.expect(
        there,
        check,
        format!("tier {tier} reads {:?}, expected {wanted}", tier_angle(ui, tier)),
    );
}

fn undo(ui: &MainWindow) {
    ui.global::<EditorModel>().invoke_undo();
    pump(500);
}

fn a_wheel_nudge_and_a_tune_nudge_both_count(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_tune(ctx) else {
        return;
    };
    let Some((tier, before)) = pick_pavilion(ctx, &ui) else {
        return;
    };
    let Ok(index) = i32::try_from(tier) else {
        return;
    };
    let mark = harness_support::message_mark();
    ui.global::<EditorModel>().invoke_nudge_angle(index, 0.1);
    ui.global::<TuneModel>().invoke_nudge(0.1);
    pump(600);
    expect_angle(ctx, &ui, tier, before + 0.2, "both-nudges-count");
    let said: Vec<String> = harness_support::messages_since(mark)
        .into_iter()
        .map(|message| message.text)
        .collect();
    ctx.expect(
        !said.iter().any(|text| text.contains("older design revision")),
        "no-nudge-was-dropped",
        format!("the app said {said:?}"),
    );
    undo(&ui);
    undo(&ui);
    expect_angle(ctx, &ui, tier, before, "both-nudges-undone");
    ctx.check_health("wheel and tune nudge");
}

/// The title of the step the History list marks as current.
fn current_step(ui: &MainWindow) -> String {
    ui.global::<EditorModel>().set_inspector_tab(4);
    ui.global::<VariantsModel>().set_view(0);
    pump(500);
    let rows = ui.global::<HistoryModel>().get_rows();
    (0..rows.row_count())
        .filter_map(|i| rows.row_data(i))
        .find(|step| step.current)
        .map_or_else(String::new, |step| step.title.to_string())
}

/// Shows the Trials view and picks its newest trial; `false` when there is none.
fn pick_newest_trial(ui: &MainWindow) -> bool {
    ui.global::<EditorModel>().set_inspector_tab(4);
    ui.global::<VariantsModel>().set_view(2);
    pump(400);
    let trials = ui.global::<TrialsModel>();
    let rows = trials.get_rows();
    let newest = (0..rows.row_count())
        .filter_map(|i| rows.row_data(i))
        .map(|trial| trial.number)
        .max();
    newest.is_some_and(|number| {
        trials.invoke_select(number);
        pump(400);
        true
    })
}

fn restore_brings_exactly_the_trial(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_tune(ctx) else {
        return;
    };
    ui.global::<EditorModel>().set_inspector_tab(4);
    ui.global::<VariantsModel>().set_view(2);
    pump(400);
    ui.global::<TrialsModel>().invoke_keep_trial();
    pump(400);
    if !ctx.expect(pick_newest_trial(&ui), "restore-trial-kept", "no trial was kept") {
        return;
    }
    let kept = harness_support::editor_design_dump();
    let settings = ui.global::<SettingsModel>();
    settings.set_girdle_frosted(!settings.get_girdle_frosted());
    settings.invoke_stone_effects_edited();
    ui.global::<TrialsModel>().invoke_restore();
    pump(500);
    ctx.expect(
        harness_support::editor_design_dump() == kept,
        "restore-is-the-trial",
        "the design differs from the trial",
    );
    let step = current_step(&ui);
    ctx.expect(
        step.contains("Restore Trial 1"),
        "restore-is-the-newest-step",
        format!("the current step reads {step:?}"),
    );
    ctx.check_health("restore over a waiting effect");
}

fn a_typed_tune_angle_is_applied_first_and_never_guessed(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_tune(ctx) else {
        return;
    };
    let Some((tier, before)) = pick_pavilion(ctx, &ui) else {
        return;
    };
    let tune = ui.global::<TuneModel>();

    // A nudge starts from the typed angle, in a step of its own.
    let typed = type_into(ctx, text_field("Tune Angle"), "43.1");
    ctx.expect(typed, "angle-typed", "the Tune Angle field was not found");
    tune.invoke_nudge(0.1);
    expect_angle(ctx, &ui, tier, 43.2, "nudge-after-typed");
    undo(&ui);
    undo(&ui);
    expect_angle(ctx, &ui, tier, before, "typed-and-nudge-undone");

    // A rebuild of the view leaves the typed text alone.
    let typed = type_into(ctx, text_field("Tune Angle"), "43.1");
    ctx.expect(typed, "angle-typed-again", "the Tune Angle field was not found");
    tune.set_figure_index(1);
    tune.invoke_figure_changed();
    tune.invoke_metric_toggled(0);
    pump(500);
    let shown = driving::field_text(ctx.app, text_field("Tune Angle"));
    ctx.expect(
        shown.as_deref() == Some("43.1"),
        "typed-text-survives",
        format!("the field reads {shown:?}"),
    );
    // Undo applies the typed text first, then takes it back.
    undo(&ui);
    expect_angle(ctx, &ui, tier, before, "typed-text-undone");

    // An Undo right before Accept stays undone: the box was never typed in.
    let kept = kept_trials(&ui);
    pick_pavilion(ctx, &ui);
    tune.invoke_nudge(0.1);
    ui.global::<EditorModel>().invoke_undo();
    let accepted = tune.invoke_accept();
    pump(500);
    ctx.expect(accepted, "accept-after-undo", "Accept was refused");
    expect_angle(ctx, &ui, tier, before, "accept-keeps-the-undo");
    ctx.expect(
        ui.global::<EditorModel>().get_can_redo(),
        "redo-is-kept",
        "there is nothing to redo",
    );
    ctx.expect(
        kept_trials(&ui) == kept + 1 && pick_newest_trial(&ui),
        "accept-kept-a-trial",
        "no trial was kept",
    );
    ui.global::<TrialsModel>().invoke_restore();
    pump(400);
    ctx.expect(
        ui.get_toast_message() == CURRENT_TRIAL_TEXT,
        "trial-has-the-angle",
        format!("restoring the trial says {:?}", ui.get_toast_message()),
    );
    ctx.check_health("typed tune angle");
}

/// The entry of the Sweep dialog's combo at `choice`, empty past the end.
fn sweep_entry(sweep: &SweepModel<'_>, choice: i32) -> String {
    usize::try_from(choice)
        .ok()
        .and_then(|at| sweep.get_tier_names().row_data(at))
        .map_or_else(String::new, |entry| entry.to_string())
}

fn pair_with_opens_the_partner_that_was_chosen(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_tune(ctx) else {
        return;
    };
    let tune = ui.global::<TuneModel>();
    let Some(pavilion) = row(&tune, "Pavilion Main") else {
        ctx.expect(
            false,
            "tune-pavilion-main",
            "the Tune view lists no Pavilion Main",
        );
        return;
    };
    tune.invoke_select_tier(pavilion.id.clone());
    pump(500);
    let names = tune.get_pair_names();
    // The first entry is the combo's heading.
    let partner = (1..names.row_count())
        .find(|&i| {
            names
                .row_data(i)
                .is_some_and(|name| name.ends_with("Crown Main"))
        })
        .and_then(|i| i32::try_from(i - 1).ok());
    let Some(partner) = partner else {
        ctx.expect(
            false,
            "tune-pair-entry",
            "Pair With offers no Crown Main",
        );
        return;
    };
    // Moving the Star down moves Crown Main, and the Tune list has not looked yet.
    ui.global::<EditorModel>().invoke_move_tier(1, 1);
    tune.invoke_pair_chosen(partner);
    pump(400);
    let sweep = ui.global::<SweepModel>();
    let across = sweep_entry(&sweep, sweep.get_tier_index());
    let down = sweep_entry(&sweep, sweep.get_tier_b_index());
    ctx.expect(
        sweep.get_dialog_open() && across.contains("Pavilion Main") && down.contains("Crown Main"),
        "tune-pair-partner",
        format!("the sweep pairs {across:?} with {down:?}"),
    );
    driving::stroke(ui.window(), Key::Escape);
    if ctx.wait_for("the first Sweep closes before returning to Tune", Duration::from_secs(5), || {
        !sweep.get_dialog_open() && tune.get_chosen()
    }) && let Err(why) = pair_from_the_visible_combo(ctx.app, &ui, &pavilion.id)
    {
        ctx.expect(false, "tune-pair-combo", why);
    }
    ctx.check_health("tune pair with");
}

/// Opens the real Pair With list and picks the named partner after the tier order changed.
fn pair_from_the_visible_combo(app: &HarnessApp, ui: &MainWindow, pavilion: &str) -> Result<(), String> {
    let tune = ui.global::<TuneModel>();
    let selected = row(&tune, "Pavilion Main")
        .filter(|row| row.id.as_str() == pavilion)
        .ok_or("the original Pavilion Main is no longer in Tune")?;
    let label = format!("{} Pavilion Main,", selected.code);
    let control = Control::starting(&label).role(uiprobe::AccessibleRole::ListItem)
        .inside_component("TuneTab");
    driving::scroll_to(app, "EditorInspector", control)?;
    let selection = driving::pointer_press(app, control)?;
    let ready = crate::support::reach("Tune selects the original Pavilion Main and lists Crown Main", Duration::from_secs(10), || {
        tune.get_has_selection() && tune.get_tier_id().as_str() == pavilion
            && tune.get_pair_names().iter().skip(1).any(|name| name.ends_with("Crown Main"))
    });
    selection.judge(ready.is_ok());
    ready?;
    let names = tune.get_pair_names();
    let partner = names.iter().skip(1)
        .find(|name| name.ends_with("Crown Main"))
        .ok_or("the current Pair With list has no Crown Main")?;
    let combo = Control::named("Pair With")
        .role(uiprobe::AccessibleRole::Combobox).inside_component("TuneTab");
    driving::scroll_to(app, "EditorInspector", combo)?;
    let opened = driving::pointer_press(app, combo)?;
    let option = Control::named(&partner).role(uiprobe::AccessibleRole::ListItem);
    let shown = crate::support::reach("Pair With opens its Crown Main choice", Duration::from_secs(5), || {
        harness_support::open_popup(ui.window()).is_some()
            && !option.find_all(&app.main_view()).is_empty()
    });
    opened.judge(shown.is_ok());
    shown?;
    let picked = driving::pointer_press(app, option)?;
    let sweep = ui.global::<SweepModel>();
    let result = crate::support::reach("the live choice pairs Pavilion Main with Crown Main", Duration::from_secs(10), || {
        sweep.get_dialog_open() && sweep_entry(&sweep, sweep.get_tier_index()).contains("Pavilion Main")
            && sweep_entry(&sweep, sweep.get_tier_b_index()).contains("Crown Main")
    });
    picked.judge(result.is_ok());
    if result.is_ok() {
        driving::stroke(ui.window(), Key::Escape);
    }
    result
}
