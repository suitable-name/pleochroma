//! Scenarios: the keys of the library batch dialogs and the Tilt Chart in the wired window.

use super::{
    super::{
        Scenario,
        dialogs::edit_design,
        editor::{Card, show_edit_tab, template_design},
        existing_install,
    },
    focus_is_within, press_scoped_by_keys,
};
use crate::support::{Ctx, app::pump, driving::{press, scroll_to}};
use pleochroma_cut::{
    BatchModel, EditorModel, LibraryBatchModel, MainWindow, SolidPreviewModel, TiltModel,
    SettingsModel, TiltVideoExportModel,
    harness_routes::control::Control,
    harness_support::{self, editor_design_dump, focus_path},
};
use pleochroma_editor::long_jobs::LongJob;
use slint::ComponentHandle;
use std::{cell::Cell, rc::Rc, time::Duration};
use uiprobe::AccessibleRole;

/// The scenarios of this file.
pub(super) fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "the_tilt_batch_answers_keys_in_the_wired_window",
            seed: existing_install,
            run: the_tilt_batch_answers_keys_in_the_wired_window,
        },
        Scenario {
            name: "a_hidden_preview_batch_goes_on",
            seed: existing_install,
            run: a_hidden_preview_batch_goes_on,
        },
        Scenario {
            name: "keys_in_the_tilt_dialog_never_reach_the_design",
            seed: existing_install,
            run: keys_in_the_tilt_dialog_never_reach_the_design,
        },
    ]
}

/// The tilt batch dialog keeps the keyboard through its three steps, with the window's own
/// watcher, and Enter closes the summary.
fn the_tilt_batch_answers_keys_in_the_wired_window(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let batch = ui.global::<BatchModel>();
    let held = Rc::new(Cell::new(None));
    let weak = ui.as_weak();
    let holder = Rc::clone(&held);
    batch.on_tilt_generate_confirmed(move || {
        if let Some(ui) = weak.upgrade() {
            ui.global::<BatchModel>().set_tilt_confirming(false);
            holder.set(Some(harness_support::hold_long_job(&ui, LongJob::TiltBatch)));
        }
    });
    batch.on_tilt_cancel(|| {});
    let weak = ui.as_weak();
    batch.on_tilt_close(move || {
        if let Some(ui) = weak.upgrade() {
            ui.global::<BatchModel>().set_tilt_visible(false);
        }
    });
    batch.set_tilt_confirming(true);
    batch.set_tilt_offer_count(2);
    batch.set_tilt_visible(true);
    pump(150);
    expect_tilt_dialog_focus(ctx, &ui, "offer");

    if !press_scoped_by_keys(ctx, "TiltBatchDialog", "Compute") {
        return;
    }
    pump(150);
    expect_tilt_dialog_focus(ctx, &ui, "running");

    if !press_scoped_by_keys(ctx, "TiltBatchDialog", "Cancel") {
        return;
    }
    pump(150);
    expect_tilt_dialog_focus(ctx, &ui, "after Cancel");
    batch.set_tilt_done(true);
    drop(held.take());
    pump(150);
    expect_tilt_dialog_focus(ctx, &ui, "done");

    ctx.press("Return");
    pump(150);
    ctx.expect(
        !batch.get_tilt_visible(),
        "tilt-batch-enter",
        "Enter did not close the summary",
    );
}

fn expect_tilt_dialog_focus(ctx: &mut Ctx<'_>, ui: &MainWindow, step: &str) {
    ctx.expect(
        focus_is_within(ui, "TiltBatchDialog"),
        "tilt-batch-keyboard",
        format!("{step}: focus is {:?}", focus_path(ui.window())),
    );
}

/// Escape on a running preview batch hides its dialog; the batch runs on and keeps its chip.
fn a_hidden_preview_batch_goes_on(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let batch = ui.global::<BatchModel>();
    // Dropping the guard ends the job, so it lives to the end of the scenario.
    let _held = harness_support::hold_long_job(&ui, LongJob::PreviewBatch);
    batch.set_preview_confirming(false);
    batch.set_preview_visible(true);
    pump(150);
    ctx.press("Escape");
    pump(150);
    ctx.expect(
        !batch.get_preview_visible(),
        "preview-batch-hidden",
        "Escape did not hide the running preview batch",
    );
    ctx.expect(
        batch.get_preview_batch_running(),
        "preview-batch-goes-on",
        "hiding the dialog ended the batch",
    );
    ctx.expect(
        ui.global::<LibraryBatchModel>().get_chip_visible(),
        "preview-batch-chip",
        "the hidden batch has no chip",
    );
}

const TILT_DIALOG: &str = "PerformanceGraphDialog";

const fn samples_slider() -> Control<'static> {
    Control::named("Samples per Pixel, as a Power of Two")
        .role(AccessibleRole::Slider)
        .inside_component("TiltVideoQuality")
}

fn slider_holds_keyboard(ctx: &Ctx<'_>) -> bool {
    let path = focus_path(ctx.app.ui().window());
    // Slint's Slider forwards to SliderBase's zero-size FocusScope. Read its
    // ancestry directly even if a Tab moved the control outside the visible query.
    path.iter().any(|part| part == "SliderBase")
        && path.iter().any(|part| part == "TiltVideoQuality")
}

/// Unfolds the video section and chooses the renderer that has the samples slider.
fn show_video_samples(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let fold = Control::named("Export Tilt Video")
        .role(AccessibleRole::Button)
        .inside_component(TILT_DIALOG);
    let unfolded = scroll_to(ctx.app, TILT_DIALOG, fold).and_then(|()| press(ctx.app, fold));
    let unfold = match unfolded {
        Ok(credit) => credit,
        Err(why) => return ctx.expect(false, "video-section", why),
    };
    let renderer = Control::named("Path-Traced")
        .role(AccessibleRole::RadioButton)
        .inside_component("TiltVideoQuality");
    let pressed = scroll_to(ctx.app, TILT_DIALOG, renderer).and_then(|()| press(ctx.app, renderer));
    let picked = match pressed {
        Ok(credit) => credit,
        Err(why) => {
            unfold.failed();
            return ctx.expect(false, "video-renderer", why);
        }
    };
    let video = ui.global::<TiltVideoExportModel>();
    let scrolled = scroll_to(ctx.app, TILT_DIALOG, samples_slider());
    let shown = video.get_engine_index() == 0 && scrolled.is_ok()
        && !samples_slider().find_all(&ctx.app.main_view()).is_empty();
    picked.judge(shown);
    unfold.judge(shown);
    ctx.expect(
        shown,
        "video-section",
        format!("the path-traced samples slider is not usable, engine {}, scroll {scrolled:?}", video.get_engine_index()),
    )
}

/// Walks the dialog by Tab rather than putting the keyboard on the slider with the pointer.
fn tab_to_samples(ctx: &mut Ctx<'_>) -> bool {
    let reached = (0..200).any(|_| {
        ctx.press("Tab");
        slider_holds_keyboard(ctx)
    });
    ctx.expect(
        reached,
        "control-reached",
        format!("Tab never reaches the video samples slider, focus {:?}", focus_path(ctx.app.ui().window())),
    )
}

/// The tabbed slider responds to an arrow and can be returned to its original value.
fn samples_accept_arrows(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let video = ui.global::<TiltVideoExportModel>();
    let original = video.get_sample_exponent_raw();
    let Ok(ceiling) = i16::try_from(ui.global::<SettingsModel>().get_export_samples_max_exponent()) else {
        return ctx.expect(false, "tilt-samples-ceiling", "the samples exponent ceiling is too large");
    };
    let (step, back, delta) = if original + 1.0 <= f32::from(ceiling) {
        ("Right", "Left", 1.0)
    } else {
        ("Left", "Right", -1.0)
    };
    ctx.press(step);
    let changed = video.get_sample_exponent_raw();
    ctx.press(back);
    let restored = video.get_sample_exponent_raw();
    ctx.expect(
        (changed - original - delta).abs() < f32::EPSILON
            && (restored - original).abs() < f32::EPSILON && slider_holds_keyboard(ctx),
        "tilt-samples-arrows",
        format!("samples exponent from {original} to {changed}, restored {restored}"),
    )
}

/// No key pressed in a control of the Tilt Chart changes the design behind it.
fn keys_in_the_tilt_dialog_never_reach_the_design(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) || !edit_design(ctx) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    let preview = ui.global::<SolidPreviewModel>();
    let tilt = ui.global::<TiltModel>();
    let before = editor_design_dump();
    let saved = (preview.get_view_mode(), ui.get_active_tab());
    tilt.invoke_toggle_dialog();
    if !ctx.wait_for("the Tilt Chart has opened", Duration::from_secs(30), || tilt.get_dialog_open())
        || !show_video_samples(ctx, &ui)
        || !tab_to_samples(ctx)
        || !samples_accept_arrows(ctx, &ui)
    {
        return;
    }
    let mark = harness_support::message_mark();
    for chord in ["Ctrl+Z", "Ctrl+S", "Ctrl+N", "Ctrl+2", "F5", "3"] {
        ctx.press(chord);
        ctx.expect(
            slider_holds_keyboard(ctx),
            "tilt-samples-keeps-focus",
            format!("{chord} left the keyboard at {:?}", focus_path(ui.window())),
        );
    }
    pump(150);
    ctx.expect(
        editor_design_dump() == before
            && (preview.get_view_mode(), ui.get_active_tab()) == saved
            && !editor.get_new_dialog_open()
            && tilt.get_dialog_open(),
        "tilt-dialog-blocks-shortcuts",
        "a key pressed in the Tilt Chart acted on the window behind it",
    );
    let said = harness_support::messages_since(mark);
    ctx.expect(
        said.is_empty(),
        "tilt-dialog-silent",
        format!("{} messages were posted", said.len()),
    );
    tilt.set_dialog_open(false);
    pump(150);
}
