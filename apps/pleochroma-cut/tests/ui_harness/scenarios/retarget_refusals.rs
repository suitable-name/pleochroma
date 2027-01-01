//! Scenarios of the Retarget dialog: what Apply refuses once the world moved on from the
//! checked proposal, and how often the estimate probe warms up,
//! what a search may spend and which of its options can be picked.
//!
//! The held check uses the gate `harness_support::RETARGET_CHECKS` (`parked()`, `kept()` and
//! `release()` are asked of the `DeliveryHold` that `hold_next()` returns); the excluded
//! option uses the one-time fault `harness_support::fail_next_option_validation`, and the list
//! it is judged in is set by `harness_support::control_next_options`.

use super::{
    Scenario,
    editor::solved_template,
    existing_install,
};
use crate::support::{
    Ctx,
    app::{pump, wait_until},
    reach,
};
use pleochroma_cut::{
    EditorModel, MainWindow, PreferencesModel, RetargetInk, RetargetModel, RetargetRisk, Theme,
    ViewportModel, harness_effects::search_line::search_total_of, harness_support,
};
use pleochroma_cut_core::Design;
use slint::{ComponentHandle, Model};
use std::time::{Duration, Instant};

mod options;

use options::{
    Angles, ELIGIBLE, OPTIONS, expect_wrong_lists_are_found, expected_angles, list_faults,
    shown_list, wanted_list,
};

/// The custom target of the refusal scenario.
pub(super) const TARGET: &str = "Harness Target Glass";
/// A second custom material, for the proposal applied before a tier edit.
const SECOND: &str = "Harness Target Two";
/// A custom material that sorts ahead of [`TARGET`], so deleting it moves the target.
const PAD: &str = "Aaa Harness Pad";
/// Built-in targets and their sodium-line indices, lowest first.
const BUILT_INS: [(&str, f64); 4] = [
    ("Quartz", 1.544),
    ("Spinel", 1.718),
    ("Sapphire", 1.762),
    ("Diamond", 2.417),
];

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "retarget_apply_refuses_what_the_check_did_not_see",
            seed: existing_install,
            run: retarget_apply_refuses_what_the_check_did_not_see,
        },
        Scenario {
            name: "retarget_probe_warms_up_once_and_lists_only_eligible_picks",
            seed: existing_install,
            run: retarget_probe_warms_up_once_and_lists_only_eligible_picks,
        },
        Scenario {
            name: "a_long_material_name_stays_inside_the_target_line",
            seed: existing_install,
            run: long_target_name_at_two_sizes,
        },
        Scenario {
            name: "the_risk_badges_of_an_open_dialog_follow_high_contrast",
            seed: existing_install,
            run: risk_badges_follow_high_contrast,
        },
    ]
}

/// High Contrast switched in the Preferences reaches the badges of the open dialog: "Safe" is
/// drawn in the green of the palette that is on. The harness draws no pixels, so the ink the
/// table asks for is read.
fn risk_badges_follow_high_contrast(ctx: &mut Ctx<'_>) {
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    let model = ui.global::<RetargetModel>();
    model.invoke_open();
    wait_for_verdict(ctx, &ui);
    ctx.expect(
        model.get_rows().row_count() > 0,
        "risk-badge-rows",
        "the proposal lists no tier",
    );
    let preferences = ui.global::<PreferencesModel>();
    let mut inks = Vec::new();
    for on in [false, true] {
        preferences.set_high_contrast(on);
        preferences.invoke_high_contrast_changed(on);
        pump(100);
        let ink = ui.global::<RetargetInk>().invoke_risk(RetargetRisk::Safe);
        let green = ui.global::<Theme>().get_accent_emerald();
        ctx.expect(
            ink == green,
            "risk-badge-ink",
            format!("High Contrast {on}: Safe is {ink:?}, the palette's green {green:?}"),
        );
        inks.push(ink);
    }
    ctx.expect(
        inks[0] != inks[1],
        "risk-badge-palettes",
        "Safe has one color in both palettes",
    );
    preferences.set_high_contrast(false);
    preferences.invoke_high_contrast_changed(false);
    model.invoke_close();
    ctx.check_health("the risk badges in both palettes");
}

/// The right edge of the first element of the main window whose label passes `is`.
fn right_edge(ctx: &Ctx<'_>, is: impl Fn(&str) -> bool) -> Option<f32> {
    ctx.app
        .main_view()
        .elements()
        .into_iter()
        .find(|element| element.accessible_label().is_some_and(|label| is(&label)))
        .map(|element| element.absolute_position().x + element.size().width)
}

/// With the real font a long target name is cut short: the critical angle ends inside the
/// target line, and the line is no wider than the picker's row above it.
fn long_target_name_at_two_sizes(ctx: &mut Ctx<'_>) {
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    let model = ui.global::<RetargetModel>();
    for (width, height) in [(1280, 900), (720, 480)] {
        ctx.app.set_size(width, height);
        model.invoke_open();
        wait_for_verdict(ctx, &ui);
        model.set_target_material_name("A".repeat(90).as_str().into());
        pump(200);
        let critical = right_edge(ctx, |label| label.starts_with("critical "));
        let line = right_edge(ctx, |label| label.starts_with("Target: "));
        let picker = right_edge(ctx, |label| label == "Custom Refractive Index n_D");
        ctx.expect(
            matches!(
                (critical, line, picker),
                (Some(critical), Some(line), Some(picker))
                    if critical < line && line <= picker + 1.0
            ),
            "target-line-width",
            format!(
                "{width} x {height}: critical ends at {critical:?}, the line at {line:?}, the \
                 picker's row at {picker:?}"
            ),
        );
        model.invoke_close();
        pump(200);
    }
}

/// Waits for the dialog's verdict.
///
/// The rebuild is queued on a timer of one frame, so the 100 ms run first; without them the wait
/// would end on the state before the check.
pub(super) fn wait_for_verdict(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let model = ui.global::<RetargetModel>();
    pump(100);
    ctx.wait_for("the Retarget check ends", Duration::from_secs(60), || {
        model.get_validity_state() != 1
    });
}

/// Picks `name` in the dialog's target list and waits for the verdict; `false` when the list
/// does not have it.
pub(super) fn pick_target(ctx: &mut Ctx<'_>, ui: &MainWindow, name: &str) -> bool {
    let model = ui.global::<RetargetModel>();
    let position = model
        .get_material_options()
        .iter()
        .position(|option| option.as_str() == name)
        .and_then(|index| i32::try_from(index).ok());
    let Some(position) = position else {
        return ctx.expect(false, "target-listed", format!("{name} is not offered"));
    };
    model.set_target_material_index(position);
    model.set_target_ri_override_text("".into());
    model.invoke_proposal_changed();
    wait_for_verdict(ctx, ui);
    true
}

/// Saves a custom material called `name` with refractive index `ri`.
pub(super) fn save_material(ctx: &mut Ctx<'_>, ui: &MainWindow, name: &str, ri: f64) {
    let viewport = ui.global::<ViewportModel>();
    let values = crate::support::material_editor::Values {
        ri: pleochroma::cast::f64_to_f32(ri),
        gravity: 3.5,
        ..Default::default()
    };
    let saved = crate::support::material_editor::save_new(ui, name, &values);
    let listed = wait_until(Duration::from_secs(10), || {
        viewport
            .get_material_options()
            .iter()
            .any(|option| option.as_str() == name)
    });
    ctx.expect(
        saved && listed,
        "material-saved",
        format!("{name} was not saved"),
    );
}

/// Presses Apply and checks that nothing was applied and that a message of `kind` starts with
/// `said`.
fn expect_refused(ctx: &mut Ctx<'_>, ui: &MainWindow, what: &str, kind: &str, said: &str) {
    let before = harness_support::design_revision();
    let mark = harness_support::message_mark();
    ui.global::<RetargetModel>().invoke_apply();
    pump(100);
    ctx.expect(
        harness_support::design_revision() == before,
        "refused-apply-leaves-history",
        format!("Apply after {what} changed the design"),
    );
    ctx.expect_message(mark, kind, said);
}

/// Cancel and then Search drop a check that is still on its way; Apply then has nothing.
fn held_check_is_dropped_across_cancel_and_search(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let model = ui.global::<RetargetModel>();
    let hold = harness_support::RETARGET_CHECKS.hold_next();
    model.invoke_proposal_changed();
    ctx.wait_for("the held check arrives", Duration::from_secs(60), || {
        hold.parked() >= 1
    });
    model.invoke_cancel_optimize();
    model.set_mode_index(1);
    model.set_effort_index(2);
    model.invoke_search();
    pump(50);
    ctx.expect(
        model.get_is_busy(),
        "search-started",
        "Search did not start after Cancel",
    );
    hold.release();
    ctx.wait_for("the held check lands", Duration::from_secs(10), || {
        !hold.kept().is_empty()
    });
    ctx.expect(
        hold.kept() == [false] && model.get_validity_state() == 0,
        "held-check-is-dropped",
        format!(
            "kept {:?}, verdict {} ({:?})",
            hold.kept(),
            model.get_validity_state(),
            model.get_validity_text()
        ),
    );
    expect_refused(ctx, ui, "Cancel and Search", "info", "Search for candidates first");
    model.invoke_cancel_optimize();
    model.set_mode_index(0);
    expect_refused(ctx, ui, "Cancel", "info", "Nothing is ready to apply");
}

/// The real Apply rechecks target and design. Fails when Apply does
/// not ask `refusal_for` (an edited custom target is then committed) and when a superseded
/// check is installed.
fn retarget_apply_refuses_what_the_check_did_not_see(ctx: &mut Ctx<'_>) {
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    let Some(design) = harness_support::editor_design() else {
        ctx.expect(false, "live-design", "no live design");
        return;
    };
    let base = design.effective_refractive_index_with(&[]);
    save_material(ctx, &ui, PAD, base + 0.02);
    save_material(ctx, &ui, TARGET, base + 0.08);
    let model = ui.global::<RetargetModel>();
    model.invoke_open();
    if !pick_target(ctx, &ui, TARGET) {
        return;
    }
    held_check_is_dropped_across_cancel_and_search(ctx, &ui);

    // An edit of the checked custom material: same name, same place, other optics.
    if !pick_target(ctx, &ui, TARGET) {
        return;
    }
    ctx.expect(
        model.get_validity_state() == 2,
        "proposal-valid",
        format!("{:?}", model.get_validity_text()),
    );
    save_material(ctx, &ui, TARGET, base + 0.12);
    expect_refused(
        ctx,
        &ui,
        "an edit of the target",
        "error",
        "The target material changed",
    );
    wait_for_verdict(ctx, &ui);

    // Deleting an entry ahead of the target reorders the list the dialog showed.
    let deleted = crate::support::material_editor::delete(&ui, PAD);
    ctx.expect(deleted, "material-deleted", format!("{PAD} was not deleted"));
    let changed = "The material list has changed";
    expect_refused(ctx, &ui, "a reorder", "error", changed);
    // The refused proposal is still held, so the next press says the same.
    expect_refused(ctx, &ui, "a second press", "error", changed);

    model.invoke_close();
    model.invoke_open();
    if !pick_target(ctx, &ui, TARGET) {
        return;
    }
    let deleted = crate::support::material_editor::delete(&ui, TARGET);
    ctx.expect(deleted, "material-deleted", format!("{TARGET} was not deleted"));
    expect_refused(ctx, &ui, "a removed target", "error", changed);
    model.invoke_close();

    fresh_proposal_applies_then_a_tier_edit_is_refused(ctx, &ui, base);
    ctx.check_health("Retarget Apply refusals");
}

/// Control: a matching fresh proposal applies. Then a tier edit under a checked proposal is
/// refused.
fn fresh_proposal_applies_then_a_tier_edit_is_refused(
    ctx: &mut Ctx<'_>,
    ui: &MainWindow,
    base: f64,
) {
    let model = ui.global::<RetargetModel>();
    save_material(ctx, ui, TARGET, base + 0.08);
    save_material(ctx, ui, SECOND, base + 0.12);
    model.invoke_open();
    if !pick_target(ctx, ui, TARGET) {
        return;
    }
    let before = harness_support::design_revision();
    model.invoke_apply();
    pump(300);
    ctx.expect(
        harness_support::design_revision() != before && !model.get_is_open(),
        "fresh-proposal-applies",
        format!("toast: {:?}", ui.get_toast_message()),
    );
    // The success used the proposal up.
    expect_refused(ctx, ui, "a success", "info", "Nothing is ready to apply");
    let editor = ui.global::<EditorModel>();
    ctx.wait_for(
        "the applied design is solved",
        Duration::from_secs(30),
        || !editor.get_solve_running(),
    );
    model.invoke_open();
    if !pick_target(ctx, ui, SECOND) {
        return;
    }
    editor.invoke_duplicate_tier(0);
    pump(300);
    expect_refused(
        ctx,
        ui,
        "a tier edit",
        "error",
        "The design is not the one this change was checked against",
    );
    wait_for_verdict(ctx, ui);
    model.invoke_close();
}

/// Rebuilds the Optimize seed and waits for every probe worker it may have started.
fn rebuild_and_settle(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    ui.global::<RetargetModel>().invoke_proposal_changed();
    pump(100);
    ctx.wait_for(
        "the estimate probe ends",
        Duration::from_secs(120),
        harness_support::probes_idle,
    );
    wait_for_verdict(ctx, ui);
}

/// One warm-up per probe key: crown and range changes keep the key, another target changes it.
fn expect_one_warm_up_per_key(ctx: &mut Ctx<'_>, ui: &MainWindow, first: &str, other: &str) {
    let model = ui.global::<RetargetModel>();
    let start = harness_support::probe_warm_ups();
    let expect_warm_ups = |ctx: &mut Ctx<'_>, wanted: usize, after: &str| {
        let seen = harness_support::probe_warm_ups() - start;
        ctx.expect(
            seen == wanted,
            "warm-ups-per-key",
            format!("{seen} warm-ups after {after}, expected {wanted}"),
        );
    };
    model.set_mode_index(1);
    if !pick_target(ctx, ui, first) {
        return;
    }
    rebuild_and_settle(ctx, ui);
    expect_warm_ups(ctx, 1, "the first plan");
    for crown in [0.1, -0.1, 0.2] {
        model.set_crown_fraction(crown);
        rebuild_and_settle(ctx, ui);
    }
    for range in [0, 2] {
        model.set_range_index(range);
        rebuild_and_settle(ctx, ui);
    }
    expect_warm_ups(ctx, 1, "crown and range changes");
    if !pick_target(ctx, ui, other) {
        return;
    }
    rebuild_and_settle(ctx, ui);
    expect_warm_ups(ctx, 2, "another target");
    rebuild_and_settle(ctx, ui);
    expect_warm_ups(ctx, 2, "the same target again");
    if !pick_target(ctx, ui, first) {
        return;
    }
    rebuild_and_settle(ctx, ui);
    expect_warm_ups(ctx, 3, "the first target again");
}

/// Runs a search to its end and gives the total its progress line named, which is cleared when
/// the search ends.
pub(super) fn search_and_total(ctx: &mut Ctx<'_>, ui: &MainWindow) -> Option<i32> {
    let model = ui.global::<RetargetModel>();
    model.invoke_search();
    let mut total = None;
    let mut last_progress = model.get_search_progress_text();
    let ended = reach("the Retarget search ends", Duration::from_mins(20), || {
        let progress = model.get_search_progress_text();
        if !progress.is_empty() {
            total = search_total_of(&progress).or(total);
            last_progress = progress;
        }
        model.get_search_done()
    });
    let error = model.get_search_error();
    if ended.is_err() || !error.is_empty() || total.is_none() {
        ctx.expect(
            false,
            "retarget-search-completion",
            format!(
                "Retarget search {ended:?}; busy {}, last progress {last_progress:?}, budget {total:?}, \
                 error {error:?}, summary {:?}, rows {}",
                model.get_is_busy(), model.get_search_summary(), model.get_candidates().row_count(),
            ),
        );
        return None;
    }
    total
}

/// Picks every option in turn and compares its identity, geometry and actions.
fn expect_each_pick(ctx: &mut Ctx<'_>, ui: &MainWindow, angles: &[Angles; 4], summary: &str) {
    let model = ui.global::<RetargetModel>();
    let revision = harness_support::design_revision();
    for (index, (&eligible, geometry)) in ELIGIBLE.iter().zip(angles).enumerate() {
        let row = i32::try_from(index).expect("four options");
        model.invoke_select_candidate(row);
        pump(100);
        let wanted = wanted_list(index, geometry);
        let shown = shown_list(ctx, ui, geometry);
        let faults = list_faults(&shown, &wanted);
        let target_column_measured = [2, 5, 8].into_iter().all(|cell| {
            model.get_metrics_cells().row_data(cell)
                .is_some_and(|text| !text.is_empty() && text.as_str() != "n/a")
        });
        let wanted_verdict = if eligible { 2 } else { 3 };
        ctx.expect(
            faults.is_empty()
                && shown.summary == summary
                && model.get_validity_state() == wanted_verdict
                && (!eligible || target_column_measured),
            "selectable-rows",
            format!("option {index}: wrong {faults:?}, shown {shown:?}, verdict {:?}", model.get_validity_text()),
        );
        let reason = match index {
            0 => Some("Not valid: The retargeted design cannot be solved (the edit could not be validated (injected))."),
            2 => Some("Not valid: The retargeted design cannot be solved (The design changed since the original meets were captured)."),
            _ => None,
        };
        if let Some(reason) = reason {
            ctx.expect(
                model.get_validity_text() == reason,
                "excluded-for-its-own-reason",
                format!("option {index}: wanted {reason:?}, got {:?}", model.get_validity_text()),
            );
        }
    }
    ctx.expect(
        harness_support::design_revision() == revision,
        "selecting-does-not-apply",
        "selecting a candidate changed the design",
    );
}

fn apply_last_pick(ctx: &mut Ctx<'_>, ui: &MainWindow, wanted: &[(usize, f64)], host: &str) {
    let model = ui.global::<RetargetModel>();
    let revision = harness_support::design_revision();
    model.invoke_apply();
    if !ctx.wait_for("the selected option applies", Duration::from_secs(30), || {
        !model.get_is_open() && harness_support::design_revision() != revision
    }) {
        return;
    }
    let got = harness_support::editor_design();
    ctx.expect(
        got.as_ref().is_some_and(|design| {
            design.material.name.as_deref() == Some(host)
                && wanted.iter().all(|&(tier, angle)| {
                    design.tiers.get(tier).is_some_and(|tier| {
                        tier.angle_deg.is_sign_negative() == angle.is_sign_negative()
                            && (tier.angle_deg - angle).abs() <= 1e-6
                    })
                })
        }),
        "selected-geometry-applies",
        "Apply did not commit the selected option's independently expected signed angles and target",
    );
}

/// The search's total and the list of options, which the search is made to report from
/// [`OPTIONS`], so what each row must do is known before the dialog shows it.
fn expect_totals_and_eligible_rows(ctx: &mut Ctx<'_>, ui: &MainWindow, design: &Design, target: &str) {
    let angles = match expected_angles(ui, design, target) {
        Ok(angles) => angles,
        Err(reason) => {
            ctx.expect(false, "independent-geometry", reason);
            return;
        }
    };
    let model = ui.global::<RetargetModel>();
    model.set_effort_index(0);
    let controlled = harness_support::control_next_options(OPTIONS.to_vec());
    let fault = harness_support::fail_next_option_validation();
    let started = Instant::now();
    let Some(total) = search_and_total(ctx, ui) else {
        ctx.expect(
            false,
            "retarget-search-stage",
            format!(
                "search did not complete with progress: controlled options reached {}, validation fault reached {}",
                controlled.reached(), fault.reached(),
            ),
        );
        return;
    };
    ctx.expect(
        fault.reached(),
        "option-was-excluded",
        "the search ended before it reached the injected option fault",
    );
    let seconds = started.elapsed().as_secs();
    let free = i32::try_from(angles[0].len()).expect("the fixture has only a few tiers");
    let shown_free = model.get_free_tier_count();
    // Quick effort is 100 evaluations per run, its polish 20 and 3 per free angle; keeping
    // the look makes at least three runs.
    let per_run = 100 + 20 + 3 * free;
    ctx.expect(
        free > 0 && shown_free == free
            && total % per_run == 0 && total >= 3 * per_run,
        "multi-run-total",
        format!("total {total:?} for runs of {per_run} steps; {shown_free} free angles shown, expected {free}"),
    );
    ctx.expect(
        controlled.reached(),
        "options-were-controlled",
        "the search did not report the controlled options",
    );
    if model.get_candidates().row_count() == 0 {
        let stage = match (controlled.reached(), fault.reached()) {
            (false, _) => "running Optimize",
            (true, false) => "constructing the controlled geometry before edit validation",
            (true, true) => "delivering the validated options",
        };
        ctx.expect(
            false,
            "search-produced-no-options",
            format!(
                "No candidates after {stage}. Error {:?}, summary {:?}.",
                model.get_search_error(),
                model.get_search_summary(),
            ),
        );
        return;
    }
    // The first option Apply would accept is picked: the second one here.
    let seen = shown_list(ctx, ui, &angles[1]);
    let wanted = wanted_list(1, &angles[1]);
    let faults = list_faults(&seen, &wanted);
    ctx.expect(
        faults.is_empty(),
        "listed-options",
        format!("wrong {faults:?}: {seen:?}; runs of {free} free angles took {seconds} s"),
    );
    let steps = seen.summary.rsplit_once(". The search used ").and_then(|(_, tail)| {
        tail.strip_suffix(" steps.")?.parse::<i32>().ok()
    });
    ctx.expect(
        steps.is_some_and(|steps| (1..=total).contains(&steps)),
        "completed-steps-within-budget",
        format!("the summary reported {steps:?} evaluations for a budget of {total:?}"),
    );
    expect_wrong_lists_are_found(ctx, &seen, &wanted, &wanted_list(3, &angles[3]));
    expect_each_pick(ctx, ui, &angles, &seen.summary);
    apply_last_pick(ctx, ui, &angles[3], target);
}

/// A burst of changes under one key pays one warm-up, and the
/// list's total, count and selectable rows agree. Fails when `probe::claim` lets an unchanged
/// key start again.
fn retarget_probe_warms_up_once_and_lists_only_eligible_picks(ctx: &mut Ctx<'_>) {
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    let Some(design) = harness_support::editor_design() else {
        ctx.expect(false, "live-design", "no live design");
        return;
    };
    let own = design.effective_refractive_index_with(&[]);
    let mut others = BUILT_INS
        .iter()
        .filter(|(_, ri)| (ri - own).abs() > 0.05)
        .map(|(name, _)| *name);
    let (Some(first), Some(other)) = (others.next(), others.next()) else {
        ctx.expect(
            false,
            "two-targets",
            "no two targets differ from the design",
        );
        return;
    };
    let model = ui.global::<RetargetModel>();
    model.invoke_open();
    wait_for_verdict(ctx, &ui);
    expect_one_warm_up_per_key(ctx, &ui, first, other);
    expect_totals_and_eligible_rows(ctx, &ui, &design, first);
    model.invoke_close();
    ctx.check_health("Retarget probe and option list");
}
