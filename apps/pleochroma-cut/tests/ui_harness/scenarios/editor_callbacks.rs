//! The editor's own callbacks in the wired window.

use super::{
    Scenario,
    editor::{Card, duplicate_first_tier, expect_template_replacement, solved_template},
    existing_install,
};
use crate::support::{Ctx, app::pump};
use pleochroma_cut::{
    EditorModel, MainWindow, SettingsModel, SolverState, ViewportModel, harness_support,
};
use slint::{ComponentHandle, Model};
use std::time::Duration;

/// The journeys of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "flipping_a_stone_control_back_keeps_a_solved_design_solved",
            seed: existing_install,
            run: flipping_a_stone_control_back_keeps_a_solved_design_solved,
        },
        Scenario {
            name: "retyping_a_relation_with_spaces_makes_no_undo_step",
            seed: existing_install,
            run: retyping_a_relation_with_spaces_makes_no_undo_step,
        },
        Scenario {
            name: "the_width_typed_in_the_stone_tab_reaches_the_design",
            seed: existing_install,
            run: the_width_typed_in_the_stone_tab_reaches_the_design,
        },
        Scenario {
            name: "removing_a_tier_blanks_the_form_and_opens_no_design",
            seed: existing_install,
            run: removing_a_tier_blanks_the_form_and_opens_no_design,
        },
    ]
}

/// A relation typed again with other spacing is the same relation: no edit, so the design
/// keeps its solve.
fn retyping_a_relation_with_spaces_makes_no_undo_step(ctx: &mut Ctx<'_>) {
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    let tiers = editor.get_tiers();
    let mut rows = (0..tiers.row_count()).filter_map(|row| {
        let item = tiers.row_data(row)?;
        let angle = item.angle_full.parse::<f64>().ok()?.abs();
        let free = item.relation_text.is_empty() && !item.name.is_empty();
        (free && (1.0..=89.0).contains(&angle)).then_some((row, item))
    });
    let (first, second) = (rows.next(), rows.next());
    let (Some((_, first)), Some((row, second))) = (first, second) else {
        ctx.expect(false, "relation-rows", "the template has no two free tiers");
        return;
    };
    let Ok(row) = i32::try_from(row) else {
        return;
    };
    let save = |angle: String| {
        editor.invoke_save_tier(
            row,
            angle.into(),
            second.constraint_kind,
            second.constraint_text.clone(),
            second.name.clone(),
            second.indices_full.clone(),
        );
        pump(600);
    };

    save(format!("=[{}]+0.5", first.name));
    if !ctx.wait_for(
        "the solve after the relation ends",
        Duration::from_secs(30),
        || !editor.get_solve_running(),
    ) {
        return;
    }
    ctx.expect(
        editor.get_tier_form_error().is_empty(),
        "relation-saved",
        format!("the form says {}", editor.get_tier_form_error()),
    );
    let readings = || {
        (
            editor.get_tier_form_revision().to_string(),
            editor.get_solve_state(),
        )
    };
    let before = readings();

    save(format!("=[{}] + 0.5", first.name));
    let after = readings();
    ctx.expect(
        after == before,
        "relation-no-change",
        format!("the screen changed from {before:?} to {after:?}"),
    );
    ctx.expect(
        editor.get_tier_form_error().is_empty(),
        "relation-no-error",
        format!("the form says {}", editor.get_tier_form_error()),
    );
}

/// Removing a tier blanks the Tier form and is not taken for another design; a replaced design
/// is.
fn removing_a_tier_blanks_the_form_and_opens_no_design(ctx: &mut Ctx<'_>) {
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    let counters = || {
        (
            editor.get_form_reset_pulse(),
            editor.get_design_opened_pulse(),
        )
    };
    if let Err(why) = duplicate_first_tier(ctx.app) {
        ctx.expect(false, "duplicate-tier", why);
        return;
    }
    editor.set_selected_tier_index(1);
    pump(200);
    let before = counters();
    editor.invoke_remove_tier(1);
    pump(200);
    let after = counters();
    ctx.expect(
        after == (before.0.wrapping_add(1), before.1),
        "tier-removed",
        format!("the counters went from {before:?} to {after:?}"),
    );

    // Two fresh copies, which no other tier meets by name.
    for _ in 0..2 {
        if let Err(why) = duplicate_first_tier(ctx.app) {
            ctx.expect(false, "duplicate-tier", why);
            return;
        }
    }
    editor.invoke_toggle_multi_select(1);
    editor.invoke_toggle_multi_select(2);
    pump(200);
    let before = counters();
    editor.invoke_remove_multi_selected();
    pump(200);
    let after = counters();
    ctx.expect(
        after == (before.0.wrapping_add(1), before.1),
        "tiers-removed",
        format!("the counters went from {before:?} to {after:?}"),
    );

    let opened = editor.get_design_opened_pulse();
    if !expect_template_replacement(ctx, Card::Last, "design-replaced") {
        return;
    }
    pump(200);
    let now = editor.get_design_opened_pulse();
    ctx.expect(
        now > opened,
        "design-opened",
        format!("the counter went from {opened} to {now}"),
    );
}

/// A width committed from the Stone tab's field reaches the design with every digit.
fn the_width_typed_in_the_stone_tab_reaches_the_design(ctx: &mut Ctx<'_>) {
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    let answer = ui
        .global::<EditorModel>()
        .invoke_commit_stone_width("6.7".into());
    ctx.expect(
        answer.is_empty(),
        "width-accepted",
        format!("the field answers {answer}"),
    );
    let width = harness_support::editor_stone_state().and_then(|(width, _)| width);
    ctx.expect(
        width.map(f64::to_bits) == Some(6.7_f64.to_bits()),
        "width-stored",
        format!("the design holds {width:?}"),
    );
}

/// What a solve put on screen and what an edit would move: the status text, the facet count,
/// the number of cutting rows, whether Undo is offered and the Tier form's revision.
fn solve_readings(ui: &MainWindow) -> (String, i32, usize, bool, String) {
    let editor = ui.global::<EditorModel>();
    (
        editor.get_status_text().to_string(),
        editor.get_facet_count(),
        editor.get_cutting_rows().row_count(),
        editor.get_can_undo(),
        editor.get_tier_form_revision().to_string(),
    )
}

/// A Stone-tab control flipped and flipped back before its commit edits nothing.
fn flipping_a_stone_control_back_keeps_a_solved_design_solved(ctx: &mut Ctx<'_>) {
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    let viewport = ui.global::<ViewportModel>();
    if !ctx.wait_for(
        "the design reads solved on the picture",
        Duration::from_secs(30),
        || editor.get_solve_state() == SolverState::Solved && viewport.get_shows_editor_design(),
    ) {
        return;
    }
    let _hold = harness_support::hold_auto_solve_off();
    let before = solve_readings(&ui);

    let settings = ui.global::<SettingsModel>();
    let frosted = settings.get_girdle_frosted();
    for value in [!frosted, frosted] {
        settings.set_girdle_frosted(value);
        settings.invoke_stone_effects_edited();
    }
    pump(600);

    let after = solve_readings(&ui);
    ctx.expect(
        after == before,
        "stone-no-change",
        format!("the screen changed from {before:?} to {after:?}"),
    );
    ctx.expect(
        !editor.get_live_effect_edit_pending(),
        "stone-settled",
        "the Stone tab's request still waits",
    );
    ctx.expect(
        editor.get_solve_state() == SolverState::Solved,
        "stone-solved",
        format!("the solve state reads {:?}", editor.get_solve_state()),
    );
}
