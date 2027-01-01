//! Inspector height across real window sizes, including a lesson that needs Design settings.

use super::{ROOMY, design, handle, move_to, press_at, release_at};
use crate::support::{
    Ctx, HarnessApp,
    app::{pump, wait_until},
    driving,
};
use pleochroma_cut::{EditorModel, GuideModel, ParametersModel, harness_routes::control::Control, harness_support};
use pleochroma_editor::guide::{Goal, Guide, GuideCategory, GuideStep, Perform, stage_for};
use slint::ComponentHandle;
use std::time::Duration;
use uiprobe::AccessibleRole;

/// A window too short for the chosen inspector height.
const SHORT: (u32, u32) = (1600, 620);
/// A small window, for a lesson step that names the DESIGN line.
const SMALL: (u32, u32) = (1280, 620);

/// The height the inspector is drawn at.
fn inspector_element_height(app: &HarnessApp) -> Option<f32> {
    app.main_view()
        .root
        .query_descendants()
        .match_inherits("EditorInspector")
        .find_first()
        .map(|inspector| inspector.size().height)
}

/// Drags the flat split handle up by `rise` pixels in one move.
fn drag_inspector_up(ctx: &mut Ctx<'_>, rise: f32) -> bool {
    let ui = ctx.app.ui().clone_strong();
    let Some(bar) = handle(ctx.app, false) else {
        return ctx.expect(false, "split-handle", "no flat handle");
    };
    let (at, size) = (bar.absolute_position(), bar.size());
    let (x, y) = (at.x + size.width / 2.0, at.y + 4.0);
    press_at(&ui, x, y);
    move_to(&ui, x, y - rise);
    release_at(&ui, x, y - rise);
    pump(300);
    true
}

/// Registers a lesson whose real gear offset action needs the Design settings line.
fn register_design_settings_lesson() -> Result<&'static str, String> {
    const ID: &str = "harness-design-settings-line";
    let lesson = Guide::new(ID, "Turn the Index Gear", "Find the gear offset.", GuideCategory::Solving)
        .step(GuideStep::new("Turn the Index Gear", "Change the gear offset.")
            .actions(["Open the Design sheet and enter 2.5 in the gear index offset."])
            .check("The index offset is 2.5 teeth.")
            .goal(Goal::GearIndexOffset(2.5), "an offset of 2.5 teeth")
            .highlight("design_settings")
            .perform(Perform::GearIndexOffset("2.5".to_owned())));
    if !stage_for(&lesson, 0).expand_settings {
        return Err("the gear offset lesson no longer requires Design settings".to_owned());
    }
    harness_support::register_guide(lesson)?;
    Ok(ID)
}

/// Moves away from the guide's stage, then checks the real Show Me Where button gives it back.
fn lesson_step_on_the_design_line(ctx: &mut Ctx<'_>) {
    let lesson = match register_design_settings_lesson() {
        Ok(id) => id,
        Err(why) => {
            ctx.expect(false, "lesson-step", why);
            return;
        }
    };
    let ui = ctx.app.ui().clone_strong();
    let guide = ui.global::<GuideModel>();
    guide.invoke_start_guide(lesson.into());
    if !ctx.wait_for("the gear offset lesson starts", Duration::from_secs(5), || {
        guide.get_open() && guide.get_guide_id().as_str() == lesson && guide.get_step_index() == 0
    }) {
        return;
    }

    let panel = ui.global::<ParametersModel>();
    panel.invoke_show_panel(1);
    let design = Control::named("Edit Design Settings").inside_component("EditorDesignSettings");
    let wrong_stage = wait_until(Duration::from_secs(5), || {
        guide.get_stage_mismatched() && design.find_all(&ctx.app.main_view()).is_empty()
    });
    if ctx.expect(wrong_stage, "design-line-before", "the gear offset step did not detect the Stone panel") {
        match driving::press(ctx.app, Control::named("Show Me Where").inside_component("GuidePanel")) {
            Ok(credit) => {
                let shown = wait_until(Duration::from_secs(5), || {
                    !guide.get_stage_mismatched()
                        && design.find_all(&ctx.app.main_view()).iter().any(|button| {
                            button.size().width > 0.0 && button.size().height > 0.0
                        })
                });
                credit.judge(ctx.expect(shown, "design-line-step",
                    format!("the Design settings are unavailable; stage hint reads {}", guide.get_stage_hint())));
            }
            Err(why) => {
                ctx.expect(false, "design-line-step", why);
            }
        }
    }
    guide.invoke_close();
}

/// The dragged inspector height comes back after the window was short for a moment, and a
/// lesson asks for nothing nobody can do.
pub(super) fn inspector_height(ctx: &mut Ctx<'_>) {
    if !design(ctx) {
        return;
    }
    ctx.app.set_size(ROOMY.0, ROOMY.1);
    pump(400);
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    editor.set_inspector_height(400.0);
    pump(400);
    let Some((start, ceiling)) = inspector_element_height(ctx.app).zip(
        handle(ctx.app, false).and_then(|bar| bar.accessible_value_maximum())
    ) else {
        ctx.expect(false, "inspector-drag-geometry", "the inspector or its split limit is missing");
        return;
    };
    let wanted = start + 120.0;
    if !ctx.expect(
        (start - 400.0).abs() < 1.0 && wanted <= ceiling,
        "inspector-drag-geometry",
        format!("the inspector starts at {start}, target {wanted}, split limit {ceiling}"),
    ) || !drag_inspector_up(ctx, 120.0) {
        return;
    }
    let chosen = editor.get_inspector_height();
    let drawn = inspector_element_height(ctx.app);
    ctx.expect(
        (chosen - wanted).abs() < 1.0 && drawn.is_some_and(|height| (height - wanted).abs() < 1.0),
        "inspector-dragged",
        format!("the drag chose {chosen} and drew {drawn:?}, expected {wanted}"),
    );
    ctx.app.set_size(SHORT.0, SHORT.1);
    pump(600);
    let tier = Control::named("Tier")
        .role(AccessibleRole::Tab)
        .inside_component("EditorInspector");
    let reached = driving::scroll_to(ctx.app, "EditorView", tier);
    let view = ctx.app.main_view();
    let visible = tier.find_all(&view).into_iter().any(|tab| view.spot(&tab).click_point().is_some());
    let short = inspector_element_height(ctx.app);
    ctx.expect(
        reached.is_ok() && visible && short.is_some_and(|height| height > 0.0 && height < chosen)
            && (editor.get_inspector_height() - chosen).abs() < 0.5,
        "inspector-short-ceiling",
        format!("the short layout drew {short:?} and stored {}, chosen {chosen}; Tier tab visible {visible}: {reached:?}",
            editor.get_inspector_height()),
    );
    ctx.app.set_size(ROOMY.0, ROOMY.1);
    pump(600);
    let back = inspector_element_height(ctx.app);
    ctx.expect(
        (editor.get_inspector_height() - chosen).abs() < 0.5 && back == drawn,
        "inspector-height-kept",
        format!(
            "after a short window the choice is {} (was {chosen}) and {back:?} is drawn (was {drawn:?})",
            editor.get_inspector_height()
        ),
    );
    ctx.app.set_size(SMALL.0, SMALL.1);
    pump(600);
    lesson_step_on_the_design_line(ctx);
    ctx.check_health("inspector height");
}
