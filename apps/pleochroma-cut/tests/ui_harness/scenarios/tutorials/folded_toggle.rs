//! Scenario `a_lesson_step_points_at_the_folded_toggle`: on a narrow picture a lesson step
//! about a toggle of the Show menu outlines the menu's button.

use super::start_builtin;
use crate::support::{Ctx, app::{pump, wait_until}, driving};
use pleochroma_cut::{EditorModel, GuideModel, MainWindow, ShowState, SolidPreviewModel, SolverState, ViewportModel, harness_routes::control::Control, harness_support};
use pleochroma_editor::guide::GuideCatalog;
use slint::{ComponentHandle, Model, platform::Key};
use std::time::Duration;
use uiprobe::AccessibleRole;

const SCOPE: &str = "tutorial:folded_toggle";
/// The lesson whose steps point at the Snap toggle.
const LESSON: &str = "viewing-drag-handles";
/// A window size at which the picture folds its toggles into the Show menu.
const NARROW: (u32, u32) = (860, 3200);

/// Runs the lesson to its Snap step and back to a step without a target.
pub fn run(ctx: &mut Ctx<'_>) {
    ctx.report.set_context(SCOPE.to_owned());
    let catalog = GuideCatalog::new();
    let Some(guide) = catalog.get(LESSON) else {
        ctx.expect(false, "folded-guide-missing", format!("{LESSON} is not there"));
        return;
    };
    if !start_builtin(ctx, SCOPE, guide) {
        return;
    }
    ctx.app.set_size(NARROW.0, NARROW.1);
    pump(300);
    let ui = ctx.app.ui().clone_strong();
    let model = ui.global::<GuideModel>();
    let steps = model.get_steps();
    let step_of = |target: &str| {
        (0..steps.row_count())
            .find(|&at| {
                steps
                    .row_data(at)
                    .is_some_and(|step| step.highlight_target == target)
            })
            .and_then(|at| i32::try_from(at).ok())
    };
    let (Some(snap), Some(plain)) = (step_of("snap_pill"), step_of("")) else {
        ctx.expect(false, "folded-steps", "no step about Snap, or none without a target");
        return;
    };
    let show = ui.global::<ShowState>();
    let owner = ui.global::<ViewportModel>();
    if !ctx.wait_for("the lesson's template arrives", Duration::from_secs(30), || {
        ui.global::<EditorModel>().get_has_design() && !model.get_launch_pending()
    }) {
        return;
    }
    for (step, target, outlined) in [(snap, "snap_pill", true), (plain, "", false)] {
        if !go_to_step(ctx, &model, step) || !own_solid_picture(ctx, &ui) {
            return;
        }
        let folded = snap_is_in_the_show_menu(ctx, &ui);
        let lit = show.get_any_guided();
        ctx.expect(
            folded && owner.get_view_owner() == 1 && !show.get_view_only() && !show.get_clean()
                && model.get_highlight_target() == target && lit == outlined,
            "folded-toggle-outline",
            format!("step {step}: folded {folded}, owner {}, clean {}, target {:?}, any_guided {lit}",
                owner.get_view_owner(), show.get_clean(), model.get_highlight_target()),
        );
    }
    ctx.check_health("lesson step at a folded toggle");
}

/// Restores the lesson design and the Solid layer using the controls that actually show.
fn own_solid_picture(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    if ui.get_active_tab() != 0
        && !press_and_check(
            ctx, Control::named("Design").role(AccessibleRole::Tab), || ui.get_active_tab() == 0,
        )
    {
        return false;
    }
    let viewport = ui.global::<ViewportModel>();
    let editor = ui.global::<EditorModel>();
    if !ctx.wait_for("the lesson's first solve finishes and assigns the picture", Duration::from_secs(30), || {
        !editor.get_solve_running() && editor.get_solve_state() == SolverState::Solved
            && harness_support::solved_masts_match_design() && viewport.get_view_owner() != 0
    }) {
        return ctx.expect(false, "folded-solid-view", format!(
            "picture owner {}, solve {:?}, running {}", viewport.get_view_owner(),
            editor.get_solve_state(), editor.get_solve_running(),
        ));
    }
    for _ in 0..2 {
        let owner = viewport.get_view_owner();
        if !matches!(owner, 2 | 3) {
            break;
        }
        if !press_and_check(
            ctx, Control::starting("Back to ").inside_component("LibraryTiersView"),
            || viewport.get_view_owner() != owner,
        ) {
            return false;
        }
    }
    let solid = ui.global::<SolidPreviewModel>();
    if !solid.get_solid_selected()
        && !press_and_check(
            ctx, Control::named("Solid").role(AccessibleRole::Button).inside_component("SolidViewportToolbar"),
            || solid.get_solid_selected(),
        )
    {
        return false;
    }
    ctx.wait_for("the editor shows its own solid", Duration::from_secs(30), || {
        viewport.get_view_owner() == 1 && solid.get_has_solid() && solid.get_solid_selected()
            && solid.get_image_current() && !solid.get_picture_outdated()
    })
}

fn press_and_check(ctx: &mut Ctx<'_>, control: Control<'_>, done: impl FnMut() -> bool) -> bool {
    match driving::press(ctx.app, control) {
        Ok(press) => {
            let reached = ctx.wait_for(control.label(), Duration::from_secs(5), done);
            press.judge(reached);
            reached
        }
        Err(reason) => ctx.expect(false, "folded-solid-view", reason),
    }
}

/// Opens the folded menu to prove Snap is reachable in both guide steps.
fn snap_is_in_the_show_menu(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let open = Control::named("Show Overlays").role(AccessibleRole::Button);
    let snap = Control::named("Snap").role(AccessibleRole::Button).inside_labelled("Show Menu");
    let credit = match driving::press(ctx.app, open) {
        Ok(credit) => credit,
        Err(reason) => return ctx.expect(false, "folded-show-menu", reason),
    };
    let shown = wait_until(Duration::from_secs(5), || {
        let view = ctx.app.main_view();
        snap.find_all(&view).iter().any(|entry| view.spot(entry).click_point().is_some())
    });
    credit.judge(shown);
    if !shown {
        return ctx.expect(false, "folded-show-menu", "Snap did not appear in the Show menu");
    }
    driving::stroke(ui.window(), Key::Escape);
    let closed = wait_until(Duration::from_secs(5), || snap.find_all(&ctx.app.main_view()).is_empty());
    ctx.expect(closed, "folded-show-menu", "Escape did not close the Show menu")
}

/// Visits the step through the same navigation as the guide's footer, including step entry.
fn go_to_step(ctx: &mut Ctx<'_>, guide: &GuideModel<'_>, wanted: i32) -> bool {
    for _ in 0..guide.get_steps().row_count() {
        let current = guide.get_step_index();
        if current == wanted {
            return true;
        }
        if current < wanted {
            guide.invoke_next();
        } else {
            guide.invoke_back();
        }
        pump(50);
    }
    ctx.expect(
        guide.get_open() && guide.get_step_index() == wanted,
        "folded-steps",
        format!("the guide is on step {}, wanted {wanted}", guide.get_step_index()),
    )
}
