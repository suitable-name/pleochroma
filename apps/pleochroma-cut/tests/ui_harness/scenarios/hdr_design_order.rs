//! Scenarios: a map or a saved lighting asked for before a design opened, landing after it
//! opened.
//!
//! The design's saved lighting is not covered and the choice is not lost: it becomes the
//! normal lighting and shows when the design's lighting is left. The order is fixed by holding
//! the answers (`harness_support::HDR_ANSWERS`, `harness_support::DESIGN_LOOKUPS`), and each
//! sentence expected on screen is written out here.

use super::{
    Scenario,
    editor::Card,
    existing_install,
    files::save_as,
    hdr_lighting::{
        Map, NOTE_PUMP_MS, WAIT, another_template, apply_preset, expect_shown, expect_stored,
        hold_the_lookup, load, load_and_wait, open_design, save_preset, template, traces,
        use_for_design, write_map,
    },
};
use crate::support::{
    Ctx,
    app::pump,
    stays,
};
use pleochroma_cut::{
    DesignLightingModel, MainWindow, SettingsModel, ViewportModel, harness_support,
};
use slint::ComponentHandle;
use std::{path::PathBuf, time::Duration};

/// What the status line adds for a loaded map that waits behind a design's lighting.
const MAP_LATER: &str = "The map you just loaded shows when you leave this design's lighting.";
/// The same for a saved lighting.
const LIGHTING_LATER: &str =
    "The saved lighting you just applied shows when you leave this design's lighting.";

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "hdr_load_asked_before_a_design_opened",
            seed: existing_install,
            run: |ctx| asked_before_the_opening(ctx, Choice::Load),
        },
        Scenario {
            name: "saved_lighting_asked_before_a_design_opened",
            seed: existing_install,
            run: |ctx| asked_before_the_opening(ctx, Choice::SavedLighting),
        },
        Scenario {
            name: "a_map_loaded_over_a_designs_lighting_keeps_the_turns_apart",
            seed: existing_install,
            run: turns_stay_apart,
        },
        Scenario {
            name: "hdr_load_asked_after_a_design_opened",
            seed: existing_install,
            run: asked_after_the_opening,
        },
        Scenario {
            name: "failed_hdr_load_asked_before_a_design_opened",
            seed: existing_install,
            run: failed_before_the_opening,
        },
        Scenario {
            name: "hdr_load_landing_while_a_design_lookup_waits",
            seed: existing_install,
            run: landing_before_the_lookup,
        },
        Scenario {
            name: "failed_design_lighting_write_finishes_the_opening",
            seed: existing_install,
            run: failed_write_finishes_the_opening,
        },
        Scenario {
            name: "failed_design_lighting_write_keeps_the_lights",
            seed: existing_install,
            run: failed_write_keeps_the_lights,
        },
        Scenario {
            name: "the_saved_map_of_the_start_lands_over_a_designs_lighting",
            seed: existing_install,
            run: |ctx| start_map_and_a_design(ctx, Order::MapFirst),
        },
        Scenario {
            name: "the_saved_map_of_the_start_lands_after_the_design_was_left",
            seed: existing_install,
            run: |ctx| start_map_and_a_design(ctx, Order::LeaveFirst),
        },
        Scenario {
            name: "reset_during_an_opening_still_describes_the_design",
            seed: existing_install,
            run: |ctx| chosen_during_an_opening(ctx, Choice::Load),
        },
        Scenario {
            name: "saved_lighting_during_an_opening_still_describes_the_design",
            seed: existing_install,
            run: |ctx| chosen_during_an_opening(ctx, Choice::SavedLighting),
        },
    ]
}

/// The summary of Y's stored lighting, read off the tab, with another design open again
/// afterwards.
fn summary_of_y(ctx: &mut Ctx<'_>, ui: &MainWindow, setup: &Setup) -> Option<String> {
    if !open_y(ctx, ui, setup) {
        return None;
    }
    let summary = ui.global::<DesignLightingModel>().get_summary().to_string();
    (another_template(ctx, Card::Last) && load_and_wait(ctx, ui, &setup.normal)).then_some(summary)
}

/// Whether the tab describes a stored lighting with `summary`.
fn describes(ui: &MainWindow, summary: &str) -> bool {
    let model = ui.global::<DesignLightingModel>();
    model.get_has_saved() && model.get_summary() == summary
}

/// Y opens with its look-up held, then Use (and in a second round Forget) fails. Fails when
/// nothing looks the row up again, so the tab keeps describing the design before.
fn failed_write_finishes_the_opening(ctx: &mut Ctx<'_>) {
    if !template(ctx) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let Some(setup) = setup(ctx, &ui, false) else {
        return;
    };
    let Some(summary) = summary_of_y(ctx, &ui, &setup) else {
        return;
    };
    for forget in [false, true] {
        let Some(hold) = hold_the_lookup(ctx, &ui, &setup.path) else {
            return;
        };
        let mark = harness_support::message_mark();
        let fault = harness_support::fail_next_design_lighting_write();
        let model = ui.global::<DesignLightingModel>();
        let wanted = if forget {
            model.invoke_forget_for_design();
            "Could not forget the lighting for this design: refused by the UI harness"
        } else {
            model.invoke_use_for_design();
            "Could not save the lighting for this design: refused by the UI harness"
        };
        let told = ctx.expect_message(mark, "error", wanted);
        hold.release();
        ctx.expect(fault.reached(), "write-fault-reached", "no write took the fault");
        if !(told
            && ctx.wait_for("the design's lighting shows", WAIT, || {
                traces(&setup.design) && describes(&ui, &summary)
            }))
        {
            return;
        }
        ctx.expect(
            hold.kept().contains(&false),
            "first-lookup-dropped",
            format!("kept: {:?}", hold.kept()),
        );
        if !(another_template(ctx, Card::Last) && load_and_wait(ctx, &ui, &setup.normal)) {
            return;
        }
    }
    ctx.check_health("failed write while a lookup waits");
}

/// A failed save without a waiting look-up leaves the lights as the cutter set them.
fn failed_write_keeps_the_lights(ctx: &mut Ctx<'_>) {
    if !template(ctx) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let Some(setup) = setup(ctx, &ui, false) else {
        return;
    };
    if !open_y(ctx, &ui, &setup) {
        return;
    }
    let settings = ui.global::<SettingsModel>();
    settings.set_exposure_val(2.0);
    settings.invoke_exposure_changed(2.0);
    let mark = harness_support::message_mark();
    let fault = harness_support::fail_next_design_lighting_write();
    ui.global::<DesignLightingModel>().invoke_use_for_design();
    let told = ctx.expect_message(
        mark,
        "error",
        "Could not save the lighting for this design: refused by the UI harness",
    );
    ctx.expect(fault.reached(), "write-fault-reached", "no write took the fault");
    if !told {
        return;
    }
    let kept = stays("the exposure stays", Duration::from_millis(500), || {
        (settings.get_exposure_val() - 2.0).abs() < f32::EPSILON
    });
    ctx.expect(kept.is_ok(), "lights-kept", format!("{kept:?}"));
    ctx.check_health("failed write without a waiting lookup");
}

/// Y opens with its look-up held and the cutter resets the tab (or applies a saved lighting).
/// Fails when the tab keeps describing the design before, or when the late row changes the
/// lights.
fn chosen_during_an_opening(ctx: &mut Ctx<'_>, choice: Choice) {
    if !template(ctx) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let Some(setup) = setup(ctx, &ui, choice == Choice::SavedLighting) else {
        return;
    };
    let Some(summary) = summary_of_y(ctx, &ui, &setup) else {
        return;
    };
    let Some(hold) = hold_the_lookup(ctx, &ui, &setup.path) else {
        return;
    };
    let chosen = if choice == Choice::SavedLighting {
        apply_preset(ctx, &ui)
            && ctx.wait_for("the applied map is traced", WAIT, || traces(&setup.late))
    } else {
        ui.global::<ViewportModel>().invoke_reset_lighting_tab();
        true
    };
    let exposure = ui.global::<SettingsModel>().get_exposure_val();
    hold.release();
    if !(chosen
        && ctx.wait_for("the tab describes the open design", WAIT, || {
            describes(&ui, &summary)
        }))
    {
        return;
    }
    let kept = stays("the chosen lights stay", Duration::from_millis(500), || {
        (ui.global::<SettingsModel>().get_exposure_val() - exposure).abs() < f32::EPSILON
    });
    ctx.expect(kept.is_ok(), "lights-kept", format!("{kept:?}"));
    ctx.check_health("a lighting chosen while a design opens");
}

/// What the cutter asked for before the design opened.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Choice {
    Load,
    SavedLighting,
}

/// A saved design with its own map, the normal lighting's map, and a third one to ask for.
struct Setup {
    path: PathBuf,
    design: Map,
    normal: Map,
    late: Map,
}

/// Design Y stores map `design`, the normal lighting is map `normal`, and another design is
/// open. With `preset`, a saved lighting holds map `late`.
fn setup(ctx: &mut Ctx<'_>, ui: &MainWindow, preset: bool) -> Option<Setup> {
    let design = write_map(ctx, "hdr_design.hdr", 0xc0)?;
    let normal = write_map(ctx, "hdr_normal.hdr", 0x40)?;
    let late = write_map(ctx, "hdr_late.hdr", 0x60)?;
    if preset && !(load_and_wait(ctx, ui, &late) && save_preset(ctx, ui)) {
        return None;
    }
    if !load_and_wait(ctx, ui, &design) {
        return None;
    }
    let path = save_as(ctx, "order_y.psdd")?;
    (use_for_design(ctx, ui)
        && another_template(ctx, Card::Last)
        && load_and_wait(ctx, ui, &normal))
    .then_some(Setup {
        path,
        design,
        normal,
        late,
    })
}

/// Opens Y and waits until its lighting shows.
fn open_y(ctx: &mut Ctx<'_>, ui: &MainWindow, setup: &Setup) -> bool {
    open_design(ctx, ui, &setup.path)
        && ctx.wait_for("the design's lighting shows", WAIT, || {
            traces(&setup.design)
        })
}

/// Lets the held map answer land and waits for it.
fn release_the_map(ctx: &mut Ctx<'_>, hold: &harness_support::DeliveryHold) -> bool {
    hold.release();
    let landed = ctx.wait_for("the held answer lands", WAIT, || !hold.kept().is_empty());
    pump(300);
    landed
}

/// The status line names the map on show, followed by `note`.
fn expect_waiting(ctx: &mut Ctx<'_>, ui: &MainWindow, shown: &Map, note: &str) {
    let wanted = format!("Loaded: {} (1\u{d7}1). {note}", shown.name);
    let status = ui
        .global::<SettingsModel>()
        .get_env_map_status()
        .to_string();
    ctx.expect(
        status == wanted,
        "status-says-it-waits",
        format!("status {status:?}, expected {wanted:?}"),
    );
    let name = ui.global::<ViewportModel>().get_env_map_name();
    ctx.expect(
        name.as_str() == shown.name,
        "name-of-the-shown-map",
        format!("name {name:?}, expected {:?}", shown.name),
    );
}

/// Loads `map` and waits for the message of that load, so a map that is traced already still
/// counts only once it has been loaded again.
fn load_and_hear(ctx: &mut Ctx<'_>, ui: &MainWindow, map: &Map) -> bool {
    let mark = harness_support::message_mark();
    load(ui, map);
    let wanted = format!("Loaded: {} (1\u{d7}1)", map.name);
    ctx.wait_for(&wanted, WAIT, || {
        harness_support::messages_since(mark)
            .iter()
            .any(|message| message.text == wanted)
    })
}

fn expect_turn(ctx: &mut Ctx<'_>, ui: &MainWindow, degrees: f32, check: &str) {
    let turn = ui.global::<SettingsModel>().get_env_map_yaw_deg();
    ctx.expect(
        (turn - degrees).abs() < 0.01,
        check,
        format!("the map is turned by {turn}, expected {degrees}"),
    );
}

/// Design Y stores its map turned by 90 degrees, the normal lighting's map is turned by 30.
/// Fails when a map loaded over Y's lighting, or Y's lighting left again, takes the turn of
/// the other map.
fn turns_stay_apart(ctx: &mut Ctx<'_>) {
    if !template(ctx) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let (Some(design), Some(normal), Some(late)) = (
        write_map(ctx, "hdr_design.hdr", 0xc0),
        write_map(ctx, "hdr_normal.hdr", 0x40),
        write_map(ctx, "hdr_late.hdr", 0x60),
    ) else {
        return;
    };
    if !load_and_wait(ctx, &ui, &design) {
        return;
    }
    ui.global::<ViewportModel>()
        .invoke_env_map_turn_changed(90.0);
    let Some(path) = save_as(ctx, "turn_y.psdd") else {
        return;
    };
    if !(use_for_design(ctx, &ui)
        && another_template(ctx, Card::Last)
        && load_and_wait(ctx, &ui, &normal))
    {
        return;
    }
    ui.global::<ViewportModel>()
        .invoke_env_map_turn_changed(30.0);
    let setup = Setup {
        path,
        design,
        normal,
        late,
    };
    if !(open_y(ctx, &ui, &setup) && load_and_hear(ctx, &ui, &setup.normal)) {
        return;
    }
    expect_turn(ctx, &ui, 30.0, "normal-map-over-the-design");
    if !(open_y(ctx, &ui, &setup) && load_and_hear(ctx, &ui, &setup.design)) {
        return;
    }
    expect_turn(ctx, &ui, 90.0, "design-map-again");
    leave_and_expect(ctx, &ui, &setup.normal);
    expect_turn(ctx, &ui, 30.0, "normal-lighting-after-leaving");
    ctx.check_health("turns of the maps over a design's lighting");
}

/// Leaves Y for a design without saved lighting: `map` shows.
fn leave_and_expect(ctx: &mut Ctx<'_>, ui: &MainWindow, map: &Map) {
    if !(another_template(ctx, Card::First)
        && ctx.wait_for("the normal lighting is back", WAIT, || traces(map)))
    {
        return;
    }
    pump(NOTE_PUMP_MS);
    expect_shown(ctx, ui, Some(map), "normal-lighting-after-leaving");
}

/// The answer is held, Y opens, the answer lands. Fails when it is applied over Y's lighting,
/// when the settings file does not get the chosen map, when the status does not say that it
/// waits, or when leaving Y does not show it.
fn asked_before_the_opening(ctx: &mut Ctx<'_>, choice: Choice) {
    if !template(ctx) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let Some(setup) = setup(ctx, &ui, choice == Choice::SavedLighting) else {
        return;
    };
    let gate = harness_support::HDR_ANSWERS.hold_next();
    let asked = if choice == Choice::Load {
        load(&ui, &setup.late);
        true
    } else {
        apply_preset(ctx, &ui)
    };
    let opened = asked
        && ctx.wait_for("the answer is held", WAIT, || gate.parked() == 1)
        && open_y(ctx, &ui, &setup);
    if !opened {
        gate.release();
        return;
    }
    if !release_the_map(ctx, &gate) {
        return;
    }
    ctx.expect(
        traces(&setup.design),
        "design-lighting-not-covered",
        "the late answer is traced over the design's lighting",
    );
    let note = if choice == Choice::Load {
        MAP_LATER
    } else {
        LIGHTING_LATER
    };
    expect_waiting(ctx, &ui, &setup.design, note);
    expect_stored(ctx, Some(&setup.late));
    leave_and_expect(ctx, &ui, &setup.late);
    ctx.check_health("asked before a design opened");
}

/// Whether the held answer lands while Y shows, or after Y was left.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Order {
    MapFirst,
    LeaveFirst,
}

/// The app restarts with the answer for the saved map held, and Y opens. Fails when the saved
/// map covers Y's lighting, or is lost for the designs without one.
fn start_map_and_a_design(ctx: &mut Ctx<'_>, order: Order) {
    if !template(ctx) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let Some(setup) = setup(ctx, &ui, false) else {
        return;
    };
    expect_stored(ctx, Some(&setup.normal));
    let Some(other) = save_as(ctx, "order_without_lighting.psdd") else {
        return;
    };
    // A window that is still referenced stays open over the restart.
    drop(ui);
    let gate = harness_support::HDR_ANSWERS.hold_next();
    if !ctx.restart("start with a held map", || Ok(())) {
        gate.release();
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let opened = ctx.wait_for("the answer is held", WAIT, || gate.parked() == 1)
        && open_y(ctx, &ui, &setup)
        && (order == Order::MapFirst || open_other_design(ctx, &ui, &other));
    if !opened {
        gate.release();
        return;
    }
    if !release_the_map(ctx, &gate) {
        return;
    }
    if order == Order::MapFirst {
        expect_shown(ctx, &ui, Some(&setup.design), "design-lighting-not-covered");
        if open_other_design(ctx, &ui, &other)
            && ctx.wait_for("the saved map shows after leaving", WAIT, || traces(&setup.normal))
        {
            expect_shown(ctx, &ui, Some(&setup.normal), "saved-map-after-leaving");
        }
    } else if ctx.wait_for("the saved map shows", WAIT, || traces(&setup.normal)) {
        expect_shown(ctx, &ui, Some(&setup.normal), "saved-map-after-leaving");
    }
    ctx.check_health("the saved map of the start and a design");
}

fn open_other_design(ctx: &mut Ctx<'_>, ui: &MainWindow, path: &std::path::Path) -> bool {
    let before = harness_support::editor_design_dump();
    let opens = harness_support::opened_designs().len();
    open_design(ctx, ui, path) && ctx.expect(
        harness_support::opened_designs().get(opens..)
            == Some(&[path.display().to_string()][..])
            && harness_support::editor_design_dump().is_some_and(|design| Some(design) != before),
        "another-design",
        "the exact native file did not replace Y with the other design",
    )
}

/// The control: a Load pressed after Y opened is shown over it.
fn asked_after_the_opening(ctx: &mut Ctx<'_>) {
    if !template(ctx) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let Some(setup) = setup(ctx, &ui, false) else {
        return;
    };
    if !open_y(ctx, &ui, &setup) {
        return;
    }
    let gate = harness_support::HDR_ANSWERS.hold_next();
    load(&ui, &setup.late);
    if !ctx.wait_for("the answer is held", WAIT, || gate.parked() == 1) {
        gate.release();
        return;
    }
    if !release_the_map(ctx, &gate) {
        return;
    }
    expect_shown(ctx, &ui, Some(&setup.late), "load-after-opening-shown");
    ctx.check_health("asked after a design opened");
}

/// A Load of a file that does not exist, landing after Y opened: it is reported and changes
/// nothing. Fails when the failure is folded into the normal lighting or the view.
fn failed_before_the_opening(ctx: &mut Ctx<'_>) {
    if !template(ctx) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let Some(setup) = setup(ctx, &ui, false) else {
        return;
    };
    let missing = ctx.scratch_file("hdr_missing.hdr");
    let gate = harness_support::HDR_ANSWERS.hold_next();
    crate::support::choose_hdr_map(&ui, &missing);
    let opened =
        ctx.wait_for("the answer is held", WAIT, || gate.parked() == 1) && open_y(ctx, &ui, &setup);
    if !opened {
        gate.release();
        return;
    }
    pump(NOTE_PUMP_MS);
    let mark = harness_support::message_mark();
    if !release_the_map(ctx, &gate) {
        return;
    }
    ctx.expect_message(mark, "error", "Could not load the HDR map");
    expect_shown(ctx, &ui, Some(&setup.design), "design-lighting-unchanged");
    expect_stored(ctx, Some(&setup.normal));
    leave_and_expect(ctx, &ui, &setup.normal);
    ctx.check_health("failed load asked before a design opened");
}

/// The map lands while Y's lighting is still being looked up: it is shown, then Y's lighting
/// covers it, and leaving Y shows it. Fails when the older Load counts as a choice made for
/// Y, so Y's saved map is never shown.
fn landing_before_the_lookup(ctx: &mut Ctx<'_>) {
    if !template(ctx) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let Some(setup) = setup(ctx, &ui, false) else {
        return;
    };
    let map = harness_support::HDR_ANSWERS.hold_next();
    load(&ui, &setup.late);
    if !ctx.wait_for("the answer is held", WAIT, || map.parked() == 1) {
        return;
    }
    let Some(lookup) = hold_the_lookup(ctx, &ui, &setup.path) else {
        return;
    };
    let landed = release_the_map(ctx, &map)
        && ctx.wait_for("the loaded map is traced meanwhile", WAIT, || {
            traces(&setup.late)
        });
    lookup.release();
    if !(landed
        && ctx.wait_for("the design's lighting shows", WAIT, || {
            traces(&setup.design)
        }))
    {
        return;
    }
    pump(NOTE_PUMP_MS);
    expect_shown(ctx, &ui, Some(&setup.design), "design-lighting-wins");
    expect_stored(ctx, Some(&setup.late));
    leave_and_expect(ctx, &ui, &setup.late);
    ctx.check_health("load landing while a lookup waits");
}
