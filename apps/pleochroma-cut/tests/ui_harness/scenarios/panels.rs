//! Scenarios: the popups, panels and keyboard routes of the desktop
//! window, driven in the real window.
//!
//! - the More Actions button follows its popup (a click outside closes it and the button no
//!   longer reads "expanded"); the Color popup and the Optical Diagnostics panel stay inside a
//!   short window.
//! - the guide panel starts a new step at the top of its text; the palette pages by the rows
//!   it shows; Return on a design row or a color variant row of the Material Reference acts.

mod diagnostics;
mod header;
mod look_tabs;

use super::{
    Scenario,
    editor::{Card, show_edit_tab, template_design},
    existing_install,
    main_window::select_top_tab_model,
};
use crate::support::{
    Ctx, HarnessApp,
    app::{pump, wait_until},
    driving::{self, stroke},
    library_designs,
};
use pleochroma_cut::{
    CommandPaletteModel, DesignRow, DesignsState, EditorModel, GuideModel, LibraryModel, MainWindow,
    MaterialReferenceModel, ParametersModel, VariantRow,
    ViewportModel, harness_routes::control::Control, harness_support,
};
use slint::{
    ComponentHandle, LogicalPosition, Model, ModelRc, VecModel,
    platform::{Key, PointerEventButton, WindowEvent},
};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Duration,
};
use uiprobe::{AccessibleRole, ElementHandle};

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "detail_menu_button_follows_the_popup",
            seed: existing_install,
            run: detail_menu_button_follows_the_popup,
        },
        Scenario {
            name: "color_popup_stays_inside_a_short_window",
            seed: existing_install,
            run: color_popup_stays_inside_a_short_window,
        },
        Scenario {
            name: "diagnostics_panel_stays_above_the_bottom_row",
            seed: existing_install,
            run: diagnostics::diagnostics_panel_stays_above_the_bottom_row,
        },
        Scenario {
            name: "guide_step_starts_at_the_top",
            seed: existing_install,
            run: guide_step_starts_at_the_top,
        },
        Scenario {
            name: "parked_guide_takes_at_most_45_percent_of_the_height",
            seed: existing_install,
            run: parked_guide_takes_at_most_45_percent,
        },
        Scenario {
            name: "palette_pages_by_visible_rows",
            seed: existing_install,
            run: palette_pages_by_visible_rows,
        },
        Scenario {
            name: "reference_rows_act_on_return",
            seed: existing_install,
            run: reference_rows_act_on_return,
        },
        Scenario {
            name: "each_look_tab_ends_where_its_content_ends",
            seed: existing_install,
            run: look_tabs::each_look_tab_ends_where_its_content_ends,
        },
        Scenario {
            name: "the_one_line_header_drops_its_chips_in_the_window",
            seed: existing_install,
            run: header::the_one_line_header_drops_its_chips_in_the_window,
        },
        Scenario {
            name: "delete_in_the_header_asks_in_a_dialog",
            seed: existing_install,
            run: header::delete_in_the_header_asks_in_a_dialog,
        },
    ]
}

/// The first element labelled `label` that has a size.
fn sized(app: &HarnessApp, label: &str) -> Option<ElementHandle> {
    app.main_view()
        .by_label(label)
        .into_iter()
        .find(|e| e.size().width > 0.0)
}

/// A press and release away from everything, which closes a popup that closes on a click outside.
fn click_outside(ui: &MainWindow) {
    let window = ui.window();
    let away = LogicalPosition::new(1.0, 1.0);
    window.dispatch_event(WindowEvent::PointerMoved { position: away });
    window.dispatch_event(WindowEvent::PointerPressed {
        position: away,
        button: PointerEventButton::Left,
    });
    window.dispatch_event(WindowEvent::PointerReleased {
        position: away,
        button: PointerEventButton::Left,
    });
    pump(200);
}

/// The "More Actions" button reads the popup's own state, so a click
/// outside (the framework closes the popup) never leaves it reporting "expanded". Fails when
/// the button keeps a copy of the state that only its own handlers clear.
fn detail_menu_button_follows_the_popup(ctx: &mut Ctx<'_>) {
    if !ctx.relaunch_with_library(&library_designs()) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let library = ui.global::<LibraryModel>();
    let listed = ctx.wait_for(
        "the seeded library lists designs",
        Duration::from_secs(20),
        || library.get_diagram_list().row_count() > 0,
    );
    let Some(first) = library.get_diagram_list().row_data(0).filter(|_| listed) else {
        return;
    };
    library.invoke_select_diagram(first.id);
    // The detail loads on a worker; the header's title arrives with it.
    if !ctx.wait_for(
        "the library detail shows its title",
        Duration::from_secs(30),
        || library.get_current_detail().title == first.title,
    ) {
        return;
    }
    pump(200);
    let Some(button) = sized(ctx.app, "More Actions") else {
        ctx.expect(
            false,
            "more-actions-button",
            "the detail header shows no More Actions button",
        );
        return;
    };
    button.invoke_accessible_default_action();
    pump(300);
    if !ctx.expect(
        ctx.app.main_view().has("Design Actions Menu")
            && sized(ctx.app, "More Actions")
                .is_some_and(|b| b.accessible_expanded() == Some(true)),
        "more-actions-opens",
        "More Actions did not open its menu with the button reading expanded (precondition)",
    ) {
        click_outside(&ui);
        return;
    }
    click_outside(&ui);
    ctx.expect(
        !ctx.app.main_view().has("Design Actions Menu"),
        "outside-click-closes-the-menu",
        "a click outside left the Design Actions menu open (precondition)",
    );
    ctx.expect(
        sized(ctx.app, "More Actions").is_some_and(|b| b.accessible_expanded() != Some(true)),
        "button-follows-the-popup",
        "the More Actions button still reads expanded after the menu closed by a click outside",
    );
}

/// In a window of the smallest height (480 px) the Color popup takes a
/// fitted height (its card scrolls) and lies inside the window. The old placement gave the popup
/// the card's whole height `H` (`render_color_picker.slint`: `height: card.preferred-height`), and
/// it clipped when `H > max(window - top - anchor - 12, top - 12)` (the room below or above the
/// pill, `PopupPlace.fit_height`). `H` is measured here in a 1400 px window, where the popup shows
/// whole, and the room at 480 px from the pill's real position; the scenario states both numbers
/// and fails with `old-placement-would-clip` when the geometry could not clip a badly placed
/// popup, so it never passes without discriminating.
fn color_popup_stays_inside_a_short_window(ctx: &mut Ctx<'_>) {
    let Some((ui, label)) = color_pill_of_a_library_design(ctx) else {
        return;
    };
    let Some(content) = color_card_height(ctx, &ui, &label) else {
        return;
    };
    color_popup_fits_the_short_window(ctx, &ui, &label, content);
}

/// A library design shown as a built-in sapphire in a 1400 px high window, on the Stone tab.
/// Returns the main window and the label of the Color pill; `None` when a step fails.
fn color_pill_of_a_library_design(ctx: &mut Ctx<'_>) -> Option<(MainWindow, String)> {
    // A seeded library design gives the Stone tab's library branch something to show, while a
    // template design keeps the editor enabled so the side panel mounts in the 480 px window.
    if !ctx.relaunch_with_library(&library_designs()) {
        return None;
    }
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return None;
    }
    let ui = ctx.app.ui().clone_strong();
    ctx.wait_for("the first solve ends", Duration::from_secs(30), || {
        !ui.global::<EditorModel>().get_solve_running()
    });
    let library = ui.global::<LibraryModel>();
    let listed = ctx.wait_for(
        "the seeded library lists designs",
        Duration::from_secs(20),
        || library.get_diagram_list().row_count() > 0,
    );
    let first = library.get_diagram_list().row_data(0).filter(|_| listed)?;
    library.invoke_select_diagram(first.id);
    let viewport = ui.global::<ViewportModel>();
    if !ctx.wait_for(
        "the library design is on the viewport",
        Duration::from_secs(30),
        || library.get_current_detail().title == first.title && !viewport.get_shows_editor_design(),
    ) {
        return None;
    }
    ctx.app.set_size(1100, 1400);
    pump(200);
    select_top_tab_model(ctx.app, 0);
    ui.global::<ParametersModel>().invoke_show_panel(1);
    pump(150);
    // The Stone tab's pill belongs to a library design shown as a built-in sapphire.
    let options: Vec<String> = viewport
        .get_material_options()
        .iter()
        .map(String::from)
        .collect();
    let Some(place) = options
        .iter()
        .position(|o| o.to_lowercase().contains("sapphire"))
    else {
        ctx.expect(
            false,
            "sapphire-offered",
            "the app offers no sapphire to show a library design as",
        );
        return None;
    };
    viewport.invoke_library_material_chosen(options[place].as_str().into());
    pump(300);
    viewport.invoke_render_color_refresh();
    pump(300);
    let label = format!("Color: {}", viewport.get_render_color_summary());
    Some((ui, label))
}

/// Opens the Color popup in the tall window, closes it again and returns the height its card
/// takes there; `None` when the popup does not open.
fn color_card_height(ctx: &mut Ctx<'_>, ui: &MainWindow, label: &str) -> Option<f32> {
    // The Stone tab scrolls; reveal the pill before pressing it.
    let _ = super::color_intent::reveal_in_sidebar(ctx.app, label);
    pump(100);
    let opened = driving::press(ctx.app, Control::named(label));
    pump(300);
    let menu = sized(ctx.app, "Color Menu");
    let unpressed = opened.map(|credit| credit.judge(menu.is_some())).err();
    if !ctx.expect(
        unpressed.is_none(),
        "color-pill",
        format!("the Stone tab shows no {label:?} button: {unpressed:?}"),
    ) {
        return None;
    }
    let Some(whole) = menu else {
        ctx.expect(
            false,
            "color-popup-open",
            "the Color popup did not open in the tall window",
        );
        return None;
    };
    let content = whole.size().height;
    click_outside(ui);
    Some(content)
}

/// In the 480 px window the popup lies inside the window, in a geometry where the old placement
/// would have clipped the card of `content` px.
fn color_popup_fits_the_short_window(
    ctx: &mut Ctx<'_>,
    ui: &MainWindow,
    label: &str,
    content: f32,
) {
    ctx.app.set_size(1100, 480);
    pump(300);
    let height = ctx.app.main_view().size.1;
    // In the short window the side panel fills the narrow stack; scroll its Stone tab to the
    // pill before reading its geometry.
    let _ = super::color_intent::reveal_in_sidebar(ctx.app, label);
    pump(100);
    let Some(pill) = sized(ctx.app, label) else {
        ctx.expect(
            false,
            "color-pill-short",
            "the Color pill is gone in the 480 px window",
        );
        return;
    };
    let (top, pill_height) = (pill.absolute_position().y, pill.size().height);
    let room = (height - top - pill_height - 12.0).max(top - 12.0);
    if !ctx.expect(
        content > room,
        "old-placement-would-clip",
        format!("the card is {content} px high and the room is {room} px (pill at {top}, window {height}): the old placement would not clip here"),
    ) {
        return;
    }
    let opened = driving::press(ctx.app, Control::named(label));
    pump(300);
    let menu = sized(ctx.app, "Color Menu");
    let unpressed = opened.map(|credit| credit.judge(menu.is_some())).err();
    let Some(card) = menu else {
        ctx.expect(
            false,
            "color-popup-open",
            format!("the Color popup did not open in the short window: {unpressed:?}"),
        );
        return;
    };
    let (at, size) = (card.absolute_position(), card.size());
    ctx.expect(
        at.y >= -0.5 && at.y + size.height <= height + 0.5,
        "color-popup-inside-the-window",
        format!(
            "the Color popup spans {} to {} in a window {height} px high",
            at.y,
            at.y + size.height
        ),
    );
    click_outside(ui);
}

/// The first action line of the guide's current step.
fn first_action(ui: &MainWindow) -> Option<String> {
    ui.global::<GuideModel>()
        .get_current()
        .actions
        .row_data(0)
        .map(|a| a.to_string())
}

/// The y of the first element with a size labelled `text`.
fn top_of(app: &HarnessApp, text: &str) -> Option<f32> {
    sized(app, text).map(|e| e.absolute_position().y)
}

/// A new guide step starts at the top of its text. The first step's text
/// is scrolled down in a short window, the guide goes on, and the first line of the next step is
/// at least as high as the first line of the first step was before scrolling. Fails when the
/// scroll position carries over and hides the first lines.
fn guide_step_starts_at_the_top(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    ctx.app.set_size(900, 480);
    pump(200);
    let guide = ui.global::<GuideModel>();
    guide.invoke_start_guide("new-design-walkthrough".into());
    pump(600);
    let Some(text) = first_action(&ui) else {
        ctx.expect(
            false,
            "guide-step-text",
            "the first guide step has no action line",
        );
        return;
    };
    let Some(before) = top_of(ctx.app, &text) else {
        ctx.expect(
            false,
            "guide-text-shown",
            "the first action line of the guide is not showing",
        );
        guide.invoke_close();
        return;
    };
    let Some(element) = sized(ctx.app, &text) else {
        return;
    };
    let (at, size) = (element.absolute_position(), element.size());
    let on = LogicalPosition::new(at.x + size.width / 2.0, at.y + size.height / 2.0);
    ui.window()
        .dispatch_event(WindowEvent::PointerMoved { position: on });
    ui.window().dispatch_event(WindowEvent::PointerScrolled {
        position: on,
        delta_x: 0.0,
        delta_y: -600.0,
    });
    pump(300);
    // The wheel scrolls to the end of the step; the first action line can move above the clipped
    // body, in which case it is no longer an element while the panel stays up.
    let scrolled = match top_of(ctx.app, &text) {
        Some(y) => y < before - 0.5,
        None => sized(ctx.app, "Guide Panel").is_some(),
    };
    ctx.expect(
        scrolled,
        "guide-body-scrolls",
        "the first step's text did not scroll in a 480 px window (precondition: the step must be taller than the panel)",
    );
    let step = guide.get_step_index();
    guide.invoke_next();
    pump(300);
    if guide.get_step_index() == step {
        guide.invoke_go_on();
        pump(500);
    }
    if !ctx.expect(
        guide.get_step_index() != step,
        "guide-advanced",
        "the guide did not go on to the next step",
    ) {
        guide.invoke_close();
        return;
    }
    let next_step = guide.get_current();
    let next_title = next_step.title;
    let next_intro = next_step.intro;
    let title_bottom =
        sized(ctx.app, next_title.as_str()).map(|e| e.absolute_position().y + e.size().height);
    let intro_top = top_of(ctx.app, next_intro.as_str());
    let next_top = first_action(&ui).and_then(|t| top_of(ctx.app, &t));
    // The body scroll is back at the top of the step when the new step's intro sits one layout
    // gap (8 px) below its title, with the first action line below the intro.
    let starts_at_top = match (title_bottom, intro_top) {
        (Some(bottom), Some(intro)) if !next_intro.is_empty() => {
            (intro - (bottom + 8.0)).abs() <= 3.0 && next_top.is_some_and(|y| y >= intro - 0.5)
        }
        _ => next_top.is_some_and(|y| y >= before - 0.5),
    };
    ctx.expect(
        starts_at_top,
        "new-step-starts-at-the-top",
        format!(
            "the next step's first line is at {next_top:?}, its title ends at {title_bottom:?} and its intro is at {intro_top:?}"
        ),
    );
    guide.invoke_close();
    pump(150);
}

/// While a dialog is up the guide panel is parked and takes at most 45%
/// of the window's height (`GuideOverlayLayer`), so it never covers the dialog's buttons. The
/// guide is lifted only when the window leaves 640 px between two 284 px gutters (1208 px wide), so
/// the sizes are 1280x480 (the smallest height: 216 px) and 1366x768 (345.6 px); at 720 px wide the
/// guide stays under the scrim and is not parked.
fn parked_guide_takes_at_most_45_percent(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let guide = ui.global::<GuideModel>();
    guide.invoke_start_guide("new-design-walkthrough".into());
    pump(500);
    ui.global::<EditorModel>().set_new_dialog_open(true);
    // `absolute_position()` is in window coordinates: the in-window menu bar lies above the
    // content, so the app's own top edge is the menu bar's bottom.
    let content_top = ["MenuBarImpl", "MenuBar"]
        .iter()
        .find_map(|name| {
            ctx.app
                .main_view()
                .root
                .query_descendants()
                .match_inherits(*name)
                .find_first()
        })
        .map_or(0.0, |bar| bar.absolute_position().y + bar.size().height);
    for (width, height) in [(1280_u32, 480_u32), (1366, 768)] {
        ctx.app.set_size(width, height);
        pump(400);
        let Some(panel) = sized(ctx.app, "Guide Panel") else {
            ctx.expect(
                false,
                "parked-guide-shown",
                format!("no guide panel at {width}x{height}"),
            );
            continue;
        };
        ctx.expect(
            panel.absolute_position().y <= content_top + 12.5,
            "guide-is-parked",
            format!("the guide is not parked at the top right at {width}x{height} (precondition)"),
        );
        let limit = f32::from(u16::try_from(height).unwrap_or(0)).mul_add(0.45, 1.0);
        ctx.expect(
            panel.size().height <= limit,
            "parked-guide-height",
            format!(
                "the parked guide is {} px high at {width}x{height}, limit {limit}",
                panel.size().height
            ),
        );
    }
    ui.global::<EditorModel>().set_new_dialog_open(false);
    guide.invoke_close();
    pump(150);
}

/// `PageDown` in the palette moves by the rows the list shows, not by its
/// 12-row cap. In a window of the smallest height eight rows show, so one page lands on row 7;
/// paging by the cap would land on row 11, past rows nobody saw.
fn palette_pages_by_visible_rows(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    ctx.app.set_size(900, 480);
    pump(200);
    let palette = ui.global::<CommandPaletteModel>();
    palette.invoke_open_palette();
    pump(400);
    palette.set_query("e".into());
    palette.invoke_query_changed();
    let listed = wait_until(Duration::from_secs(10), || {
        palette.get_rows().row_count() >= 12
    });
    if !ctx.expect(
        listed,
        "palette-rows",
        "the palette lists fewer than 12 commands for \"e\"",
    ) {
        palette.set_open(false);
        return;
    }
    pump(300);
    palette.set_selected(0);
    pump(100);
    // The list's own element is as tall as the palette leaves it in this window; read its
    // height there rather than assuming the whole window is content (the in-window menu bar
    // takes its share).
    let Some(list_height) = ctx
        .app
        .main_view()
        .by_label("Matching Commands")
        .into_iter()
        .find(|e| e.accessible_role() == Some(AccessibleRole::List))
        .map(|e| f64::from(e.size().height))
    else {
        ctx.expect(
            false,
            "palette-list-shown",
            "the palette's result list is not showing",
        );
        palette.set_open(false);
        return;
    };
    let page_rows = (1..=12_i32)
        .take_while(|n| 38.0 * f64::from(*n) <= list_height)
        .last()
        .unwrap_or(1);
    stroke(ui.window(), Key::PageDown);
    ctx.expect(
        palette.get_selected() == page_rows - 1,
        "palette-pages-by-visible-rows",
        format!(
            "PageDown selected row {}, expected {} (the list shows {page_rows} rows)",
            palette.get_selected(),
            page_rows - 1
        ),
    );
    palette.set_open(false);
    pump(150);
}

/// The Material Reference window on the details page of its first material, with `variant_rows`
/// of two color variants and `design_rows` of one design seeded.
fn open_reference_page(ctx: &mut Ctx<'_>) -> Option<pleochroma_cut::MaterialReferenceWindow> {
    ctx.app
        .ui()
        .global::<EditorModel>()
        .invoke_open_material_reference("".into());
    let opened = ctx.wait_for(
        "the Material Reference window opens",
        Duration::from_secs(10),
        || harness_support::material_reference_window().is_some(),
    );
    let window = harness_support::material_reference_window().filter(|_| opened)?;
    pump(300);
    let model = window.global::<MaterialReferenceModel>();
    if model.get_page() != 1 {
        model.invoke_row_opened(0);
    }
    // The page and its designs arrive from workers: rows set before them would be replaced.
    if !ctx.wait_for(
        "the material's page and its designs arrive",
        Duration::from_secs(10),
        || model.get_page() == 1 && model.get_design_state() != DesignsState::Looking,
    ) {
        return None;
    }
    pump(300);
    let variant = |label: &str| VariantRow {
        key: label.into(),
        label: label.into(),
        swatch: slint::Color::from_rgb_u8(40, 80, 200),
        source: "Test source".into(),
        estimated: false,
    };
    model.set_variant_rows(ModelRc::new(VecModel::from(vec![
        variant("Test Blue"),
        variant("Test Green"),
    ])));
    model.set_design_rows(ModelRc::new(VecModel::from(vec![DesignRow {
        id: 7,
        title: "Test Design".into(),
        range: "RI 1.60 and up (estimate)".into(),
    }])));
    model.set_design_more(0);
    model.set_design_state(DesignsState::List);
    pump(300);
    Some(window)
}

/// The design rows and the variant rows are Tab stops that Return
/// activates. The callbacks are replaced by recorders, then Tab and Return walk the page until both
/// rows have acted. A Return that leaves the page (the Back
/// button) reopens it and the walk goes on from the same place.
fn reference_rows_act_on_return(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    let Some(mut window) = open_reference_page(ctx) else {
        return;
    };
    let design = Rc::new(Cell::new(-1_i32));
    let variant = Rc::new(RefCell::new(String::new()));
    let model = window.global::<MaterialReferenceModel>();
    model.on_design_clicked({
        let design = Rc::clone(&design);
        move |id| design.set(id)
    });
    model.on_variant_selected({
        let variant = Rc::clone(&variant);
        move |key| *variant.borrow_mut() = key.to_string()
    });
    // Each round presses Tab once, so `tabs` is also how far a reopened page has to walk.
    for tabs in 0..90 {
        if design.get() >= 0 && !variant.borrow().is_empty() {
            break;
        }
        if window.global::<MaterialReferenceModel>().get_page() != 1 {
            let Some(reopened) = open_reference_page(ctx) else {
                break;
            };
            window = reopened;
            let model = window.global::<MaterialReferenceModel>();
            let (design, variant) = (Rc::clone(&design), Rc::clone(&variant));
            model.on_design_clicked(move |id| design.set(id));
            model.on_variant_selected(move |key| *variant.borrow_mut() = key.to_string());
            for _ in 0..tabs {
                stroke(window.window(), Key::Tab);
            }
        }
        stroke(window.window(), Key::Tab);
        stroke(window.window(), Key::Return);
    }
    ctx.expect(
        design.get() == 7,
        "design-row-returns",
        "Tab and Return never opened the design row (design_clicked was not called with its id)",
    );
    ctx.expect(
        !variant.borrow().is_empty(),
        "variant-row-returns",
        "Tab and Return never picked a color variant row (variant_selected was not called)",
    );
    window.global::<MaterialReferenceModel>().invoke_close();
    pump(150);
    ctx.wait_for(
        "the Material Reference window closes",
        Duration::from_secs(5),
        || harness_support::material_reference_window().is_none(),
    );
}
