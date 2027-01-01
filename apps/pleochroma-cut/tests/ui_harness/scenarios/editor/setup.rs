//! Helpers that make a design for the scenarios of the Design place.
//!
//! They set a scene: each one that does not find its control says which, and none has a
//! fallback that drives the model in its place.

mod tier_list;

pub(in crate::scenarios) use tier_list::{duplicate_first_tier, reach_tier_row};

use super::show_edit_tab;
use crate::support::{Ctx, HarnessApp, app::pump, driving, effects::Credit, reach, waits::WORKER};
use pleochroma_cut::{
    EditorModel, MainWindow, TemplateGalleryModel, ViewportModel,
    harness_effects::judges::new_design::NewDesignShown, harness_routes::control::Control,
    harness_support,
};
use slint::{ComponentHandle, Model};
use std::time::Duration;
use uiprobe::AccessibleRole;

/// Which gallery card of the "Shapes" section to pick.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::scenarios) enum Card {
    /// The first card (the round brilliant).
    First,
    /// The last card of the section (a different outline).
    Last,
}

/// The longest the picture may take to be the new design's.
const PICTURE: Duration = Duration::from_secs(15);

/// A template design whose first background solve has ended, so the scenario's own edits are the
/// only solves in flight.
///
/// `None` when no design came up or its first solve did not end in time; both are findings.
pub(in crate::scenarios) fn solved_template(ctx: &mut Ctx<'_>) -> Option<MainWindow> {
    solved_template_within(ctx, Duration::from_secs(30))
}

/// [`solved_template`] that waits at most `bound` for the first solve.
pub(in crate::scenarios) fn solved_template_within(
    ctx: &mut Ctx<'_>,
    bound: Duration,
) -> Option<MainWindow> {
    show_edit_tab(ctx.app);
    if let Err(why) = install_template(ctx.app, Card::First) {
        ctx.expect(false, "template-design", why);
        return None;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    if !ctx.wait_for("the new design's first solve ends", bound, || {
        !editor.get_solve_running()
    }) {
        return None;
    }
    if let Err(why) = wait_for_picture(ctx.app, bound) {
        ctx.expect(false, "template-picture", why);
        return None;
    }
    Some(ui)
}

/// What the editor shows after Create.
fn new_design_shown(editor: &EditorModel<'_>) -> NewDesignShown {
    NewDesignShown {
        question: editor.get_unsaved_dialog_open(),
        dialog: editor.get_new_dialog_open(),
        has_design: editor.get_has_design(),
        tiers: editor.get_tiers().row_count(),
    }
}

/// Whether the template gallery has its cards, gears and materials.
fn gallery_is_listed(ui: &MainWindow) -> Result<(), String> {
    let editor = ui.global::<EditorModel>();
    let gallery = ui.global::<TemplateGalleryModel>();
    reach(
        "the New Design dialog lists shapes, gears and materials",
        Duration::from_secs(8),
        || {
            gallery.get_shapes().row_count() > 0
                && gallery.get_material_options().row_count() > 0
                // The Empty design (template 0, which a guide opens the dialog on) lists no gears.
                && (editor.get_new_template_index() == 0
                    || gallery.get_gear_options().row_count() > 0)
        },
    )
}

/// Opens the New Design dialog (the command bar's File menu, then "New Design...") and waits
/// until the template gallery has its cards, gears and materials.
pub(in crate::scenarios) fn open_new_design_dialog(app: &HarnessApp) -> Result<(), String> {
    let ui = app.ui();
    if ui.global::<EditorModel>().get_new_dialog_open() {
        return gallery_is_listed(ui);
    }
    let file_control = Control::named("File");
    show_file_menu(app, file_control)?;
    let file = driving::press(app, file_control)?;
    let item = match driving::press(app, Control::named("New Design...")) {
        Ok(item) => item,
        Err(why) => {
            file.failed();
            return Err(why);
        }
    };
    let listed = gallery_is_listed(ui);
    file.judge(listed.is_ok());
    item.judge(listed.is_ok());
    listed
}

/// Picks a card of the "Shapes" section by pressing its radio button, which is labelled
/// "<name>, <shape>".
fn pick_card(app: &HarnessApp, card: Card) -> Result<(), String> {
    let ui = app.ui();
    let shapes = ui.global::<TemplateGalleryModel>().get_shapes();
    let count = shapes.row_count();
    let index = match card {
        Card::First => 0,
        Card::Last => count.saturating_sub(1),
    };
    let Some(item) = shapes.row_data(index) else {
        return Err("the gallery lists no shape".to_owned());
    };
    let label = if item.shape.is_empty() {
        item.name.to_string()
    } else {
        format!("{}, {}", item.name, item.shape)
    };
    let credit = driving::press(
        app,
        Control::named(&label).role(AccessibleRole::RadioButton),
    )?;
    let editor = ui.global::<EditorModel>();
    let chosen = reach("the card is chosen", WORKER, || {
        editor.get_new_template_index() == item.template_index
    });
    credit.judge(chosen.is_ok());
    chosen
}

/// Makes the command bar's File menu reachable from another panel or a scrolled dock.
fn show_file_menu(app: &HarnessApp, file: Control<'_>) -> Result<(), String> {
    let view = app.main_view();
    if file
        .find_all(&view)
        .iter()
        .any(|element| driving::center(app.ui().window(), element, view.size).is_some())
    {
        return Ok(());
    }

    show_edit_tab(app);
    driving::scroll_to(app, "EditorView", file)
}

/// Opens the dialog, picks `card` and presses Create; the credit owes the check of its effect.
fn press_create(app: &HarnessApp, card: Card) -> Result<(Credit, usize), String> {
    open_new_design_dialog(app)?;
    pick_card(app, card)?;
    let mark = harness_support::message_mark();
    let credit = driving::press(
        app,
        Control::named("Create").inside_component("NewDesignDialog"),
    )?;
    Ok((credit, mark))
}

/// Opens the New Design dialog, picks `card` and presses Create, and waits for the answer: a
/// question, or the dialog closing. The new design itself is not waited for.
pub(in crate::scenarios) fn start_template(app: &HarnessApp, card: Card) -> Result<(), String> {
    let (credit, _) = press_create(app, card)?;
    let editor = app.ui().global::<EditorModel>();
    let answered = reach("Create is answered", WORKER, || {
        editor.get_unsaved_dialog_open()
            || editor.get_write_confirm_open()
            || !editor.get_new_dialog_open()
    });
    credit.judge(answered.is_ok());
    answered
}

/// Waits for the new design to own the picture and its solved geometry.
fn wait_for_picture(app: &HarnessApp, bound: Duration) -> Result<(), String> {
    let ui = app.ui();
    let viewport = ui.global::<ViewportModel>();
    reach("the picture shows the new design", bound, || {
        viewport.get_shows_editor_design() && harness_support::solved_masts_match_design()
    }).map_err(|why| {
        let editor = ui.global::<EditorModel>();
        format!(
            "{why}; picture shows editor {}, solve running {}, live geometry {:?}, solved geometry {:?}",
            viewport.get_shows_editor_design(), editor.get_solve_running(),
            harness_support::editor_generation(), harness_support::solved_masts_generation(),
        )
    })?;
    pump(300);
    Ok(())
}

/// Records whether Create brought its design.
fn judge_create(came: bool) {
    Credit::callback("TemplateGalleryModel.create").judge(came);
}

enum CreateAnswer {
    Installed,
    UnsavedQuestion,
}

fn document_epoch() -> Option<u64> {
    harness_support::design_revision().map(|(epoch, _)| epoch)
}

fn new_template_installed(editor: &EditorModel<'_>, before: Option<u64>) -> bool {
    new_design_shown(editor).problem().is_none()
        && document_epoch().is_some_and(|epoch| Some(epoch) != before)
}

fn template_refusal(mark: usize) -> Option<String> {
    harness_support::messages_since(mark)
        .into_iter()
        .find(|message| message.kind == "error" && message.window == "MainWindow")
        .map(|message| message.text)
}

fn start_template_install(
    app: &HarnessApp,
    card: Card,
    before: Option<u64>,
) -> Result<CreateAnswer, String> {
    let (credit, mark) = press_create(app, card)?;
    let editor = app.ui().global::<EditorModel>();
    let landed = || new_template_installed(&editor, before);
    let answered = reach(
        "Create installs a new design or asks about unsaved changes",
        WORKER,
        || editor.get_unsaved_dialog_open() || landed() || template_refusal(mark).is_some(),
    );
    let question = editor.get_unsaved_dialog_open();
    let installed = landed();
    credit.judge(answered.is_ok() && (question || installed));
    if question {
        answered?;
        return Ok(CreateAnswer::UnsavedQuestion);
    }
    judge_create(answered.is_ok() && installed);
    if installed {
        return answered.map(|()| CreateAnswer::Installed);
    }
    if let Some(why) = template_refusal(mark) {
        return Err(format!("Create refused the template: {why}"));
    }
    let detail = new_design_shown(&editor)
        .problem()
        .unwrap_or("the open document did not change");
    Err(answered
        .err()
        .map_or_else(|| detail.to_owned(), |why| format!("{why}; {detail}")))
}

fn install_template(app: &HarnessApp, card: Card) -> Result<(), String> {
    match start_template_install(app, card, document_epoch())? {
        CreateAnswer::Installed => Ok(()),
        CreateAnswer::UnsavedQuestion => Err("the app asks about unsaved changes".into()),
    }
}

/// Creates the chosen template and waits for its picture. An unsaved-changes question is left open.
pub(in crate::scenarios) fn try_template(app: &HarnessApp, card: Card) -> Result<(), String> {
    try_template_with_picture_wait(app, card, PICTURE)
}

fn try_template_with_picture_wait(
    app: &HarnessApp,
    card: Card,
    bound: Duration,
) -> Result<(), String> {
    install_template_then(app, card, |app| wait_for_picture(app, bound))
}

fn install_template_then(
    app: &HarnessApp,
    card: Card,
    after_install: impl FnOnce(&HarnessApp) -> Result<(), String>,
) -> Result<(), String> {
    install_template(app, card)?;
    after_install(app)
}

/// Uses the same Create interaction as the normal template setup with an explicit postcondition
/// for scenarios that intentionally prevent the first solve.
pub(in crate::scenarios) fn template_design_waiting_for(
    ctx: &mut Ctx<'_>,
    card: Card,
    after_install: impl FnOnce(&HarnessApp) -> Result<(), String>,
) -> bool {
    match install_template_then(ctx.app, card, after_install) {
        Ok(()) => true,
        Err(why) => ctx.expect(false, "template-design", why),
    }
}

/// Reports a failed creation or picture as a template setup finding.
pub(in crate::scenarios) fn template_design(ctx: &mut Ctx<'_>, card: Card) -> bool {
    match try_template(ctx.app, card) {
        Ok(()) => true,
        Err(why) => ctx.expect(false, "template-design", why),
    }
}

/// Asks for the round brilliant on the first gear the dialog offers that is not `other`, and
/// gives the gear's teeth. The new design itself is not waited for.
pub(in crate::scenarios) fn request_template_on_another_gear(
    app: &HarnessApp,
    other: &str,
) -> Result<i32, String> {
    open_new_design_dialog(app)?;
    pick_card(app, Card::First)?;
    let gallery = app.ui().global::<TemplateGalleryModel>();
    let (place, teeth) = gallery
        .get_gear_options()
        .iter()
        .enumerate()
        .filter(|(_, text)| text.as_str() != other)
        .find_map(|(place, text)| text.parse::<i32>().ok().map(|teeth| (place, teeth)))
        .ok_or_else(|| "New Design offers no other gear".to_owned())?;
    gallery.set_gear_index(i32::try_from(place).map_err(|error| error.to_string())?);
    let credit = driving::press(
        app,
        Control::named("Create").inside_component("NewDesignDialog"),
    )?;
    let editor = app.ui().global::<EditorModel>();
    let answered = reach("Create is answered", WORKER, || {
        editor.get_unsaved_dialog_open() || !editor.get_new_dialog_open()
    });
    credit.judge(answered.is_ok());
    answered.map(|()| teeth)
}

/// Replaces the design through Create and Discard, then waits for the replacement's picture.
pub(in crate::scenarios) fn replace_template(app: &HarnessApp, card: Card) -> Result<(), String> {
    install_template_replacement(app, card)?;
    wait_for_picture(app, PICTURE)
}

/// Reports a failed replacement or picture as a finding at the caller's step.
pub(in crate::scenarios) fn expect_template_replacement(
    ctx: &mut Ctx<'_>,
    card: Card,
    check: &str,
) -> bool {
    match replace_template(ctx.app, card) {
        Ok(()) => true,
        Err(why) => ctx.expect(false, check, why),
    }
}

/// Installs a replacement while the scenario holds a solve or its result.
pub(in crate::scenarios) fn install_template_replacement(
    app: &HarnessApp,
    card: Card,
) -> Result<(), String> {
    let before = document_epoch();
    if matches!(
        start_template_install(app, card, before)?,
        CreateAnswer::Installed
    ) {
        return Ok(());
    }
    discard_for_template(app, before)
}

fn discard_for_template(app: &HarnessApp, before: Option<u64>) -> Result<(), String> {
    let mark = harness_support::message_mark();
    let discard = driving::press(
        app,
        Control::named("Discard").inside_component("ConfirmActionDialog"),
    )
    .map_err(|why| format!("Discard the old design: {why}"))?;
    let editor = app.ui().global::<EditorModel>();
    let installed = || new_template_installed(&editor, before);
    let came = reach("the new design is installed after Discard", WORKER, || {
        installed() || template_refusal(mark).is_some()
    })
    .and_then(|()| {
        if installed() {
            Ok(())
        } else {
            let why =
                template_refusal(mark).unwrap_or_else(|| "the open document did not change".into());
            Err(format!("Discard did not install the new design: {why}"))
        }
    });
    discard.judge(came.is_ok());
    judge_create(came.is_ok());
    came
}

pub(super) fn template_readiness_reports_failures(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    let hold = harness_support::AUTO_SOLVE_WORKERS.block();
    let missing = try_template_with_picture_wait(ctx.app, Card::First, Duration::from_millis(50));
    let before = document_epoch();
    if !ctx.expect(
        before.is_some()
            && missing
                .as_ref()
                .is_err_and(|why| why.contains("the picture shows the new design")),
        "template-picture-timeout",
        format!("the picture for installed document {before:?} gave {missing:?}"),
    ) || !ctx.wait_for("the first solver reaches the gate", WORKER, || {
        hold.waiting() > 0
    }) {
        return;
    }
    let no_discard = discard_for_template(ctx.app, before);
    ctx.expect(
        no_discard
            .as_ref()
            .is_err_and(|why| why.contains("Discard the old design"))
            && document_epoch() == before,
        "template-discard-missing",
        format!("Discard without an open question gave {no_discard:?}"),
    );

    let question = try_template(ctx.app, Card::Last);
    if !ctx.expect(
        question
            .as_ref()
            .is_err_and(|why| why.contains("the app asks about unsaved changes"))
            && document_epoch() == before,
        "template-question-reported",
        format!("another Create without Discard gave {question:?}"),
    ) {
        return;
    }
    let cancelled = press_for_setup(
        ctx.app,
        Control::named("Cancel").inside_component("ConfirmActionDialog"),
        "Cancel closes the unsaved-changes question",
        || {
            !ctx.app
                .ui()
                .global::<EditorModel>()
                .get_unsaved_dialog_open()
                && document_epoch() == before
        },
    );
    if !ctx.expect(
        cancelled.is_ok(),
        "template-cancel-question",
        format!("{cancelled:?}"),
    ) {
        return;
    }
    let replaced = install_template_replacement(ctx.app, Card::Last);
    if !ctx.expect(
        replaced.is_ok() && document_epoch() != before,
        "template-discard-installs",
        format!("the installation-only replacement gave {replaced:?}"),
    ) {
        return;
    }
    hold.release();
    let pictured = wait_for_picture(ctx.app, PICTURE);
    ctx.expect(
        pictured.is_ok(),
        "template-picture-after-release",
        format!("{pictured:?}"),
    );
}

fn press_for_setup(
    app: &HarnessApp,
    control: Control<'_>,
    what: &str,
    shown: impl FnMut() -> bool,
) -> Result<(), String> {
    let credit = driving::pointer_press(app, control)?;
    let ready = reach(what, Duration::from_secs(5), shown);
    credit.judge(ready.is_ok());
    ready
}
