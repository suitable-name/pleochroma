//! The closing press and wheel isolation of a real job menu.

use super::{add_jobs, job_actions, label_towards, popups};
use super::super::super::{
    drag_gestures::{press_at, release_at},
    editor::{Card, show_edit_tab, template_design},
};
use crate::support::{
    Ctx, WindowView,
    app::{pump, wait_until},
    driving::stroke,
};
use pleochroma_cut::{
    JobCopyModel, JobEditModel, MainWindow, RenderJobRow, RenderJobsModel,
    harness_routes::control::Control,
    harness_support::{self, focus_path},
};
use slint::{
    ComponentHandle, LogicalPosition, Model,
    platform::{Key, WindowEvent},
    private_unstable_api::re_exports::{AccessibleStringProperty, ItemRc, WindowInner},
};
use std::time::Duration;
use uiprobe::{AccessibleRole, view::Rect};

fn job_button_point(view: &WindowView, id: i32) -> Option<(LogicalPosition, Rect)> {
    let label = format!("Card of Job {id}");
    let matches = job_actions().inside_labelled(&label).find_all(view);
    let [button] = matches.as_slice() else { return None };
    if button.accessible_enabled() != Some(true) {
        return None;
    }
    let spot = view.spot(button);
    let (x, y) = spot.click_point()?;
    let viewport = spot.clips().last()?.rect;
    viewport.contains(&Rect::new(x, y, 0.0, 0.0), -1.0)
        .then_some((LogicalPosition::new(x, y), viewport))
}

fn outside_job_button(ctx: &Ctx<'_>, ui: &MainWindow, owner: i32) -> Result<(i32, LogicalPosition), String> {
    let window = ui.window();
    let menu = harness_support::open_popup(window).ok_or("Job Actions has no mounted popup")?;
    let (left, top, width, height) = menu.on_window();
    let bounds = Rect::new(left, top, width, height);
    let view = ctx.app.main_view();
    let jobs = ui.global::<RenderJobsModel>();
    if !view.has("Job Actions") || jobs.get_menu_job().id != owner || bounds.is_empty() {
        return Err(format!("expected Job Actions for job {owner}, found job {} at {bounds:?}", jobs.get_menu_job().id));
    }
    let points: Vec<_> = jobs.get_rows().iter().filter(|row| row.id != owner)
        .filter_map(|row| job_button_point(&view, row.id).map(|(at, _)| (row.id, at))).collect();
    points.iter().copied().find(|&(_, at)| !bounds.contains(&Rect::new(at.x, at.y, 0.0, 0.0), 2.0))
        .ok_or_else(|| format!("no visible enabled job action lies outside menu {bounds:?}; candidates {points:?}"))
}

fn click_job_point(ui: &MainWindow, at: LogicalPosition) {
    press_at(ui, at.x, at.y);
    release_at(ui, at.x, at.y);
}

fn job_dialogs(ctx: &Ctx<'_>) -> Vec<String> {
    ctx.app.main_view().root.query_descendants().match_inherits("ModalScope").find_all()
        .into_iter().filter_map(|dialog| dialog.type_name().map(String::from)).collect()
}

fn jobs_unchanged(ctx: &Ctx<'_>, ui: &MainWindow, rows: &[RenderJobRow], dialogs: &[String]) -> bool {
    let jobs = ui.global::<RenderJobsModel>();
    jobs.get_panel_open() && jobs.get_rows().iter().eq(rows.iter().cloned())
        && !ui.global::<JobCopyModel>().get_open() && !ui.global::<JobEditModel>().get_open()
        && job_dialogs(ctx) == dialogs
}

/// The closing press and the wheel reach nothing behind an open job menu.
pub(in super::super) fn a_press_outside_closes_the_menu_and_nothing_else(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) || !add_jobs(ctx, 12) {
        return;
    }
    // Leave several cards visible while the twelve-job queue still overflows.
    ctx.app.set_size(1360, 1120);
    let ui = ctx.app.ui().clone_strong();
    let jobs = ui.global::<RenderJobsModel>();
    jobs.set_panel_open(true);
    pump(300);
    let rows: Vec<_> = jobs.get_rows().iter().collect();
    let [first, second, ..] = rows.as_slice() else {
        ctx.expect(false, "job-rows", "the queue needs at least two jobs");
        return;
    };
    let view = ctx.app.main_view();
    let (Some((first_at, viewport)), Some((second_at, _))) =
        (job_button_point(&view, first.id), job_button_point(&view, second.id))
    else {
        ctx.expect(false, "job-rows", "the first two real job buttons are not visible and enabled");
        return;
    };
    let pitch = second_at.y - first_at.y;
    if !ctx.expect(rows.len() == 12 && pitch > 0.0 && pitch * 12.0 > viewport.h,
        "job-list-overflow", format!("{} jobs in {viewport:?}, row spacing {pitch}px", rows.len())) {
        return;
    }
    check_outside_job_press(ctx, &ui, second.id, second_at, &rows);
    ctx.check_health("press beside a job menu");
}

fn check_outside_job_press(ctx: &mut Ctx<'_>, ui: &MainWindow, owner: i32, opener: LogicalPosition, rows: &[RenderJobRow]) {
    let dialogs = job_dialogs(ctx);
    let jobs = ui.global::<RenderJobsModel>();
    let no_popup = |ctx: &Ctx<'_>| harness_support::open_popup(ui.window()).is_none()
        && !ctx.app.main_view().has("Job Actions");
    click_job_point(ui, opener);
    let outside = crate::support::reach("the second job opens its own menu", Duration::from_secs(5), || {
        ctx.app.main_view().has("Job Actions") && jobs.get_menu_job().id == owner
    }).and_then(|()| outside_job_button(ctx, ui, owner));
    let (other, at) = match outside {
        Ok(target) => target,
        Err(why) => {
            ctx.expect(false, "job-menu-target", why);
            return;
        }
    };
    click_job_point(ui, at);
    let swallowed = wait_until(Duration::from_secs(5), || no_popup(ctx));
    if !ctx.expect(swallowed && jobs.get_menu_job().id == owner && jobs_unchanged(ctx, ui, rows, &dialogs),
        "closing-press-swallowed", format!("press beside job {owner} menu at job {other}, menu owner {}, dialogs {:?}",
            jobs.get_menu_job().id, job_dialogs(ctx))) {
        return;
    }
    // The identical click on the revealed target must now open exactly its own menu.
    click_job_point(ui, at);
    let reached = wait_until(Duration::from_secs(5), || job_menu_holds_keyboard(ctx, ui) && jobs.get_menu_job().id == other);
    if !ctx.expect(reached && jobs_unchanged(ctx, ui, rows, &dialogs),
        "job-button-unblocked", format!("job {other} at {at:?} did not take the same click without the popup")) {
        return;
    }
    stroke(ui.window(), Key::Escape);
    let closed = wait_until(Duration::from_secs(5), || no_popup(ctx));
    if !ctx.expect(closed && jobs_unchanged(ctx, ui, rows, &dialogs),
        "job-button-probe-closed", "Escape must close the other job's menu without changing the queue or opening a dialog") {
        return;
    }
    ui.window().dispatch_event(WindowEvent::PointerExited);
    pump(0);
    check_job_menu_wheel(ctx, ui, owner, rows, &dialogs);
}

fn check_job_menu_wheel(ctx: &mut Ctx<'_>, ui: &MainWindow, owner: i32, rows: &[RenderJobRow], dialogs: &[String]) {
    let jobs = ui.global::<RenderJobsModel>();
    if !reopen_job_menu_by_keyboard(ctx, ui, owner) {
        return;
    }
    let watched = format!("Card of Job {owner}");
    let card = Control::named(&watched).role(AccessibleRole::Groupbox)
        .inside_component("RenderJobsPanel");
    let Some(before) = job_card_position(ctx, card) else {
        ctx.expect(false, "job-list-watched-row", "the menu's job card is not mounted");
        return;
    };
    let (other, position) = match outside_job_button(ctx, ui, owner) {
        Ok(target) => target,
        Err(why) => {
            ctx.expect(false, "job-list-wheel-target", why);
            return;
        }
    };
    let wheel = || {
        ui.window().dispatch_event(WindowEvent::PointerMoved { position });
        let result = ui.window().dispatch_event_with_result(WindowEvent::PointerScrolled {
            position, delta_x: 0.0, delta_y: -80.0,
        });
        pump(600);
        result
    };
    let _ = wheel();
    ctx.expect(job_menu_holds_keyboard(ctx, ui) && jobs.get_menu_job().id == owner
        && job_card_position(ctx, card) == Some(before) && jobs_unchanged(ctx, ui, rows, dialogs),
        "wheel-swallowed", "the wheel moved the list, changed jobs or moved focus away from the open menu");
    if !escape_job_menu(ctx, ui, owner) {
        return;
    }
    if !ctx.expect(job_button_point(&ctx.app.main_view(), other).is_some_and(|(at, _)| at == position),
        "job-list-wheel-target", format!("job {other} is no longer reachable at {position:?} after Escape")) {
        return;
    }
    ui.window().dispatch_event(WindowEvent::PointerExited);
    let sent = wheel();
    let after = job_card_position(ctx, card);
    ctx.expect(
        jobs_unchanged(ctx, ui, rows, dialogs) && after.is_some_and(|position| before.y - position.y >= 2.0),
        "job-list-scrolls-without-the-menu",
        format!("wheel at {position:?}: {sent:?}; job card {before:?} -> {after:?}"),
    );
}

fn job_menu_holds_keyboard(ctx: &Ctx<'_>, ui: &MainWindow) -> bool {
    harness_support::open_popup(ui.window()).is_some()
        && ctx.app.main_view().has("Job Actions")
        && focus_path(ui.window()).iter().any(|name| name == "KitMenu")
}

/// Finds the focused item within the actual repeated card, without using the geometry of the
/// accessible wrapper to identify its separate keyboard scope.
fn focused_job_card(item: &ItemRc, held: &ItemRc) -> Option<i32> {
    if let Some(id) = item.accessible_string_property(AccessibleStringProperty::Label)
        .and_then(|label| label.strip_prefix("Card of Job ")?.parse().ok())
    {
        return label_towards(item, held).is_some().then_some(id);
    }
    let mut child = item.first_child();
    while let Some(next) = child {
        if let Some(id) = focused_job_card(&next, held) {
            return Some(id);
        }
        child = next.next_sibling();
    }
    None
}

fn focused_job_menu_button(ui: &MainWindow) -> Option<i32> {
    let runtime = WindowInner::from_pub(ui.window());
    let held = runtime.focus_item.borrow().upgrade()?;
    let dots = (0..held.element_count().unwrap_or(0)).any(|index| {
        held.element_type_names_and_ids(index).unwrap_or_default().iter()
            .any(|(_, id)| id.ends_with("JobRowMenu::dots-focus"))
    });
    if dots {
        focused_job_card(&ItemRc::new_root(runtime.component()), &held)
    } else {
        None
    }
}

fn tab_to_job_menu_button(ctx: &mut Ctx<'_>, ui: &MainWindow, id: i32) -> bool {
    let mut reached = Vec::new();
    for _ in 0..600 {
        if let Some(job) = focused_job_menu_button(ui) {
            if job == id {
                return true;
            }
            if reached.len() < 8 && !reached.contains(&job) {
                reached.push(job);
            }
        }
        ctx.press("Tab");
        pump(0);
    }
    ctx.expect(false, "job-menu-keyboard", format!(
        "Tab never reached More actions for job {id}, reached job scopes {reached:?}, open popups {}, focus {:?}",
        popups(ctx), focus_path(ui.window()),
    ))
}

fn reopen_job_menu_by_keyboard(ctx: &mut Ctx<'_>, ui: &MainWindow, id: i32) -> bool {
    if !tab_to_job_menu_button(ctx, ui, id) {
        return false;
    }
    stroke(ui.window(), Key::Space);
    let owns_menu = || ui.global::<RenderJobsModel>().get_menu_job().id == id && job_menu_holds_keyboard(ctx, ui);
    let shown = wait_until(Duration::from_secs(5), owns_menu);
    ctx.expect(shown, "job-menu-reopens", format!("Space on job {id}, focus {:?}", focus_path(ui.window())))
}

fn escape_job_menu(ctx: &mut Ctx<'_>, ui: &MainWindow, id: i32) -> bool {
    if !ctx.expect(job_menu_holds_keyboard(ctx, ui), "job-menu-escape",
        format!("the open Job Actions menu lost the keyboard after the wheel, focus {:?}", focus_path(ui.window()))) {
        return false;
    }
    let jobs = ui.global::<RenderJobsModel>();
    let ids = || jobs.get_rows().iter().map(|row| row.id).collect::<Vec<_>>();
    let expected_rows = ids();
    stroke(ui.window(), Key::Escape);
    let closed = wait_until(Duration::from_secs(5), || {
        harness_support::open_popup(ui.window()).is_none() && !ctx.app.main_view().has("Job Actions")
            && jobs.get_panel_open() && jobs.get_menu_job().id == id && ids() == expected_rows
            && focused_job_menu_button(ui) == Some(id)
    });
    ctx.expect(closed, "job-menu-escape", format!(
        "Escape for job {id}, popup {:?}, panel open {}, menu job {}, focus {:?}, rows {:?} (expected {expected_rows:?})",
        harness_support::open_popup(ui.window()), jobs.get_panel_open(), jobs.get_menu_job().id, focus_path(ui.window()), ids(),
    ))
}

/// Reads the live card by its job ID each time, even if the `ListView` reused its delegates.
fn job_card_position(ctx: &Ctx<'_>, card: Control<'_>) -> Option<LogicalPosition> {
    let matches = card.find_all(&ctx.app.main_view());
    match matches.as_slice() {
        [one] => Some(one.absolute_position()),
        _ => None,
    }
}
