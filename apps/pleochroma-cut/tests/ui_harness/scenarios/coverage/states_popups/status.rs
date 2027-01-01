//! Picture status evidence for the banner action and the deliberately read-only notices.

use super::{
    super::overlay_states::{Base, press_until, shows, text_mark},
    Piece, existing_install, traced_view,
};
use crate::support::{Ctx, HarnessApp, app::pump, effects};
use pleochroma_cut::{EditorModel, ViewportModel, harness_routes::control::Control, harness_support};
use pleochroma_editor::long_jobs::LongJob;
use slint::{ComponentHandle, LogicalPosition, platform::{PointerEventButton, WindowEvent}};
use uiprobe::{AccessibleRole, ElementHandle};

pub(super) fn pieces() -> Vec<Piece> {
    [
        ("Design, problem banner, stale picture and graphics status", recompute as fn(&HarnessApp) -> Result<(), String>),
        ("Design, Ray-Traced graphics status", ray_graphics),
        ("Design, status pill held by Optimize", |a| held_status(a, LongJob::Optimize, 1, "Paused while Optimize runs")),
        ("Design, Ray-Traced status pill held by Deep Solve", |a| held_status(a, LongJob::DeepSolve, 4, "Paused while Deep Solve runs")),
        ("Design, status pill held by the Angle Sweep", |a| held_status(a, LongJob::AngleSweep, 1, "Paused while the Angle Sweep runs")),
    ].into_iter().map(|(name, check)| {
        Piece::new(format!("overlay:popups-design:{name}"), existing_install, move |ctx| {
            run(ctx, name, check);
        })
    }).collect()
}

fn run(ctx: &mut Ctx<'_>, name: &str, check: fn(&HarnessApp) -> Result<(), String>) {
    let answer = super::super::overlays::launch_base(ctx.app, ctx.profile, &ctx.seed, Base::Design)
        .and_then(|()| check(ctx.app));
    if let Err(why) = answer {
        ctx.expect(false, "picture-status", why);
    }
    ctx.check_health(name);
}

fn graphics_text(a: &HarnessApp, text: &str) -> bool {
    shows(a, text_mark(text).inside_component("ProblemBanner"))
}

fn recompute(a: &HarnessApp) -> Result<(), String> {
    const GRAPHICS: &str = "Graphics Status: Reacquiring the graphics card";
    traced_view(a, 1)?;
    let viewport = a.ui().global::<ViewportModel>();
    let editor = a.ui().global::<EditorModel>();
    // The test renderer is off. Supply the stale and GPU facts while using the real Solve action.
    effects::synthetic("stale Path-Traced frame and GPU status");
    viewport.set_trace_stale(true);
    viewport.set_gpu_status_text("Reacquiring the graphics card".into());
    pump(200);
    if !graphics_text(a, GRAPHICS) || !viewport.get_trace_stale() {
        return Err("the stale Path-Traced picture does not show its graphics status".to_owned());
    }
    let before = harness_support::solve_generation();
    let button = Control::named("Recompute").role(AccessibleRole::Button).inside_component("ProblemBanner");
    press_until(a, button, "Recompute lands a new solve of the editor design", || {
        harness_support::solve_generation() > before && !editor.get_solve_running()
            && viewport.get_shows_editor_design() && harness_support::solved_masts_match_design()
    })?;
    viewport.set_gpu_status_text("".into());
    Ok(())
}

fn ray_graphics(a: &HarnessApp) -> Result<(), String> {
    const GRAPHICS: &str = "Graphics Status: CPU fallback (GPU lost)";
    traced_view(a, 4)?;
    let viewport = a.ui().global::<ViewportModel>();
    effects::synthetic("Ray-Traced graphics status");
    viewport.set_gpu_status_text("CPU fallback (GPU lost)".into());
    pump(150);
    let shown = graphics_text(a, GRAPHICS);
    let recompute = Control::named("Recompute").inside_component("ProblemBanner");
    let actionless = !shows(a, recompute);
    viewport.set_gpu_status_text("".into());
    pump(150);
    if shown && actionless && !graphics_text(a, GRAPHICS) {
        Ok(())
    } else {
        Err("the read-only Ray-Traced graphics status did not show and clear as expected".to_owned())
    }
}

fn held_status(a: &HarnessApp, job: LongJob, mode: i32, reason: &str) -> Result<(), String> {
    traced_view(a, mode)?;
    let viewport = a.ui().global::<ViewportModel>();
    if viewport.get_render_paused() || !viewport.get_render_hold_reason().is_empty() {
        return Err("the live view was already paused or held".to_owned());
    }
    let held = harness_support::hold_long_job(a.ui(), job);
    pump(150);
    if !harness_support::running_jobs().contains(&job.id())
        || viewport.get_render_hold_reason() != reason
        || !shows(a, text_mark(reason).inside_component("StatusPill"))
    {
        return Err(format!("the running job {:?} does not show the pill reason {reason:?}", job.id()));
    }
    if mode == 1 {
        try_disabled_pause(a, reason)?;
    } else {
        let has_button = a.main_view().root.query_descendants().match_inherits("StatusPill")
            .find_all().into_iter().any(|pill| {
                pill.query_descendants().find_all().iter().any(|item| {
                    item.accessible_role() == Some(AccessibleRole::Button)
                })
            });
        if has_button {
            return Err("the Ray-Traced hold has a pause button".to_owned());
        }
    }
    drop(held);
    pump(150);
    if !viewport.get_render_hold_reason().is_empty()
        || shows(a, text_mark(reason).inside_component("StatusPill"))
    {
        return Err("the finished job still holds the render".to_owned());
    }
    if mode == 1 {
        pause_and_resume(a)?;
    }
    Ok(())
}

fn try_disabled_pause(a: &HarnessApp, reason: &str) -> Result<(), String> {
    let viewport = a.ui().global::<ViewportModel>();
    let element = a.main_view().by_label(reason).into_iter().find(|item| {
        item.accessible_role() == Some(AccessibleRole::Button)
            && item.accessible_enabled() == Some(false)
            && item.size().width > 0.0 && item.size().height > 0.0
    }).ok_or("no visible disabled pause button carries the hold reason")?;
    press_at(a, &element);
    if viewport.get_render_paused() || viewport.get_render_hold_reason() != reason {
        return Err("pressing the disabled button changed the user's live pause or the job hold".to_owned());
    }
    Ok(())
}

fn press_at(a: &HarnessApp, element: &ElementHandle) {
    let (at, size) = (element.absolute_position(), element.size());
    let position = LogicalPosition::new(at.x + size.width / 2.0, at.y + size.height / 2.0);
    let window = a.ui().window();
    let button = PointerEventButton::Left;
    window.dispatch_event(WindowEvent::PointerMoved { position });
    window.dispatch_event(WindowEvent::PointerPressed { position, button });
    window.dispatch_event(WindowEvent::PointerReleased { position, button });
    pump(150);
}

fn pause_and_resume(a: &HarnessApp) -> Result<(), String> {
    let viewport = a.ui().global::<ViewportModel>();
    let pills = a.main_view().root.query_descendants().match_inherits("StatusPill").find_all();
    let [pill] = pills.as_slice() else {
        return Err("expected exactly one mounted render status pill".to_owned());
    };
    let id = pill.id().filter(|id| id.ends_with("SolidViewportToolbar::status-pill"))
        .ok_or("the render status is outside the viewport toolbar")?;
    let button = |label| Control::named(label).role(AccessibleRole::Button).inside_component("StatusPill");
    press_until(a, button("Live"), "the released live button pauses the render", || viewport.get_render_paused())?;
    press_until(a, button("Paused"), "the pause button resumes the render", || !viewport.get_render_paused())?;
    uiprobe::coverage::record_site_id(&id);
    Ok(())
}
