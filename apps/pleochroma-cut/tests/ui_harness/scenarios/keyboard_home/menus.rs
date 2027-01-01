//! Scenarios of the popup menus in the wired app: the keys, the closing press, a window that
//! is closed with a menu open and a choice made by a screen reader.

mod outside;

pub(super) use outside::a_press_outside_closes_the_menu_and_nothing_else;

use super::super::{
    editor::{Card, show_edit_tab, template_design},
    explore_levels::{open_staged, open_staged_gallery},
};
use crate::support::{
    Ctx, ElementHandle, WindowView,
    app::{pump, wait_until},
    driving::{press, scroll_to},
};
use pleochroma_cut::{
    BuildDesignModel, EditorModel, LibraryModel, MainWindow, ManipulateModel, PathsModel,
    RemoteWorkerModel, RenderJobsModel, SolidPreviewModel,
    ViewportModel,
    harness_routes::control::Control,
    harness_support::{self, focus_is_in, focus_path},
};
use slint::{
    ComponentHandle, Model,
    platform::WindowEvent,
    private_unstable_api::re_exports::{AccessibleStringProperty, ItemRc, WindowInner},
};
use std::time::Duration;
use uiprobe::AccessibleRole;

/// The label of the innermost labelled item on the way from `held` up to `item`; `None` when
/// `held` is not inside `item`.
fn label_towards(item: &ItemRc, held: &ItemRc) -> Option<String> {
    let own = || {
        item.accessible_string_property(AccessibleStringProperty::Label)
            .map_or_default(|label| label.to_string())
    };
    if item == held {
        return Some(own());
    }
    let mut child = item.first_child();
    while let Some(next) = child {
        if let Some(found) = label_towards(&next, held) {
            return Some(if found.is_empty() { own() } else { found });
        }
        child = next.next_sibling();
    }
    None
}

/// The name of what holds the keyboard, also inside a popup.
fn focused_label(window: &slint::Window) -> Option<String> {
    let runtime = WindowInner::from_pub(window);
    let held = runtime.focus_item.borrow().upgrade()?;
    let mut roots = vec![ItemRc::new_root(runtime.component())];
    roots.extend(
        runtime
            .active_popups()
            .iter()
            .map(|popup| ItemRc::new_root(popup.component.clone())),
    );
    roots.iter().find_map(|root| label_towards(root, &held))
}

/// The name of the menu entry that holds the keyboard.
fn held_entry(ctx: &Ctx<'_>) -> Option<String> {
    let window = ctx.app.ui().window();
    focus_path(window)
        .iter()
        .any(|name| name == "KitMenuItem")
        .then(|| focused_label(window))
        .flatten()
}

/// Whether the scoped opener or one of its descendants holds the keyboard.
fn opener_holds(ctx: &Ctx<'_>, opener: Control<'_>) -> bool {
    opener.find_all(&ctx.app.main_view()).iter().any(|button| {
        focus_is_in(ctx.app.ui().window(), button)
    })
}

/// Opens the menu of the button `opener` with Space, moves through it with every key and
/// closes it with Escape. `greyed` is an entry the walk must pass over.
fn walk_menu(ctx: &mut Ctx<'_>, button: Control<'_>, greyed: Option<&str>) {
    let opener = button.label();
    let reached = opener_holds(ctx, button) || (0..600).any(|_| {
        ctx.press("Tab");
        pump(0);
        opener_holds(ctx, button)
    });
    if !ctx.expect(reached, "menu-button", format!("Tab never reaches {opener}")) {
        return;
    }
    ctx.press("Space");
    pump(300);
    let Some(first) = held_entry(ctx) else {
        ctx.expect(false, "menu-takes-keyboard", format!("{opener}: no entry has the keyboard"));
        return;
    };
    let mut entries = vec![first.clone()];
    let mut wrapped = false;
    for _ in 0..12 {
        ctx.press("Down");
        pump(0);
        match held_entry(ctx) {
            Some(entry) if entry == first => {
                wrapped = true;
                break;
            }
            Some(entry) => entries.push(entry),
            None => break,
        }
    }
    ctx.expect(wrapped, "menu-wraps", format!("{opener}: {entries:?}"));
    ctx.expect(
        greyed.is_none_or(|greyed| !entries.iter().any(|entry| entry == greyed)),
        "menu-skips-greyed",
        format!("{opener}: {entries:?}"),
    );
    let last = entries.last().cloned().unwrap_or_default();
    let second = entries.get(1).unwrap_or(&first).clone();
    for (key, wanted) in [
        ("Down", &second),
        ("Up", &first),
        ("End", &last),
        ("Home", &first),
        ("End", &last),
        ("Down", &first),
    ] {
        ctx.press(key);
        pump(0);
        let held = held_entry(ctx);
        ctx.expect(
            held.as_ref() == Some(wanted),
            "menu-keys",
            format!("{opener}, {key}: {held:?}, expected {wanted}"),
        );
    }
    ctx.press("Escape");
    pump(300);
    let held = focused_label(ctx.app.ui().window());
    ctx.expect(
        opener_holds(ctx, button) && held_entry(ctx).is_none(),
        "menu-returns-keyboard",
        format!("{opener}: after Escape {held:?} has the keyboard"),
    );
}

/// Queues one still job of a new template design; `false` after a finding.
fn queue_job(ctx: &mut Ctx<'_>) -> bool {
    show_edit_tab(ctx.app);
    template_design(ctx, Card::First) && add_jobs(ctx, 1)
}

/// Queues real still jobs of the design in the editor, all in the folder picked for the first.
fn add_jobs(ctx: &mut Ctx<'_>, count: usize) -> bool {
    let ui = ctx.app.ui().clone_strong();
    let jobs = ui.global::<RenderJobsModel>();
    let folder = ctx.scratch_file("menu_exports");
    let made = std::fs::create_dir_all(&folder);
    if !ctx.expect(made.is_ok(), "job-output-folder", format!("could not create the folder: {made:?}")) {
        return false;
    }
    let before = jobs.get_rows().row_count();
    harness_support::queue_picker_path(folder);
    for number in 1..=count {
        jobs.invoke_add_still_jobs(1280, 720, 32, 0, 0, 2);
        if !ctx.wait_for(&format!("real still job {number} is listed"), Duration::from_secs(30), || {
            jobs.get_rows().row_count() == before + number
        }) {
            return false;
        }
    }
    ctx.expect(harness_support::pending_picker_answers() == 0, "job-output-picked", "the export folder was not picked")
}

/// The job row, Compute, path card and design header menus, worked from the keyboard.
pub(super) fn a_menu_works_from_the_keyboard(ctx: &mut Ctx<'_>) {
    // The path card first: its staged result needs a design of its own, which the other
    // menus then use.
    let Some(ui) = open_staged_gallery(ctx, 2) else {
        return;
    };
    check_staged_card_menu(ctx, &ui);
    let paths = ui.global::<PathsModel>();
    let close = Control::named("Close").inside_component("PathsGallery");
    if !press_and_check_gallery_close(ctx, close, &paths) {
        return;
    }
    if !add_jobs(ctx, 1) {
        return;
    }
    let jobs = ui.global::<RenderJobsModel>();
    jobs.set_panel_open(true);
    pump(300);
    walk_menu(ctx, job_actions(), None);
    ui.global::<RemoteWorkerModel>()
        .set_availability_reason("No coordinator.".into());
    jobs.set_compute_remote_enabled(false);
    pump(150);
    walk_menu(ctx, Control::named("Compute").inside_component("RenderJobsPanel"), Some("Remote Only"));
    jobs.set_panel_open(false);
    pump(300);

    // The header's menu, over a library design with "Build This Design" greyed.
    let library = ui.global::<LibraryModel>();
    if library.get_diagram_list().row_count() == 0 {
        harness_support::queue_picker_path(ctx.scratch_file("menu_design.psdd"));
        ui.global::<EditorModel>().invoke_save_native_as();
    }
    let listed = ctx.wait_for("the library lists a design", Duration::from_secs(30), || {
        library.get_diagram_list().row_count() > 0
    });
    if let Some(first) = library.get_diagram_list().row_data(0).filter(|_| listed) {
        library.invoke_select_diagram(first.id);
        let shown = ctx.wait_for("the detail shows its title", Duration::from_secs(30), || {
            library.get_current_detail().title == first.title
        });
        pump(300);
        if shown {
            ui.global::<BuildDesignModel>().set_busy(true);
            pump(0);
            walk_menu(ctx, Control::named("More Actions").inside_component("DetailActions"), Some("Build This Design"));
            ui.global::<BuildDesignModel>().set_busy(false);
        }
    }
    ctx.check_health("popup menus from the keyboard");
}

/// Brings the staged Paths card itself on screen before giving its opener the keyboard.
fn check_staged_card_menu(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let paths = ui.global::<PathsModel>();
    if !ctx.expect(paths.get_gallery_open() && paths.get_cards().row_count() == 2,
        "paths-menu-gallery", "the staged two-card gallery is not open") {
        return;
    }
    let Some(card) = paths.get_cards().row_data(0) else {
        ctx.expect(false, "paths-menu-card", "the staged result has no first card");
        return;
    };
    let label = format!("More actions for {}", card.title);
    let opener = Control::named(&label).role(AccessibleRole::Button).inside_component("PathCard");
    let scrolled = scroll_to(ctx.app, "PathsGallery", opener);
    if ctx.expect(scrolled.is_ok(), "paths-menu-card", format!("{label}: {scrolled:?}")) {
        walk_menu(ctx, opener, None);
    }
}

fn press_and_check_gallery_close(ctx: &mut Ctx<'_>, close: Control<'_>, paths: &PathsModel<'_>) -> bool {
    match press(ctx.app, close) {
        Ok(credit) => {
            let closed = !paths.get_gallery_open();
            credit.judge(closed);
            ctx.expect(closed, "paths-menu-gallery-close", "Close left the gallery open")
        }
        Err(why) => ctx.expect(false, "paths-menu-gallery-close", why),
    }
}

const fn job_actions() -> Control<'static> {
    Control::named("More actions").role(AccessibleRole::Button).inside_component("RenderJobsPanel")
}

const fn toolbar_button(label: &str) -> Control<'_> {
    Control::named(label).role(AccessibleRole::Button).inside_component("SolidViewportToolbar")
}

/// A width and height at which the picture folds its toggles and camera buttons into menus.
const NARROW: (u32, u32) = (860, 3200);
/// A width at which the picture shows every toggle and camera button.
const WIDE: (u32, u32) = (2400, 1600);

/// How many popups the main window has open.
fn popups(ctx: &Ctx<'_>) -> usize {
    WindowInner::from_pub(ctx.app.ui().window())
        .active_popups()
        .len()
}

/// The editor's design on a narrow picture; `false` after a finding.
fn narrow_design(ctx: &mut Ctx<'_>) -> bool {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return false;
    }
    let ui = ctx.app.ui().clone_strong();
    let viewport = ui.global::<ViewportModel>();
    let solid = ui.global::<SolidPreviewModel>();
    solid.set_view_mode(0);
    ctx.app.set_size(NARROW.0, NARROW.1);
    ctx.wait_for("the narrow Solid View draws the editor's design", Duration::from_secs(30), || {
        viewport.get_view_owner() == 1 && solid.get_solid_selected() && solid.get_has_solid()
    })
}

/// The Show, View and Export menus over the picture, worked from the keyboard: Escape closes
/// the menu and leaves the tier selection alone.
pub(super) fn the_toolbars_menus_work_from_the_keyboard(ctx: &mut Ctx<'_>) {
    if !narrow_design(ctx) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    editor.set_selected_tier_index(1);
    pump(100);
    for opener in ["Show Overlays", "View", "Export"] {
        walk_menu(ctx, toolbar_button(opener), None);
        let selected = editor.get_selected_tier_index();
        ctx.expect(
            selected == 1,
            "menu-keeps-selection",
            format!("{opener}: tier {selected} is selected after Escape"),
        );
    }
    ctx.check_health("toolbar menus from the keyboard");
}

/// A menu whose button is not drawn any more closes and stays closed.
pub(super) fn a_menu_goes_with_its_button(ctx: &mut Ctx<'_>) {
    if !narrow_design(ctx) {
        return;
    }
    for (opener, menu) in [("Show Overlays", "Show Menu"), ("View", "View Menu")] {
        if !open_toolbar_menu(ctx, opener, menu) {
            return;
        }
        for ((width, height), present) in [(WIDE, false), (NARROW, true)] {
            ctx.app.set_size(width, height);
            let view = ctx.app.main_view();
            let button = !toolbar_button(opener).find_all(&view).is_empty();
            let open = popups(ctx);
            ctx.expect(
                open == 0 && button == present,
                "menu-goes-with-button",
                format!("{opener}, width {width}: {open} popups, button present {button}"),
            );
        }
    }
    ctx.check_health("a menu whose button went");
}

/// Opens the labelled popup through its own real toolbar button.
fn open_toolbar_menu(ctx: &mut Ctx<'_>, opener: &str, menu: &str) -> bool {
    match press(ctx.app, toolbar_button(opener)) {
        Ok(credit) => {
            let shown = popups(ctx) == 1 && ctx.app.main_view().by_label(menu).iter().any(|entry| {
                entry.accessible_role() == Some(AccessibleRole::List)
            });
            credit.judge(shown);
            ctx.expect(shown, "menu-open", format!("{opener} did not open {menu}"))
        }
        Err(why) => ctx.expect(false, "menu-open", format!("{opener}: {why}")),
    }
}

/// The greyed Pick Meet entry says why, and the walk passes over it.
pub(super) fn pick_meet_in_the_menu_says_why_it_is_off(ctx: &mut Ctx<'_>) {
    if !narrow_design(ctx) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let first = harness_support::editor_design().and_then(|design| {
        design.cutting_order().into_iter().find_map(|tier| match tier {
            pleochroma_cut_core::design::TierRef::Flat(index) => i32::try_from(index).ok(),
            pleochroma_cut_core::design::TierRef::Concave(_) => None,
        })
    });
    let Some(first) = first else {
        ctx.expect(false, "pick-meet-first-cut", "the template has no first flat tier");
        return;
    };
    ui.global::<EditorModel>().invoke_pick_tier(first);
    let pick = ui.global::<ManipulateModel>();
    if !ctx.wait_for("Pick Meet explains why the first cut is ineligible", Duration::from_secs(5), || {
        !pick.get_pick_available() && pick.get_pick_blocked_reason().starts_with("Nothing is cut before ")
    }) {
        return;
    }
    let reason = pick.get_pick_blocked_reason();
    walk_menu(ctx, toolbar_button("Show Overlays"), Some("Pick Meet"));
    if !open_toolbar_menu(ctx, "Show Overlays", "Show Menu") {
        return;
    }
    let entries: Vec<_> = ctx.app.main_view().by_label("Show Menu").iter()
        .flat_map(|menu| menu.query_descendants().match_inherits("KitMenuItem").find_all())
        .filter(|entry| entry.accessible_label().as_deref() == Some("Pick Meet"))
        .collect();
    let said = entries.first().and_then(ElementHandle::accessible_description);
    ctx.expect(
        matches!(entries.as_slice(), [entry] if entry.accessible_enabled() == Some(false))
            && said.as_ref() == Some(&reason),
        "pick-meet-reason",
        format!("{} Pick Meet entries in Show Menu, description {said:?}, expected {reason:?}", entries.len()),
    );
    ctx.press("Escape");
    ctx.check_health("greyed Pick Meet in the Show menu");
}

/// The elements labelled `label` in the main window that have a size.
fn shown(ctx: &Ctx<'_>, label: &str) -> Vec<ElementHandle> {
    ctx.app
        .main_view()
        .by_label(label)
        .into_iter()
        .filter(|element| element.size().width > 0.0)
        .collect()
}

/// A Paths window closed with a card menu open is opened again without it.
pub(super) fn a_menu_closes_with_its_window(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_staged(ctx, 2) else {
        return;
    };
    let model = ui.global::<PathsModel>();
    model.invoke_pop_out();
    pump(500);
    let title = model.get_cards().row_data(0).map(|card| card.title);
    let (Some(window), Some(title)) = (harness_support::paths_window(), title) else {
        ctx.expect(false, "paths-pop-out", "no Paths window with a card");
        return;
    };
    let popups = || WindowInner::from_pub(window.window()).active_popups().len();
    for button in WindowView::of("PathsWindow", &window).by_label(&format!("More actions for {title}"))
    {
        button.invoke_accessible_default_action();
        pump(300);
        if popups() > 0 {
            break;
        }
    }
    if !ctx.expect(popups() > 0, "card-menu-open", "the card menu did not open") {
        return;
    }
    window.window().dispatch_event(WindowEvent::CloseRequested);
    pump(300);
    model.invoke_pop_out();
    pump(500);
    let left = harness_support::paths_window()
        .map(|window| WindowInner::from_pub(window.window()).active_popups().len());
    ctx.expect(
        left == Some(0),
        "menu-closes-with-window",
        format!("popups in the reopened window: {left:?}"),
    );
    ctx.check_health("card menu in a closed window");
}

/// "Duplicate" chosen by the accessible action acts once and closes the menu.
pub(super) fn a_screen_reader_choice_closes_the_menu(ctx: &mut Ctx<'_>) {
    if !queue_job(ctx) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let jobs = ui.global::<RenderJobsModel>();
    jobs.set_panel_open(true);
    pump(300);
    let before = jobs.get_rows().row_count();
    if let Some(button) = shown(ctx, "More actions").first() {
        button.invoke_accessible_default_action();
        pump(300);
    }
    let Some(duplicate) = shown(ctx, "Duplicate").into_iter().next() else {
        ctx.expect(false, "duplicate-offered", "the job menu offers no Duplicate");
        return;
    };
    duplicate.invoke_accessible_default_action();
    let added = wait_until(Duration::from_secs(10), || jobs.get_rows().row_count() == before + 1);
    pump(300);
    ctx.expect(
        added && !ctx.app.main_view().has("Job Actions"),
        "choice-closes-menu",
        format!(
            "{} jobs after {before}, the menu open: {}",
            jobs.get_rows().row_count(),
            ctx.app.main_view().has("Job Actions")
        ),
    );
    ctx.check_health("screen reader choice in a job menu");
}
