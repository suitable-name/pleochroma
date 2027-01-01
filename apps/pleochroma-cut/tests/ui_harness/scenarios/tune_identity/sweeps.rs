//! When Tune can draw a sweep and what it shows when it cannot.

use super::{open_tune, pick_pavilion, row};
use crate::support::{
    Ctx,
    app::{pump, wait_until},
    driving,
};
use pleochroma_cut::{
    EditorModel, MainWindow, ParametersModel, PathsModel, PreferencesModel, TuneModel, ViewportModel,
    harness_routes::control::Control, harness_support,
};
use pleochroma_cut_core::native::{DesignExtras, design_to_string};
use pleochroma_editor::long_jobs::LongJob;
use slint::ComponentHandle;
use std::{fs, path::Path, time::Duration};
use uiprobe::AccessibleRole;

/// A way out of the screen by name, with the switch that turns it on or off.
type Cover = (&'static str, fn(&MainWindow, bool));

/// The ways the Tune view leaves the screen; each is switched on and off.
const COVERS: [Cover; 4] = [
    ("paths", |ui, on| ui.global::<PathsModel>().set_active(on)),
    ("simple", |ui, on| {
        let preferences = ui.global::<PreferencesModel>();
        preferences.set_simple_mode(on);
        preferences.invoke_simple_mode_changed(on);
    }),
    ("library-row", |ui, on| {
        ui.global::<ViewportModel>()
            .set_view_owner(if on { 2 } else { 0 });
    }),
    ("folded-panel", |ui, on| {
        ui.global::<ParametersModel>().set_open(!on);
    }),
];

pub(super) fn tune_rests_while_another_view_covers_it(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_tune(ctx) else {
        return;
    };
    if pick_pavilion(ctx, &ui).is_none() {
        return;
    }
    let tune = ui.global::<TuneModel>();
    let Some(crown) = row(&tune, "Crown Main") else {
        ctx.expect(false, "tune-crown-main", "the Tune view lists no Crown Main");
        return;
    };
    let drawn = || tune.get_sweep_state() == 2 && !tune.get_sweep_stale();
    for (name, cover) in COVERS {
        ctx.wait_for("the chart is drawn", Duration::from_secs(60), drawn);
        cover(&ui, true);
        pump(500);
        ui.global::<EditorModel>()
            .invoke_nudge_angle(crown.tier, 0.1);
        pump(600);
        let state = tune.get_sweep_state();
        let rested = crate::support::stays("no sweep for a hidden view", Duration::from_secs(2), || {
            !harness_support::running_jobs().contains(&LongJob::TuneSweep.id())
                && tune.get_sweep_state() == state
        });
        ctx.expect(
            rested.is_ok(),
            "tune-rests",
            format!("{name}: {rested:?}, jobs {:?}", harness_support::running_jobs()),
        );
        cover(&ui, false);
        pump(500);
    }
    ctx.wait_for("the chart comes back", Duration::from_secs(60), drawn);
    ctx.check_health("tune rests behind other views");
}

/// Writes the open design with a material no library holds and opens it.
fn open_unknown_material(ui: &MainWindow, path: &Path, name: &str) -> bool {
    let Some(mut design) = harness_support::editor_design() else {
        return false;
    };
    design.material.name = Some(name.to_owned());
    design.material.refractive_index_override = None;
    let written = design_to_string(&design, None, &DesignExtras::default())
        .is_ok_and(|text| fs::write(path, text).is_ok());
    if !written {
        return false;
    }
    harness_support::queue_picker_path(path.to_path_buf());
    let editor = ui.global::<EditorModel>();
    editor.invoke_open_native();
    pump(150);
    if editor.get_unsaved_dialog_open() {
        editor.invoke_unsaved_dialog_discard();
        pump(150);
    }
    let opened = wait_until(Duration::from_secs(10), || {
        harness_support::editor_design()
            .is_some_and(|design| design.material.name.as_deref() == Some(name))
    });
    pump(500);
    opened
}

fn claim_loader_notice(ctx: &mut Ctx<'_>, mark: usize, path: &Path) -> bool {
    let sentence = format!(
        "Loaded '{}'. material not recognized as a built-in preset -- it may render as \
         Diamond until a matching custom material is restored",
        path.display()
    );
    let arrived = wait_until(Duration::from_secs(10), || {
        harness_support::messages_since(mark)
            .iter()
            .any(|message| message.kind == "warning" && message.text == sentence)
    });
    let matching = harness_support::messages_since(mark)
        .iter()
        .filter(|message| message.kind == "warning" && message.text == sentence)
        .count();
    ctx.expect(
        arrived && matching == 1,
        "unknown-material-notice",
        format!("the native loader must issue its exact unresolved-material warning once, received {matching}"),
    ) && ctx.expect_message(mark, "warning", &sentence)
}

fn unfold_sweep(ctx: &mut Ctx<'_>) -> bool {
    let show = Control::named("Show sweep").inside_component("TuneTab");
    let pressed = driving::scroll_to(ctx.app, "EditorView", show)
        .and_then(|()| driving::press(ctx.app, show));
    match pressed {
        Ok(credit) => {
            let opened = wait_until(Duration::from_secs(10), || {
                let view = ctx.app.main_view();
                !view.by_label("Hide sweep").is_empty()
                    && view.root.query_descendants().match_inherits("TuneChart").find_first().is_some()
            });
            credit.judge(opened);
            ctx.expect(opened, "tune-show-sweep", "the link did not unfold the sweep chart")
        }
        Err(why) => ctx.expect(false, "tune-show-sweep", why),
    }
}

pub(super) fn a_tier_that_cannot_be_swept_says_why(ctx: &mut Ctx<'_>) {
    const REASON: &str = "Material Unobtainium is not in the library. Pick a material in the \
                          Stone tab, or save the custom material again.";
    let Some(ui) = open_tune(ctx) else {
        return;
    };
    let mark = harness_support::message_mark();
    let path = ctx.scratch_file("unknown-material.psdd");
    if !ctx.expect(
        open_unknown_material(&ui, &path, "Unobtainium"),
        "unknown-material-open",
        "the design with an unknown material did not open",
    ) || !claim_loader_notice(ctx, mark, &path)
    {
        return;
    }
    let mark = harness_support::message_mark();
    ui.global::<EditorModel>().set_inspector_tab(2);
    let tune = ui.global::<TuneModel>();
    tune.set_active(true);
    tune.invoke_mode_changed();
    pump(600);
    let Some(crown) = row(&tune, "Crown Main") else {
        ctx.expect(false, "tune-row", "the Tune view lists no Crown Main");
        return;
    };
    tune.invoke_select_tier(crown.id);
    if !ctx.wait_for("the first Tune selection opens its controls", Duration::from_secs(10), || {
        row(&tune, "Crown Main").is_some_and(|row| row.selected)
    }) || !unfold_sweep(ctx)
    {
        return;
    }
    for name in ["Pavilion Main", "Crown Main", "Pavilion Main"] {
        let Some(found) = row(&tune, name) else {
            ctx.expect(false, "tune-row", format!("the Tune view lists no {name}"));
            return;
        };
        tune.invoke_select_tier(found.id.clone());
        let said = wait_until(Duration::from_secs(10), || {
            tune.get_tier_id() == found.id && tune.get_sweep_note() == REASON
        });
        ctx.expect(
            said,
            "tune-sweep-note",
            format!("{name}: the note reads {:?}", tune.get_sweep_note()),
        );
        pump(500);
        ctx.expect(
            !ctx.app.main_view().by_label(REASON).is_empty(),
            "tune-sweep-note-shown",
            format!("{name}: the sentence is not on screen"),
        );
        let jump = ctx.app.main_view().by_label("Jump to Best").into_iter()
            .find(|element| element.accessible_role() == Some(AccessibleRole::Button));
        let described = jump.as_ref().and_then(uiprobe::ElementHandle::accessible_description);
        let disabled = jump.and_then(|element| element.accessible_enabled()) == Some(false);
        ctx.expect(
            disabled && described.as_deref() == Some(REASON),
            "tune-jump-reason",
            format!("{name}: Jump to Best disabled {disabled}, says {described:?}"),
        );
    }
    let errors: Vec<String> = harness_support::messages_since(mark)
        .into_iter()
        .filter(|message| message.kind == "error")
        .map(|message| message.text)
        .collect();
    ctx.expect(
        errors.is_empty(),
        "tune-no-message",
        format!("errors were shown: {errors:?}"),
    );
    ctx.check_health("tier that cannot be swept");
}
