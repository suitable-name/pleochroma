//! Scenarios of the shared controls in the wired app: what a greyed entry says, and no tooltip
//! without a text.

use super::super::{
    design_helpers::{open_tier_form, text_field, type_into},
    dialogs,
    editor::{Card, show_edit_tab, template_design},
    library::{ensure_library_open, select_row},
    tooltips::opened_over,
};
use crate::support::{Ctx, ElementHandle, app::pump, driving::{self, type_text}, fixtures::template_designs};
use pleochroma_cut::{
    EditorModel, LibraryModel, MainWindow, RemoteWorkerModel, RenderJobsModel, ViewportModel,
    harness_routes::control::Control, harness_support,
};
use slint::{
    ComponentHandle, LogicalPosition, Model,
    platform::{PointerEventButton, WindowEvent},
};
use std::{cell::RefCell, rc::Rc, time::Duration};
use uiprobe::AccessibleRole;

const SET_UP: &str = "Set up a coordinator in File > Remote Rendering... first.";

/// The shown button labelled `label`.
fn button(ctx: &Ctx<'_>, label: &str) -> Option<ElementHandle> {
    ctx.app.main_view().by_label(label).into_iter().find(|element| {
        element.accessible_role() == Some(AccessibleRole::Button) && element.size().width > 0.0
    })
}

fn described(ctx: &Ctx<'_>, label: &str) -> Option<String> {
    button(ctx, label)
        .and_then(|element| element.accessible_description())
        .map(String::from)
}

/// The Compute menu of Render Jobs without and with a coordinator.
pub(super) fn a_greyed_control_says_why(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let jobs = ui.global::<RenderJobsModel>();
    jobs.set_panel_open(true);
    pump(300);
    let Some(compute) = button(ctx, "Compute") else {
        ctx.expect(false, "compute-button", "Render Jobs has no Compute button");
        return;
    };
    compute.mock_single_click(PointerEventButton::Left);
    pump(300);
    let said = described(ctx, "Remote Only");
    ctx.expect(said.as_deref() == Some(SET_UP), "greyed-says-why", format!("{said:?}"));
    let shown = button(ctx, "Remote Only").map(|entry| opened_over(&ui, &entry));
    ctx.expect(shown == Some(1), "greyed-tooltip", format!("{shown:?} tooltips"));

    ui.global::<RemoteWorkerModel>().set_availability_reason("".into());
    jobs.set_compute_remote_enabled(true);
    pump(150);
    let said = described(ctx, "Remote Only");
    ctx.expect(
        said.as_deref() == Some("Render these jobs on the coordinator."),
        "enabled-says-hint",
        format!("{said:?}"),
    );
}

/// Rename in the live detail header: Return and a click away commit once. Escape keeps the title.
pub(super) fn an_inline_name_field_commits_once(ctx: &mut Ctx<'_>) {
    if !ctx.relaunch_with_library(&template_designs()) {
        return;
    }
    ctx.app.set_size(2560, 1440);
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    let library = ui.global::<LibraryModel>();
    let viewport = ui.global::<ViewportModel>();
    if !ctx.expect(
        dialogs::nudge_first_tier(&ui) && editor.get_is_dirty(),
        "rename-unsaved-design",
        "the tier nudge did not leave an unsaved editor design",
    ) {
        return;
    }
    editor.set_selected_tier_index(0);
    ensure_library_open(ctx);
    let bound = Duration::from_secs(30);
    if !ctx.wait_for("the seeded library lists its design", bound, || {
        library.get_diagram_list().row_count() > 0
    }) {
        return;
    }
    let Some((id, title)) = select_row(ctx, 0) else {
        ctx.expect(false, "rename-row", "could not pick the listed design");
        return;
    };
    if !ctx.wait_for("the selected local design owns the committed detail", bound, || {
        let detail = library.get_current_detail();
        detail.id == id && detail.title.as_str() == title.as_str() && detail.is_local
            && library.get_selected_entry_id() == id && library.get_edit_reason().is_empty()
            && viewport.get_view_owner() == 2 && viewport.get_view_only_reason() == 1
    }) {
        return;
    }
    let calls = Rc::new(RefCell::new(Vec::new()));
    let record = Rc::clone(&calls);
    library.on_rename_diagram(move |row, name| record.borrow_mut().push((row, name.to_string())));

    let mut expected = Vec::new();
    for (way, name) in [("Return", "First rename"), ("Escape", "Discard this"), ("click", "Last rename")] {
        if !type_rename(ctx, &ui, id, name) {
            return;
        }
        if way == "click" {
            click_away_from_title(&ui);
        } else {
            ctx.press(way);
        }
        if way != "Escape" {
            expected.push((id, name.to_owned()));
        }
        if !ctx.wait_for("the title field closes", bound, || library.get_renaming_id() != id) {
            return;
        }
        pump(300);
        ctx.expect(
            *calls.borrow() == expected,
            "rename-once",
            format!("{way}: title callbacks {:?}", calls.borrow()),
        );
        ctx.expect(
            editor.get_selected_tier_index() == 0 && library.get_selected_entry_id() == id
                && library.get_current_detail().title.as_str() == title.as_str(),
            "rename-keeps-selection",
            format!("{way}: the editor tier, library row, or captured title changed"),
        );
    }
}

fn type_rename(ctx: &mut Ctx<'_>, ui: &MainWindow, id: i32, name: &str) -> bool {
    let pencil = Control::named("Rename This Design").inside_component("DetailHeaderView");
    let title = text_field("Design Title").inside_component("DetailHeaderView");
    let credit = match driving::pointer_press(ctx.app, pencil) {
        Ok(credit) => credit,
        Err(why) => return ctx.expect(false, "rename-button", why),
    };
    let library = ui.global::<LibraryModel>();
    let focused = crate::support::reach("the picked row's title field gets focus", Duration::from_secs(10), || {
        library.get_renaming_id() == id && title.find_all(&ctx.app.main_view()).iter().any(|field| {
            harness_support::focus_is_in(ui.window(), field)
        })
    });
    credit.judge(focused.is_ok());
    if !ctx.expect(focused.is_ok(), "rename-focus", format!("{focused:?}")) {
        return false;
    }
    ctx.press("Ctrl+A");
    type_text(ui.window(), name);
    ctx.wait_for("the title field has the typed name", Duration::from_secs(10), || {
        library.get_renaming_id() == id && library.get_rename_text().as_str() == name
    })
}

fn click_away_from_title(ui: &MainWindow) {
    let size = ui.window().size().to_logical(ui.window().scale_factor());
    let position = LogicalPosition::new(size.width / 2.0, size.height / 2.0);
    let button = PointerEventButton::Left;
    ui.window().dispatch_event(WindowEvent::PointerMoved { position });
    ui.window().dispatch_event(WindowEvent::PointerPressed { position, button });
    ui.window().dispatch_event(WindowEvent::PointerReleased { position, button });
}

/// The field's caption owns its tooltip. The field itself shows no empty bubble.
pub(super) fn a_control_without_a_hint_opens_no_tooltip(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_tier_form(ctx) else {
        return;
    };
    let field = text_field("Cheater Offset in Degrees");
    let typed = type_into(ctx, field, "0.5");
    pump(200);
    // The button beside it has a hint: its tooltip shows that the row is on screen.
    let beside = button(ctx, "Clear Cheater Offset").map(|clear| opened_over(&ui, &clear));
    if !ctx.expect(
        typed && beside == Some(1),
        "offset-row",
        format!("typed {typed}, {beside:?} tooltips over Clear"),
    ) {
        return;
    }
    let revert = "Revert Cheater Offset Draft";
    let hint = described(ctx, revert);
    let over = button(ctx, revert).map(|target| opened_over(&ui, &target));
    ctx.expect(
        over == Some(1) && hint.as_deref() == Some("Put back the text the design holds."),
        "revert-tooltip",
        format!("the Revert button reads {hint:?} and opens {over:?} tooltips"),
    );
    // The edit stays a real text input. Its caption carries the mouse hint, and the input
    // itself exposes it to the screen reader without opening a second popup.
    let field_over = field.find_all(&ctx.app.main_view()).first().map(|target| {
        (opened_over(&ui, target), target.accessible_description())
    });
    ctx.expect(
        field_over.as_ref().is_some_and(|(count, said)| {
            *count == 0 && said.as_ref().is_some_and(|text| text.starts_with("Cheater/azimuth offset"))
        }),
        "no-empty-tooltip",
        format!("the offset field shows {field_over:?}"),
    );
    let editor = ui.global::<EditorModel>();
    editor.set_material_suggestion_text("The catalog says Sapphire.".into());
    pump(0);
    let details_button = Control::named("Details").role(AccessibleRole::Button)
        .inside_component("EditorStatusStrip");
    let details = match driving::pointer_press(ctx.app, details_button) {
        Ok(credit) => credit,
        Err(why) => {
            ctx.expect(false, "tooltip-details", why);
            return;
        }
    };
    let no_thanks = Control::named("No Thanks").role(AccessibleRole::Button).inside_labelled("Editor Details");
    let found = crate::support::reach("Details shows the suggestion popup", Duration::from_secs(10), || {
        harness_support::open_popup(ui.window()).is_some() && ctx.app.main_view().has("Editor Details")
            && editor.get_material_suggestion_text() == "The catalog says Sapphire."
    }).and_then(|()| driving::scroll_to(ctx.app, "EditorLogPopup", no_thanks));
    details.judge(found.is_ok());
    if !ctx.expect(found.is_ok(), "tooltip-no-thanks", format!("{found:?}")) {
        return;
    }
    // Count the hint inside the open Details popup, separately from the popup itself.
    let over = no_thanks.find_all(&ctx.app.main_view()).first().map(|target| {
        (opened_over(&ui, target), target.accessible_description())
    });
    ctx.expect(
        over.as_ref().is_some_and(|(count, said)| {
            *count == 1 && said.as_deref() == Some("Ignore the suggested material.")
        }),
        "dismiss-material-tooltip",
        format!("No Thanks shows {over:?}"),
    );
    match driving::pointer_press(ctx.app, no_thanks) {
        Ok(credit) => credit.judge(ctx.wait_for("No Thanks dismisses the suggestion", Duration::from_secs(10), || {
            editor.get_material_suggestion_text().is_empty()
        })),
        Err(why) => {
            ctx.expect(false, "tooltip-target-action", why);
        }
    }
}
