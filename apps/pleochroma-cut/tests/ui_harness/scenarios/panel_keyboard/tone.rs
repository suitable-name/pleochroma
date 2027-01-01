//! The sliders of the custom objective in the wired window: each move brings the tone note and
//! the time estimate up to date.

use super::{MINIMUM_SIZE, OPTIMIZE_TAB, Scenario, is_shown, resize};
use super::super::{
    editor::{Card, show_edit_tab, template_design},
    existing_install,
};
use crate::support::{Ctx, app::pump, driving, effects::Credit};
use pleochroma_cut::{EditorModel, OptimizeModel, harness_routes::control::Control};
use slint::{ComponentHandle, Model, platform::Key};
use std::time::Duration;
use uiprobe::AccessibleRole;

/// How the tone note of a stone without body color begins.
const NO_BODY_COLOR: &str = "The material has no body color";
/// What the estimate of a run with a pattern term says.
const ROCKS: &str = "each try also rocks the stone";

pub(super) fn scenario() -> Scenario {
    Scenario {
        name: "the_tone_note_and_the_estimate_follow_the_custom_sliders",
        seed: existing_install,
        run: the_tone_note_and_the_estimate_follow_the_custom_sliders,
    }
}

/// Presses the slider labelled `label` with the pointer; a missing one is a finding.
fn press_slider(ctx: &mut Ctx<'_>, label: &str, name: &str) -> Option<Credit> {
    let slider = Control::named(label).role(AccessibleRole::Slider);
    driving::pointer_press(ctx.app, slider)
        .inspect_err(|why| {
            let detail = format!("the {name} slider is not shown: {why}");
            ctx.expect(false, "tone-sliders", detail);
        })
        .ok()
}

fn the_tone_note_and_the_estimate_follow_the_custom_sliders(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    let model = ui.global::<OptimizeModel>();
    ctx.wait_for(
        "the new design's first solve ends",
        Duration::from_secs(60),
        || !editor.get_solve_running(),
    );
    editor.invoke_set_material_from_guess("Diamond".into());
    ctx.wait_for(
        "the solve after the material change ends",
        Duration::from_secs(60),
        || !editor.get_solve_running(),
    );
    editor.set_inspector_tab(OPTIMIZE_TAB);
    editor.set_inspector_collapsed(false);
    if !resize(ctx, MINIMUM_SIZE.0) {
        return;
    }
    let labels = model.get_preset_labels();
    let custom = labels
        .row_data(labels.row_count().saturating_sub(1))
        .unwrap_or_default();
    match driving::press(ctx.app, Control::named(&custom)) {
        Ok(credit) => credit.judge(
            usize::try_from(model.get_preset_index()) == Ok(labels.row_count().saturating_sub(1)),
        ),
        Err(why) => {
            ctx.expect(
                false,
                "tone-sliders",
                format!("the Custom tile is not shown: {why}"),
            );
            return;
        }
    }
    pump(300);

    let Some(tone) = press_slider(ctx, "Tone Weight", "Tone") else {
        return;
    };
    driving::stroke_for(ui.window(), Key::End, 60);
    pump(300);
    // The End key reaches the slider only when the press gave it the keyboard.
    tone.judge((editor.get_optimize_weight_tone() - 3.0).abs() < 1e-3);
    let note = model.get_tone_note();
    ctx.expect(
        note.starts_with(NO_BODY_COLOR) && is_shown(ctx, &note),
        "tone-sliders",
        format!("the tone note at full Tone is \"{note}\""),
    );

    let Some(lively) = press_slider(ctx, "Lively Weight", "Lively") else {
        return;
    };
    let mut reached_the_end = false;
    for (key, rocks) in [(Key::Home, false), (Key::End, true), (Key::Home, false)] {
        driving::stroke_for(ui.window(), key, 60);
        pump(300);
        reached_the_end |= (editor.get_optimize_weight_lively() - 30.0).abs() < 1e-3;
        let estimate = model.get_estimate_text();
        ctx.expect(
            !estimate.is_empty() && estimate.contains(ROCKS) == rocks,
            "tone-sliders",
            format!("with the pattern term {rocks} the estimate is \"{estimate}\""),
        );
    }
    lively.judge(reached_the_end);
    ctx.check_health("the sliders of the custom objective");
}
