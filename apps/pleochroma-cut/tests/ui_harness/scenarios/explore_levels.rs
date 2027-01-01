//! Scenarios of the Design Paths gallery and detail page over staged results (no run): the page
//! is the same in the main window and in the pop-out window, its body belongs to the path its
//! title names, and a window made while a page is open shows it.

mod ends;
mod entries;
mod focus;
mod help;
mod lists;
mod outcomes;
mod preview_label;
mod sheet;
mod stale;
mod trials;
mod views;

use super::{
    Scenario,
    design_helpers::raise_inspector,
    editor::{Card, show_edit_tab, template_design},
    existing_install, optical_overlay, tune_identity::small_trace_seed,
};
use crate::support::{Ctx, WindowView, app::pump, driving};
use pleochroma_cut::{
    CompareModel, EditorModel, MainWindow, OpticalModel, ParametersModel, PathsModel, PathsSection, PathsWindow,
    PreferencesModel, SolidPreviewModel, ViewportModel,
    gui::{harness_detail_asks, harness_show_paths_result, harness_stone_status},
    harness_routes::control::Control,
    harness_support,
};
use slint::{
    ComponentHandle, LogicalPosition, Model,
    platform::{PointerEventButton, WindowEvent},
};
use std::time::Duration;
use uiprobe::AccessibleRole;

/// The title of the group that the widest range adds.
const WIDE_GROUP: &str = "Tilt average to \u{b1}90\u{b0}";
/// The longest wait for the traces of a page.
const PAGE_WAIT: Duration = Duration::from_secs(120);

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    let mut all = vec![
        Scenario {
            name: "the_page_opened_in_the_pop_out_window_gets_its_maps",
            seed: existing_install,
            run: window_page_gets_maps,
        },
        Scenario {
            name: "a_tilt_range_change_refills_the_page_in_the_window",
            seed: existing_install,
            run: range_refills_window_page,
        },
        Scenario {
            name: "a_click_in_the_inspector_keeps_the_page_open",
            seed: existing_install,
            run: inspector_click_keeps_page,
        },
        Scenario {
            name: "the_page_shows_the_path_its_title_names",
            seed: existing_install,
            run: page_follows_title,
        },
        Scenario {
            name: "the_first_pop_out_shows_the_open_page_complete",
            seed: existing_install,
            run: first_pop_out_is_complete,
        },
        Scenario {
            name: "a_card_picked_in_the_window_leaves_the_optimize_tab_alone",
            seed: existing_install,
            run: window_pick_leaves_the_tab,
        },
        Scenario {
            name: "a_fold_in_the_window_holds_when_the_inspector_is_used",
            seed: existing_install,
            run: window_fold_holds,
        },
        Scenario {
            name: "the_trial_before_an_applied_further_path_shows_your_designs_figures",
            seed: existing_install,
            run: trials::further_apply_trials,
        },
        Scenario {
            name: "the_link_opens_the_view_that_draws_its_layer",
            seed: small_trace_seed,
            run: link_draws_its_layer,
        },
        Scenario {
            name: "a_previewed_path_stays_on_the_stone_while_it_turns",
            seed: existing_install,
            run: preview_stays_while_turning,
        },
        Scenario {
            name: "a_window_preview_names_the_path_in_the_main_picture",
            seed: existing_install,
            run: preview_label::a_window_preview_names_the_path_in_the_main_picture,
        },
        Scenario {
            name: "a_trial_takes_the_preview_from_the_card_and_back",
            seed: existing_install,
            run: trials::trial_takes_the_preview,
        },
        Scenario {
            name: "a_failed_look_does_not_switch_a_layer_on_later",
            seed: existing_install,
            run: failed_look_stays_failed,
        },
    ];
    all.extend(stale::scenarios());
    all.extend(outcomes::scenarios());
    all.extend(ends::scenarios());
    all.extend(lists::scenarios());
    all.extend(entries::scenarios());
    all.extend(sheet::scenarios());
    all.extend(focus::scenarios());
    all.extend(views::scenarios());
    all.extend(help::scenarios());
    all
}

/// A template design in the editor with a staged result of `paths` paths; `None` after a
/// finding.
pub(super) fn open_staged(ctx: &mut Ctx<'_>, paths: u32) -> Option<MainWindow> {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return None;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    ctx.wait_for(
        "the new design's first solve ends",
        Duration::from_secs(60),
        || !editor.get_solve_running(),
    );
    // The panel is told of the new document a turn later, and would drop a result shown before.
    pump(500);
    stage(ctx, &ui, paths, false).then_some(ui)
}

/// Shows the Paths form for checks that use its compact list or Gallery link.
pub(super) fn show_paths_inspector(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    ui.global::<ParametersModel>().invoke_show_panel(0);
    ui.global::<EditorModel>().set_inspector_tab(2);
    pleochroma_cut::gui::harness_show_paths_view(ui);
    raise_inspector(ctx.app);
    let app = &*ctx.app;
    let mounted = crate::support::reach("the Optimize inspector mounts its Paths form", Duration::from_secs(10), || {
        let model = ui.global::<PathsModel>();
        model.get_active() && model.get_has_result() && model.get_cards().row_count() > 0
            && !model.get_gallery_open()
            && app.main_view().root.query_descendants().match_inherits("PathsView").find_first().is_some()
    });
    ctx.expect(mounted.is_ok(), "paths-inspector", format!("{mounted:?}"))
}

/// A staged result with its actual gallery mounted by the inspector's Gallery link.
pub(super) fn open_staged_gallery(ctx: &mut Ctx<'_>, count: u32) -> Option<MainWindow> {
    let ui = open_staged(ctx, count)?;
    (show_paths_inspector(ctx, &ui) && press_gallery_link(ctx, &ui)).then_some(ui)
}

/// Opens the inline gallery from its compact-list link in the Tiers dock.
pub(super) fn press_gallery_link(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let link = Control::named("Gallery")
        .role(AccessibleRole::Button)
        .inside_component("PathsView");
    let pressed = reveal_paths_control(ctx, link).and_then(|()| driving::press(ctx.app, link));
    match pressed {
        Ok(credit) => {
            let paths = ui.global::<PathsModel>();
            let app = &*ctx.app;
            let shown = crate::support::reach("the Gallery link opens the inline gallery", Duration::from_secs(10), || {
                paths.get_gallery_open() && matches!(paths.get_mode(), 1..=3)
                    && app.main_view().has("Design Paths Gallery")
            });
            credit.judge(shown.is_ok());
            ctx.expect(shown.is_ok(), "paths-gallery-open", format!("{shown:?}"))
        }
        Err(why) => ctx.expect(false, "paths-gallery-open", why),
    }
}

/// Reveals a control in the actual inspector scroller, or in the surrounding compact dock.
fn reveal_paths_control(ctx: &Ctx<'_>, control: Control<'_>) -> Result<(), String> {
    driving::scroll_to(ctx.app, "EditorInspector", control)
        .or_else(|_| driving::scroll_to(ctx.app, "EditorView", control))
}

/// Stages a result; `false` after a finding.
fn stage(ctx: &mut Ctx<'_>, ui: &MainWindow, paths: u32, further: bool) -> bool {
    let shown = harness_show_paths_result(ui, paths, further);
    pump(300);
    ctx.expect(shown, "paths-staged", "no staged result could be shown")
}

/// Whether the page of `model` has its maps and no group is still being measured.
fn page_complete(model: &PathsModel<'_>) -> bool {
    model.get_map_path_static().size().width > 0
        && model.get_detail_groups().row_count() > 0
        && !model.get_detail_groups().iter().any(|group| group.measuring)
}

/// Pops the gallery out and returns the window; `None` after a finding.
fn pop_out(ctx: &mut Ctx<'_>, ui: &MainWindow) -> Option<PathsWindow> {
    ui.global::<PathsModel>().invoke_pop_out();
    pump(500);
    let window = harness_support::paths_window();
    ctx.expect(window.is_some(), "paths-pop-out", "\"Pop Out\" made no window");
    window
}

/// Opens the page of card 0 in the window and waits for it.
fn open_in_window(ctx: &mut Ctx<'_>, window: &PathsWindow) -> bool {
    let model = window.global::<PathsModel>();
    model.invoke_open_detail(0);
    pump(300);
    ctx.wait_for("the page in the window is complete", PAGE_WAIT, || {
        page_complete(&model)
    })
}

fn window_page_gets_maps(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_staged(ctx, 2) else {
        return;
    };
    let Some(window) = pop_out(ctx, &ui) else {
        return;
    };
    open_in_window(ctx, &window);
    ctx.expect(
        ui.global::<PathsModel>().get_detail_open()
            && window.global::<PathsModel>().get_detail_open(),
        "paths-page-in-both",
        "the page is not open in both windows",
    );
    ctx.check_health("Paths page in the pop-out window");
}

fn range_refills_window_page(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_staged(ctx, 2) else {
        return;
    };
    let preferences = ui.global::<PreferencesModel>();
    let narrow = harness_support::tilt_range_index(30);
    preferences.set_tilt_range_index(narrow);
    preferences.invoke_tilt_range_changed(narrow);
    let Some(window) = pop_out(ctx, &ui) else {
        return;
    };
    if !open_in_window(ctx, &window) {
        return;
    }
    let wide = harness_support::tilt_range_index(90);
    preferences.set_tilt_range_index(wide);
    preferences.invoke_tilt_range_changed(wide);
    pump(300);
    let model = window.global::<PathsModel>();
    ctx.wait_for("the window's page gets the wide group", PAGE_WAIT, || {
        model
            .get_detail_groups()
            .iter()
            .any(|group| group.title.as_str() == WIDE_GROUP)
    });
    ctx.check_health("Paths page refilled after a range change");
}

fn inspector_click_keeps_page(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_staged(ctx, 2) else {
        return;
    };
    let Some(window) = pop_out(ctx, &ui) else {
        return;
    };
    if !open_in_window(ctx, &window) {
        return;
    }
    let main = ui.global::<PathsModel>();
    main.invoke_select(1);
    pump(300);
    let other = window.global::<PathsModel>();
    ctx.expect(
        main.get_detail_open()
            && other.get_detail_open()
            && other.get_detail_counter().as_str() == "2 of 2",
        "paths-page-kept",
        format!(
            "after the click the page is open {} / {}, counter {:?}",
            main.get_detail_open(),
            other.get_detail_open(),
            other.get_detail_counter()
        ),
    );
    ctx.check_health("Paths page after a click in the inspector");
}

/// The path's "Brilliance" in the page's "Table up" group, empty when there is none.
fn brilliance(model: &PathsModel<'_>) -> String {
    model
        .get_detail_groups()
        .iter()
        .find(|group| group.title.as_str() == "Table up")
        .and_then(|group| {
            group
                .rows
                .iter()
                .find(|row| row.label.as_str() == "Brilliance")
        })
        .map_or_else(String::new, |row| row.path.to_string())
}

/// The title of the selected card, empty when there is none.
fn selected_title(model: &PathsModel<'_>) -> String {
    usize::try_from(model.get_selected())
        .ok()
        .and_then(|card| model.get_cards().row_data(card))
        .map_or_else(String::new, |card| card.title.to_string())
}

/// Records a finding unless the page shows `counter` and the path of brilliance `figure` under
/// the selected card's title.
fn expect_page(ctx: &mut Ctx<'_>, model: &PathsModel<'_>, counter: &str, figure: &str) {
    ctx.wait_for(&format!("page {counter} shows brilliance {figure}"), PAGE_WAIT, || {
        model.get_detail_open()
            && model.get_detail_counter() == counter
            && brilliance(model) == figure
            && model.get_map_path_label().as_str() == selected_title(model)
    });
}

/// Records a finding when the page is open.
fn expect_closed(ctx: &mut Ctx<'_>, model: &PathsModel<'_>, after: &str) {
    pump(300);
    ctx.expect(
        !model.get_detail_open(),
        "paths-page-closed",
        format!("the page is open after {after}"),
    );
}

/// Picks "Dismiss" in the "···" menu of the open page; a missing control is a finding.
fn dismiss_from_menu(ctx: &mut Ctx<'_>, model: &PathsModel<'_>) -> bool {
    pump(300);
    let title = selected_title(model);
    let label = format!("More actions for {title}");
    let more = Control::named(&label).inside_component("PathDetail");
    let menu = match driving::press(ctx.app, more) {
        Ok(credit) => credit,
        Err(why) => {
            ctx.expect(false, "paths-page-menu", format!("the menu of {title:?}: {why}"));
            return false;
        }
    };
    pump(300);
    let entry = format!("Dismiss {title}");
    menu.judge(ctx.app.main_view().has(&entry));
    let counter = model.get_detail_counter();
    match driving::press(ctx.app, Control::named(&entry)) {
        Ok(credit) => {
            let removed = ctx.wait_for("Dismiss removes the path from the page", PAGE_WAIT, || {
                model.get_detail_counter() != counter && model.get_dismissed_count() == 1
            });
            credit.judge(removed);
            removed
        }
        Err(why) => ctx.expect(
            false,
            "paths-page-menu",
            format!("\"Dismiss\" was not reached in the menu of {title:?}: {why}"),
        ),
    }
}

fn page_follows_title(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_staged_gallery(ctx, 3) else {
        return;
    };
    let model = ui.global::<PathsModel>();
    model.invoke_open_detail(1);
    if !dismiss_from_menu(ctx, &model) {
        return;
    }
    expect_page(ctx, &model, "2 of 2", "83.0");
    model.invoke_show_dismissed();
    expect_page(ctx, &model, "3 of 3", "83.0");

    if !stage(ctx, &ui, 3, true) {
        return;
    }
    model.invoke_open_detail(0);
    model.invoke_breadcrumb_start();
    expect_closed(ctx, &model, "\"Start\"");

    if !stage(ctx, &ui, 2, false) {
        return;
    }
    model.invoke_open_detail(0);
    model.invoke_dismiss(0);
    model.invoke_dismiss(0);
    model.invoke_show_dismissed();
    expect_closed(ctx, &model, "both cards were dismissed and shown again");
    ctx.check_health("Paths page follows its title");
}

fn first_pop_out_is_complete(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_staged(ctx, 2) else {
        return;
    };
    let main = ui.global::<PathsModel>();
    main.invoke_open_detail(0);
    pump(300);
    if !ctx.wait_for("the inline page is complete", PAGE_WAIT, || {
        page_complete(&main)
    }) {
        return;
    }
    ctx.expect(
        harness_support::paths_window().is_none(),
        "paths-no-window-yet",
        "the Paths window exists before \"Pop Out\"",
    );
    let asked = harness_detail_asks().len();
    let Some(window) = pop_out(ctx, &ui) else {
        return;
    };
    let other = window.global::<PathsModel>();
    ctx.expect(
        other.get_detail_open()
            && other.get_detail_counter().as_str() == "1 of 2"
            && other.get_detail_groups().row_count() == main.get_detail_groups().row_count()
            && other.get_map_path_static().size().width > 0,
        "paths-first-pop-out",
        format!(
            "the new window's page: open {}, counter {:?}, {} group(s)",
            other.get_detail_open(),
            other.get_detail_counter(),
            other.get_detail_groups().row_count()
        ),
    );
    let asks = harness_detail_asks();
    ctx.expect(
        asks.iter().skip(asked).all(Vec::is_empty),
        "paths-pop-out-asks",
        format!("\"Pop Out\" asked for parts again: {asks:?}"),
    );
    ctx.check_health("Paths first pop out with a page open");
}

fn window_pick_leaves_the_tab(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_staged(ctx, 2) else {
        return;
    };
    let main = ui.global::<PathsModel>();
    main.set_active(true);
    let Some(window) = pop_out(ctx, &ui) else {
        return;
    };
    // "Search" picked in the Optimize tab, and a fold of the inspector changed.
    main.set_active(false);
    main.set_run_card_open(true);
    main.set_changes_open(false);
    let other = window.global::<PathsModel>();
    other.invoke_select(1);
    pump(300);
    ctx.expect(
        !main.get_active()
            && main.get_run_card_open()
            && !main.get_changes_open()
            && main.get_selected() == 1
            && other.get_selected() == 1,
        "paths-window-pick",
        format!(
            "after the pick: Paths {}, run card {}, changes {}, selected {} / {}",
            main.get_active(),
            main.get_run_card_open(),
            main.get_changes_open(),
            main.get_selected(),
            other.get_selected()
        ),
    );
    ctx.check_health("Paths card picked in the window");
}

fn window_fold_holds(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_staged(ctx, 2) else {
        return;
    };
    let Some(window) = pop_out(ctx, &ui) else {
        return;
    };
    if !open_in_window(ctx, &window) {
        return;
    }
    let main = ui.global::<PathsModel>();
    let other = window.global::<PathsModel>();
    other.invoke_toggle_section(PathsSection::Maps);
    other.invoke_pick_map_layer(1);
    main.invoke_select(1);
    pump(300);
    ctx.expect(
        !main.get_detail_maps_open()
            && !other.get_detail_maps_open()
            && main.get_map_layer() == 1
            && other.get_map_layer() == 1,
        "paths-fold-held",
        format!(
            "maps open {} / {}, layer {} / {}",
            main.get_detail_maps_open(),
            other.get_detail_maps_open(),
            main.get_map_layer(),
            other.get_map_layer()
        ),
    );
    compare_pair_switches(ctx, &main);
    ctx.check_health("Paths fold in the window");
}

/// The pair of maps in the Compare window still switches its own layer.
fn compare_pair_switches(ctx: &mut Ctx<'_>, model: &PathsModel<'_>) {
    model.invoke_compare(0);
    if !ctx.wait_for("the Compare window rates the pattern", PAGE_WAIT, || {
        harness_support::compare_window()
            .is_some_and(|window| window.global::<CompareModel>().get_pattern_state() == 3)
    }) {
        return;
    }
    let Some(window) = harness_support::compare_window() else {
        return;
    };
    let segment = WindowView::of("CompareWindow", &window)
        .by_label("Viewer's Reflection")
        .into_iter()
        .next();
    if let Some(segment) = segment {
        segment.invoke_accessible_default_action();
        pump(300);
    }
    let compare = window.global::<CompareModel>();
    ctx.expect(
        compare.get_pattern_layer() == 1,
        "compare-pair-switches",
        format!("the Compare window's layer is {}", compare.get_pattern_layer()),
    );
    compare.invoke_close();
    pump(300);
}

fn link_draws_its_layer(ctx: &mut Ctx<'_>) {
    use pleochroma::optics::raytracer::LightingPreset;

    let Some(ui) = open_staged(ctx, 2) else {
        return;
    };
    let views = ui.global::<SolidPreviewModel>();
    let optical = ui.global::<OpticalModel>();
    views.set_view_mode(0);
    ui.global::<ViewportModel>()
        .invoke_lighting_changed(LightingPreset::IsoHemisphere.index());
    if !ctx.expect(
        views.get_view_mode() == 0 && !optical.get_enabled() && !optical.get_viewer_reflection(),
        "paths-layer-start",
        "the link needs Solid with diagnostics and the reflection layer off",
    ) {
        return;
    }
    let previous = harness_support::render_generation();
    let _trace = harness_support::allow_small_cpu_viewport_trace();
    ui.global::<PathsModel>().invoke_show_in_live_render(1);
    if !optical_overlay::wait_for_picture(ctx, &ui, previous) {
        return;
    }
    optical_overlay::wait_for_overlay(ctx, &optical, "the Viewer's Reflection layer is drawn", || {
        optical.get_enabled()
            && optical.get_panel_open()
            && optical.get_pattern_sensed()
            && optical.get_viewer_reflection()
            && optical.get_pattern_ready()
            && optical.get_pattern_image().size().width > 0
    });
    ctx.check_health("Paths link to a layer");
}

fn failed_look_stays_failed(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_staged(ctx, 2) else {
        return;
    };
    ui.global::<SolidPreviewModel>().set_view_mode(0);
    let optical = ui.global::<OpticalModel>();
    let fault = harness_support::refuse_next_thread("optical-look");
    ui.global::<PathsModel>().invoke_show_in_live_render(1);
    if !ctx.wait_for("the refused look is told", PAGE_WAIT, || {
        optical
            .get_pattern_note()
            .starts_with("The look could not be started")
    }) {
        return;
    }
    ctx.expect(
        fault.reached(),
        "paths-look-refused",
        "the refusal was not reached",
    );
    optical.invoke_look_at_design();
    if !ctx.wait_for("the second look lands", PAGE_WAIT, || {
        optical.get_pattern_sensed()
    }) {
        return;
    }
    pump(700);
    ctx.expect(
        !optical.get_viewer_reflection(),
        "paths-look-late-layer",
        "the layer of the failed look switched on later",
    );
    ctx.check_health("Paths link after a failed look");
}

/// Records a finding unless the stone still shows the preview of `owner` and card 0 says so.
fn expect_shown(ctx: &mut Ctx<'_>, ui: &MainWindow, owner: &str, after: &str) {
    pump(600);
    let status = harness_stone_status(ui).map(|(owner, status)| (owner, format!("{status:?}")));
    let previewed = ui.global::<PathsModel>().get_previewed();
    ctx.expect(
        status
            .as_ref()
            .is_some_and(|(held, status)| held == owner && status == "Shown")
            && previewed == 0,
        "paths-preview-turns",
        format!("after {after}: the stone reads {status:?}, previewed card {previewed}"),
    );
}

/// Drags over the picture, to the right and down.
fn orbit(ui: &MainWindow, from: LogicalPosition) {
    let to = LogicalPosition::new(from.x + 60.0, from.y + 25.0);
    let window = ui.window();
    window.dispatch_event(WindowEvent::PointerMoved { position: from });
    window.dispatch_event(WindowEvent::PointerPressed {
        position: from,
        button: PointerEventButton::Left,
    });
    pump(50);
    window.dispatch_event(WindowEvent::PointerMoved { position: to });
    window.dispatch_event(WindowEvent::PointerReleased {
        position: to,
        button: PointerEventButton::Left,
    });
}

/// One wheel step over the picture.
fn zoom(ui: &MainWindow, at: LogicalPosition) {
    let window = ui.window();
    window.dispatch_event(WindowEvent::PointerMoved { position: at });
    window.dispatch_event(WindowEvent::PointerScrolled {
        position: at,
        delta_x: 0.0,
        delta_y: 120.0,
    });
}

fn preview_stays_while_turning(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_staged(ctx, 2) else {
        return;
    };
    let solid = ui.global::<SolidPreviewModel>();
    solid.set_view_mode(0);
    ui.global::<PathsModel>().invoke_preview(0);
    if !ctx.wait_for("the preview is on the stone", PAGE_WAIT, || {
        harness_stone_status(&ui).is_some_and(|(_, status)| format!("{status:?}") == "Shown")
    }) {
        return;
    }
    let Some((owner, _)) = harness_stone_status(&ui) else {
        return;
    };
    let picture = ctx
        .app
        .main_view()
        .root
        .query_descendants()
        .match_inherits("SolidViewportView")
        .find_first();
    let Some(picture) = picture else {
        ctx.expect(false, "paths-preview-viewport", "no viewport on screen");
        return;
    };
    let origin = picture.absolute_position();
    let size = picture.size();
    let middle = LogicalPosition::new(origin.x + size.width / 2.0, origin.y + size.height / 2.0);

    orbit(&ui, middle);
    expect_shown(ctx, &ui, &owner, "an orbit");
    zoom(&ui, middle);
    expect_shown(ctx, &ui, &owner, "a zoom");
    solid.set_view_mode(3);
    expect_shown(ctx, &ui, &owner, "the change to the Diagram");
    zoom(&ui, middle);
    expect_shown(ctx, &ui, &owner, "a zoom of the Diagram");
    ctx.check_health("Paths preview while the stone turns");
}
