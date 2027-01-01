//! Scenario: every way the cutter picks a tier applies the pending change of the Tier form.

use super::super::{
    Scenario,
    design_helpers::{ANGLE_FIELD, advanced_mode, open_tier_form, set_angle_text},
    editor::tier_angle,
    existing_install,
};
use crate::support::{
    Ctx, ElementHandle,
    app::{pump, wait_until},
    driving,
};
use pleochroma_cut::{
    EditorModel, MainWindow, SolidPreviewModel, TuneModel, VerdictModel, VerdictReasonData,
    harness_routes::clear_area,
};
use slint::{
    ComponentHandle, LogicalPosition, Model, ModelRc, VecModel,
    platform::{Key, PointerEventButton, WindowEvent},
};
use std::time::Duration;

/// The scenarios of this file.
pub(super) fn scenarios() -> Vec<Scenario> {
    vec![Scenario {
        name: "every_way_to_pick_a_tier_applies_the_pending_change",
        seed: existing_install,
        run: every_way_applies_the_change,
    }]
}

fn settle(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let editor = ui.global::<EditorModel>();
    let verdict = ui.global::<VerdictModel>();
    ctx.wait_for("the solve ends", Duration::from_secs(30), || {
        !editor.get_solve_running()
    });
    pump(400);
    ctx.wait_for("the solve and the verdict come to rest", Duration::from_secs(30), || {
        !editor.get_solve_running() && !verdict.get_busy() && !verdict.get_stale()
    });
    pump(200);
}

/// Loads tier `row` into the Tier form and types an angle of `degrees`, without a sign as the
/// table shows it, not applied. Answers the typed text.
fn draft(ctx: &mut Ctx<'_>, ui: &MainWindow, row: i32, degrees: &str) -> Option<String> {
    settle(ctx, ui);
    ui.global::<EditorModel>().set_selected_tier_index(row);
    pump(400);
    let typed = degrees.to_owned();
    let entered = set_angle_text(ctx.app, &typed);
    pump(150);
    ctx.expect(entered, "angle-typed", "the Angle field was not found")
        .then_some(typed)
}

/// Tier `from` has the typed angle, the form shows tier `to` and no notice asks about it.
fn expect_applied(
    ctx: &mut Ctx<'_>,
    ui: &MainWindow,
    way: &str,
    from: usize,
    to: i32,
    typed: &str,
) {
    settle(ctx, ui);
    let editor = ui.global::<EditorModel>();
    let shown = usize::try_from(to)
        .ok()
        .and_then(|row| editor.get_tiers().row_data(row))
        .map(|row| row.angle_full.to_string());
    let notice = !ctx.app.main_view().by_label("Keep Draft").is_empty();
    let form = driving::field_text(ctx.app, ANGLE_FIELD);
    ctx.expect(
        editor.get_selected_tier_index() == to
            && tier_angle(ui, from).starts_with(typed)
            && form == shown
            && !notice,
        "pick-applies-the-change",
        format!(
            "{way}: row {}, angle {:?}, form {form:?} (expected {shown:?}), notice {notice}",
            editor.get_selected_tier_index(),
            tier_angle(ui, from)
        ),
    );
}

fn view_element(ctx: &Ctx<'_>) -> Option<ElementHandle> {
    ctx.app
        .main_view()
        .root
        .query_descendants()
        .match_inherits("SolidViewportView")
        .find_first()
}

fn pointer(ui: &MainWindow, position: LogicalPosition, press: bool) {
    let window = ui.window();
    window.dispatch_event(WindowEvent::PointerMoved { position });
    if press {
        let button = PointerEventButton::Left;
        window.dispatch_event(WindowEvent::PointerPressed { position, button });
        window.dispatch_event(WindowEvent::PointerReleased { position, button });
    }
    pump(600);
}

fn down_in_the_picture(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    // A press on free picture, past the cards and bars that lie on it, gives it the keyboard.
    match clear_area::drag_start(ui, (1.0, 1.0)) {
        Ok((x, y)) => pointer(ui, LogicalPosition::new(x, y), true),
        Err(why) => {
            ctx.expect(false, "pick-picture", why);
            return;
        }
    }
    let Some(typed) = draft(ctx, ui, 0, "41.5") else {
        return;
    };
    driving::stroke(ui.window(), Key::DownArrow);
    expect_applied(ctx, ui, "Down in the picture", 0, 1, &typed);
}

/// Presses "Select" of the banner that `raise` shows about tier 1.
fn banner(ctx: &mut Ctx<'_>, ui: &MainWindow, way: &str, degrees: &str, raise: fn(&MainWindow)) {
    let Some(typed) = draft(ctx, ui, 0, degrees) else {
        return;
    };
    raise(ui);
    pump(300);
    let select = ctx
        .app
        .main_view()
        .root
        .query_descendants()
        .match_id("DesignBanner::select")
        .find_first();
    let Some(select) = select else {
        ctx.expect(false, "pick-banner", format!("{way}: no Select button"));
        return;
    };
    select.invoke_accessible_default_action();
    pump(400);
    expect_applied(ctx, ui, way, 0, 1, &typed);
}

fn raise_problem(ui: &MainWindow) {
    let verdict = ui.global::<VerdictModel>();
    let reason = VerdictReasonData {
        level: 2,
        tier: 1,
        text: "This stone leaks light.".into(),
        ..VerdictReasonData::default()
    };
    verdict.set_vanish_notice_shown(false);
    verdict.set_problem_banner_hidden(false);
    verdict.set_stale(false);
    verdict.set_reasons(ModelRc::new(VecModel::from(vec![reason])));
    verdict.set_level(2);
}

fn raise_notice(ui: &MainWindow) {
    let verdict = ui.global::<VerdictModel>();
    verdict.invoke_problem_banner_dismiss();
    verdict.set_vanish_notice_text("This cut away a tier.".into());
    verdict.set_vanish_notice_tier(1);
    verdict.set_vanish_notice_tier_label("Tier 2".into());
    verdict.set_vanish_notice_shown(true);
}

fn a_row_of_the_tune_tab(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let Some(typed) = draft(ctx, ui, 0, "43.5") else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    let tune = ui.global::<TuneModel>();
    editor.set_inspector_tab(2);
    tune.set_active(true);
    tune.invoke_mode_changed();
    pump(600);
    // The girdle is listed but cannot be picked, so another tier than the drafted one that can.
    let rows = tune.get_tiers();
    let found = (0..rows.row_count())
        .filter_map(|i| rows.row_data(i))
        .find(|row| row.selectable && row.tier != 0);
    let Some(row) = found else {
        ctx.expect(false, "pick-tune-row", "no other tier can be picked in Tune");
        return;
    };
    let to = row.tier;
    tune.invoke_select_tier(row.id);
    pump(600);
    tune.set_active(false);
    tune.invoke_mode_changed();
    editor.set_inspector_tab(0);
    pump(600);
    expect_applied(ctx, ui, "a row of the Tune tab", 0, to, &typed);
}

/// The first point of the middle of the Diagram whose readout names a facet.
fn facet_point(ctx: &Ctx<'_>, ui: &MainWindow) -> Option<LogicalPosition> {
    let view = view_element(ctx)?;
    let (at, size) = (view.absolute_position(), view.size());
    let solid = ui.global::<SolidPreviewModel>();
    for row in 2_u8..18 {
        for column in 2_u8..18 {
            let position = LogicalPosition::new(
                size.width.mul_add(f32::from(column) / 20.0, at.x),
                size.height.mul_add(f32::from(row) / 20.0, at.y),
            );
            ui.window()
                .dispatch_event(WindowEvent::PointerMoved { position });
            pump(20);
            let text = solid.get_diagram_hover_text();
            if !text.is_empty() && !text.starts_with("Index ") {
                return Some(position);
            }
        }
    }
    None
}

fn a_click_on_a_facet(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    settle(ctx, ui);
    let solid = ui.global::<SolidPreviewModel>();
    solid.set_view_mode(3);
    let drawn = wait_until(Duration::from_secs(30), || solid.get_has_diagram());
    pump(600);
    let Some(position) = drawn.then(|| facet_point(ctx, ui)).flatten() else {
        ctx.expect(false, "pick-facet", "no facet of the Diagram was found");
        return;
    };
    pointer(ui, position, true);
    let editor = ui.global::<EditorModel>();
    let clicked = editor.get_selected_tier_index();
    let other = i32::from(clicked == 0);
    if !ctx.expect(clicked >= 0, "pick-facet", "the click selected no tier") {
        return;
    }
    let Some(typed) = draft(ctx, ui, other, "40.5") else {
        return;
    };
    pointer(ui, position, true);
    let from = usize::try_from(other).unwrap_or(0);
    expect_applied(ctx, ui, "a facet click", from, clicked, &typed);
}

fn every_way_applies_the_change(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_tier_form(ctx) else {
        return;
    };
    advanced_mode(&ui);
    down_in_the_picture(ctx, &ui);
    banner(ctx, &ui, "the problem banner", "42.5", raise_problem);
    banner(ctx, &ui, "the notice", "44.5", raise_notice);
    a_row_of_the_tune_tab(ctx, &ui);
    a_click_on_a_facet(ctx, &ui);
    ctx.check_health("every way to pick a tier");
}
