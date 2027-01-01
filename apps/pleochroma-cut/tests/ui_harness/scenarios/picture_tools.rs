//! Scenarios: the tools over the picture of the wired window, and what Rust does for them.

mod hint_line;

use super::{
    Scenario, design_helpers::TALL_INSPECTOR, editor::{reach_tier_row, solved_template}, existing_install,
};
use crate::support::{
    Ctx, ElementHandle,
    app::{pump, wait_until},
    driving, settle_solid_view, stays,
};
use pleochroma_cut::{
    EditorModel, MainWindow, SolidPreviewModel, SurfaceModel,
    harness_routes::control::Control, harness_support,
};
use slint::{ComponentHandle, LogicalPosition, Model, platform::{Key, PointerEventButton, WindowEvent}};
use std::time::Duration;
use uiprobe::AccessibleRole;

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    let mut scenarios = vec![Scenario {
        name: "a_toggle_places_the_surface_marks_once",
        seed: existing_install,
        run: one_placement_per_toggle,
    }];
    scenarios.push(Scenario {
        name: "the_picture_says_what_it_shows",
        seed: existing_install,
        run: picture_names,
    });
    scenarios.extend(hint_line::scenarios());
    scenarios
}

/// The wired picture carries the name of each of its six views.
fn picture_names(ctx: &mut Ctx<'_>) {
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    let names = [
        "Picture, Solid",
        "Picture, Path-Traced",
        "Picture, Solid + Path-Traced",
        "Picture, Diagram",
        "Picture, Ray-Traced",
        "Picture, Solid + Ray-Traced",
    ];
    for (mode, name) in (0..).zip(names) {
        ui.global::<SolidPreviewModel>().set_view_mode(mode);
        pump(300);
        let found = ctx
            .app
            .main_view()
            .by_label(name)
            .into_iter()
            .any(|element| element.accessible_role() == Some(AccessibleRole::Groupbox));
        ctx.expect(found, "picture-name", format!("mode {mode}: no {name}"));
    }
    ctx.check_health("the picture's names");
}

/// The first element of component `kind` labelled `label`, open menus included.
fn component(ctx: &Ctx<'_>, kind: &str, label: &'static str) -> Option<ElementHandle> {
    ctx.app
        .main_view()
        .root
        .query_descendants()
        .match_inherits(kind)
        .match_predicate(move |element| element.accessible_label().as_deref() == Some(label))
        .find_first()
}

/// Capture the count only when the editor has a current Solid frame.
fn settled_placements(ctx: &mut Ctx<'_>, ui: &MainWindow) -> Option<(i32, usize)> {
    let settled = settle_solid_view(ui);
    if !ctx.expect(settled.is_ok(), "surface-marks-frame", format!("{settled:?}")) {
        return None;
    }
    let solid = ui.global::<SolidPreviewModel>();
    Some((solid.get_frame_serial(), harness_support::surface_marks_placed()))
}

/// Press the final toggle after reaching it, and check its effect on the same Solid frame.
fn expect_one_placement(
    ctx: &mut Ctx<'_>,
    ui: &MainWindow,
    control: Control<'_>,
    on: bool,
) -> bool {
    let Some((frame, before)) = settled_placements(ctx, ui) else {
        return false;
    };
    let credit = match driving::press(ctx.app, control) {
        Ok(credit) => credit,
        Err(why) => return ctx.expect(false, "surface-marks-control", why),
    };
    let surface = ui.global::<SurfaceModel>();
    let updated = wait_until(Duration::from_secs(5), || {
        surface.get_show_overlay() == on && surface.get_overlay_visible() == on
            && (surface.get_ticks().row_count() > 0) == on
    });
    let follows = ctx.expect(
        updated,
        "surface-marks-follow-the-switch",
        format!(
            "{}: expected {on}; switch {}, visible {}, ticks {}",
            control.label(), surface.get_show_overlay(), surface.get_overlay_visible(),
            surface.get_ticks().row_count(),
        ),
    );
    let outcome = stays("the same frame and placement remain", Duration::from_millis(300), || {
        ui.global::<SolidPreviewModel>().get_frame_serial() == frame
            && harness_support::surface_marks_placed() == before + 1
            && harness_support::solid_view_unsettled().is_none()
    });
    let after = harness_support::surface_marks_placed();
    let actual_frame = ui.global::<SolidPreviewModel>().get_frame_serial();
    let placed_once = ctx.expect(
        outcome.is_ok(),
        "surface-marks-placed-once",
        format!("{}: placements {before} to {after}, frame {frame} to {actual_frame}: {outcome:?}", control.label()),
    );
    credit.judge(follows && placed_once);
    follows && placed_once
}

/// The row of the first crown tier: the marks are drawn on facets that face the camera.
fn crown_row() -> Option<usize> {
    harness_support::editor_design()?.tiers.iter()
        .position(|tier| tier.angle_deg > 1.0 && tier.angle_deg < 89.0)
}

fn wait_menu(
    ctx: &mut Ctx<'_>,
    item: Control<'_>,
    visible: bool,
    matches_row: impl Fn() -> bool,
) -> bool {
    let ready = wait_until(Duration::from_secs(5), || {
        let shown = !item.find_all(&ctx.app.main_view()).is_empty();
        matches_row() && shown == visible
    });
    ctx.expect(ready, "surface-marks-menu", format!("{} should be visible: {visible}", item.label()))
}

fn toolbar_finish(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let open = Control::named("Show Overlays").role(AccessibleRole::Button);
    let menu = Control::named("Surface Finish").inside_labelled("Show Menu");
    let credit = match driving::press(ctx.app, open) {
        Ok(credit) => credit,
        Err(why) => return ctx.expect(false, "surface-marks-show-menu", why),
    };
    let reached = wait_menu(ctx, menu, true, || true);
    credit.judge(reached);
    let placed = reached && expect_one_placement(ctx, ui, menu, true);
    driving::stroke(ui.window(), Key::Escape);
    let closed = wait_menu(ctx, menu, false, || true);
    placed && closed
}

fn tier_finish(ctx: &mut Ctx<'_>, ui: &MainWindow, crown: usize, tier: i32) -> bool {
    let row = match reach_tier_row(ctx.app, crown) {
        Ok(row) => row,
        Err(why) => return ctx.expect(false, "surface-marks-tier-row", why),
    };
    let (origin, size) = (row.absolute_position(), row.size());
    let position = LogicalPosition::new(origin.x + size.width / 2.0, origin.y + size.height / 2.0);
    let button = PointerEventButton::Right;
    ui.window().dispatch_event(WindowEvent::PointerMoved { position });
    ui.window().dispatch_event(WindowEvent::PointerPressed { position, button });
    ui.window().dispatch_event(WindowEvent::PointerReleased { position, button });
    let editor = ui.global::<EditorModel>();
    let finish = Control::named("Surface Finish").inside_labelled("Tier Actions");
    let correct_row = || editor.get_row_menu_item().index == tier;
    if !wait_menu(ctx, finish, true, correct_row) {
        return false;
    }
    let credit = match driving::press(ctx.app, finish) {
        Ok(credit) => credit,
        Err(why) => return ctx.expect(false, "surface-marks-tier-menu", why),
    };
    let toggle = Control::named("Show Surface Finish").inside_labelled("Surface Finish");
    let reached = wait_menu(ctx, toggle, true, correct_row);
    credit.judge(reached);
    reached && expect_one_placement(ctx, ui, toggle, true)
}

/// The toolbar's toggle, the inspector's box and the entry of the tier menu each place the
/// marks once.
fn one_placement_per_toggle(ctx: &mut Ctx<'_>) {
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    ctx.app.set_size(1920, 2400);
    let solid = ui.global::<SolidPreviewModel>();
    if solid.get_view_mode() != 0 {
        solid.set_view_mode(0);
        solid.invoke_view_mode_changed(0);
    }
    let Some(crown) = crown_row() else {
        ctx.expect(false, "surface-marks-design", "the template has no crown tier");
        return;
    };
    let tier = i32::try_from(crown).expect("a tier index fits in the editor model");
    let surface = ui.global::<SurfaceModel>();
    // Menu position 3 is Commercial. A finish-only edit keeps the prior Solid raster.
    surface.invoke_grade_chosen(tier, 3);
    let stored = harness_support::editor_design().is_some_and(|design| {
        design.tier_surface(crown)
            .is_some_and(|surface| surface.finish.grade == pleochroma_cut_core::SurfaceGrade::Commercial)
    });
    if !ctx.expect(stored, "surface-marks-grade", "the crown tier did not take Commercial") {
        return;
    }
    // Establish a fresh frame of this exact generation before counting overlay-only work.
    ui.global::<EditorModel>().invoke_solve();
    if settled_placements(ctx, &ui).is_none() {
        return;
    }
    if !ctx.expect(!surface.get_show_overlay(), "surface-marks-initial", "the marks already show")
        || !toolbar_finish(ctx, &ui)
    {
        return;
    }

    let editor = ui.global::<EditorModel>();
    let height = editor.get_inspector_height();
    editor.invoke_pick_tier(tier);
    editor.set_inspector_tab(0);
    editor.set_inspector_height(TALL_INSPECTOR);
    let finish = Control::named("Show Surface Finish")
        .role(AccessibleRole::Checkbox)
        .inside_component("EditorInspector");
    let reached = driving::scroll_to(ctx.app, "EditorView", finish);
    if !ctx.expect(reached.is_ok(), "surface-marks-inspector", format!("{reached:?}"))
        || !expect_one_placement(ctx, &ui, finish, false)
    {
        return;
    }

    // The tier table gets its room back before reaching the same tier's popup.
    editor.set_inspector_height(height);
    if tier_finish(ctx, &ui, crown, tier) {
        ctx.check_health("surface finish marks");
    }
}
