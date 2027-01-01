//! The wired close request: the editors with unsaved edits, a held editor state and a save
//! while a render job runs.

use super::super::{
    super::{
        Piece,
        editor::{Card, duplicate_first_tier, show_edit_tab, template_design},
        existing_install,
        files::save_as,
        render_queue::{HELD_STILL_SAMPLES, use_cpu_for_queue_fixture},
    },
    overlay_states::type_text,
};
use crate::support::{Ctx, app::pump, driving, material_editor};
use pleochroma_cut::{
    ColorPatternModel, ColorPatternWindow, EditorModel, LibraryModel, MainWindow, RawTextModel,
    RenderJobsModel, ViewportModel, harness_routes::control::Control, harness_support,
};
use pleochroma_cut_core::native::design_from_str;
use slint::{ComponentHandle, Model, platform::WindowEvent};
use std::{fs, time::Duration};

const WAIT: Duration = Duration::from_secs(10);
const SAVE_WAIT: Duration = Duration::from_secs(45);
const TEXT_SENTENCE: &str = "Edit as Text holds a text that was not applied to the design.";
const MATERIAL_SENTENCE: &str = "The Material Editor has changes that are not saved.";
const METADATA_SENTENCE: &str = "Edit Design Metadata has changes that are not saved.";
const PATTERN_SENTENCE: &str = "The Color Pattern window has changes that are not saved.";

pub(super) fn pieces() -> Vec<Piece> {
    vec![
        Piece::new(
            "closing_asks_for_every_editor_with_unsaved_edits",
            existing_install,
            closing_asks_for_every_editor,
        ),
        Piece::new(
            "an_editor_without_edits_asks_nothing",
            existing_install,
            an_editor_without_edits_asks_nothing,
        ),
        Piece::new(
            "an_unedited_material_editor_asks_nothing",
            existing_install,
            an_unedited_material_editor_asks_nothing,
        ),
        Piece::new(
            "an_unedited_metadata_editor_asks_nothing",
            existing_install,
            an_unedited_metadata_editor_asks_nothing,
        ),
        Piece::new(
            "an_unedited_color_pattern_window_asks_nothing",
            existing_install,
            an_unedited_color_pattern_window_asks_nothing,
        ),
        Piece::new(
            "a_held_editor_keeps_the_window_open",
            existing_install,
            a_held_editor_keeps_the_window_open,
        ),
        Piece::new(
            "saving_with_a_running_job_closes_at_once",
            existing_install,
            saving_with_a_running_job_closes_at_once,
        ),
    ]
}

/// A template design on the Edit tab.
fn design(ctx: &mut Ctx<'_>) -> Option<MainWindow> {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return None;
    }
    Some(ctx.app.ui().clone_strong())
}

fn request_close(ui: &MainWindow) {
    ui.window().dispatch_event(WindowEvent::CloseRequested);
    pump(150);
}

/// An edit after a close-save took its snapshot must keep the window open and dirty.
pub(super) fn close_save_after_edit(ctx: &mut Ctx<'_>) {
    let Some(ui) = design(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    let blocked = ctx.scratch_file("close-save-edit.psdd");
    let sentinel = b"existing file";
    if !ctx.expect(
        fs::write(&blocked, sentinel).is_ok(),
        "close-edit",
        "Could not seed a save conflict.",
    ) {
        return;
    }
    let Some(before) = harness_support::editor_design() else {
        ctx.expect(false, "close-edit", "the original design is missing");
        return;
    };
    harness_support::queue_picker_path(blocked.clone());
    request_close(&ui);
    if !ctx.wait_for("the close question appears", WAIT, || {
        ui.get_close_confirm_open()
    }) {
        return;
    }
    let question = ui.get_close_question();
    let save = Control::named(&question.save_label).inside_component("ConfirmActionDialog");
    let credit = match driving::press(ctx.app, save) {
        Ok(credit) => credit,
        Err(why) => {
            ctx.expect(false, "close-edit-save", why);
            return;
        }
    };
    let asked = ctx.wait_for("close save reaches overwrite confirmation", WAIT, || {
        editor.get_write_confirm_open()
    });
    credit.judge(asked);
    if !asked {
        return;
    }
    let gate = harness_support::NATIVE_WRITERS.block();
    let mark = harness_support::message_mark();
    editor.invoke_write_confirm_accept();
    if !ctx.wait_for("the earlier snapshot parks on the writer", SAVE_WAIT, || {
        gate.waiting() == 1
    }) {
        return;
    }
    if let Err(why) = duplicate_first_tier(ctx.app) {
        ctx.expect(false, "close-edit-duplicate", why);
        return;
    }
    let later = harness_support::editor_design();
    let pending = ctx.expect(
        gate.waiting() == 1 && fs::read(&blocked).is_ok_and(|bytes| bytes == sentinel)
            && later.as_ref().is_some_and(|design| design.tiers.len() == before.tiers.len() + 1)
            && editor.get_is_dirty(),
        "close-edit-held",
        "the live design needs one extra tier while the earlier write is parked",
    );
    gate.release();
    if !ctx.wait_for("the earlier revision reaches the close guard", SAVE_WAIT, || {
        ui.get_close_confirm_open()
    }) {
        return;
    }
    let sentence = "The design changed while saving. Review the current design before continuing.";
    let warned = ctx.expect_message(mark, "warning", sentence);
    let stored = fs::read_to_string(&blocked).ok().and_then(|text| design_from_str(&text).ok());
    ctx.expect(
        pending && warned && ui.window().is_visible() && editor.get_is_dirty()
            && !ui.get_close_question().save_label.is_empty()
            && Control::named(&ui.get_close_question().save_label).inside_component("ConfirmActionDialog")
                .find_all(&ctx.app.main_view()).len() == 1
            && harness_support::editor_design() == later
            && stored.is_some_and(|saved| saved.design.tiers == before.tiers && saved.design.tier_ids_eq(&before))
            && harness_support::messages_since(mark).iter().filter(|message| {
                message.window == "MainWindow" && message.kind == "warning" && message.text == sentence
            }).count() == 1,
        "close-edit",
        "the disk must hold the earlier tiers and the accessible close question must leave the later edit dirty",
    );
}

/// The window stays, the question holds `sentence`, and Cancel is pressed.
fn asks_about(ctx: &mut Ctx<'_>, ui: &MainWindow, sentence: &str) {
    request_close(ui);
    let message = ui.get_close_question().message;
    ctx.expect(
        ui.window().is_visible() && ui.get_close_confirm_open() && message.contains(sentence),
        "close-names-the-editor",
        format!("closing did not ask about {sentence:?}: {message:?}"),
    );
    ui.set_close_confirm_open(false);
    pump(100);
}

fn closing_asks_for_every_editor(ctx: &mut Ctx<'_>) {
    const CHECK: &str = "close-names-the-editor";
    let Some(ui) = design(ctx) else {
        return;
    };
    if save_as(ctx, "close_editors.psdd").is_none() {
        return;
    }

    let raw = ui.global::<RawTextModel>();
    if !open_edit_as_text(ctx, &ui) {
        return;
    }
    let typed = format!("{}a", raw.get_text());
    raw.invoke_text_edited(typed.into());
    asks_about(ctx, &ui, TEXT_SENTENCE);
    ctx.expect(
        raw.get_is_open() && raw.get_text_differs(),
        CHECK,
        "the typed text is gone",
    );
    raw.invoke_close();
    pump(200);

    let viewport = ui.global::<ViewportModel>();
    if !ctx.expect(
        material_editor::open_on(&ui, ""),
        CHECK,
        "the Material Editor did not open",
    ) {
        return;
    }
    if let Err(why) = type_text(ctx.app, "Material Name", "Close test") {
        ctx.expect(false, CHECK, why);
        return;
    }
    asks_about(ctx, &ui, MATERIAL_SENTENCE);
    ctx.expect(
        viewport.get_material_editor_open(),
        CHECK,
        "the Material Editor is gone",
    );
    viewport.set_material_editor_open(false);
    pump(200);

    let library = ui.global::<LibraryModel>();
    library.set_metadata_editor_open(true);
    pump(300);
    if let Err(why) = type_text(ctx.app, "Title:", "Close test") {
        ctx.expect(false, CHECK, why);
        return;
    }
    asks_about(ctx, &ui, METADATA_SENTENCE);
    ctx.expect(
        library.get_metadata_editor_open(),
        CHECK,
        "the metadata editor is gone",
    );
    library.set_metadata_editor_open(false);
    pump(200);

    let Some(window) = open_pattern_window(ctx, &ui) else {
        return;
    };
    let pattern = window.global::<ColorPatternModel>();
    pattern.invoke_add_zone(0);
    if !ctx.wait_for("the pattern has an edit", WAIT, || pattern.get_dirty()) {
        return;
    }
    asks_about(ctx, &ui, PATTERN_SENTENCE);
    ctx.expect(
        harness_support::color_pattern_window().is_some() && pattern.get_dirty(),
        CHECK,
        "the pattern's edit is gone",
    );
    pattern.invoke_discard_confirmed();
    pump(200);
}

/// Opens Edit as Text and waits until it shows the design's text.
fn open_edit_as_text(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let raw = ui.global::<RawTextModel>();
    raw.invoke_open();
    ctx.wait_for("Edit as Text shows the text", SAVE_WAIT, || {
        raw.get_is_open() && !raw.get_busy() && !raw.get_text().is_empty()
    })
}

fn open_pattern_window(ctx: &mut Ctx<'_>, ui: &MainWindow) -> Option<ColorPatternWindow> {
    harness_support::open_color_pattern_window(ui);
    if !ctx.wait_for("the Color Pattern window", WAIT, || {
        harness_support::color_pattern_window().is_some()
    }) {
        return None;
    }
    harness_support::color_pattern_window()
}

const CLEAN_CHECK: &str = "close-without-edits";

/// A design without unsaved changes.
fn saved_design(ctx: &mut Ctx<'_>) -> Option<MainWindow> {
    let ui = design(ctx)?;
    save_as(ctx, "close_clean.psdd")?;
    Some(ui)
}

fn closes_at_once(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    request_close(ui);
    ctx.expect(
        !ui.window().is_visible() && !ui.get_close_confirm_open(),
        CLEAN_CHECK,
        "an editor without edits held the window",
    );
}

fn an_editor_without_edits_asks_nothing(ctx: &mut Ctx<'_>) {
    let Some(ui) = saved_design(ctx) else {
        return;
    };
    if open_edit_as_text(ctx, &ui) {
        closes_at_once(ctx, &ui);
    }
}

fn an_unedited_material_editor_asks_nothing(ctx: &mut Ctx<'_>) {
    let Some(ui) = saved_design(ctx) else {
        return;
    };
    if ctx.expect(
        material_editor::open_on(&ui, ""),
        CLEAN_CHECK,
        "the Material Editor did not open",
    ) {
        closes_at_once(ctx, &ui);
    }
}

fn an_unedited_metadata_editor_asks_nothing(ctx: &mut Ctx<'_>) {
    let Some(ui) = saved_design(ctx) else {
        return;
    };
    ui.global::<LibraryModel>().set_metadata_editor_open(true);
    pump(300);
    closes_at_once(ctx, &ui);
}

fn an_unedited_color_pattern_window_asks_nothing(ctx: &mut Ctx<'_>) {
    let Some(ui) = saved_design(ctx) else {
        return;
    };
    if open_pattern_window(ctx, &ui).is_some() {
        pump(200);
        closes_at_once(ctx, &ui);
    }
}

fn a_held_editor_keeps_the_window_open(ctx: &mut Ctx<'_>) {
    const CHECK: &str = "close-held-editor";
    const BUSY: &str = "Finish the active design edit, then try again.";
    let Some(ui) = design(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    ctx.expect(editor.get_is_dirty(), CHECK, "a new template is not dirty");
    let mark = harness_support::message_mark();
    harness_support::with_editor_held(|| {
        ui.window().dispatch_event(WindowEvent::CloseRequested);
    });
    pump(150);
    let warned = harness_support::messages_since(mark)
        .iter()
        .any(|message| message.kind == "warning" && message.text == BUSY);
    ctx.expect(
        ui.window().is_visible() && !ui.get_close_confirm_open() && warned,
        CHECK,
        "a held editor must keep the window open and say why",
    );
    request_close(&ui);
    ctx.expect(
        ui.get_close_confirm_open(),
        CHECK,
        "the free editor was not asked about",
    );
    ui.set_close_confirm_open(false);
    ctx.expect_message(mark, "warning", BUSY);
}

fn saving_with_a_running_job_closes_at_once(ctx: &mut Ctx<'_>) {
    const CHECK: &str = "close-save-with-a-job";
    let Some(ui) = design(ctx) else {
        return;
    };
    let output = ctx.scratch_file("close-job-output");
    if !ctx.expect(
        std::fs::create_dir_all(&output).is_ok(),
        CHECK,
        "Could not create the output folder.",
    ) {
        return;
    }
    use_cpu_for_queue_fixture(&ui);
    let _hold = harness_support::hold_render_jobs();
    let jobs = ui.global::<RenderJobsModel>();
    let before = jobs.get_rows().row_count();
    harness_support::queue_picker_path(output);
    jobs.invoke_add_still_jobs(32, 32, HELD_STILL_SAMPLES, 0, 0, 4);
    if !ctx.wait_for("a still job is queued", SAVE_WAIT, || {
        jobs.get_rows().row_count() > before
    }) {
        return;
    }
    harness_support::clear_picker_answers();
    jobs.invoke_start_queue();
    if !ctx.wait_for("the job renders", SAVE_WAIT, || {
        jobs.get_job_running() && jobs.get_rows().iter().any(|row| {
            row.state_word == "running" && row.progress > 0.0 && row.progress < 1.0
        })
    }) {
        return;
    }
    let path = ctx.scratch_file("close-with-job.psdd");
    harness_support::queue_picker_path(path.clone());
    request_close(&ui);
    ctx.expect(
        ui.get_close_question().message.contains("A render job is running."),
        CHECK,
        "the question does not name the job",
    );
    ui.invoke_close_confirm_save();
    if !ctx.wait_for("the saved design hides the window", SAVE_WAIT, || {
        !ui.window().is_visible()
    }) {
        return;
    }
    ctx.expect(
        path.is_file() && !ui.get_close_confirm_open(),
        CHECK,
        "the save asked a second time, or wrote no file",
    );
}
