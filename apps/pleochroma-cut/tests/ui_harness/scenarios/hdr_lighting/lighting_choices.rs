//! Scenarios: what a click on a saved lighting or on a rig of the gallery leaves on screen.

use super::{
    super::{
        color_intent::{reveal_in_sidebar, stone_tab},
        render_queue::queue_small_still,
    },
    Map, WAIT, clear_and_wait, expect_shown, load, load_and_wait, expect_stored, template,
    traces, write_map,
};
use crate::support::{
    Ctx,
    app::pump,
    driving,
};
use pleochroma_cut::{
    MainWindow, ParametersModel, RenderJobsModel, ViewportModel, harness_routes::control::Control,
    harness_support,
};
use slint::{ComponentHandle, Model, SharedString};
use uiprobe::AccessibleRole;

/// The id of the saved lighting called `name`.
fn lighting_id(ui: &MainWindow, name: &str) -> Option<SharedString> {
    ui.global::<ViewportModel>()
        .get_lighting_presets()
        .iter()
        .find(|preset| preset.name.as_str() == name)
        .map(|preset| preset.id)
}

/// Writes the maps A and B, saves a lighting for each and leaves the studio rig on screen.
fn two_saved_lightings(ctx: &mut Ctx<'_>, ui: &MainWindow) -> Option<(Map, Map)> {
    let a = write_map(ctx, "hdr_a.hdr", 0x40)?;
    let b = write_map(ctx, "hdr_b.hdr", 0xc0)?;
    for (map, name) in [(&a, "Map A"), (&b, "Map B")] {
        if !load_and_wait(ctx, ui, map) {
            return None;
        }
        let kept = ui
            .global::<ViewportModel>()
            .invoke_save_lighting(name.into(), false, true)
            .saved;
        if !ctx.expect(kept, "preset-saved", format!("{name} was not saved")) {
            return None;
        }
    }
    clear_and_wait(ctx, ui).then_some((a, b))
}

/// A job's view shows and the worker is held on map A while B, A and B are clicked. Fails when a
/// click is refused, when the banner stays after the first click, and when the last click is not
/// the lighting on screen.
pub(super) fn newest_lighting_ends_the_job_view(ctx: &mut Ctx<'_>) {
    if !template(ctx) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let Some((_, b)) = two_saved_lightings(ctx, &ui) else {
        return;
    };
    let (Some(map_a), Some(map_b)) = (lighting_id(&ui, "Map A"), lighting_id(&ui, "Map B")) else {
        ctx.expect(false, "preset-listed", "the saved lightings are not listed");
        return;
    };
    let Some(job) = queue_small_still(ctx, WAIT) else {
        return;
    };
    let jobs = ui.global::<RenderJobsModel>();
    jobs.invoke_load_job_view(job);
    if !ctx.wait_for("the job's view shows", WAIT, || jobs.get_job_view_id() == job) {
        return;
    }
    pump(300);
    let viewport = ui.global::<ViewportModel>();
    let gate = harness_support::HDR_WORK.block();
    let mark = harness_support::message_mark();
    viewport.invoke_apply_lighting_preset(map_a.clone());
    ctx.expect(
        jobs.get_job_view_id() == -1,
        "view-ends-with-the-first-click",
        format!("the view of job {} shows", jobs.get_job_view_id()),
    );
    if !ctx.wait_for("the worker holds A", WAIT, || gate.waiting() == 1) {
        return;
    }
    for id in [map_b.clone(), map_a, map_b] {
        viewport.invoke_apply_lighting_preset(id);
    }
    let message = ui.get_toast_message().to_string();
    ctx.expect(
        !message.starts_with("The lighting was not applied"),
        "no-refusal",
        format!("a click said {message:?}"),
    );
    gate.release();
    if !ctx.wait_for("B is traced", WAIT, || traces(&b)) {
        return;
    }
    pump(300);
    expect_shown(ctx, &ui, Some(&b), "newest-lighting-shown");
    let message = ui.get_toast_message().to_string();
    ctx.expect(
        harness_support::messages_since(mark).len() == 1 && message == "Applied lighting 'Map B'",
        "one-message",
        format!(
            "{} messages, the last {message:?}",
            harness_support::messages_since(mark).len()
        ),
    );
    ctx.check_health("several lightings over a job's view");
}

/// Map A lights the stone, then a rig is picked in the gallery; after that, a rig is picked while
/// the answer for A is held. Fails when the map stays the light, or lands over the rig.
pub(super) fn a_picked_rig_shows_in_the_picture(ctx: &mut Ctx<'_>) {
    let Some(ui) = stone_tab(ctx) else {
        return;
    };
    ui.global::<ParametersModel>().invoke_show_panel(2);
    let Some(a) = write_map(ctx, "hdr_a.hdr", 0x40) else {
        return;
    };
    if !load_and_wait(ctx, &ui, &a) {
        return;
    }
    let viewport = ui.global::<ViewportModel>();
    let selected = viewport.get_selected_lighting_index();
    let mut others = (0..3_i32).filter(|&index| index != selected);
    let (Some(second), Some(third)) = (others.next(), others.next()) else {
        return;
    };
    let name = usize::try_from(second)
        .ok()
        .and_then(|row| viewport.get_lighting_rigs().row_data(row))
        .map(|rig| rig.full_name.to_string());
    let Some(name) = name else {
        ctx.expect(false, "rig-listed", "the rig is not listed");
        return;
    };
    reveal_in_sidebar(ctx.app, "Lighting Rig");
    let opened = driving::press(ctx.app, Control::named("Lighting Rig"));
    pump(300);
    let picked = opened.and_then(|credit| {
        credit.judge(ctx.app.main_view().has("Close Lighting Rigs"));
        let row = Control::named(&name).role(AccessibleRole::RadioButton);
        driving::press(ctx.app, row)
    });
    pump(300);
    ctx.expect(
        picked.is_ok(),
        "rig-pressed",
        format!(
            "{name:?} could not be pressed: {:?}",
            picked.as_ref().err()
        ),
    );
    let Ok(credit) = picked else {
        return;
    };
    credit.judge(viewport.get_selected_lighting_index() == second);
    expect_shown(ctx, &ui, None, "studio-after-the-pick");
    expect_stored(ctx, None);

    let hold = harness_support::HDR_ANSWERS.hold_next();
    load(&ui, &a);
    if !ctx.wait_for("A's answer is held", WAIT, || hold.parked() == 1) {
        return;
    }
    viewport.invoke_lighting_changed(third);
    hold.release();
    if !ctx.wait_for("A's answer lands", WAIT, || !hold.kept().is_empty()) {
        return;
    }
    ctx.expect(
        hold.kept() == [false],
        "pick-drops-the-map",
        format!("the answer was kept: {:?}", hold.kept()),
    );
    pump(300);
    expect_shown(ctx, &ui, None, "studio-after-the-held-answer");
    ctx.check_health("a rig picked over an HDR map");
}
