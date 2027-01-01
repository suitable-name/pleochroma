//! Measuring a trial's material while the traced picture is on screen.

use super::open_tune;
use crate::support::{Ctx, app::{pump, wait_until}, stays};
use pleochroma_cut::{
    EditorModel, MainWindow, SettingsModel, SolidPreviewModel, TrialsModel, VariantsModel,
    ViewportModel, harness_support,
};
use pleochroma_editor::trials::{PATTERN_CAPTION, PREVIEW_OTHER_VIEW_TEXT, PREVIEW_SHOWN_TEXT};
use slint::{ComponentHandle, Model};
use std::time::Duration;

fn measured_pattern(trials: &TrialsModel<'_>) -> bool {
    trials.get_selected_figures().iter().any(|group| {
        group.title == PATTERN_CAPTION
            && group.rows.iter().any(|value| !value.value.is_empty())
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Picture {
    samples: i32,
    frame: usize,
    scenes: (u64, u64),
}

impl Picture {
    fn now(viewport: &ViewportModel<'_>) -> Option<Self> {
        Some(Self {
            samples: viewport.get_render_samples_done(),
            frame: harness_support::render_generation(),
            scenes: harness_support::picture_scenes()?,
        })
    }
}

fn trace_diagnostic(ui: &MainWindow) -> String {
    let settings = ui.global::<SettingsModel>();
    let view = ui.global::<ViewportModel>();
    format!(
        "trial preview {:?}, owner {}, stage {:?}, refusal {:?}, {} of {} samples, {}x{} configured",
        ui.global::<TrialsModel>().get_selected_preview(),
        view.get_view_owner(),
        view.get_render_progress_stage(),
        view.get_trace_refusal(),
        view.get_render_samples_done(),
        view.get_render_samples_target(),
        settings.get_resolution_width(),
        settings.get_resolution_height(),
    )
}

pub(super) fn measuring_a_pattern_keeps_the_picture(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_tune(ctx) else {
        return;
    };
    let trials = ui.global::<TrialsModel>();
    trials.invoke_keep_trial();
    ui.global::<EditorModel>().set_inspector_tab(4);
    ui.global::<VariantsModel>().set_view(2);
    let preview = ui.global::<SolidPreviewModel>();
    pump(500);
    trials.invoke_select(1);
    if !ctx.wait_for("the selected trial takes the picture", Duration::from_secs(30), || {
        trials.get_selected() == 1 && trials.get_selected_preview() == PREVIEW_SHOWN_TEXT
    }) {
        return;
    }
    let frame_mark = harness_support::render_generation();
    let _trace = harness_support::allow_small_cpu_viewport_trace();
    // The stored trial remains picked; the traced mode shows the open editor design.
    preview.set_view_mode(1);
    preview.invoke_view_mode_changed(1);
    let viewport = ui.global::<ViewportModel>();
    let settled = ctx.wait_for("the picture settles", Duration::from_secs(120), || {
        trials.get_selected() == 1
            && trials.get_selected_preview() == PREVIEW_OTHER_VIEW_TEXT
            && viewport.get_view_owner() == 1
            && preview.get_path_selected()
            && viewport.get_has_render()
            && viewport.get_render_samples_target() == 8
            && viewport.get_render_samples_done() == 8
            && harness_support::render_generation() > frame_mark
            && harness_support::traced_picture_current()
    });
    if !settled {
        ctx.expect(false, "pattern-picture", trace_diagnostic(&ui));
        return;
    }
    let Some(before) = Picture::now(&viewport) else {
        ctx.expect(false, "pattern-picture", "the finished picture had no live render context");
        return;
    };
    if !ctx.expect(
        trials.get_pattern_missing() && !measured_pattern(&trials),
        "pattern-not-measured",
        "the selected trial must begin without measured pattern figures",
    ) {
        return;
    }

    let design = harness_support::editor_design_dump();
    let design_generation = harness_support::editor_generation();
    trials.invoke_measure_pattern();
    ctx.expect(
        trials.get_pattern_measuring(),
        "pattern-started",
        "the pattern measurement did not start",
    );
    let same_picture = || {
        trials.get_selected() == 1
            && trials.get_selected_preview() == PREVIEW_OTHER_VIEW_TEXT
            && viewport.get_view_owner() == 1
            && preview.get_path_selected()
            && viewport.get_has_render()
            && harness_support::editor_generation() == design_generation
            && Picture::now(&viewport) == Some(before)
    };
    let mut stayed = same_picture();
    let finished = wait_until(Duration::from_secs(120), || {
        stayed &= same_picture();
        !trials.get_pattern_measuring() && !trials.get_pattern_missing() && measured_pattern(&trials)
    });
    ctx.expect(
        finished,
        "pattern-measured",
        "the selected trial never received actual pattern figures",
    );
    let kept = stays("the picture goes on", Duration::from_secs(2), same_picture);
    ctx.expect(
        stayed && kept.is_ok() && harness_support::editor_design_dump() == design,
        "pattern-keeps-the-picture",
        format!("{kept:?}: {:?} after {before:?}", Picture::now(&viewport)),
    );
    ctx.check_health("measure the pattern beside the traced picture");
}
