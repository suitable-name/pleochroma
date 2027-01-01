//! Scenarios: the material facts of the Stone tab and the Material Reference window.
//!
//! `material_reference_stone_card` puts Topaz on a template design and checks its specific
//! gravity, Mohs hardness, toughness and cleavage on the Stone tab. It also checks that there is
//! no fold card of its own, that `Material Details...` opens the Material Reference window with a
//! material selected, and the two states without material data: a custom material without gem
//! data (one line that leads to the Material Editor) and no material (nothing is shown).
//!
//! `material_reference_window` drives the window: the table and its footer, the sort headers (a
//! second click reverses), the filter chips and their counts, the search field, the B-G / F-C
//! switch, a row's details page (spectrum mode, variants, Back), Copy Table (the clipboard capture),
//! Escape, and opening the window again on another material. The window is swept at its default and
//! its minimum size on both pages.

use super::{
    Scenario,
    editor::{Card, show_edit_tab, template_design},
    existing_install,
    main_window::{select_render_view, select_top_tab_model, wait_for_editor_picture},
};
use crate::support::{
    Ctx, SecondaryWindow, WindowView,
    app::{pump, wait_until},
    driving,
    effects::Credit,
};
use pleochroma_cut::{
    EditorModel, MainWindow, MaterialReferenceModel, MaterialReferenceWindow, ViewportModel,
    harness_effects::judges::reference::{curves_problem, preview_problem, used_variant_problem},
    harness_routes::control::Control,
    harness_support,
};
use slint::{
    ComponentHandle, LogicalSize, Model, SharedString,
    platform::Key,
};
use std::time::Duration;
use uiprobe::AccessibleRole;

mod details;
mod editor_buttons;
mod preview_end;
mod stone_card;
mod table_checks;
use table_checks::{check_filters, check_scale, check_search, check_sort};

/// The view name used in findings.
const VIEW_NAME: &str = "MaterialReferenceWindow";
/// The material whose details page is checked: it has several color variants.
const DETAILED_MATERIAL: &str = "Sapphire";
/// How long a page or a variant may take to arrive.
const SETTLE: Duration = Duration::from_secs(10);
/// The filter chips with their `MaterialReferenceModel.filter` index.
const FILTERS: [(&str, i32); 5] = [
    ("Natural", 1),
    ("Synthetic", 2),
    ("Glass", 3),
    ("My Materials", 4),
    ("All", 0),
];
/// The window's default size.
const DEFAULT_SIZE: (f32, f32) = (1180.0, 780.0);
/// The window's minimum size.
const MIN_SIZE: (f32, f32) = (640.0, 480.0);
/// A window height at which the whole details page lies on screen, so each of its controls can
/// be pressed.
const TALL_HEIGHT: f32 = 2400.0;
/// A built-in material every build knows.
const KNOWN_MATERIAL: &str = "Diamond";

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "material_reference_stone_card",
            seed: existing_install,
            run: stone_card::run,
        },
        Scenario {
            name: "material_reference_window",
            seed: existing_install,
            run: reference_window,
        },
        Scenario {
            name: "material_reference_opens_the_material_editor",
            seed: existing_install,
            run: editor_buttons::run,
        },
        Scenario {
            name: "a_material_edit_ends_the_preview",
            seed: existing_install,
            run: preview_end::run,
        },
        Scenario {
            name: "the_rows_follow_a_real_switch_of_the_library",
            seed: existing_install,
            run: details::the_rows_follow_a_real_switch_of_the_library,
        },
        Scenario {
            name: "a_duplicated_preset_takes_nothing_from_the_designs_material",
            seed: existing_install,
            run: details::a_duplicated_preset_takes_nothing_from_the_designs_material,
        },
        Scenario {
            name: "a_duplicated_gem_is_saved_with_its_weight",
            seed: existing_install,
            run: details::a_duplicated_gem_is_saved_with_its_weight,
        },
        Scenario {
            name: "the_open_list_follows_the_library",
            seed: existing_install,
            run: details::the_open_list_follows_the_library,
        },
        Scenario {
            name: "the_page_is_built_while_the_library_is_held",
            seed: existing_install,
            run: details::the_page_is_built_while_the_library_is_held,
        },
        Scenario {
            name: "all_materials_returns_to_the_same_place",
            seed: existing_install,
            run: details::all_materials_returns_to_the_same_place,
        },
        Scenario {
            name: "the_chosen_material_is_in_view_when_the_window_opens",
            seed: existing_install,
            run: details::the_chosen_material_is_in_view_when_the_window_opens,
        },
        Scenario {
            name: "escape_closes_the_material_reference_from_the_details",
            seed: existing_install,
            run: details::escape_closes_the_material_reference_from_the_details,
        },
        Scenario {
            name: "a_color_saved_meanwhile_does_not_shift_the_choice",
            seed: existing_install,
            run: details::a_color_saved_meanwhile_does_not_shift_the_choice,
        },
    ]
}

/// Presses and releases `key` on `window`.
fn press_key(window: &slint::Window, key: Key) {
    driving::stroke_for(window, key, 200);
}

/// Sends Escape to `window`.
fn press_escape(window: &slint::Window) {
    press_key(window, Key::Escape);
}

/// The window, when it is open.
fn open_window() -> Option<MaterialReferenceWindow> {
    harness_support::material_reference_window()
}

/// `control`, looked for in the Material Reference window.
const fn in_reference(control: Control<'_>) -> Control<'_> {
    control.in_window(SecondaryWindow::MaterialReference)
}

/// The window's view.
fn window_view(window: &MaterialReferenceWindow) -> WindowView {
    WindowView::of(VIEW_NAME, window)
}

/// The number of table rows the window holds.
fn row_count(model: &MaterialReferenceModel<'_>) -> usize {
    model.get_rows().row_count()
}

/// The name of table row `index`.
fn row_name(model: &MaterialReferenceModel<'_>, index: usize) -> String {
    model
        .get_rows()
        .row_data(index)
        .map_or_default(|row| row.name.to_string())
}

/// The name of the selected row, empty when none is selected.
fn selected_name(model: &MaterialReferenceModel<'_>) -> String {
    usize::try_from(model.get_selected()).map_or_default(|index| row_name(model, index))
}

/// The count the filter chip `index` shows.
fn filter_count(model: &MaterialReferenceModel<'_>, index: i32) -> Option<usize> {
    let slot = usize::try_from(index).ok()?;
    let count = model.get_filter_counts().row_data(slot)?;
    usize::try_from(count).ok()
}

/// Sweeps the open window at its default and its minimum size, then restores the default.
fn sweep_window(ctx: &mut Ctx<'_>, window: &MaterialReferenceWindow, label: &str) {
    for (width, height) in [DEFAULT_SIZE, MIN_SIZE] {
        window.window().set_size(LogicalSize::new(width, height));
        pump(150);
        let view = window_view(window);
        ctx.sweep_view(&view, label);
    }
    window
        .window()
        .set_size(LogicalSize::new(DEFAULT_SIZE.0, DEFAULT_SIZE.1));
    pump(150);
}

/// Closes the window with Escape (the key the window answers); hides it when the key did not close
/// it, and says so in a finding. Returns whether Escape closed it.
fn close_with_escape(ctx: &mut Ctx<'_>, window: &MaterialReferenceWindow, check: &str) -> bool {
    // Escape reaches `MaterialReferenceModel.close`, whose handler hides the window.
    let credit = Credit::callback("MaterialReferenceModel.close");
    press_escape(window.window());
    let closed = open_window().is_none();
    credit.judge(closed);
    ctx.expect(
        closed,
        check,
        "Escape did not close the Material Reference window",
    );
    if !closed {
        // GAP: Escape is not handled; the window is hidden the way its close button would.
        let _ = window.hide();
        pump(200);
    }
    closed
}

/// Opens the window on `material` through the card's callback, waits for it and returns it.
fn open_on(ctx: &mut Ctx<'_>, ui: &MainWindow, material: &str) -> Option<MaterialReferenceWindow> {
    let credit = Credit::callback("EditorModel.open_material_reference");
    ui.global::<EditorModel>()
        .invoke_open_material_reference(material.into());
    let opened = ctx.wait_for(
        "the Material Reference window opens",
        Duration::from_secs(10),
        || open_window().is_some(),
    );
    credit.judge(opened);
    let window = open_window().filter(|_| opened)?;
    pump(300);
    Some(window)
}

/// Opens the window through the actual menu bar and its Material Reference row.
fn open_from_menu(ctx: &mut Ctx<'_>) -> Option<MaterialReferenceWindow> {
    let title = Control::named("Help")
        .role(AccessibleRole::Text)
        .inside_component("MenuBarItemBase");
    let row = Control::named("Material Reference...")
        .role(AccessibleRole::Text)
        .inside_component("MenuItemBase");
    // Slint's menu bar opens from the pointer-down handler on the label's parent.
    let help = match driving::pointer_press(ctx.app, title) {
        Ok(credit) => credit,
        Err(why) => {
            ctx.expect(false, "help-menu", why);
            return None;
        }
    };
    let app = &*ctx.app;
    let listed = crate::support::reach("the Help menu shows Material Reference", SETTLE, || {
        harness_support::open_popup(app.ui().window()).is_some()
            && !row.find_all(&app.main_view()).is_empty()
    });
    help.judge(listed.is_ok());
    if let Err(why) = listed {
        ctx.expect(false, "help-menu", why);
        return None;
    }
    let view = ctx.app.main_view();
    let rows = row.find_all(&view);
    let [item] = rows.as_slice() else {
        ctx.expect(false, "material-reference-menu-row", format!("the Help menu has {} matching rows", rows.len()));
        return None;
    };
    let ui = ctx.app.ui().clone_strong();
    let Some(at) = menu_item_position(ui.window(), item) else {
        ctx.expect(false, "material-reference-menu-row", "the Material Reference row is outside the open menu");
        return None;
    };
    let entry = Credit::pressed(&view.root, item);
    // Slint's menu highlights under the pointer and activates that row on Return.
    driving::send_pointer(ui.window(), at, None);
    press_key(ui.window(), Key::Return);
    let opened = ctx.wait_for("Help > Material Reference... opens the window", SETTLE, || {
        open_window().is_some_and(|window| window.window().is_visible())
    });
    entry.judge(opened);
    open_window().filter(|_| opened)
}

/// Converts the actual menu row's popup-relative position to the main window.
fn menu_item_position(window: &slint::Window, item: &uiprobe::ElementHandle) -> Option<(f32, f32)> {
    let menu = harness_support::open_popup(window)?;
    let (left, top, width, height) = menu.on_window();
    let origin = item.absolute_position();
    let size = item.size();
    let x = size.width.mul_add(0.5, origin.x);
    let y = size.height.mul_add(0.5, origin.y);
    let native = (x + menu.dx, y + menu.dy);
    (size.width > 0.0 && size.height > 0.0 && (left..left + width).contains(&native.0)
        && (top..top + height).contains(&native.1)).then_some(native)
}

/// Copy Table puts a tab-separated table on the (captured) clipboard.
fn check_copy(ctx: &mut Ctx<'_>, window: &MaterialReferenceWindow) {
    let model = window.global::<MaterialReferenceModel>();
    let _ = harness_support::take_clipboard_writes();
    let button = in_reference(Control::named("Copy Table"));
    let credit = ctx.press_or_drive(button, |_| model.invoke_copy_table());
    let mut copied: Vec<String> = Vec::new();
    let tabbed = wait_until(Duration::from_secs(3), || {
        copied.extend(harness_support::take_clipboard_writes());
        copied.iter().any(|text| text.contains('\t'))
    });
    if let Some(credit) = credit {
        credit
            .drives("MaterialReferenceModel.copy_table")
            .judge(tabbed);
    }
    ctx.expect(
        tabbed,
        "mr-copy-table",
        "Copy Table put no tab-separated text on the clipboard",
    );
}

/// Opens the details page of the selected row with its button; the callback only lets the later
/// checks run when the button does not navigate.
fn open_details(ctx: &mut Ctx<'_>, model: &MaterialReferenceModel<'_>, selected: &str) {
    let button = in_reference(Control::named("Open Details"));
    let credit = ctx.press_or_drive(button, |_| model.invoke_row_opened(model.get_selected()));
    let navigated = wait_until(SETTLE, || model.get_page() == 1);
    if let Some(credit) = credit {
        credit
            .drives("MaterialReferenceModel.row_opened")
            .judge(navigated);
    }
    if !ctx.expect(
        navigated,
        "mr-open-details-navigation",
        format!("pressing Open Details on {selected:?} did not show the details page"),
    ) {
        model.invoke_row_opened(model.get_selected());
        pump(400);
    }
}

/// The path of each curve of the spectrum card.
fn curves(model: &MaterialReferenceModel<'_>) -> Vec<String> {
    model
        .get_spectrum_series()
        .iter()
        .map(|ray| ray.path.to_string())
        .collect()
}

/// Transmission and back: every curve changes and returns.
fn check_spectrum(ctx: &mut Ctx<'_>, model: &MaterialReferenceModel<'_>) {
    let absorption = curves(model);
    let mut switched = false;
    for (label, transmission) in [("Transmission", true), ("Absorption", false)] {
        let segment = in_reference(Control::named(label));
        let mode = i32::from(transmission);
        let credit = ctx.press_or_drive(segment, |_| model.invoke_spectrum_mode(mode));
        pump(250);
        let problem = curves_problem(&absorption, &curves(model), transmission);
        switched |= transmission && problem.is_none();
        if let Some(credit) = credit {
            credit
                .drives("MaterialReferenceModel.spectrum_mode")
                .judge(switched && problem.is_none());
        }
        if let Some(why) = problem {
            ctx.expect(false, "mr-spectrum-mode", why);
        }
    }
}

/// Why the open design does not have a color variant of the detailed material.
fn variant_problem() -> Option<String> {
    let design = harness_support::editor_design();
    let material = design
        .as_ref()
        .and_then(|design| design.material.name.as_deref());
    let has_variant = design
        .as_ref()
        .is_some_and(|design| design.material.color_variant_override.is_some());
    used_variant_problem(material, has_variant, DETAILED_MATERIAL)
}

/// Selects the second color variant of the page and uses it for the design.
fn check_variants(ctx: &mut Ctx<'_>, model: &MaterialReferenceModel<'_>) {
    let listed = wait_until(SETTLE, || model.get_variant_rows().row_count() > 1);
    let second = listed.then(|| model.get_variant_rows().row_data(1)).flatten();
    let Some(key) = second.map(|row| row.key) else {
        ctx.expect(
            false,
            "mr-variant-selected",
            "the details page lists no second color variant",
        );
        return;
    };
    let credit = Credit::callback("MaterialReferenceModel.variant_selected");
    model.invoke_variant_selected(key.clone());
    let chosen = wait_until(SETTLE, || model.get_selected_variant() == key);
    credit.judge(chosen);
    ctx.expect(
        chosen,
        "mr-variant-selected",
        format!(
            "the page shows variant {:?} after {key:?} was chosen",
            model.get_selected_variant()
        ),
    );
    pump(250);
    let credit = Credit::callback("MaterialReferenceModel.use_variant");
    model.invoke_use_variant(key);
    let used = wait_until(SETTLE, || variant_problem().is_none());
    credit.judge(used);
    if !used && let Some(why) = variant_problem() {
        ctx.expect(false, "mr-variant-used", why);
    }
}

/// Back to the table keeps the selection.
fn check_back(ctx: &mut Ctx<'_>, model: &MaterialReferenceModel<'_>, selected: &str) {
    let button = in_reference(Control::named("All Materials"));
    let credit = ctx.press_or_drive(button, |_| model.invoke_back());
    pump(300);
    let returned = model.get_page() == 0;
    if let Some(credit) = credit {
        credit.drives("MaterialReferenceModel.back").judge(returned);
    }
    if !ctx.expect(
        returned,
        "mr-back",
        "All Materials did not return to the table page",
    ) {
        model.invoke_back();
        pump(300);
    }
    ctx.expect(
        selected_name(model) == selected,
        "mr-back-keeps-selection",
        format!(
            "the selection was {selected:?} before the details page and {:?} after Back",
            selected_name(model)
        ),
    );
    ctx.check_health("Material Reference back on the table");
}

/// The row of the detailed material: open it, the cards, spectrum mode, variants, back.
fn check_details(ctx: &mut Ctx<'_>, window: &MaterialReferenceWindow) {
    let model = window.global::<MaterialReferenceModel>();
    let Some(index) = (0..row_count(&model))
        .find(|&index| row_name(&model, index) == DETAILED_MATERIAL)
        .and_then(|index| i32::try_from(index).ok())
    else {
        ctx.expect(
            false,
            "mr-details-identity",
            format!("the table has no row called {DETAILED_MATERIAL}"),
        );
        return;
    };
    model.invoke_row_selected(index);
    pump(150);
    let selected = selected_name(&model);
    open_details(ctx, &model, &selected);
    ctx.expect(
        model.get_page() == 1,
        "mr-details-page",
        "opening a row did not show the details page",
    );
    // Tall enough for every card: a card below the fold is not in the view.
    window
        .window()
        .set_size(LogicalSize::new(DEFAULT_SIZE.0, TALL_HEIGHT));
    pump(150);
    let view = window_view(window);
    let titles = [
        "refractive index",
        "optics",
        "durability and cutting",
        "absorption spectrum",
        "color by direction and light",
        "color variants",
        "sources",
    ];
    let lower: Vec<String> = view.labels().iter().map(|l| l.to_lowercase()).collect();
    ctx.expect(
        !selected.is_empty()
            && lower
                .iter()
                .any(|label| label.contains(&selected.to_lowercase())),
        "mr-details-identity",
        format!("the details page does not show the selected material {selected:?}"),
    );
    for title in titles {
        ctx.expect(
            lower.iter().any(|label| label.contains(title)),
            "mr-details-card",
            format!("the details page of {selected:?} shows no {title:?} card"),
        );
    }
    ctx.expect(
        view.has("All Materials"),
        "mr-details-back-button",
        "the details page has no All Materials button",
    );
    ctx.check_health("Material Reference details page");
    sweep_window(ctx, window, "Material Reference, details page");

    // Spectrum mode, then back to the default.
    window
        .window()
        .set_size(LogicalSize::new(DEFAULT_SIZE.0, TALL_HEIGHT));
    pump(150);
    check_spectrum(ctx, &model);
    window
        .window()
        .set_size(LogicalSize::new(DEFAULT_SIZE.0, DEFAULT_SIZE.1));
    pump(150);
    sweep_window(ctx, window, "Material Reference, spectrum modes");

    check_variants(ctx, &model);
    ctx.check_health("Material Reference variant used for the design");
    check_back(ctx, &model, &selected);
}

/// Opens the window on a named material, then again on another one while it is open.
fn check_reopen(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let Some(window) = open_on(ctx, ui, KNOWN_MATERIAL) else {
        ctx.expect(
            false,
            "mr-reopen",
            "the window did not open again after Escape closed it",
        );
        return;
    };
    let model = window.global::<MaterialReferenceModel>();
    model.invoke_filter_chosen(0);
    model.set_query("".into());
    model.invoke_query_edited("".into());
    pump(250);
    let _ = open_on(ctx, ui, KNOWN_MATERIAL);
    ctx.expect(
        selected_name(&model) == KNOWN_MATERIAL,
        "mr-opens-selected",
        format!(
            "the window opened on {KNOWN_MATERIAL:?} selects {:?}",
            selected_name(&model)
        ),
    );
    // Opening it again, while open, selects the material asked for. It must not be the design's
    // own, so that Preview As has something to change.
    let own: SharedString = ui.global::<ViewportModel>().get_design_material_name();
    let other = (0..row_count(&model))
        .map(|index| row_name(&model, index))
        .find(|name| !name.is_empty() && name != KNOWN_MATERIAL && name != own.as_str())
        .unwrap_or_default();
    let _ = open_on(ctx, ui, &other);
    ctx.expect(
        selected_name(&model) == other,
        "mr-reopen-selects",
        format!(
            "opening the open window on {other:?} selects {:?}",
            selected_name(&model)
        ),
    );
    // Preview As is view only: it must leave the design alone and the window open (the design's
    // tiers, dirty flag and undo state, the selection and the window's visibility are compared
    // before and after).
    let editor = ui.global::<EditorModel>();
    let design_before = (
        super::editor::tier_signature(ui),
        editor.get_is_dirty(),
        editor.get_can_undo(),
    );
    let credit = Credit::callback("MaterialReferenceModel.preview_as");
    model.invoke_preview_as(other.as_str().into());
    pump(400);
    let problem = preview_problem(
        ui.global::<ViewportModel>().get_previewing(),
        &harness_support::render_material().unwrap_or_default(),
        &other,
    );
    credit.judge(problem.is_none());
    if let Some(why) = problem {
        ctx.expect(false, "mr-preview-as-shows", why);
    }
    ctx.expect(
        design_before
            == (
                super::editor::tier_signature(ui),
                editor.get_is_dirty(),
                editor.get_can_undo(),
            ),
        "mr-preview-as-keeps-design",
        "Preview As changed the design, its dirty flag or its undo history",
    );
    ctx.expect(
        window.window().is_visible() && selected_name(&model) == other,
        "mr-preview-as-keeps-window",
        "Preview As closed the window or changed its selection",
    );
    ctx.check_health("Material Reference, Preview As");
    close_with_escape(ctx, &window, "mr-final-escape");
}

/// The window's whole journey.
fn reference_window(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    ctx.wait_for(
        "the new design's first solve ends",
        Duration::from_secs(30),
        || !editor.get_solve_running(),
    );
    select_top_tab_model(ctx.app, 0);
    select_render_view(ctx.app, 0);
    // With a library design on the picture, Preview As and Use for Design take another way.
    if !ctx.expect(
        wait_for_editor_picture(ctx.app),
        "editor-picture",
        "the picture did not become the editor's design within 10 s",
    ) {
        return;
    }

    let Some(window) = open_from_menu(ctx) else {
        ctx.expect(
            false,
            "mr-window-opens",
            "the Material Reference window did not open",
        );
        return;
    };
    let model = window.global::<MaterialReferenceModel>();
    ctx.expect(
        row_count(&model) >= 40,
        "mr-built-in-rows",
        format!(
            "the table holds {} row(s), expected the 40 built-ins at least",
            row_count(&model)
        ),
    );
    ctx.expect(
        model.get_page() == 0,
        "mr-opens-on-table",
        "the window did not open on the table page",
    );
    ctx.check_health("Material Reference table");
    sweep_window(ctx, &window, "Material Reference, table");

    check_sort(ctx, &window);
    check_filters(ctx, &window);
    check_search(ctx, &window);
    check_scale(ctx, &window);
    check_copy(ctx, &window);
    check_details(ctx, &window);

    if close_with_escape(ctx, &window, "mr-escape") {
        check_reopen(ctx, &ui);
    }
    ctx.check_health("Material Reference closed");
}
