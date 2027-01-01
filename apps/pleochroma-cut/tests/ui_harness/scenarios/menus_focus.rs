//! Scenarios: the menus and the focus of the desktop window,
//! driven in the real window.
//!
//! - the library list's keyboard cursor scrolls into view; the File menu (a `PopupWindow`)
//!   opens and an item activates.
//! - Down and Enter on an empty material table open nothing; a palette closed by a plain
//!   `open = false` releases the typing flag; the ray toggles of the spectrum card change the
//!   band rows; closing one overlay under another keeps the focus of the one still up; Tab and
//!   Shift+Tab reach every text field of the form and never leave the dialog.

use super::{
    Scenario,
    editor::{Card, open_new_design_dialog, show_edit_tab, template_design},
    existing_install,
};
use crate::support::{
    Ctx, SecondaryWindow, WindowView,
    app::{DEFAULT_SIZE, pump},
    driving::{press, stroke},
    library_designs,
    waits::WORKER,
};
use pleochroma_cut::{
    BandRow, BatchModel, CommandPaletteModel, DiagramItem, EditorModel,
    KeyboardHolder, LibraryModel, MainWindow, MaterialReferenceModel, PaletteRow, RawTextModel,
    ShortcutsModel, SpectrumRay, TemplateGalleryModel,
    harness_effects::judges::tab_walk::{Field, Stop, Walk, walk_problems},
    harness_routes::control::Control,
    harness_support,
};
use slint::{
    ComponentHandle, LogicalPosition, Model, ModelRc, SharedString, VecModel,
    platform::{Key, PointerEventButton, WindowEvent},
};
use std::time::Duration;
use uiprobe::{AccessibleRole, ElementHandle};

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "every_row_of_the_palette_is_shown_whole",
            seed: existing_install,
            run: every_row_of_the_palette_is_shown_whole,
        },
        Scenario {
            name: "library_cursor_scrolls_into_view",
            seed: existing_install,
            run: library_cursor_scrolls_into_view,
        },
        Scenario {
            name: "file_menu_opens_and_activates",
            seed: existing_install,
            run: file_menu_opens_and_activates,
        },
        Scenario {
            name: "empty_material_table_opens_nothing",
            seed: existing_install,
            run: empty_material_table_opens_nothing,
        },
        Scenario {
            name: "palette_closed_by_open_false_releases_typing",
            seed: existing_install,
            run: palette_close_releases_typing,
        },
        Scenario {
            name: "closing_one_overlay_keeps_the_other_focus",
            seed: existing_install,
            run: closing_one_overlay_keeps_the_other_focus,
        },
        Scenario {
            name: "tab_walks_the_new_design_form",
            seed: existing_install,
            run: tab_walks_the_new_design_form,
        },
        Scenario {
            name: "tab_walks_the_metadata_form",
            seed: existing_install,
            run: tab_walks_the_metadata_form,
        },
        Scenario {
            name: "ray_toggles_change_the_band_rows",
            seed: existing_install,
            run: ray_toggles_change_the_band_rows,
        },
    ]
}

/// Sixty rows, the cursor moved down forty times by the arrow keys: the
/// cursor row is instantiated and lies inside the window. Fails when the list does not scroll
/// to the cursor, so the row sits far below the view (or is not built at all).
fn library_cursor_scrolls_into_view(ctx: &mut Ctx<'_>) {
    // A seeded library makes the start-up load observable before the test rows replace it; the
    // missing-preview offer it opens is dismissed first so no modal backdrop swallows the press.
    if !ctx.relaunch_with_library_offered(&library_designs()) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let batch = ui.global::<BatchModel>();
    if !ctx.wait_for(
        "the missing-preview offer opens",
        Duration::from_secs(10),
        || batch.get_preview_visible() || batch.get_preview_confirming(),
    ) {
        return;
    }
    batch.invoke_preview_dismiss_offer();
    if !ctx.wait_for("the offer gives the library list its window back", WORKER, || {
        !batch.get_preview_visible() && !batch.get_preview_confirming() && ui.get_open_dialog().is_empty()
    }) {
        return;
    }
    let library = ui.global::<LibraryModel>();
    if library.get_panel_collapsed() {
        let expand = Control::named("Show the Library List");
        if let Some(credit) = ctx.press_or_drive(expand, |_| library.set_panel_collapsed(false)) {
            credit.judge(!library.get_panel_collapsed());
        }
    }
    let rows: Vec<DiagramItem> = (0..60)
        .map(|i| DiagramItem {
            id: i + 1,
            title: format!("Cursor Row {i:02}").into(),
            ..DiagramItem::default()
        })
        .collect();
    library.set_diagram_list(ModelRc::new(VecModel::from(rows)));
    pump(150);
    // The testing backend lays out only when asked: nudge the height by one pixel and back.
    let window = ui.window();
    let size = window.size().to_logical(window.scale_factor());
    window.set_size(slint::LogicalSize::new(size.width, size.height + 1.0));
    pump(50);
    window.set_size(size);
    pump(100);
    let first = ctx.app.main_view().elements().into_iter().find(|e| {
        e.accessible_role() == Some(AccessibleRole::ListItem)
            && e.accessible_label()
                .is_some_and(|l| l.starts_with("Cursor Row 00"))
    });
    let Some(first) = first else {
        ctx.expect(
            false,
            "cursor-rows-built",
            "the library list built no row for the test rows",
        );
        return;
    };
    // Focus the list's key scope with a press that is released away from the row, so no click
    // selects a design.
    let origin = first.absolute_position();
    let size = first.size();
    let on = LogicalPosition::new(origin.x + size.width / 2.0, origin.y + size.height / 2.0);
    let away = LogicalPosition::new(1.0, 1.0);
    window.dispatch_event(WindowEvent::PointerMoved { position: on });
    window.dispatch_event(WindowEvent::PointerPressed {
        position: on,
        button: PointerEventButton::Left,
    });
    window.dispatch_event(WindowEvent::PointerMoved { position: away });
    window.dispatch_event(WindowEvent::PointerReleased {
        position: away,
        button: PointerEventButton::Left,
    });
    pump(100);
    for _ in 0..40 {
        stroke(ui.window(), Key::DownArrow);
    }
    pump(200);
    let height = ctx.app.main_view().size.1;
    let cursor = ctx.app.main_view().elements().into_iter().find(|e| {
        e.accessible_role() == Some(AccessibleRole::ListItem)
            && e.accessible_label()
                .is_some_and(|l| l.starts_with("Cursor Row 39"))
    });
    let inside = cursor.is_some_and(|row| {
        let at = row.absolute_position();
        at.y >= 0.0 && at.y + row.size().height <= height
    });
    ctx.expect(
        inside,
        "cursor-row-in-view",
        "after forty Down presses the cursor row (39) is not inside the window: the list did not scroll to it",
    );
    library.set_diagram_list(ModelRc::new(VecModel::default()));
    pump(100);
}

/// The File menu is a window-level popup now. The File button opens it
/// and its New Design... item opens the New Design dialog.
fn file_menu_opens_and_activates(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    editor.set_new_dialog_open(false);
    pump(100);
    let file = match press(ctx.app, Control::named("File")) {
        Ok(credit) => Some(credit),
        Err(why) => {
            ctx.expect(
                false,
                "file-button",
                format!("the command bar has no File button: {why}"),
            );
            None
        }
    };
    pump(200);
    let listed = ctx.app.main_view().has("New Design...");
    ctx.expect(
        listed,
        "file-menu-lists-items",
        "the File menu did not list New Design... after the File button was pressed",
    );
    if let Some(credit) = file {
        credit.judge(listed && ctx.app.main_view().has("File Menu"));
    }
    // The empty editor has a card of the same name: the entry is taken from the menu.
    let item = Control::named("New Design...").inside_labelled("File Menu");
    match press(ctx.app, item) {
        Ok(credit) => {
            pump(200);
            let open = editor.get_new_dialog_open();
            ctx.expect(
                open,
                "file-menu-item-activates",
                "New Design... in the File menu did not open the New Design dialog",
            );
            credit.judge(open);
        }
        Err(why) => {
            ctx.expect(false, "file-menu-item-activates", why);
        }
    }
    editor.set_new_dialog_open(false);
    pump(100);
    ctx.check_health("File menu popup");
}

/// No row is selected in an empty result list, so Down and Enter open
/// nothing. Fails when Down selects row 0 of no rows.
fn empty_material_table_opens_nothing(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    ui.global::<EditorModel>()
        .invoke_open_material_reference("".into());
    let opened = ctx.wait_for(
        "the Material Reference window opens",
        Duration::from_secs(10),
        || harness_support::material_reference_window().is_some(),
    );
    let Some(window) = harness_support::material_reference_window().filter(|_| opened) else {
        return;
    };
    let model = window.global::<MaterialReferenceModel>();
    model.set_query("zzzzqq".into());
    model.invoke_query_edited("zzzzqq".into());
    let empty = ctx.wait_for(
        "the search finds no material",
        Duration::from_secs(10),
        || model.get_rows().row_count() == 0,
    );
    if !empty {
        return;
    }
    pump(200);
    stroke(window.window(), Key::DownArrow);
    stroke(window.window(), Key::Return);
    ctx.expect(
        model.get_selected() == -1 && model.get_page() == 0,
        "empty-table-selects-nothing",
        format!(
            "Down and Enter on an empty table left row {} selected on page {}",
            model.get_selected(),
            model.get_page()
        ),
    );
    model.invoke_close();
    pump(150);
}

/// The label of the palette's row for `row`.
fn palette_label(row: &PaletteRow) -> String {
    if row.reason.is_empty() {
        row.title.to_string()
    } else {
        format!("{}. Not available: {}", row.title, row.reason)
    }
}

/// The distances of the palette row labelled `label` to the top and bottom edge of its list.
fn palette_gaps(ctx: &Ctx<'_>, label: &str) -> Option<(f32, f32)> {
    let view = ctx.app.main_view();
    let list = view.by_label("Matching Commands").into_iter().next()?;
    let row = view
        .by_label(label)
        .into_iter()
        .find(|element| element.accessible_role() == Some(AccessibleRole::ListItem))?;
    let above = row.absolute_position().y - list.absolute_position().y;
    Some((above, list.size().height - above - row.size().height))
}

/// The wired palette shows its rows whole: with one result 4 px are left above and below,
/// and the same stands at both ends of the full list.
fn every_row_of_the_palette_is_shown_whole(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let palette = ui.global::<CommandPaletteModel>();
    let four = |gap: f32| (gap - 4.0).abs() < 0.5;
    palette.invoke_open_palette();
    pump(400);
    let titles: Vec<_> = palette.get_rows().iter().map(|row| row.title).collect();
    let single = titles.into_iter().find(|title| {
        palette.set_query(title.clone());
        pump(150);
        palette.get_rows().row_count() == 1
    });
    let Some(row) = single.and_then(|_| palette.get_rows().row_data(0)) else {
        ctx.expect(false, "palette-one-result", "no title is a query with one result");
        return;
    };
    let gaps = palette_gaps(ctx, &palette_label(&row));
    ctx.expect(
        gaps.is_some_and(|(above, below)| four(above) && four(below)),
        "palette-one-row-whole",
        format!("the gaps of the only row are {gaps:?}"),
    );

    palette.set_query("".into());
    pump(300);
    for (key, last) in [("End", true), ("Home", false)] {
        ctx.press(key);
        pump(300);
        let rows = palette.get_rows();
        let index = if last { rows.row_count().saturating_sub(1) } else { 0 };
        let gaps = rows
            .row_data(index)
            .and_then(|row| palette_gaps(ctx, &palette_label(&row)));
        ctx.expect(
            gaps.is_some_and(|(above, below)| four(if last { below } else { above })),
            "palette-end-row-whole",
            format!("{key}: the gaps of the row are {gaps:?}"),
        );
    }
    palette.invoke_close_palette();
    pump(200);
}

/// The palette closed by a plain write of `open` releases the typing
/// flag its search field held (the removed field cannot report the lost focus itself).
fn palette_close_releases_typing(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let palette = ui.global::<CommandPaletteModel>();
    let typing = || {
        matches!(
            harness_support::keyboard_holder(ui.window()),
            KeyboardHolder::Line | KeyboardHolder::Text
        )
    };
    palette.invoke_open_palette();
    pump(400);
    if !ctx.expect(
        typing(),
        "palette-holds-typing",
        "the open palette's search field does not have the keyboard (precondition)",
    ) {
        palette.set_open(false);
        return;
    }
    palette.set_open(false);
    pump(300);
    ctx.expect(
        !typing(),
        "palette-close-releases-typing",
        "closing the palette by `open = false` left a text field with the keyboard",
    );
}

/// Edit as Text is open and the shortcuts overlay opens over it; closing
/// the text dialog must not hand the keyboard to the main window under the overlay, so Escape
/// still closes the overlay.
fn closing_one_overlay_keeps_the_other_focus(ctx: &mut Ctx<'_>) {
    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let raw = ui.global::<RawTextModel>();
    raw.invoke_open();
    let ready = ctx.wait_for(
        "Edit as Text shows the text",
        Duration::from_secs(30),
        || raw.get_is_open() && !raw.get_busy() && !raw.get_text().is_empty(),
    );
    if !ready {
        return;
    }
    let shortcuts = ui.global::<ShortcutsModel>();
    shortcuts.set_open(true);
    pump(300);
    raw.invoke_close();
    pump(300);
    ctx.press("Escape");
    pump(200);
    ctx.expect(
        !shortcuts.get_open(),
        "overlay-keeps-focus",
        "closing Edit as Text moved the keyboard away from the shortcuts overlay: Escape did not close it",
    );
    shortcuts.set_open(false);
    pump(100);
}

/// The text fields below the dialog `component`.
fn dialog_inputs(ui: &MainWindow, component: &str) -> Vec<ElementHandle> {
    WindowView::of("MainWindow", ui)
        .root
        .query_descendants()
        .match_inherits(component)
        .find_all()
        .iter()
        .flat_map(|dialog| dialog.query_descendants().find_all())
        .filter(|e| e.accessible_role() == Some(AccessibleRole::TextInput))
        .collect()
}

/// The name of a text field.
fn field_label(element: &ElementHandle) -> String {
    element
        .accessible_label()
        .map_or_default(|label| label.to_string())
}

/// Every visible text field of the main window; `inside` marks those of the dialog `component`.
fn fields(ctx: &Ctx<'_>, component: &str) -> Vec<Field> {
    let dialog: Vec<_> = dialog_inputs(ctx.app.ui(), component)
        .iter()
        .map(|e| (field_label(e), e.absolute_position()))
        .collect();
    ctx.app
        .main_view()
        .elements()
        .into_iter()
        .filter(|e| e.accessible_role() == Some(AccessibleRole::TextInput))
        .map(|e| {
            let label = field_label(&e);
            let at = e.absolute_position();
            let inside = dialog
                .iter()
                .any(|(name, place)| *name == label && *place == at);
            Field {
                value: e
                    .accessible_value()
                    .map_or_default(|value| value.to_string()),
                label,
                inside,
            }
        })
        .collect()
}

/// One round with `key` through the dialog `component`, which has just opened or been walked
/// round: at most 200 presses, until the dialog itself has the keyboard again or has lost it.
fn walk_dialog(ctx: &Ctx<'_>, component: &str, key: &SharedString) -> Walk {
    let ui = ctx.app.ui().clone_strong();
    let window = ui.window();
    let home = harness_support::focus_path(window);
    let mut walk = Walk {
        stops: Vec::new(),
        came_home: false,
    };
    for _ in 0..200 {
        stroke(window, key.clone());
        let path = harness_support::focus_path(window);
        if path == home {
            walk.came_home = true;
            break;
        }
        let mut stop = Stop {
            path,
            before: Vec::new(),
            after: Vec::new(),
        };
        if matches!(
            harness_support::keyboard_holder(window),
            KeyboardHolder::Line | KeyboardHolder::Text
        ) {
            stop.before = fields(ctx, component);
            // Tab may select the whole text: a digit typed over an equal one would look like
            // no change.
            stroke(window, Key::End);
            stroke(window, "7");
            stop.after = fields(ctx, component);
        }
        let left = !stop.path.iter().any(|part| *part == component);
        walk.stops.push(stop);
        if left {
            break;
        }
    }
    walk
}

/// A round in each direction through the dialog `component`; the second is not started when the
/// first left the dialog.
fn expect_round(ctx: &mut Ctx<'_>, component: &str) {
    let names: Vec<String> = dialog_inputs(ctx.app.ui(), component)
        .iter()
        .filter(|e| e.accessible_enabled() != Some(false))
        .map(field_label)
        .collect();
    for (key, name) in [
        (SharedString::from(Key::Tab), "Tab"),
        (SharedString::from(Key::Backtab), "Shift+Tab"),
    ] {
        let walk = walk_dialog(ctx, component, &key);
        let left = walk
            .stops
            .iter()
            .any(|stop| !stop.path.iter().any(|part| *part == component));
        for (check, text) in walk_problems(component, name, &names, &walk) {
            ctx.expect(false, check, text);
        }
        if left {
            break;
        }
    }
}

/// Tab and Shift+Tab reach every text field of the form and never leave the dialog.
fn tab_walks_the_new_design_form(ctx: &mut Ctx<'_>) {
    // A field that is scrolled out is not in the element tree.
    ctx.app.set_size(1366, 3200);
    walk_the_new_design_form(ctx);
    ctx.app.set_size(DEFAULT_SIZE.0, DEFAULT_SIZE.1);
}

/// The walk of the New Design form, on its blank design, which has several fields.
fn walk_the_new_design_form(ctx: &mut Ctx<'_>) {
    if let Err(why) = open_new_design_dialog(ctx.app) {
        ctx.expect(false, "new-design-dialog", why);
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    let Some(card) = ui.global::<TemplateGalleryModel>().get_blank().row_data(0) else {
        ctx.expect(false, "new-design-card", "the gallery has no blank design");
        return;
    };
    let label = if card.shape.is_empty() {
        card.name.to_string()
    } else {
        format!("{}, {}", card.name, card.shape)
    };
    let blank = Control::named(&label)
        .role(AccessibleRole::RadioButton)
        .inside_component("NewDesignDialog");
    let credit = match press(ctx.app, blank) {
        Ok(credit) => credit,
        Err(why) => {
            ctx.expect(false, "new-design-card", why);
            return;
        }
    };
    let chosen = ctx.wait_for("the blank design is chosen", WORKER, || {
        editor.get_new_template_index() == 0
    });
    credit.judge(chosen);
    if !chosen {
        return;
    }
    expect_round(ctx, "NewDesignDialog");
    ctx.press("Escape");
    pump(150);
    ctx.expect(
        !editor.get_new_dialog_open(),
        "new-design-closes",
        "Escape did not close the New Design dialog",
    );
}

/// Tab and Shift+Tab reach every text field of the form and never leave the dialog.
fn tab_walks_the_metadata_form(ctx: &mut Ctx<'_>) {
    if !ctx.relaunch_with_library(&library_designs()) {
        return;
    }
    ctx.app.set_size(1366, 3200);
    walk_the_metadata_form(ctx);
    ctx.app.set_size(DEFAULT_SIZE.0, DEFAULT_SIZE.1);
}

/// The walk of the metadata editor over the first library design, closed with Cancel and
/// Discard.
fn walk_the_metadata_form(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    if !open_metadata_for_walk(ctx, &ui) {
        return;
    }
    expect_round(ctx, "MetadataEditorDialog");
    let library = ui.global::<LibraryModel>();
    let cancel = Control::named("Cancel").inside_component("MetadataEditorDialog");
    let cancel = match press(ctx.app, cancel) {
        Ok(credit) => credit,
        Err(why) => {
            ctx.expect(false, "metadata-closes", why);
            return;
        }
    };
    let discard = Control::named("Discard").inside_component("ConfirmActionDialog");
    let discard = match press(ctx.app, discard) {
        Ok(credit) => credit,
        Err(why) => {
            cancel.failed();
            ctx.expect(false, "metadata-closes", why);
            return;
        }
    };
    let closed = ctx.wait_for("the metadata editor closes", WORKER, || {
        !library.get_metadata_editor_open()
    });
    cancel.judge(closed);
    discard.judge(closed);
}

/// Lets the selected library design and the editor's automatic open settle behind the form.
fn open_metadata_for_walk(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    const FIELDS: [&str; 8] = [
        "Title:", "Designer:", "Facet Count:", "L/W Ratio:",
        "H/W Ratio:", "C/W Ratio:", "P/W Ratio:", "Volume (Vol/W³):",
    ];
    let library = ui.global::<LibraryModel>();
    let editor = ui.global::<EditorModel>();
    let Some(row) = library.get_diagram_list().row_data(0) else {
        return ctx.expect(false, "metadata-editor", "the library lists no design");
    };
    library.invoke_select_diagram(row.id);
    if !ctx.wait_for("the selected design and its editor have loaded", WORKER, || {
        library.get_selected_entry_id() == row.id
            && library.get_detail_geometry_ready()
            && editor.get_has_design()
            && editor.get_design_title() == row.title
            && !editor.get_solve_running()
    }) {
        return false;
    }
    library.invoke_open_metadata_editor();
    ctx.wait_for("the complete metadata form has the keyboard", WORKER, || {
        if !library.get_metadata_editor_open() || library.get_metadata_editor_seed().id != row.id {
            return false;
        }
        let fields = dialog_inputs(ui, "MetadataEditorDialog");
        FIELDS.iter().all(|label| fields.iter().any(|field| {
            field.accessible_label().as_deref() == Some(*label)
                && field.accessible_enabled() != Some(false) && field.size().height > 0.0
        })) && harness_support::focus_path(ui.window()).iter().any(|name| name == "MetadataEditorDialog")
    })
}

/// The number of labels of `view` equal to `text`.
fn label_count(view: &WindowView, text: &str) -> usize {
    view.labels().iter().filter(|l| l.as_str() == text).count()
}

/// A spectrum ray with one band at `center`.
fn seeded_ray(label: &str, ink: i32, center: &str) -> SpectrumRay {
    SpectrumRay {
        label: label.into(),
        ink,
        bands: ModelRc::new(VecModel::from(vec![BandRow {
            ray: label.into(),
            center: center.into(),
            width: "40 nm".into(),
            peak: "0.8".into(),
            shape: "Gaussian".into(),
        }])),
        ..SpectrumRay::default()
    }
}

/// A ray chip hides its ray's band rows. A seeded material shows two
/// rays with a band each; with the Bands table open, turning ray 0 off removes the label of its
/// band. Fails when the table lists every band whatever the chips say.
fn ray_toggles_change_the_band_rows(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    ui.global::<EditorModel>()
        .invoke_open_material_reference("".into());
    let opened = ctx.wait_for(
        "the Material Reference window opens",
        Duration::from_secs(10),
        || harness_support::material_reference_window().is_some(),
    );
    let Some(window) = harness_support::material_reference_window().filter(|_| opened) else {
        return;
    };
    pump(300);
    window
        .window()
        .set_size(slint::LogicalSize::new(1400.0, 2000.0));
    let model = window.global::<MaterialReferenceModel>();
    if !ctx.expect(
        model.get_rows().row_count() > 0,
        "reference-rows",
        "the material table lists no row",
    ) {
        model.invoke_close();
        return;
    }
    model.invoke_row_opened(0);
    // The page arrives from a worker.
    if !ctx.wait_for("the material's page arrives", Duration::from_secs(10), || {
        model.get_page() == 1
    }) {
        model.invoke_close();
        return;
    }
    pump(300);
    // A material with two rays and one band each is seeded, so the check never depends on which
    // built-in material has bands; the card draws what the model holds.
    model.set_spectrum_series(ModelRc::new(VecModel::from(vec![
        seeded_ray("Ray One", 0, "611 nm"),
        seeded_ray("Ray Two", 1, "522 nm"),
    ])));
    pump(300);
    let bands = Control::named("Bands...").in_window(SecondaryWindow::MaterialReference);
    let bands = match press(ctx.app, bands) {
        Ok(credit) => credit,
        Err(why) => {
            ctx.expect(
                false,
                "bands-button",
                format!("the spectrum card shows no Bands... button: {why}"),
            );
            model.invoke_close();
            return;
        }
    };
    let center = "611 nm".to_owned();
    let series = seeded_ray("Ray One", 0, "611 nm");
    let view = WindowView::of("MaterialReferenceWindow", &window);
    let shown = label_count(&view, &center);
    ctx.expect(
        shown >= 1,
        "band-row-listed",
        "the open Bands table did not list the band of ray 0",
    );
    bands.judge(shown >= 1);
    let ray_toggle =
        Control::named(series.label.as_str()).in_window(SecondaryWindow::MaterialReference);
    let toggled = press(ctx.app, ray_toggle);
    let after = label_count(&WindowView::of("MaterialReferenceWindow", &window), &center);
    let refused = match toggled {
        Ok(credit) => {
            credit.judge(after < shown);
            String::new()
        }
        Err(why) => why,
    };
    ctx.expect(
        refused.is_empty() && after < shown,
        "ray-off-hides-its-bands",
        format!(
            "turning ray 0 off left {after} of {shown} label(s) of its band {center:?} {refused}"
        ),
    );
    model.invoke_close();
    pump(150);
    ctx.wait_for(
        "the Material Reference window closes",
        Duration::from_secs(5),
        || harness_support::material_reference_window().is_none(),
    );
}
