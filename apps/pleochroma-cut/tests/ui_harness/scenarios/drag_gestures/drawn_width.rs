//! Scenarios: the side panel is drawn as wide as there is room for, and the width the cutter
//! chose stays.

use super::super::{Scenario, existing_install};
use super::{design, first_start::stored_number};
use crate::support::{
    Ctx,
    app::{pump, wait_until},
};
use pleochroma_cut::{EditorModel, GuideModel, GuideStepData, LayoutPart, LibraryModel};
use slint::{ComponentHandle, ModelRc, VecModel};
use std::time::Duration;

/// The width the cutter chose.
const CHOSEN: f32 = 900.0;
/// The narrowest the picture may be.
const PICTURE_MIN: f32 = 380.0;

/// The scenarios of this file.
pub(super) fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "the_picture_keeps_380_px_when_a_lesson_opens",
            seed: existing_install,
            run: lesson_opens,
        },
        Scenario {
            name: "a_smaller_window_does_not_change_the_chosen_width",
            seed: existing_install,
            run: smaller_window,
        },
    ]
}

/// A design in a 1700 px window with the library open and the chosen width stored.
fn chosen_width(ctx: &mut Ctx<'_>) -> bool {
    if !design(ctx) {
        return false;
    }
    ctx.app.set_size(1700, 900);
    let ui = ctx.app.ui().clone_strong();
    ui.global::<LibraryModel>().set_panel_collapsed(false);
    let editor = ui.global::<EditorModel>();
    editor.set_dock_width(CHOSEN);
    editor.invoke_layout_edited(LayoutPart::DockWidth);
    pump(600);
    true
}

/// The drawn width of the first component of the kind `kind`.
fn drawn(ctx: &Ctx<'_>, kind: &'static str) -> Option<f32> {
    ctx.app
        .main_view()
        .root
        .query_descendants()
        .match_inherits(kind)
        .find_first()
        .map(|element| element.size().width)
}

/// The panel is drawn `panel` wide, the picture keeps its minimum and the choice stays.
fn expect_widths(ctx: &mut Ctx<'_>, step: &str, panel: Option<f32>) {
    let side = drawn(ctx, "DesignPanel");
    let picture = drawn(ctx, "SolidViewportView");
    let chosen = ctx.app.ui().global::<EditorModel>().get_dock_width();
    let panel_fits = panel.is_none_or(|wanted| side.is_some_and(|w| (w - wanted).abs() < 0.5));
    ctx.expect(
        panel_fits
            && picture.is_some_and(|w| w >= PICTURE_MIN - 0.5)
            && (chosen - CHOSEN).abs() < 0.5,
        "panel-drawn-width",
        format!("{step}: panel {side:?}, picture {picture:?}, chosen {chosen}"),
    );
}

fn lesson_opens(ctx: &mut Ctx<'_>) {
    if !chosen_width(ctx) {
        return;
    }
    expect_widths(ctx, "before the lesson", Some(CHOSEN));
    let ui = ctx.app.ui().clone_strong();
    let guide = ui.global::<GuideModel>();
    guide.set_steps(ModelRc::new(VecModel::from(vec![GuideStepData {
        title: "A free step".into(),
        completion: "manual".into(),
        ..GuideStepData::default()
    }])));
    guide.set_step_index(0);
    guide.set_open(true);
    pump(600);
    expect_widths(ctx, "with the lesson open", None);
    guide.invoke_close();
    pump(600);
    expect_widths(ctx, "after the lesson", Some(CHOSEN));
    ctx.check_health("a lesson beside a wide panel");
}

fn smaller_window(ctx: &mut Ctx<'_>) {
    if !chosen_width(ctx) {
        return;
    }
    ctx.app.set_size(1200, 900);
    pump(600);
    expect_widths(ctx, "in the smaller window", None);
    ctx.app.set_size(1700, 900);
    pump(700);
    expect_widths(ctx, "back in the large window", Some(CHOSEN));
    let kept = wait_until(Duration::from_secs(5), || {
        stored_number("editor_dock_width").is_some_and(|width| (width - 900.0).abs() < 0.5)
    });
    ctx.expect(
        kept,
        "panel-chosen-width-stored",
        format!(
            "the file holds the width {:?}",
            stored_number("editor_dock_width")
        ),
    );
    ctx.check_health("a smaller window and back");
}
