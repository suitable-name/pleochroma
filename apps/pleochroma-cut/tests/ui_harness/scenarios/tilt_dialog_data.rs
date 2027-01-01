//! Scenarios: what the tilt dialog's model holds besides the three curves.
//!
//! - `the_dialog_names_the_material_of_the_curves_on_screen`: the name the dialog shows is that
//!   of the landed sweep, also while the sweep of another material runs.
//! - `a_stored_preview_material_does_not_name_the_curves`: a library design whose stored pictures
//!   are of another material names the swept one and is not swept again at every opening.
//! - `the_further_tilt_curves_belong_to_the_stone_on_screen`: the sixteen further curves and the
//!   tilt to window are there after a sweep, come down when the stone cannot be measured, come
//!   back with its inputs, and come down again the moment a sweep of another material starts.
//! - `the_tilt_chart_opens_over_an_open_chart`: the command "Tilt Chart" opens the dialog and
//!   leaves an open one open;
//! - `a_typed_video_step_is_queued_without_enter`: a step typed into the video section reaches
//!   the job that Add to Queue stores, without Enter and without leaving the field.
//! - `an_opening_during_a_solve_shows_the_wait`: a dialog opened while the finished stone is
//!   being solved shows old curves as stale and loading, and ends the wait when it lands.
//! - `a_new_opening_inspects_nothing`: closing a resweep retires it, keeps the measured curves,
//!   and reopens without a new sweep or inspection.

use super::{
    Scenario, dialogs,
    editor::{Card, show_edit_tab, template_design},
    existing_install, video_options,
};
use crate::support::{
    Ctx,
    app::{pump, wait_until},
    driving, effects::Credit, library_designs, waits::WORKER,
};
use pleochroma_cut::{
    ActivityModel, CommandModel, ExportModel, LibraryModel, MainWindow, RenderJobsModel,
    SolidPreviewModel,
    TiltModel, TiltToWindowState, TiltVideoExportModel, ViewportModel,
    harness_routes::control::Control, harness_support,
};
use pleochroma_vault::{db::sqlite::Database, model::preview::PreviewMaterialSource};
use slint::{ComponentHandle, Model, ModelRc, SharedString};
use std::time::Duration;
use uiprobe::AccessibleRole;

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "the_further_tilt_curves_belong_to_the_stone_on_screen",
            seed: existing_install,
            run: further_curves_belong_to_the_stone_on_screen,
        },
        Scenario {
            name: "the_dialog_names_the_material_of_the_curves_on_screen",
            seed: existing_install,
            run: the_dialog_names_the_material_of_the_curves_on_screen,
        },
        Scenario {
            name: "a_stored_preview_material_does_not_name_the_curves",
            seed: existing_install,
            run: a_stored_preview_material_does_not_name_the_curves,
        },
        Scenario {
            name: "the_tilt_chart_opens_over_an_open_chart",
            seed: existing_install,
            run: the_tilt_chart_opens_over_an_open_chart,
        },
        Scenario {
            name: "a_typed_video_step_is_queued_without_enter",
            seed: existing_install,
            run: a_typed_video_step_is_queued_without_enter,
        },
        Scenario {
            name: "an_opening_during_a_solve_shows_the_wait",
            seed: existing_install,
            run: an_opening_during_a_solve_shows_the_wait,
        },
        Scenario {
            name: "a_new_opening_inspects_nothing",
            seed: existing_install,
            run: a_new_opening_inspects_nothing,
        },
        Scenario {
            name: "an_open_inspection_follows_the_stone",
            seed: existing_install,
            run: an_open_inspection_follows_the_stone,
        },
    ]
}

/// Opens the dialog on a swept template design and presses "Inspect This Angle"; whether the
/// inspected picture came.
fn inspect(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return false;
    }
    let tilt = ui.global::<TiltModel>();
    tilt.invoke_toggle_dialog();
    pump(400);
    if !expect_sweep(ctx, ui, "inspect-swept", "opening inspection") {
        return false;
    }
    dialogs::scroll_dialog_until_visible(ctx.app, "PerformanceGraphDialog", "Inspect This Angle");
    let pressed = driving::press(ctx.app, Control::named("Inspect This Angle"));
    let inspecting = tilt.get_hover_inspect();
    let said = pressed.map(|credit| credit.judge(inspecting));
    if !ctx.expect(
        inspecting && said.is_ok(),
        "inspect-pressed",
        format!("Inspect This Angle is not there or starts no inspection: {said:?}"),
    ) {
        return false;
    }
    wait_for_picture(ctx, ui, "opening inspection")
}

/// Waits for the requested picture or reports the chart's refusal.
fn wait_for_picture(ctx: &mut Ctx<'_>, ui: &MainWindow, action: &str) -> bool {
    let tilt = ui.global::<TiltModel>();
    let observed = wait_until(Duration::from_secs(120), || {
        tilt.get_hover_ready() || (!tilt.get_hover_pending() && !tilt.get_hover_status().is_empty())
    });
    ctx.expect(
        observed && tilt.get_hover_ready(),
        "hover-picture-ready",
        format!(
            "{action}: inspection {}, axis {}, tilt {}, pending {}, status {:?}",
            tilt.get_hover_inspect(),
            tilt.get_hover_axis(),
            tilt.get_hover_tilt(),
            tilt.get_hover_pending(),
            tilt.get_hover_status(),
        ),
    )
}

/// The bytes of the hover picture on screen.
fn picture_bytes(ui: &MainWindow) -> Option<Vec<u8>> {
    ui.global::<TiltModel>()
        .get_hover_preview_image()
        .to_rgba8()
        .map(|buffer| buffer.as_bytes().to_vec())
}

fn a_new_opening_inspects_nothing(ctx: &mut Ctx<'_>) {
    let ui: MainWindow = ctx.app.ui().clone_strong();
    if !inspect(ctx, &ui) {
        return;
    }
    let tilt = ui.global::<TiltModel>();
    let landed = LandedCurves::from_model(&tilt);
    let Some(credit) = close_running_sweep(ctx, &ui) else {
        return;
    };
    let retired = ctx.wait_for("the abandoned tilt sweep retires", WORKER, || {
        pending_tilt_sweeps(&ui).is_empty()
    });
    let closed = ctx.expect(
        !tilt.get_dialog_open()
            && !tilt.get_extra_axes_loading()
            && !tilt.get_curves_stale()
            && LandedCurves::from_model(&tilt) == landed,
        "tilt-sweep-closed",
        format!(
            "after Close: open {}, loading {}, stale {}, measured material {:?}, expected {:?}",
            tilt.get_dialog_open(),
            tilt.get_extra_axes_loading(),
            tilt.get_curves_stale(),
            tilt.get_curves_material(),
            landed.material,
        ),
    );
    tilt.invoke_toggle_dialog();
    let no_launch = !tilt.get_extra_axes_loading() && pending_tilt_sweeps(&ui).is_empty();
    pump(400);
    let cached = ctx.expect(
        no_launch
            && tilt.get_dialog_open()
            && !tilt.get_extra_axes_loading()
            && !tilt.get_curves_stale()
            && pending_tilt_sweeps(&ui).is_empty()
            && LandedCurves::from_model(&tilt) == landed,
        "tilt-sweep-cache",
        format!(
            "after reopening: no new launch {no_launch}, open {}, loading {}, stale {}, material {:?}",
            tilt.get_dialog_open(),
            tilt.get_extra_axes_loading(),
            tilt.get_curves_stale(),
            tilt.get_curves_material(),
        ),
    );
    let reset = ctx.expect(
        !tilt.get_hover_inspect() && tilt.get_hover_status() == "",
        "inspect-ended",
        format!(
            "after the new opening: inspect {}, status {:?}",
            tilt.get_hover_inspect(),
            tilt.get_hover_status()
        ),
    );
    dialogs::scroll_dialog_until_visible(ctx.app, "PerformanceGraphDialog", "Inspect This Angle");
    let offered = ctx.app.main_view().has("Inspect This Angle");
    let offered = ctx.expect(
        offered,
        "inspect-offered",
        "the button does not offer a new inspection",
    );
    credit.judge(retired && closed && cached && reset && offered);
}

/// Every plotted ratings model and the model of the head-shadow curve. These are shared handles
/// to the landed result. A new publication replaces the handles even if its readings agree.
#[derive(PartialEq)]
struct LandedCurves {
    material: SharedString,
    rated: [ModelRc<ModelRc<f32>>; 3],
    head_shadow: ModelRc<ModelRc<f32>>,
    tilt_to_window: TiltToWindowState,
    crossing: u32,
}

impl LandedCurves {
    fn from_model(tilt: &TiltModel<'_>) -> Self {
        Self {
            material: tilt.get_curves_material(),
            rated: [
                tilt.get_graph_brilliance_extra_axes(),
                tilt.get_graph_windowing_extra_axes(),
                tilt.get_graph_extinction_extra_axes(),
            ],
            head_shadow: tilt.get_extra_curves().head_shadow.values,
            tilt_to_window: tilt.get_tilt_to_window_state(),
            crossing: tilt.get_tilt_to_window_deg().to_bits(),
        }
    }
}

fn pending_tilt_sweeps(ui: &MainWindow) -> Vec<i32> {
    ui.global::<ActivityModel>()
        .get_activities()
        .iter()
        .filter(|activity| activity.kind == "tilt_curve" && activity.label == "Computing tilt curves")
        .map(|activity| activity.id)
        .collect()
}

fn close_running_sweep(ctx: &mut Ctx<'_>, ui: &MainWindow) -> Option<Credit> {
    let tilt = ui.global::<TiltModel>();
    let before = pending_tilt_sweeps(ui);
    if !ctx.expect(
        tilt.get_dialog_open() && !tilt.get_extra_axes_loading() && before.is_empty(),
        "tilt-sweep-before-close",
        format!("the chart must start ready with no tilt activity, observed {before:?}"),
    ) {
        return None;
    }
    // A cached finished stone starts its forced resweep inline. No pump between that launch
    // and the pointer click, so even a fast worker cannot deliver a result before Close.
    tilt.invoke_recompute_curves();
    let running = pending_tilt_sweeps(ui);
    if !ctx.expect(
        tilt.get_extra_axes_loading() && running.len() == 1,
        "tilt-sweep-pending",
        format!(
            "recompute started {} named tilt activities, loading {}, problem {:?}",
            running.len(),
            tilt.get_extra_axes_loading(),
            tilt.get_curves_problem(),
        ),
    ) {
        return None;
    }

    let view = ctx.app.main_view();
    let close = Control::named("Close")
        .role(AccessibleRole::Button)
        .inside_component("PerformanceGraphDialog")
        .find_all(&view);
    let click = match close.as_slice() {
        [button] => view.spot(button).click_point().map(|point| (button, point)),
        _ => None,
    };
    let Some((button, point)) = click else {
        ctx.expect(
            false,
            "tilt-sweep-close-button",
            "expected one visible, enabled graph Close button",
        );
        return None;
    };
    let credit = Credit::pressed(&view.root, button).drives("TiltModel.cancel_sweep");
    let window = ui.window();
    driving::send_pointer(window, point, None);
    driving::send_pointer(window, point, Some(true));
    driving::send_pointer(window, point, Some(false));
    let closed_in_turn = ctx.expect(
        !tilt.get_dialog_open(),
        "tilt-sweep-closed-in-turn",
        "the graph Close button did not dismiss the chart before the event loop could deliver",
    );
    if closed_in_turn {
        Some(credit)
    } else {
        credit.failed();
        None
    }
}

fn an_open_inspection_follows_the_stone(ctx: &mut Ctx<'_>) {
    let ui: MainWindow = ctx.app.ui().clone_strong();
    if !inspect(ctx, &ui) {
        return;
    }
    let tilt = ui.global::<TiltModel>();
    let viewport = ui.global::<ViewportModel>();
    let own = viewport.get_design_material_name();
    let first = picture_bytes(&ui);

    viewport.invoke_preview_material_chosen(other_material(&own).into());
    tilt.invoke_request_tilt_profile_axes();
    ctx.expect(
        !tilt.get_hover_ready() && tilt.get_hover_status() == "Updating",
        "inspect-taken-down",
        format!(
            "at once: ready {}, status {:?}",
            tilt.get_hover_ready(),
            tilt.get_hover_status()
        ),
    );
    if !wait_for_picture(ctx, &ui, "refreshing inspection for the selected material") {
        return;
    }
    ctx.expect(
        picture_bytes(&ui) != first,
        "inspect-follows",
        "the new picture shows the old stone",
    );

    dialogs::scroll_dialog_until_visible(ctx.app, "PerformanceGraphDialog", "Close Inspection");
    let close_press = driving::press(ctx.app, Control::named("Close Inspection"));
    let closed = !tilt.get_hover_inspect();
    let said = close_press.map(|credit| credit.judge(closed));
    if !ctx.expect(
        closed && said.is_ok(),
        "inspect-closed",
        format!("Close Inspection is not there or ends nothing: {said:?}"),
    ) {
        return;
    }
    tilt.invoke_request_tilt_hover_preview(0, 10.0);
    if !wait_for_picture(ctx, &ui, "showing a hover picture after inspection closes") {
        return;
    }
    viewport.invoke_preview_material_chosen(own);
    tilt.invoke_request_tilt_profile_axes();
    ctx.expect(
        !tilt.get_hover_ready() && tilt.get_hover_status() == "",
        "hover-taken-down",
        format!(
            "after the change: ready {}, status {:?}",
            tilt.get_hover_ready(),
            tilt.get_hover_status()
        ),
    );
}

fn review_video_frame_options(ctx: &mut Ctx<'_>, video: &TiltVideoExportModel<'_>) -> bool {
    const DIALOG: &str = "PerformanceGraphDialog";
    let control = |label, role| {
        Control::named(label).role(role).inside_component("TiltVideoFrameOptions")
    };
    let show = control("Show Performance Values", AccessibleRole::Checkbox);
    let was_showing = video.get_show_values();
    let show_values = || video.get_show_values();
    if was_showing && !video_options::press(ctx, DIALOG, show, false, show_values, || true) {
        return false;
    }
    if !video_options::press(ctx, DIALOG, show, true, show_values, || true) {
        return false;
    }

    let options: [(&str, AccessibleRole, &dyn Fn() -> bool); 5] = [
        ("Stone Shadow", AccessibleRole::Checkbox, &|| video.get_stone_shadow()),
        ("Tray Reflection", AccessibleRole::Checkbox, &|| video.get_tray_reflection()),
        ("Tilt Brilliance", AccessibleRole::Button, &|| video.get_metric_tilt_brilliance()),
        ("Angle", AccessibleRole::Button, &|| video.get_metric_angle()),
        ("Keep PNG Frames After Muxing", AccessibleRole::Checkbox, &|| video.get_keep_frames()),
    ];
    let mut valid = true;
    for (label, role, read) in options {
        valid &= video_options::round_trip(ctx, DIALOG, control(label, role), read, |_| show_values());
    }
    if !was_showing {
        valid &= video_options::press(ctx, DIALOG, show, false, show_values, || true);
    }
    valid
}

fn a_typed_video_step_is_queued_without_enter(ctx: &mut Ctx<'_>) {
    let ui: MainWindow = ctx.app.ui().clone_strong();
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    let Ok(folder) = std::env::current_dir().map(|d| d.join("harness_queue_exports")) else {
        ctx.expect(false, "export-folder", "there is no current folder");
        return;
    };
    let _ = std::fs::create_dir_all(&folder);
    ui.global::<ExportModel>()
        .set_directory(folder.to_string_lossy().as_ref().into());
    let video = ui.global::<TiltVideoExportModel>();
    video.set_start_angle_deg(-90);
    video.set_end_angle_deg(90);
    ui.global::<TiltModel>().invoke_toggle_dialog();
    pump(400);
    if !expect_sweep(ctx, &ui, "tilt-data-swept", "opening the video chart") {
        return;
    }
    dialogs::scroll_dialog_until_visible(ctx.app, "PerformanceGraphDialog", "Export Tilt Video");
    let header = driving::press(ctx.app, Control::named("Export Tilt Video"));
    pump(300);
    let step = Control::named("Step Between Frames in Degrees").role(AccessibleRole::TextInput);
    let reached = driving::scroll_to(ctx.app, "PerformanceGraphDialog", step);
    // The step field exists only in the open section.
    let header = header.map(|credit| credit.judge(reached.is_ok()));
    if !ctx.expect(
        header.is_ok(),
        "video-section",
        format!("the Export Tilt Video header is not there: {header:?}"),
    ) {
        return;
    }
    if !ctx.expect(reached.is_ok(), "control-missing", format!("{reached:?}")) {
        return;
    }
    if !review_video_frame_options(ctx, &video) {
        return;
    }
    if let Err(why) = driving::scroll_to(ctx.app, "PerformanceGraphDialog", step) {
        ctx.expect(false, "control-missing", why);
        return;
    }
    match driving::type_into(ctx.app, step, "0.25") {
        Ok(credit) => {
            let held = video.get_step_text() == "0.25";
            credit.judge(held);
            ctx.expect(held, "step-typed", "the section did not take the step");
        }
        Err(error) => {
            ctx.expect(false, "control-missing", error);
            return;
        }
    }
    dialogs::scroll_dialog_until_visible(ctx.app, "PerformanceGraphDialog", "Add to Queue");
    pump(200);
    let add = driving::press(ctx.app, Control::named("Add to Queue"));
    let jobs = ui.global::<RenderJobsModel>();
    let queued = wait_until(Duration::from_secs(60), || {
        jobs.get_rows()
            .iter()
            .any(|row| row.kind_text.starts_with("Tilt Video"))
    });
    let add = add.map(|credit| credit.judge(queued));
    ctx.expect(
        add.is_ok(),
        "add-pressed",
        format!("Add to Queue is not there: {add:?}"),
    );
    let summaries: Vec<String> = jobs
        .get_rows()
        .iter()
        .map(|row| row.summary.to_string())
        .collect();
    ctx.expect(
        queued
            && summaries
                .iter()
                .any(|text| text.contains("\u{b7} 721 frames \u{b7}")),
        "typed-step-queued",
        format!("the queued jobs read {summaries:?}"),
    );
    ui.global::<TiltModel>().set_dialog_open(false);
    pump(200);
}

fn the_tilt_chart_opens_over_an_open_chart(ctx: &mut Ctx<'_>) {
    let ui: MainWindow = ctx.app.ui().clone_strong();
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    for run in 1..=2 {
        ui.global::<CommandModel>()
            .invoke_run("tools.tilt_chart".into());
        pump(400);
        ctx.expect(
            ui.global::<TiltModel>().get_dialog_open(),
            "tilt-chart-open",
            format!("the chart is not open after run {run} of the command"),
        );
    }
}

/// The head-shadow curve of the first axis; empty while the model holds no further curves.
fn head_shadow(ui: &MainWindow) -> Vec<f32> {
    ui.global::<TiltModel>()
        .get_extra_curves()
        .head_shadow
        .values
        .row_data(0)
        .map_or_else(Vec::new, |row| row.iter().collect())
}

/// Whether the model holds nothing of a sweep besides the three curves.
fn nothing_further(ui: &MainWindow) -> bool {
    let tilt = ui.global::<TiltModel>();
    let curves = tilt.get_extra_curves();
    head_shadow(ui).is_empty()
        && curves.fading_table_brightness.strokes.row_count() == 0
        && tilt.get_tilt_to_window_state() == TiltToWindowState::Unavailable
}

fn expect_sweep(ctx: &mut Ctx<'_>, ui: &MainWindow, check: &str, action: &str) -> bool {
    let tilt = ui.global::<TiltModel>();
    let ready = || {
        !tilt.get_extra_axes_loading() && !tilt.get_curves_stale() && !head_shadow(ui).is_empty()
    };
    let failed = || !tilt.get_extra_axes_loading() && !tilt.get_curves_problem().is_empty();
    let observed = wait_until(Duration::from_secs(120), || ready() || failed());
    ctx.expect(
        observed && ready() && !failed(),
        check,
        format!(
            "{action}: loading {}, stale {}, material {:?}, head-shadow poses {}, problem {:?}",
            tilt.get_extra_axes_loading(),
            tilt.get_curves_stale(),
            tilt.get_curves_material(),
            head_shadow(ui).len(),
            tilt.get_curves_problem(),
        ),
    )
}

fn further_curves_belong_to_the_stone_on_screen(ctx: &mut Ctx<'_>) {
    let ui: MainWindow = ctx.app.ui().clone_strong();
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    let tilt = ui.global::<TiltModel>();
    tilt.invoke_toggle_dialog();
    pump(400);
    if !expect_sweep(
        ctx,
        &ui,
        "tilt-data-swept",
        "sweeping the original stone",
    ) {
        return;
    }
    let first = head_shadow(&ui);
    ctx.expect(
        first.len() == 181 && tilt.get_tilt_to_window_state() != TiltToWindowState::Unavailable,
        "tilt-data-published",
        "a finished sweep did not publish its further curves and tilt to window",
    );

    // A library selection still loading: the stone on screen cannot be measured.
    let library = ui.global::<LibraryModel>();
    let requested = library.get_requested_entry_id();
    library.set_requested_entry_id(library.get_selected_entry_id() + 1);
    tilt.invoke_request_tilt_profile_axes();
    ctx.expect(
        nothing_further(&ui) && tilt.get_curves_stale(),
        "tilt-data-withdrawn",
        "the further curves stayed up for a stone that cannot be measured",
    );
    library.set_requested_entry_id(requested);
    tilt.invoke_request_tilt_profile_axes();
    ctx.expect(
        !tilt.get_extra_axes_loading() && head_shadow(&ui) == first,
        "tilt-data-restored",
        "the returned stone did not get its further curves back without a sweep",
    );

    // Another material is another sweep. Nothing is pumped between the launch and the check, so
    // the new sweep cannot have landed.
    let viewport = ui.global::<ViewportModel>();
    let own = viewport.get_design_material_name();
    let other = other_material(&own);
    viewport.invoke_preview_material_chosen(other.into());
    tilt.invoke_request_tilt_profile_axes();
    ctx.expect(
        tilt.get_extra_axes_loading() && nothing_further(&ui),
        "tilt-data-replaced",
        "the further curves of the old material stayed up while the new sweep runs",
    );

    // Back before the second sweep lands: the curves on screen are the first ones.
    viewport.invoke_preview_material_chosen(own.clone());
    tilt.invoke_request_tilt_profile_axes();
    ctx.expect(
        !tilt.get_extra_axes_loading() && head_shadow(&ui) == first,
        "tilt-data-returned",
        "the stone on screen was swept again when it returned",
    );
    viewport.invoke_preview_material_chosen(other.into());
    tilt.invoke_request_tilt_profile_axes();
    if expect_sweep(
        ctx,
        &ui,
        "tilt-data-swept-again",
        "sweeping the changed stone",
    ) {
        ctx.expect(
            head_shadow(&ui) != first,
            "tilt-data-new-material",
            "the second sweep published the old material's curves",
        );
    }
}

fn an_opening_during_a_solve_shows_the_wait(ctx: &mut Ctx<'_>) {
    let ui: MainWindow = ctx.app.ui().clone_strong();
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    let tilt = ui.global::<TiltModel>();
    tilt.invoke_toggle_dialog();
    pump(400);
    if !expect_sweep(
        ctx,
        &ui,
        "tilt-wait-swept",
        "sweeping before the solve",
    ) {
        return;
    }
    tilt.invoke_toggle_dialog();
    pump(400);

    let hold = harness_support::AUTO_SOLVE_WORKERS.block();
    let solid = ui.global::<SolidPreviewModel>();
    solid.set_tier_cutoff(1);
    solid.invoke_tier_cutoff_changed();
    let edited = dialogs::nudge_first_tier(&ui);
    if !ctx.expect(edited, "tilt-wait-edit", "no angle could be edited") {
        return;
    }
    tilt.invoke_toggle_dialog();
    ctx.expect(
        tilt.get_curves_stale() && tilt.get_extra_axes_loading() && nothing_further(&ui),
        "tilt-wait-shown",
        format!(
            "during the solve: stale {}, loading {}",
            tilt.get_curves_stale(),
            tilt.get_extra_axes_loading()
        ),
    );
    hold.release();
    expect_sweep(
        ctx,
        &ui,
        "tilt-wait-ended",
        "sweeping after the solve",
    );
}

/// A material to switch to from `own`.
fn other_material(own: &str) -> &'static str {
    if own == "Ruby" { "Diamond" } else { "Ruby" }
}

/// Closes the dialog and opens it again, then expects that nothing is swept.
fn reopen_without_a_sweep(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let tilt = ui.global::<TiltModel>();
    tilt.invoke_toggle_dialog();
    pump(400);
    tilt.invoke_toggle_dialog();
    // A sweep the opening launches raises the flag before the call returns; a short one may
    // have landed by the end of the pump.
    let quiet = !tilt.get_extra_axes_loading();
    pump(400);
    ctx.expect(
        quiet
            && tilt.get_dialog_open()
            && !tilt.get_extra_axes_loading()
            && !tilt.get_curves_stale(),
        "tilt-reopened",
        "opening the chart again swept curves that describe the stone",
    );
}

fn the_dialog_names_the_material_of_the_curves_on_screen(ctx: &mut Ctx<'_>) {
    let ui: MainWindow = ctx.app.ui().clone_strong();
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    let tilt = ui.global::<TiltModel>();
    tilt.invoke_toggle_dialog();
    pump(400);
    if !expect_sweep(
        ctx,
        &ui,
        "tilt-name-swept",
        "sweeping the original material",
    ) {
        return;
    }
    let viewport = ui.global::<ViewportModel>();
    let first = viewport.get_design_material_name();
    ctx.expect(
        tilt.get_curves_material() == first,
        "tilt-name-first",
        format!("the curves are named {:?}", tilt.get_curves_material()),
    );
    let other = other_material(&first);
    viewport.invoke_preview_material_chosen(other.into());
    tilt.invoke_request_tilt_profile_axes();
    ctx.expect(
        tilt.get_extra_axes_loading() && tilt.get_curves_material() == first,
        "tilt-name-kept",
        "the old curves carry another name while the new sweep runs",
    );
    if !expect_sweep(
        ctx,
        &ui,
        "tilt-name-swept-again",
        "sweeping the selected material",
    ) {
        return;
    }
    let suffix = format!(" for {other}");
    let named = ctx.app.main_view().elements().into_iter().any(|element| {
        element
            .accessible_label()
            .is_some_and(|label| label.ends_with(&suffix))
    });
    ctx.expect(
        tilt.get_curves_material() == other && named,
        "tilt-name-new",
        format!("the dialog does not name {other}"),
    );
    reopen_without_a_sweep(ctx, &ui);
}

fn a_stored_preview_material_does_not_name_the_curves(ctx: &mut Ctx<'_>) {
    if !ctx.relaunch_with_library(&library_designs()) {
        return;
    }
    let ui: MainWindow = ctx.app.ui().clone_strong();
    let library = ui.global::<LibraryModel>();
    let Some(row) = library.get_diagram_list().row_data(0) else {
        ctx.expect(false, "library-row", "the library has no row");
        return;
    };
    let stored = Database::new(harness_support::database_path().to_str()).is_ok_and(|db| {
        db.set_preview_material(
            i64::from(row.id),
            "Diamond",
            None,
            PreviewMaterialSource::RefractiveIndex,
        )
        .is_ok()
    });
    if !ctx.expect(
        stored,
        "tilt-stored-material",
        "the preview material could not be stored",
    ) {
        return;
    }
    library.invoke_select_diagram(row.id);
    let viewport = ui.global::<ViewportModel>();
    let arrived = ctx.wait_for("the row's stone is shown", Duration::from_secs(60), || {
        library.get_selected_entry_id() == row.id
            && library.get_detail_geometry_measured()
            && viewport.get_view_owner() == 2
    });
    if !arrived {
        return;
    }
    viewport.invoke_library_material_chosen("Ruby".into());
    pump(200);
    let tilt = ui.global::<TiltModel>();
    tilt.invoke_toggle_dialog();
    pump(400);
    if !expect_sweep(
        ctx,
        &ui,
        "tilt-stored-swept",
        "sweeping the library preview",
    ) {
        return;
    }
    ctx.expect(
        tilt.get_curves_material() == "Ruby",
        "tilt-stored-name",
        format!("the curves are named {:?}", tilt.get_curves_material()),
    );
    reopen_without_a_sweep(ctx, &ui);
}
