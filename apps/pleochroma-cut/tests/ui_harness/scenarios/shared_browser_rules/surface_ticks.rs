//! Painted scratch ticks from a real crown finish edit over the aligned Solid frame.

use super::{SETTLE, crown_row};
use crate::support::{Ctx, app::wait_until, driving, effects::Credit};
use pleochroma::optics::raytracer::camera::FACE_UP_PITCH;
use pleochroma_cut::{
    EditorModel, MainWindow, SolidPreviewModel, SurfaceModel, ViewportModel,
    harness_routes::control::Control, harness_support,
};
use pleochroma_cut_core::{Design, SurfaceGrade};
use slint::{ComponentHandle, Model};
use uiprobe::AccessibleRole;

fn camera_top(ctx: &Ctx<'_>) -> Result<Credit, String> {
    let top = Control::named("Top").inside_component("GemViewportToolbarActions");
    if !top.find_all(&ctx.app.main_view()).is_empty() {
        return driving::press(ctx.app, top);
    }

    // The narrow viewport puts the same pose in the View menu.
    let menu = Control::named("View").inside_component("GemViewportToolbarActions");
    let opened = driving::press(ctx.app, menu)?;
    let choice = Control::named("Top").inside_component("ViewMenu");
    let shown = wait_until(SETTLE, || !choice.find_all(&ctx.app.main_view()).is_empty());
    opened.judge(shown);
    if !shown {
        return Err("the View menu did not open".to_owned());
    }
    driving::press(ctx.app, choice)
}

/// Settle the starting geometry before the finish-only edits, which reuse its facet numbering.
pub(super) fn prepare_surface_frame(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let Some(crown) = crown_row() else {
        return ctx.expect(false, "shared-ticks-frame", "the template has no crown tier");
    };
    let Some(generation) = harness_support::editor_generation() else {
        return ctx.expect(false, "shared-ticks-frame", "the template has no generation");
    };
    let editor = ui.global::<EditorModel>();
    editor.set_selected_tier_index(crown);
    let solid = ui.global::<SolidPreviewModel>();
    if !solid.get_solid_selected() {
        let control = Control::named("Solid")
            .role(AccessibleRole::Button)
            .inside_component("SolidViewportToolbar");
        let press = match driving::press(ctx.app, control) {
            Ok(press) => press,
            Err(why) => return ctx.expect(false, "shared-ticks-solid", why),
        };
        let selected = solid.get_solid_selected();
        press.judge(selected);
        if !ctx.expect(selected, "shared-ticks-solid", "the Solid button did not select Solid") {
            return false;
        }
    }

    let ready = || {
        solid.get_solid_selected()
            && solid.get_has_solid()
            && solid.get_image_current()
            && !solid.get_picture_outdated()
            && ui.global::<ViewportModel>().get_view_owner() == 1
            && harness_support::editor_generation() == Some(generation)
            && harness_support::solved_masts_generation() == Some(generation)
            && harness_support::solid_view_unsettled().is_none()
    };
    if !ctx.wait_for("the template's own solved Solid frame", SETTLE, ready) {
        return false;
    }

    let images = harness_support::observe_solid_images();
    let mark = images.mark();
    let top = match camera_top(ctx) {
        Ok(top) => top,
        Err(why) => return ctx.expect(false, "shared-ticks-camera", why),
    };
    let aligned = wait_until(SETTLE, || {
        let (yaw, pitch, _) = harness_support::camera_pose();
        ready()
            && editor.get_selected_tier_index() == crown
            && yaw.abs() < 1e-6
            && (pitch - FACE_UP_PITCH).abs() < 1e-6
            && images.generations_since(mark).contains(&generation)
            && harness_support::handles_hidden_reason(ui) == "placeable"
    });
    top.judge(aligned);
    if !aligned {
        return ctx.expect(
            false,
            "shared-ticks-frame",
            format!(
                "Top did not land an aligned crown frame at generation {generation}: pose {:?}, \
                 work {:?}, handles {}; delivered {}",
                harness_support::camera_pose(),
                harness_support::solid_view_unsettled(),
                harness_support::handles_hidden_reason(ui),
                images.describe_since(mark),
            ),
        );
    }
    true
}

fn has_scratch_tick(surface: &SurfaceModel<'_>) -> bool {
    surface
        .get_ticks()
        .iter()
        .any(|tick| (tick.x1 - tick.x0).hypot(tick.y1 - tick.y0) > 0.5)
}

fn changed_crown(before: &Design, crown: usize) -> bool {
    harness_support::editor_design().is_some_and(|after| {
        after.tier_ids_eq(before)
            && after.tier_surface(crown) != before.tier_surface(crown)
            && after.tier_surface(crown).is_some_and(|surface| surface.finish.grade == SurfaceGrade::Commercial)
    })
}

/// The grade must reach the mounted overlay through its real design-version watcher.
pub(super) fn polished_crown_draws_ticks(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let editor = ui.global::<EditorModel>();
    let surface = ui.global::<SurfaceModel>();
    let (Some(crown), Some(before), Some((epoch, generation))) = (
        crown_row(),
        harness_support::editor_design(),
        harness_support::design_revision(),
    ) else {
        ctx.expect(false, "shared-ticks", "the crown or the original design is absent");
        return;
    };
    let Ok(index) = usize::try_from(crown) else {
        ctx.expect(false, "shared-ticks", "the crown index is invalid");
        return;
    };
    let previous_selection = editor.get_selected_tier_index();
    editor.set_selected_tier_index(crown);
    let marks = harness_support::surface_marks_placed();
    surface.set_show_overlay(true);
    let readable = ctx.wait_for("the unedited crown is aligned and has no scratch tick", SETTLE, || {
        surface.get_show_overlay()
            && editor.get_selected_tier_index() == crown
            && harness_support::surface_marks_placed() > marks
            && harness_support::solved_masts_match_design()
            && harness_support::handles_hidden_reason(ui) == "placeable"
            && !has_scratch_tick(&surface)
    });
    if readable {
        check_polished_crown(ctx, ui, crown, index, &before, (epoch, generation));
    }
    surface.set_show_overlay(false);
    editor.set_selected_tier_index(previous_selection);
}

fn check_polished_crown(
    ctx: &mut Ctx<'_>,
    ui: &MainWindow,
    crown: i32,
    index: usize,
    before: &Design,
    (epoch, generation): (u64, u64),
) {
    let surface = ui.global::<SurfaceModel>();
    let version = surface.get_design_version();
    let marks = harness_support::surface_marks_placed();
    let pose = harness_support::camera_pose();
    let revision = Some((epoch, generation.wrapping_add(1)));
    surface.invoke_grade_chosen(crown, 3);
    let edited = || harness_support::design_revision() == revision && changed_crown(before, index);
    let ticked = wait_until(SETTLE, || {
        edited()
            && surface.get_design_version() == version.wrapping_add(1)
            && harness_support::surface_marks_placed() > marks
            && harness_support::solved_masts_match_design()
            && harness_support::camera_pose() == pose
            && ui.global::<SolidPreviewModel>().get_solid_selected()
            && surface.get_overlay_visible()
            && has_scratch_tick(&surface)
            && !Control::component("SurfaceFinishOverlay").find_all(&ctx.app.main_view()).is_empty()
    });
    ctx.expect(
        ticked,
        "shared-ticks",
        format!(
            "crown edit {}, watched marks {} -> {}, overlay shown {}, {} marks; frame checks: {}",
            edited(),
            marks,
            harness_support::surface_marks_placed(),
            surface.get_overlay_visible(),
            surface.get_ticks().row_count(),
            harness_support::handles_hidden_reason(ui),
        ),
    );

    surface.set_show_overlay(false);
    if edited() {
        ui.global::<EditorModel>().invoke_undo();
        ctx.wait_for("undo restores the original surfaces and clears the marks", SETTLE, || {
            harness_support::editor_design().is_some_and(|now| now == *before && now.tier_ids_eq(before))
                && !surface.get_overlay_visible()
                && surface.get_ticks().row_count() == 0
        });
    }
}
