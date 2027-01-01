//! Scenarios: shared controls, driven in the real window: the color-conflict question that cannot
//! be dismissed, Reset Filters and the header's filter indicator, the header Import button and
//! Escape in the Diagram view.

use super::{
    Scenario,
    dialogs::press_last_or_report,
    drag_gestures::{move_to, press_at, release_at},
    editor::{Card, open_new_design_dialog, template_design},
    existing_install,
};
use crate::support::{Control, Ctx, WindowView, app::pump, driving, effects::Credit};
use pleochroma_cut::{
    harness_routes::control::Control as RouteControl,
    EditorModel, GuideModel, ImportStage, LibraryModel, MainWindow, ManipulateModel,
    ParametersModel, PhysicscolorModel, SolidPreviewModel, harness_support,
};
use pleochroma_editor::long_jobs::LongJob;
use slint::{ComponentHandle, platform::Key};
use uiprobe::{AccessibleRole, ElementHandle};

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "shared_controls_color_conflict",
            seed: existing_install,
            run: color_conflict_cannot_be_dismissed,
        },
        Scenario {
            name: "shared_controls_filters_and_import",
            seed: existing_install,
            run: reset_filters_and_header_import,
        },
        Scenario {
            name: "shared_controls_new_design_whole_numbers",
            seed: existing_install,
            run: new_design_needs_whole_numbers,
        },
        Scenario {
            name: "shared_controls_diagram_escape",
            seed: existing_install,
            run: escape_in_the_diagram_view,
        },
    ]
}

fn has_label(view: &WindowView, label: &str) -> bool {
    view.labels().iter().any(|text| text == label)
}

/// Escape and a click on the backdrop leave the "Which Color Should
/// Stay?" question open with its recipe pending; "Use Edited Color" answers it once.
fn color_conflict_cannot_be_dismissed(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let model = ui.global::<PhysicscolorModel>();
    model.set_ui_enabled(true);
    model.set_color_conflict_name("Harness Stone".into());
    pump(200);
    let view = ctx.app.main_view();
    if !ctx.expect(
        has_label(&view, "Use Edited Color"),
        "conflict-shown",
        "the color-conflict question is not on screen",
    ) {
        return;
    }
    ctx.expect(
        !has_label(&view, "Cancel"),
        "conflict-no-cancel",
        "the color-conflict question offers a Cancel button",
    );
    // The close button and the Cancel button both carry this hint.
    let closing = view.controls().iter().any(|control| {
        control
            .handle
            .accessible_description()
            .is_some_and(|text| text.starts_with("Close this question and change nothing"))
    });
    ctx.expect(
        !closing,
        "conflict-no-closing-control",
        "the color-conflict question offers a control that closes it unanswered",
    );
    ctx.press("Escape");
    pump(200);
    ctx.expect(
        model.get_color_conflict_name() == "Harness Stone"
            && has_label(&ctx.app.main_view(), "Use Edited Color"),
        "conflict-escape",
        "Escape answered the color-conflict question",
    );
    driving::click_at(ui.window(), 4.0, 4.0);
    ctx.expect(
        model.get_color_conflict_name() == "Harness Stone"
            && has_label(&ctx.app.main_view(), "Use Edited Color"),
        "conflict-backdrop",
        "a click on the backdrop answered the color-conflict question",
    );
    ctx.sweep_main_at_sizes("color-conflict question");
    if let Some(answer) = press_last_or_report(ctx, &["Use Edited Color"], "conflict-answer") {
        pump(200);
        answer.judge(ctx.expect(
            model.get_color_conflict_name().is_empty(),
            "conflict-answer",
            "Use Edited Color did not close the question",
        ));
    }
    ctx.check_health("color-conflict question");
}

fn import_button(view: &WindowView) -> Option<Control> {
    view.controls()
        .into_iter()
        .find(|c| c.role == AccessibleRole::Button && c.label == "Import")
}

/// Presses `control` in the main window; the finding `check` when it cannot be pressed.
fn press_or_report(ctx: &mut Ctx<'_>, control: RouteControl<'_>, check: &'static str) -> Option<Credit> {
    match driving::press(ctx.app, control) {
        Ok(credit) => Some(credit),
        Err(why) => {
            ctx.expect(false, check, why);
            None
        }
    }
}

/// A tag chip counts as an active filter in the header, Reset Filters
/// clears it (the indicator goes off), and the header Import button is enabled when the guide
/// allows file operations.
fn reset_filters_and_header_import(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let library = ui.global::<LibraryModel>();
    ctx.expect(
        import_button(&ctx.app.main_view()).is_some_and(|c| c.enabled),
        "header-import-enabled",
        "the header Import button is missing or disabled with no guide lock",
    );
    // A running guide step that does not allow file operations (no steps: every flag is off)
    // locks the header Import button, as it locks the empty state's cards.
    let guide = ui.global::<GuideModel>();
    guide.set_open(true);
    pump(200);
    ctx.expect(
        import_button(&ctx.app.main_view()).is_none_or(|c| !c.enabled),
        "header-import-guide-lock",
        "the header Import button stays enabled while the guide locks file operations",
    );
    guide.set_open(false);
    pump(200);
    // The Import dialog follows the import itself: unrelated library work (`is_busy`) neither
    // dismisses it nor disables its pickers; only the import's stage shows the progress.
    // The header's Import button opens it; the empty state's "Import a Folder" card also starts
    // with "Import" but opens a folder picker instead, so the header control is pressed.
    let import = press_or_report(
        ctx,
        RouteControl::named("Import").role(AccessibleRole::Button),
        "control-missing",
    );
    pump(200);
    let opened = ctx.expect(
        has_label(&ctx.app.main_view(), "Choose File..."),
        "import-popup-open",
        "the Import dialog did not open from the header button",
    );
    if let Some(import) = import {
        import.judge(opened);
    }
    library.set_is_busy(true);
    pump(200);
    let view = ctx.app.main_view();
    ctx.expect(
        has_label(&view, "Choose File...") && !has_label(&view, "Importing..."),
        "import-popup-unrelated-busy",
        "unrelated library work dismissed or locked the Import dialog",
    );
    library.set_is_busy(false);
    let held = harness_support::hold_long_job(&ui, LongJob::LibraryImport);
    library.set_import_stage(ImportStage::Importing);
    pump(200);
    ctx.expect(
        has_label(&ctx.app.main_view(), "Importing..."),
        "import-popup-running",
        "the Import dialog does not show a running import",
    );
    drop(held);
    library.set_import_stage(ImportStage::Idle);
    ctx.press("Escape");
    pump(200);
    ctx.expect(
        !library.get_import_open(),
        "import-dialog-closed",
        "Escape did not close the Import dialog",
    );
    ctx.expect(
        !has_label(&ctx.app.main_view(), "Filters (A Filter Is On)"),
        "filters-start-clear",
        "the header reports a filter before any is set",
    );
    // The filter panel is taller than the default window lets it show: make the window tall so
    // Reset Filters, near the panel's foot, is not scrolled out of the panel's ScrollView.
    ctx.app.set_size(1366, 3200);
    pump(200);
    library.set_active_tag_filter_name("Harness Tag".into());
    pump(200);
    ctx.expect(
        has_label(&ctx.app.main_view(), "Filters (A Filter Is On)"),
        "filters-count-tag",
        "a tag filter does not turn the header's filter indicator on",
    );
    // The button's label goes on to say that a filter is on.
    let filters = press_or_report(ctx, RouteControl::starting("Filters"), "filters-open");
    pump(200);
    let reset = press_last_or_report(ctx, &["Reset Filters"], "filters-reset-tag");
    pump(200);
    if let Some(filters) = filters {
        filters.judge(reset.is_some());
    }
    if let Some(reset) = reset {
        reset.judge(ctx.expect(
            library.get_active_tag_filter_name().is_empty(),
            "filters-reset-tag",
            "Reset Filters left the tag chip narrowing the list",
        ));
    }
    ctx.expect(
        !has_label(&ctx.app.main_view(), "Filters (A Filter Is On)"),
        "filters-reset-indicator",
        "the filter indicator stays on after Reset Filters",
    );
    ctx.check_health("filters and import");
}

/// The Empty form's Create is disabled for a custom gear of 96.5 teeth
/// and for a symmetry order of 4.5, and enabled again for whole numbers.
fn new_design_needs_whole_numbers(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    if let Err(why) = open_new_design_dialog(ctx.app) {
        ctx.expect(false, "new-design-open", why);
        return;
    }
    let editor = ui.global::<EditorModel>();
    editor.set_new_template_index(0);
    editor.set_new_gear_index(editor.get_gear_custom_index());
    editor.set_new_gear_custom_text("96.5".into());
    pump(200);
    let create_enabled = |ctx: &Ctx<'_>| {
        ctx.app
            .main_view()
            .controls()
            .into_iter()
            .rev()
            .find(|c| c.role == AccessibleRole::Button && c.label.starts_with("Create"))
            .map(|c| c.enabled)
    };
    ctx.expect(
        create_enabled(ctx) == Some(false),
        "new-design-fractional-gear",
        "Create is enabled for a custom gear of 96.5 teeth",
    );
    editor.set_new_gear_custom_text("96".into());
    editor.set_new_symmetry_order_text("4.5".into());
    pump(200);
    ctx.expect(
        create_enabled(ctx) == Some(false),
        "new-design-fractional-symmetry",
        "Create is enabled for a symmetry order of 4.5",
    );
    editor.set_new_symmetry_order_text("4".into());
    pump(200);
    ctx.expect(
        create_enabled(ctx) == Some(true),
        "new-design-whole-numbers",
        "Create stays disabled for 96 teeth and symmetry order 4",
    );
    ctx.check_health("new design whole numbers");
}

/// In the Diagram view Escape first returns an enlarged panel to all
/// three and does not end a Pick mode the diagram does not show; the view also sweeps clean at
/// 220 px height.
fn escape_in_the_diagram_view(ctx: &mut Ctx<'_>) {
    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let preview = ui.global::<SolidPreviewModel>();
    let manipulate = ui.global::<ManipulateModel>();
    preview.set_view_mode(3);
    preview.set_diagram_enlarged_panel(1);
    manipulate.set_pick_mode(true);
    pump(300);
    ctx.press("Escape");
    pump(200);
    ctx.expect(
        preview.get_diagram_enlarged_panel() == -1,
        "diagram-escape-panel",
        "Escape in the Diagram view did not return the enlarged panel",
    );
    ctx.expect(
        manipulate.get_pick_mode(),
        "diagram-escape-pick",
        "Escape in the Diagram view ended a Pick mode the diagram does not show",
    );
    ui.global::<ParametersModel>().invoke_show_panel(0);
    ctx.app.set_size(1100, 700);
    pump(200);
    let before = side_panel_bar(&ctx.app.main_view());
    ctx.expect(before.is_some(), "diagram-split-before-shrink", "no side panel bar");

    ctx.app.set_size(1100, 220);
    pump(200);
    let view = ctx.app.main_view();
    ctx.expect(
        view.by_label("Side Panel Width").iter().all(|bar| bar.size().height >= 1.0),
        "diagram-short-split",
        "the short window exposes a side panel control with no room to use it",
    );
    ctx.sweep_view(&view, "Diagram view at 220 px height");

    ctx.app.set_size(1100, 700);
    pump(200);
    if ctx.expect(
        side_panel_bar(&ctx.app.main_view()).is_some(),
        "diagram-split-restored",
        "the side panel bar did not return after restoring the height",
    ) {
        // The narrowest wide layout can only give the panel its minimum width.
        ctx.app.set_size(1600, 700);
        pump(200);
        exercise_restored_bar(ctx, &ui);
    }
    ctx.sweep_main_at_sizes("Diagram view");
    ctx.check_health("Diagram view");
}

fn side_panel_bar(view: &WindowView) -> Option<ElementHandle> {
    RouteControl::named("Side Panel Width")
        .role(AccessibleRole::Slider)
        .id("Tab3dContent::editor-split-handle")
        .find_all(view)
        .into_iter()
        .find(|bar| {
            let size = bar.size();
            (size.width - 6.0).abs() < 0.1 && size.height >= 24.0
        })
}

fn exercise_restored_bar(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let editor = ui.global::<EditorModel>();
    editor.set_dock_width(600.0);
    pump(200);
    let before = editor.get_dock_width();
    let Some(limit) = side_panel_bar(&ctx.app.main_view()).and_then(|bar| bar.accessible_value_maximum()) else {
        ctx.expect(false, "diagram-split-restored", "no usable side panel bar with a width limit");
        return;
    };
    let expected = (before + 16.0).min(limit);
    let focused = (0..400).any(|_| {
        let focused = side_panel_bar(&ctx.app.main_view())
            .is_some_and(|bar| harness_support::focus_is_in(ui.window(), &bar));
        if !focused {
            driving::stroke(ui.window(), Key::Tab);
        }
        focused
    });
    if focused {
        driving::stroke(ui.window(), Key::LeftArrow);
    }
    let keyed_width = editor.get_dock_width();
    if !ctx.expect(
        focused && keyed_width > before && (keyed_width - expected).abs() < 0.5,
        "diagram-split-key",
        format!("focused {focused}; Left moved the restored bar from {before} to {keyed_width}, expected {expected}"),
    ) {
        return;
    }

    let view = ctx.app.main_view();
    let Some((x, y)) = side_panel_bar(&view).and_then(|bar| view.spot(&bar).click_point()) else {
        ctx.expect(false, "diagram-split-drag", "the restored bar is not reachable after the key");
        return;
    };
    press_at(ui, x, y);
    move_to(ui, x + 6.0, y);
    release_at(ui, x + 6.0, y);
    let dragged_width = editor.get_dock_width();
    ctx.expect(
        (dragged_width - keyed_width + 6.0).abs() < 0.5,
        "diagram-split-drag",
        format!("the restored bar did not follow the drag: {keyed_width} became {dragged_width}"),
    );
}
