//! Scenarios: the Export dialog opens and closes.

use super::super::{
    Scenario,
    dialogs::click_backdrop,
    editor::{Card, template_design},
    existing_install,
    main_window::{select_render_view, select_top_tab},
};
use crate::support::{Ctx, HarnessApp, app::pump, driving, reach, waits::WORKER};
use pleochroma_cut::{
    CommandPaletteModel, ExportModel, ParametersModel,
    harness_effects::judges::export_dialog::{ExportDialogShown, export_dialog_problem},
    harness_routes::control::Control,
};
use slint::{ComponentHandle, Model};
use uiprobe::{AccessibleRole, ElementHandle};

/// The scenarios of this file.
pub(super) fn scenarios() -> Vec<Scenario> {
    vec![Scenario {
        name: "export_dialog_opens",
        seed: existing_install,
        run: export_dialog_opens,
    }]
}

/// One way into the Export dialog and the way out that is tried after it.
struct ExportRoute {
    name: &'static str,
    open: fn(&mut Ctx<'_>) -> Result<(), String>,
    close: fn(&mut Ctx<'_>) -> Result<(), String>,
}

const EXPORT_ROUTES: [ExportRoute; 4] = [
    ExportRoute {
        name: "toolbar",
        open: open_from_toolbar,
        close: |ctx| {
            ctx.press("Escape");
            Ok(())
        },
    },
    ExportRoute {
        name: "Render tab",
        open: open_from_render_tab,
        close: close_by_button,
    },
    ExportRoute {
        name: "Files",
        open: open_from_files,
        close: |ctx| {
            click_backdrop(ctx.app);
            Ok(())
        },
    },
    ExportRoute {
        name: "palette",
        open: open_from_palette,
        close: |ctx| {
            ctx.press("Escape");
            Ok(())
        },
    },
];

/// The open Export dialog.
fn export_dialog(app: &HarnessApp) -> Option<ElementHandle> {
    app.main_view()
        .root
        .query_descendants()
        .match_inherits("ExportDialog")
        .find_first()
}

/// What the open Export dialog draws; `None` while there is none.
fn export_dialog_shown(app: &HarnessApp) -> Option<ExportDialogShown> {
    let below = export_dialog(app)?.query_descendants().find_all();
    let labelled = |element: &ElementHandle, wanted: &str| {
        element
            .accessible_label()
            .is_some_and(|label| label.as_str() == wanted)
    };
    let title = below
        .iter()
        .any(|element| labelled(element, "Export High-Resolution Render"));
    let start = below
        .iter()
        .find(|element| {
            element.accessible_role() == Some(AccessibleRole::Button)
                && labelled(element, "Start Export")
        })
        .map(|button| button.accessible_enabled() != Some(false));
    Some(ExportDialogShown { title, start })
}

/// The picture's toolbar: Export, then "Picture..." in its menu.
fn open_from_toolbar(ctx: &mut Ctx<'_>) -> Result<(), String> {
    select_top_tab(ctx, 0);
    let menu = driving::press(
        ctx.app,
        Control::named("Export").inside_component("GemViewportToolbarActions"),
    )?;
    match driving::press(
        ctx.app,
        Control::named("Picture...").inside_component("ExportMenu"),
    ) {
        Ok(entry) => {
            menu.verified();
            entry.judge(export_dialog(ctx.app).is_some());
            Ok(())
        }
        Err(why) => {
            menu.failed();
            // An open menu would take the presses of the next route.
            ctx.press("Escape");
            Err(why)
        }
    }
}

/// The button of the Render tab.
fn open_from_render_tab(ctx: &mut Ctx<'_>) -> Result<(), String> {
    select_top_tab(ctx, 0);
    ctx.app
        .ui()
        .global::<ParametersModel>()
        .invoke_show_panel(3);
    pump(300);
    let control = Control::named("Open Export Dialog...");
    driving::scroll_to(ctx.app, "ParametersPanel", control)?;
    let button = driving::press(ctx.app, control)?;
    button.judge(export_dialog(ctx.app).is_some());
    Ok(())
}

/// "Picture..." of the Files place.
fn open_from_files(ctx: &mut Ctx<'_>) -> Result<(), String> {
    select_top_tab(ctx, 2);
    let button = driving::press(
        ctx.app,
        Control::named("Picture...").inside_component("AttachmentsView"),
    )?;
    button.judge(export_dialog(ctx.app).is_some());
    Ok(())
}

fn open_from_palette(ctx: &mut Ctx<'_>) -> Result<(), String> {
    const TITLE: &str = "Export Render Image...";
    // The palette only offers render commands on Design, including after visiting Files.
    select_top_tab(ctx, 0);
    let ui = ctx.app.ui().clone_strong();
    let palette = ui.global::<CommandPaletteModel>();
    ctx.press("Ctrl+K");
    reach("the command palette opens", WORKER, || palette.get_open())?;
    driving::focus_field(ctx.app, Control::named("Search Commands"))?;
    let field = ctx.app.main_view().by_label("Search Commands").into_iter().next()
        .ok_or("the palette has no search field")?;
    field.set_accessible_value(TITLE);
    let selected = reach("Export Render Image is selected and available", WORKER, || {
        let row = usize::try_from(palette.get_selected()).ok()
            .and_then(|index| palette.get_rows().row_data(index));
        row.is_some_and(|row| row.title == TITLE && row.reason.is_empty())
    });
    if let Err(why) = selected {
        ctx.press("Escape");
        return Err(why);
    }
    ctx.press("Return");
    reach("Return opens Export and closes the palette", WORKER, || {
        !palette.get_open() && export_dialog(ctx.app).is_some()
    })
}

fn close_by_button(ctx: &mut Ctx<'_>) -> Result<(), String> {
    let button = driving::press(
        ctx.app,
        Control::named("Close").inside_component("ExportDialog"),
    )?;
    button.judge(export_dialog(ctx.app).is_none());
    Ok(())
}

/// Opens the Export dialog from its four places and closes it by Escape, its button and a click
/// beside it. Never presses Start Export.
fn export_dialog_opens(ctx: &mut Ctx<'_>) {
    if !template_design(ctx, Card::First) {
        return;
    }
    select_top_tab(ctx, 0);
    select_render_view(ctx.app, 0);
    for (at, route) in EXPORT_ROUTES.iter().enumerate() {
        if let Err(why) = (route.open)(ctx) {
            ctx.expect(false, "export-route", format!("{}: {why}", route.name));
            continue;
        }
        let mut problem = None;
        let ready = reach("the Export dialog is ready", WORKER, || {
            problem = export_dialog_problem(route.name, export_dialog_shown(ctx.app));
            problem.is_none()
        });
        if let (Err(_), Some(text)) = (ready, problem) {
            ctx.expect(false, "export-dialog-content", text);
        }
        if at == 0 {
            ctx.sweep_main_at_sizes("Export dialog");
        }
        if let Err(why) = (route.close)(ctx) {
            ctx.expect(false, "export-route", format!("{}: {why}", route.name));
        }
        pump(300);
        let ui = ctx.app.ui().clone_strong();
        let export = ui.global::<ExportModel>();
        let closed = export_dialog(ctx.app).is_none() && !export.get_is_open();
        if !ctx.expect(
            closed,
            "export-dialog-closed",
            format!("{}: the Export dialog is still open", route.name),
        ) {
            // The next route starts without it.
            export.set_is_open(false);
            pump(300);
        }
        ctx.check_health(&format!("Export dialog, {}", route.name));
    }
}
