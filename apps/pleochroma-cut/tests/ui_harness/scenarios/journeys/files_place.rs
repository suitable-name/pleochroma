//! Journeys of the Files & Downloads place: the Make buttons and why an export is dimmed.

use super::{
    super::{
        dialogs::click_center,
        editor::{Card, show_edit_tab, template_design},
        main_window::select_top_tab,
    },
    window_mentions,
};
use crate::support::{Ctx, app::pump, driving};
use pleochroma_cut::{
    CommandModel, EditorModel, GuideAllow, GuideModel, GuideStepData, LibraryModel, MainWindow,
    PreferencesModel, harness_routes::control::Control, harness_support,
};
use slint::{ComponentHandle, ModelRc, VecModel};
use uiprobe::{AccessibleRole, ElementHandle};

/// The Make buttons of the Files & Downloads place, in their grid order.
const MAKE_BUTTONS: [&str; 6] = [
    "Picture...",
    "Tilt Video...",
    "Cutting Sheet (PDF)...",
    "Edited .asc...",
    ".gcs...",
    "Open Exports Folder",
];

/// The first element of the main window with this role and label.
fn shown(ctx: &Ctx<'_>, role: AccessibleRole, label: &str) -> Option<ElementHandle> {
    ctx.app
        .main_view()
        .by_label(label)
        .into_iter()
        .find(|element| element.accessible_role() == Some(role))
}

/// Brings the button `label` of the Files place into view and checks that it lies between the
/// side edges of the place.
fn check_make_button(ctx: &mut Ctx<'_>, label: &str, at: &str) {
    let wanted = Control::named(label).role(AccessibleRole::Button);
    let reached = driving::scroll_to(ctx.app, "AttachmentsView", wanted);
    if !ctx.expect(
        reached.is_ok(),
        "make-button-reached",
        format!("{at} {label}: {reached:?}"),
    ) {
        return;
    }
    let place = ctx
        .app
        .main_view()
        .root
        .query_descendants()
        .match_inherits("AttachmentsView")
        .find_first();
    let (Some(place), Some(button)) = (place, shown(ctx, AccessibleRole::Button, label)) else {
        ctx.expect(false, "make-button-shown", format!("{at} {label} is not shown"));
        return;
    };
    let left = button.absolute_position().x;
    let right = left + button.size().width;
    let edge = place.absolute_position().x;
    let far = edge + place.size().width;
    ctx.expect(
        left >= edge - 0.5 && right <= far + 0.5,
        "make-button-inside",
        format!("{at} {label}: {left}..{right} in {edge}..{far}"),
    );
    if label.starts_with("Cutting Sheet") {
        // A text that had to be cut is as wide as the room inside the button.
        let room = button.size().width - 24.0;
        let text = shown(ctx, AccessibleRole::Text, label).map(|text| text.size().width);
        ctx.expect(
            text.is_some_and(|width| width < room - 0.5),
            "make-text-fits",
            format!("{at}: the text is {text:?} wide, the button has {room}"),
        );
    }
}

/// Scrolls to the last cell of the grid, presses it and checks that the press arrived: the
/// folder is opened, or the app says that there is none yet.
fn press_the_exports_folder(ctx: &mut Ctx<'_>, ui: &MainWindow, at: &str) {
    let scrolled = driving::wheel_in(ctx.app, "AttachmentsView", -4000.0);
    ctx.expect(scrolled.is_ok(), "files-scrolled", format!("{at}: {scrolled:?}"));
    pump(500);
    let Some(button) = shown(ctx, AccessibleRole::Button, "Open Exports Folder") else {
        ctx.expect(false, "folder-button", format!("{at}: no button"));
        return;
    };
    drop(harness_support::take_opened());
    let mark = harness_support::message_mark();
    click_center(ui, &button);
    // The folder is looked for on a worker.
    let arrived = crate::support::reach(
        "the exports folder press arrives",
        std::time::Duration::from_secs(10),
        || {
            !harness_support::take_opened().is_empty()
                || harness_support::messages_since(mark)
                    .iter()
                    .any(|message| message.text.contains("exports folder"))
        },
    );
    ctx.expect(
        arrived.is_ok(),
        "folder-press-arrives",
        format!("{at}: nothing was opened and nothing said"),
    );
}

/// With the library list open, the real font and a long design name, every Make button stays
/// inside the Files place at each window size and in both interfaces.
pub(super) fn every_make_button_is_on_the_page(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    ui.global::<LibraryModel>().set_panel_collapsed(false);
    ui.global::<EditorModel>()
        .set_design_label("A".repeat(80).as_str().into());
    select_top_tab(ctx, 2);
    for simple in [false, true] {
        let preferences = ui.global::<PreferencesModel>();
        preferences.set_simple_mode(simple);
        preferences.invoke_simple_mode_changed(simple);
        for (width, height) in [(1600, 900), (1000, 700), (720, 480)] {
            ctx.app.set_size(width, height);
            pump(300);
            let at = format!("{width}x{height} simple {simple}");
            for label in MAKE_BUTTONS {
                if !(simple && label.starts_with(".gcs")) {
                    check_make_button(ctx, label, &at);
                }
            }
            press_the_exports_folder(ctx, &ui, &at);
        }
    }
}

/// A guide step that leaves the views free and locks the file operations.
fn lock_file_operations(ui: &MainWindow) {
    let step = GuideStepData {
        completion: "manual".into(),
        allow: GuideAllow {
            view_tabs: true,
            ..GuideAllow::default()
        },
        ..GuideStepData::default()
    };
    let guide = ui.global::<GuideModel>();
    guide.set_steps(ModelRc::new(VecModel::from(vec![step])));
    guide.set_step_index(0);
    guide.set_collapsed(true);
    guide.set_open(true);
    pump(200);
}

/// Checks that "Edited .asc" says what the command table says, and that the sentence names
/// `cause`.
fn expect_the_command_reason(ctx: &mut Ctx<'_>, ui: &MainWindow, cause: &str) {
    let why = ui
        .global::<CommandModel>()
        .invoke_why_not("file.export_asc".into());
    let said = shown(ctx, AccessibleRole::Button, "Edited .asc...")
        .and_then(|button| button.accessible_description());
    ctx.expect(
        said.as_ref() == Some(&why) && why.to_lowercase().contains(cause),
        "export-reason",
        format!("the button says {said:?}, the command table {why:?}, expected {cause:?}"),
    );
}

/// A dimmed export gives the reason of the real command table: no design first, then a lesson.
pub(super) fn a_dimmed_export_says_why(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    select_top_tab(ctx, 2);
    pump(300);
    expect_the_command_reason(ctx, &ui, "design");
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    let label = ui.global::<EditorModel>().get_design_label();
    select_top_tab(ctx, 2);
    lock_file_operations(&ui);
    expect_the_command_reason(ctx, &ui, "guide");
    ctx.expect(
        window_mentions(ctx.app, &format!("MADE FROM THE OPEN DESIGN: {label}")),
        "files-title-under-a-lesson",
        format!("the heading does not name {label:?}"),
    );
}
