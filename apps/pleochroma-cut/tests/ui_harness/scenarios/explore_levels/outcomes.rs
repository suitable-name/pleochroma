//! Scenarios over the whole window: the cards work again after Undo, a problem goes with its
//! design, the picture names the job that holds it, and the picture stands alone where the gallery
//! covers it.

use super::{
    super::{Scenario, dialogs::nudge_first_tier, existing_install},
    open_staged, open_staged_gallery,
};
use crate::support::{
    Ctx,
    app::{DEFAULT_SIZE, pump},
    driving,
};
use pleochroma_cut::{
    EditorModel, MainWindow, PathsAlone, PathsModel, ViewportModel,
    harness_routes::control::Control, harness_support,
};
use pleochroma_editor::{explore_view::text::STALE_TEXT, long_jobs::LongJob};
use slint::{ComponentHandle, Model};
use std::time::Duration;

/// The longest wait for an answer of the app.
const ANSWER_WAIT: Duration = Duration::from_secs(60);

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "apply_works_again_after_apply_and_undo",
            seed: existing_install,
            run: apply_after_undo,
        },
        Scenario {
            name: "the_red_box_is_gone_when_the_design_is_fixed",
            seed: existing_install,
            run: red_box_goes,
        },
        Scenario {
            name: "the_picture_names_design_paths_while_it_runs",
            seed: existing_install,
            run: picture_names_the_job,
        },
        Scenario {
            name: "the_link_brings_the_picture_in_front_of_the_gallery",
            seed: existing_install,
            run: link_brings_the_picture,
        },
        Scenario {
            name: "a_preview_keeps_its_bar_and_the_split_layout_shows_none",
            seed: existing_install,
            run: preview_bar_and_split,
        },
    ]
}

/// The angle of the first pavilion tier of the open design.
fn pavilion_angle() -> Option<f64> {
    let (_, tiers) = harness_support::editor_tiers()?;
    tiers
        .iter()
        .map(|tier| tier.angle_deg)
        .find(|angle| *angle < 0.0)
}

fn apply_after_undo(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_staged(ctx, 2) else {
        return;
    };
    let before = pavilion_angle();
    let paths = ui.global::<PathsModel>();
    paths.invoke_apply(0);
    pump(500);
    let credit = ctx.press_or_drive(Control::named("Undo"), |app| {
        app.ui().global::<EditorModel>().invoke_undo();
    });
    pump(500);
    if let Some(credit) = credit {
        credit.judge(pavilion_angle() == before);
    }
    let mark = harness_support::message_mark();
    paths.invoke_apply(1);
    pump(500);
    let after = pavilion_angle();
    let said = harness_support::messages_since(mark);
    ctx.expect(
        before
            .zip(after)
            .is_some_and(|(before, after)| (before - after - 1.0).abs() < 1e-9)
            && !said.iter().any(|message| message.text.contains(STALE_TEXT)),
        "paths-apply-after-undo",
        format!("the pavilion went from {before:?} to {after:?}; said {said:?}"),
    );
    ctx.check_health("Paths apply after Undo");
}

fn red_box_goes(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_staged(ctx, 2) else {
        return;
    };
    let paths = ui.global::<PathsModel>();
    let fault = harness_support::refuse_next_thread("paths-sense");
    paths.invoke_look_at_design();
    if !ctx.wait_for("the refused look is told", ANSWER_WAIT, || {
        !paths.get_status().is_empty()
    }) {
        return;
    }
    ctx.expect(
        fault.reached(),
        "paths-look-refused",
        "the refusal was not reached",
    );
    let nudged = nudge_first_tier(&ui);
    if !ctx.expect(nudged, "paths-status-edit", "the nudge changed nothing") {
        return;
    }
    pump(300);
    ctx.expect(
        paths.get_status().is_empty(),
        "paths-status-gone",
        format!("after the edit the box says {:?}", paths.get_status()),
    );
    ctx.check_health("Paths problem across an edit");
}

/// Records a finding unless the picture says `wanted`.
fn expect_reason(ctx: &mut Ctx<'_>, ui: &MainWindow, wanted: &str) {
    pump(300);
    let said = ui.global::<ViewportModel>().get_render_hold_reason();
    ctx.expect(
        said.as_str() == wanted,
        "paths-hold-reason",
        format!("the picture says {said:?}, not {wanted:?}"),
    );
}

fn picture_names_the_job(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_staged(ctx, 2) else {
        return;
    };
    let paths = harness_support::hold_long_job(&ui, LongJob::DesignPaths);
    expect_reason(ctx, &ui, "Paused while Design Paths runs");
    drop(paths);
    let optimize = harness_support::hold_long_job(&ui, LongJob::Optimize);
    expect_reason(ctx, &ui, "Paused while Optimize runs");
    drop(optimize);
    let paths = harness_support::hold_long_job(&ui, LongJob::DesignPaths);
    let optimize = harness_support::hold_long_job(&ui, LongJob::Optimize);
    drop(optimize);
    expect_reason(ctx, &ui, "Paused while Design Paths runs");
    drop(paths);
    expect_reason(ctx, &ui, "");
    ctx.check_health("Paths render hold");
}

/// The staged result with the gallery open in a window of `size`; `None` after a finding.
fn open_gallery(ctx: &mut Ctx<'_>, size: (u32, u32), mode: i32) -> Option<MainWindow> {
    let ui = open_staged_gallery(ctx, 2)?;
    ctx.app.set_size(size.0, size.1);
    pump(500);
    let paths = ui.global::<PathsModel>();
    ctx.expect(
        paths.get_mode() == mode,
        "paths-gallery-mode",
        format!("the gallery is in mode {}, not {mode}", paths.get_mode()),
    )
    .then_some(ui)
}

/// Records a finding unless the bar reads `text`, with "Apply" only for `apply`.
fn expect_bar(ctx: &mut Ctx<'_>, ui: &MainWindow, text: &str, apply: bool) {
    let paths = ui.global::<PathsModel>();
    let app = &*ctx.app;
    let read = || {
        let view = app.main_view();
        let bars = Control::named("Preview Bar").role(uiprobe::AccessibleRole::Groupbox)
            .inside_component("PathsGallery").find_all(&view);
        let said = match bars.as_slice() {
            [bar] => bar.accessible_description(),
            _ => None,
        };
        let has_button = |label| {
            !Control::named(label).inside_component("PreviewBar").find_all(&view).is_empty()
        };
        (said, has_button("Back to Paths"), has_button("Apply"))
    };
    let shown = crate::support::reach("the live preview bar names the displayed picture", ANSWER_WAIT, || {
        let (said, back, applies) = read();
        paths.get_viewport_alone() && said.as_deref() == Some(text) && back && applies == apply
            && (!apply || paths.get_preview_shown())
    });
    let facts = read();
    ctx.expect(shown.is_ok(), "paths-bar", format!("expected {text:?}, got {facts:?}"));
}

/// Presses "Back to Paths"; records a finding unless the gallery is `back` in front.
fn back_to_paths(ctx: &mut Ctx<'_>, back: impl Fn() -> bool) {
    let control = Control::named("Back to Paths").inside_component("PreviewBar");
    let pressed = driving::press(ctx.app, control);
    pump(500);
    let back = back();
    let why = pressed.as_ref().err().cloned();
    ctx.expect(
        why.is_none() && back,
        "paths-bar-back",
        why.unwrap_or_else(|| "\"Back to Paths\" did not bring the cards back".to_owned()),
    );
    if let Ok(credit) = pressed {
        credit.judge(back);
    }
}

fn link_brings_the_picture(ctx: &mut Ctx<'_>) {
    if let Some(ui) = open_gallery(ctx, (1366, 768), 2) {
        let paths = ui.global::<PathsModel>();
        paths.invoke_show_in_live_render(1);
        expect_bar(ctx, &ui, "Showing: Viewer's Reflection", false);
        back_to_paths(ctx, || {
            !paths.get_viewport_alone() && paths.get_alone() == PathsAlone::No
        });
        ctx.check_health("Paths link in front of the gallery");
    }
    ctx.app.set_size(DEFAULT_SIZE.0, DEFAULT_SIZE.1);
}

fn preview_bar_and_split(ctx: &mut Ctx<'_>) {
    if let Some(ui) = open_gallery(ctx, (1366, 768), 2) {
        let paths = ui.global::<PathsModel>();
        let Some(card) = paths.get_cards().row_data(0) else {
            ctx.expect(false, "paths-preview-card", "the gallery has no first path to preview");
            ctx.app.set_size(DEFAULT_SIZE.0, DEFAULT_SIZE.1);
            return;
        };
        paths.invoke_preview(0);
        expect_bar(ctx, &ui, &format!("Previewing: {}", card.title), true);
        back_to_paths(ctx, || !paths.get_viewport_alone());
        // "Preview" again ends the preview.
        paths.invoke_preview(0);
        if !ctx.wait_for("the first preview ends before resizing", ANSWER_WAIT, || {
            paths.get_previewed() < 0 && !paths.get_preview_shown()
        }) {
            ctx.app.set_size(DEFAULT_SIZE.0, DEFAULT_SIZE.1);
            return;
        }

        // The gallery splits at 1,122 px of its own slot, after the library and Tiers columns
        // take their widths. Measure the slot as well as the mode.
        ctx.app.set_size(2560, 1080);
        pump(500);
        let view = ctx.app.main_view();
        let slot = view.root.query_descendants().match_inherits("PathsGallery").find_first()
            .map(|gallery| gallery.size().width);
        let split = paths.get_mode() == 3 && slot.is_some_and(|width| width >= 1122.0);
        if !ctx.expect(
            split,
            "paths-split-mode",
            format!("window {:?}, gallery slot {slot:?}, mode {}", view.size, paths.get_mode()),
        ) {
            ctx.app.set_size(DEFAULT_SIZE.0, DEFAULT_SIZE.1);
            return;
        }
        paths.invoke_preview(0);
        let app = &*ctx.app;
        let shown = crate::support::reach("the first path appears in the split picture", ANSWER_WAIT, || {
            paths.get_previewed() == 0 && paths.get_preview_shown()
        });
        ctx.expect(
            shown.is_ok() && paths.get_alone() == PathsAlone::No
                && !app.main_view().has("Preview Bar"),
            "paths-split-preview",
            "a preview in the split layout shows the bar",
        );
        paths.invoke_show_in_live_render(1);
        pump(500);
        ctx.expect(
            paths.get_alone() == PathsAlone::No && !ctx.app.main_view().has("Preview Bar"),
            "paths-split-layer",
            "a layer in the split layout shows the bar",
        );
        ctx.check_health("Paths preview bar and split layout");
    }
    ctx.app.set_size(DEFAULT_SIZE.0, DEFAULT_SIZE.1);
}
