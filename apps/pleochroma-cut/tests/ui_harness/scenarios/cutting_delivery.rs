//! Scenario: a cutting plan is installed only on the design it was built for
//! (a late answer).
//!
//! The read of the marks is held on the library worker, the design is replaced or edited, and
//! the read is released. The answer is then run without advancing the window's clock, so the
//! periodic watcher cannot tick: what the screen shows is the doing of the delivery check alone.

use super::{
    Scenario,
    editor::{Card, show_edit_tab, template_design},
    existing_install,
};
use crate::support::{
    Ctx,
    app::{drain_events, pump, wait_until},
    driving,
};
use pleochroma_cut::{
    CuttingModeModel, EditorModel, MainWindow, TemplateGalleryModel, harness_support,
};
use slint::{ComponentHandle, Model, platform::Key};
use std::time::{Duration, Instant};

/// How long a solve or a library read may take.
const BOUND: Duration = Duration::from_secs(30);

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![Scenario {
        name: "cutting_plan_is_installed_only_on_its_own_design",
        seed: existing_install,
        run: plan_is_installed_only_on_its_own_design,
    }]
}

/// Runs the queued events, without any time passing for the window, until `done`.
fn run_events_until(done: impl Fn() -> bool) -> bool {
    let start = Instant::now();
    loop {
        drain_events();
        if done() {
            return true;
        }
        if start.elapsed() >= BOUND {
            return false;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Whether the screen shows a page.
fn page_ready(model: &CuttingModeModel<'_>) -> bool {
    model.get_open() && !model.get_busy() && model.get_step_count() > 0
}

/// Opens Cutting Mode with the read of the marks held, and waits until it is parked.
fn open_held(
    ctx: &mut Ctx<'_>,
    ui: &MainWindow,
    check: &'static str,
) -> Option<harness_support::GateHold> {
    let gate = harness_support::CUTTING_LOADS.block();
    ui.global::<CuttingModeModel>().invoke_open_cutting_mode();
    ctx.expect(
        run_events_until(|| gate.waiting() == 1),
        check,
        "the read was not parked",
    )
    .then_some(gate)
}

/// Releases the held read and runs events until the window has received it.
fn release_and_deliver(hold: harness_support::GateHold) -> bool {
    let before = harness_support::cutting_loads_delivered();
    hold.release();
    drop(hold);
    run_events_until(|| harness_support::cutting_loads_delivered() > before)
}

/// Leaves the screen.
fn close(ui: &MainWindow) {
    driving::stroke(ui.window(), Key::Escape);
    pump(200);
}

/// Replaces the design with the first template on gear option `gear`, discarding the unsaved
/// one, all within this call. Returns the gear's tooth count as the dialog names it.
fn replace_design(ui: &MainWindow, gear: usize) -> Option<String> {
    let editor = ui.global::<EditorModel>();
    let gallery = ui.global::<TemplateGalleryModel>();
    editor.set_new_template_index(1);
    gallery.invoke_template_chosen(1);
    let teeth = gallery.get_gear_options().row_data(gear)?.to_string();
    // Create is invoked, not pressed: the design is replaced inside this one event-loop turn.
    gallery.invoke_create(
        1,
        i32::try_from(gear).ok()?,
        gallery.get_material_index(),
        "9.0".into(),
    );
    if editor.get_unsaved_dialog_open() {
        editor.invoke_unsaved_dialog_discard();
    }
    Some(teeth)
}

/// Raises the angle of the first tier that is neither table nor girdle by half a degree, the
/// way the tier table's inline cell commits it.
fn steepen_a_tier(ui: &MainWindow) -> bool {
    let editor = ui.global::<EditorModel>();
    let tiers = editor.get_tiers();
    let found = (0..tiers.row_count()).find_map(|index| {
        let angle: f64 = tiers.row_data(index)?.angle_full.parse().ok()?;
        (angle.abs() > 5.0 && angle.abs() < 80.0).then_some((index, angle.abs() + 0.5))
    });
    let Some((index, angle)) = found else {
        return false;
    };
    let Ok(row) = i32::try_from(index) else {
        return false;
    };
    let before = tiers.row_data(index).map(|tier| tier.angle_full);
    editor.invoke_inline_set_angle(row, format!("{angle}").into());
    run_events_until(|| {
        editor
            .get_tiers()
            .row_data(index)
            .map(|tier| tier.angle_full)
            != before
    })
}

/// A held answer for design A lands after A was replaced by B, and after an
/// edit of the open design. Neither may publish anything of the old steps; the unchanged
/// control installs at once.
///
/// Fails when the delivery check is removed (the ticket check and the watcher kept): the first
/// run of the answer publishes A's steps, its marks and its wheel on design B.
fn plan_is_installed_only_on_its_own_design(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let model = ui.global::<CuttingModeModel>();
    let teeth_a = ui
        .global::<TemplateGalleryModel>()
        .get_gear_options()
        .row_data(0)
        .map_or_default(|teeth| teeth.to_string());
    // A's distinctive progress: one step done.
    model.invoke_open_cutting_mode();
    let marked = wait_until(BOUND, || page_ready(&model)) && {
        model.invoke_mark_done_and_next();
        wait_until(BOUND, || model.get_done_count() == 1)
    };
    if !ctx.expect(marked, "progress-on-a", "no step of A could be marked done") {
        return;
    }
    close(&ui);
    let steps = check_control(ctx, &ui);
    check_replacement(ctx, &ui, &teeth_a, steps);
    check_edit(ctx, &ui);
    check_busy(ctx, &ui);
    ctx.check_health("cutting plan delivery");
}

/// What installing a plan would ask for besides the page: the pictures of the steps.
fn view_marks() -> usize {
    harness_support::cutting_pictures()
}

/// The unchanged control: the answer installs on its first run, with the stored mark, and
/// the page asks for its picture. Returns how many steps the design has.
fn check_control(ctx: &mut Ctx<'_>, ui: &MainWindow) -> i32 {
    let model = ui.global::<CuttingModeModel>();
    let Some(gate) = open_held(ctx, ui, "control-held") else {
        return 0;
    };
    let pictures = view_marks();
    ctx.expect(
        release_and_deliver(gate) && page_ready(&model) && model.get_done_count() == 1,
        "same-design-installs",
        format!(
            "the unchanged design shows {} steps and {} done",
            model.get_step_count(),
            model.get_done_count()
        ),
    );
    ctx.wait_for("the page asks for its picture", BOUND, || {
        view_marks() == pictures + 1
    });
    let steps = model.get_step_count();
    close(ui);
    steps
}

/// A is replaced by B while A's read is held.
fn check_replacement(ctx: &mut Ctx<'_>, ui: &MainWindow, teeth_a: &str, steps_a: i32) {
    let model = ui.global::<CuttingModeModel>();
    let Some(gate) = open_held(ctx, ui, "replacement-held") else {
        return;
    };
    let teeth_b = replace_design(ui, 1).unwrap_or_default();
    if !ctx.expect(
        !teeth_b.is_empty() && teeth_b != teeth_a && model.get_open(),
        "design-replaced",
        format!("no second design on another gear ({teeth_a} then {teeth_b})"),
    ) {
        return;
    }
    // Any page push writes the title, so a marker shows whether one happened.
    model.set_design_name("nothing pushed".into());
    let before = view_marks();
    if !ctx.expect(
        release_and_deliver(gate),
        "old-answer-ran",
        "A's read never landed",
    ) {
        return;
    }
    ctx.expect(
        model.get_step_count() == 0
            && model.get_schedule().row_count() == 0
            && model.get_heading().is_empty()
            && model.get_done_count() == 0
            && model.get_design_name() == "nothing pushed"
            && view_marks() == before,
        "nothing-of-a-on-b",
        format!(
            "after A's answer: {} steps, heading {:?}, title {:?}, {} done, view {:?} (was {before:?})",
            model.get_step_count(),
            model.get_heading(),
            model.get_design_name(),
            model.get_done_count(),
            view_marks()
        ),
    );
    let ready = wait_until(BOUND, || page_ready(&model));
    let caption = model.get_wheel_caption().to_string();
    ctx.expect(
        ready
            && caption.starts_with(&format!("{teeth_b}-tooth"))
            && model.get_step_count() == steps_a
            && model.get_done_count() == 0,
        "b-shows-b",
        format!(
            "B shows {caption:?} with {} done, expected a {teeth_b}-tooth wheel and none",
            model.get_done_count()
        ),
    );
    close(ui);
}

/// The answer arrives while the editor state is in use: it waits and installs afterwards.
///
/// Fails when a busy editor drops the answer or shows it unchecked.
fn check_busy(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let model = ui.global::<CuttingModeModel>();
    let Some(gate) = open_held(ctx, ui, "busy-held") else {
        return;
    };
    let busy = harness_support::hold_cutting_design_busy();
    if !ctx.expect(
        release_and_deliver(gate),
        "old-answer-ran",
        "the read never landed",
    ) {
        return;
    }
    pump(100);
    ctx.expect(
        model.get_step_count() == 0 && model.get_error().is_empty(),
        "busy-waits",
        format!(
            "with the editor in use the screen shows {} steps and {:?}",
            model.get_step_count(),
            model.get_error()
        ),
    );
    drop(busy);
    ctx.expect(
        wait_until(BOUND, || page_ready(&model)),
        "installs-when-free",
        "the waiting answer never installed",
    );
    close(ui);
}

/// The open design is edited in place while its read is held.
fn check_edit(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let model = ui.global::<CuttingModeModel>();
    let Some(gate) = open_held(ctx, ui, "edit-held") else {
        return;
    };
    // The inline cell's commit applies at once (the wheel nudge waits for a timer).
    if !ctx.expect(
        steepen_a_tier(ui),
        "design-edited",
        "no tier angle could be changed",
    ) {
        return;
    }
    model.set_design_name("nothing pushed".into());
    let before = view_marks();
    if !ctx.expect(
        release_and_deliver(gate),
        "old-answer-ran",
        "the old read never landed",
    ) {
        return;
    }
    ctx.expect(
        model.get_step_count() == 0
            && model.get_schedule().row_count() == 0
            && model.get_design_name() == "nothing pushed"
            && view_marks() == before,
        "nothing-of-the-old-revision",
        format!(
            "after the old answer the screen shows {} steps",
            model.get_step_count()
        ),
    );
    ctx.expect(
        wait_until(BOUND, || page_ready(&model)),
        "new-revision-installs",
        "the edited design's steps never appeared",
    );
    close(ui);
}
