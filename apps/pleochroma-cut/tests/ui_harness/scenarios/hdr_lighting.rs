//! Scenarios: HDR maps and saved lightings whose answer lands late.
//!
//! The answers are held at the door of the UI thread (`harness_support::HDR_ANSWERS`,
//! `harness_support::DESIGN_LOOKUPS`), so the order is fixed, not timed. What the live view
//! traces is read as the file it came from and that file's exact bytes
//! (`harness_support::active_environment`); the expected bytes are the ones the scenario wrote.

use super::{
    Scenario,
    editor::{Card, expect_template_replacement, show_edit_tab, template_design},
    existing_install,
    files::save_as,
};
use crate::support::{Ctx, app::pump, choose_hdr_map};
use pleochroma_cut::{
    DesignLightingModel, EditorModel, MainWindow, SettingsModel, ViewportModel,
    harness_effects::judges::stored_lighting::{preset_line, setting_line, source_problem},
    harness_support,
};
use slint::{ComponentHandle, Model, SharedString};
use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

mod after_the_start;
mod choose_button;
mod lighting_choices;

pub(super) const WAIT: Duration = Duration::from_secs(15);
/// How long the library is held at the longest; only reached when something is wrong.
const HOLD_LIMIT: Duration = Duration::from_secs(20);
/// Longer than the delay after which the note about an opened design's lighting shows.
pub(super) const NOTE_PUMP_MS: u64 = 1600;
/// The saved lighting the scenarios write.
const PRESET: &str = "Harness Map";

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "late_hdr_load_after_a_newer_load",
            seed: existing_install,
            run: |ctx| obsolete_answer(ctx, Held::Load, Newer::Load),
        },
        Scenario {
            name: "late_hdr_load_after_a_clear",
            seed: existing_install,
            run: |ctx| obsolete_answer(ctx, Held::Load, Newer::Clear),
        },
        Scenario {
            name: "late_saved_lighting_map_after_a_newer_load",
            seed: existing_install,
            run: |ctx| obsolete_answer(ctx, Held::SavedLighting, Newer::Load),
        },
        Scenario {
            name: "late_saved_lighting_map_after_a_clear",
            seed: existing_install,
            run: |ctx| obsolete_answer(ctx, Held::SavedLighting, Newer::Clear),
        },
        Scenario {
            name: "lighting_saved_over_while_a_design_lookup_waits",
            seed: existing_install,
            run: preset_over_while_a_lookup_waits,
        },
        Scenario {
            name: "an_accepted_map_survives_a_cancelled_dialog",
            seed: existing_install,
            run: survives_a_cancelled_dialog,
        },
        Scenario {
            name: "the_choose_button_loads_a_map",
            seed: existing_install,
            run: choose_button::loads_a_map,
        },
        Scenario {
            name: "a_saved_map_shows_its_name_after_the_start",
            seed: existing_install,
            run: after_the_start::shows_the_name,
        },
        Scenario {
            name: "queued_hdr_loads_are_not_refused",
            seed: existing_install,
            run: queued_loads_are_not_refused,
        },
        Scenario {
            name: "the_last_of_many_lightings_is_the_one_that_shows",
            seed: existing_install,
            run: last_of_many_lightings_shows,
        },
        Scenario {
            name: "the_newest_lighting_is_applied_and_ends_the_job_view",
            seed: existing_install,
            run: lighting_choices::newest_lighting_ends_the_job_view,
        },
        Scenario {
            name: "a_picked_rig_shows_in_the_picture",
            seed: existing_install,
            run: lighting_choices::a_picked_rig_shows_in_the_picture,
        },
        Scenario {
            name: "resetting_the_tab_drops_a_map_on_its_way",
            seed: existing_install,
            run: reset_drops_a_map_on_its_way,
        },
    ]
}

/// The answer for map A is held and "Choose..." is opened and cancelled, for a Load and for a
/// saved lighting. Fails when the dialog counts as a map choice, so A never arrives.
fn survives_a_cancelled_dialog(ctx: &mut Ctx<'_>) {
    if !template(ctx) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let Some(a) = write_map(ctx, "hdr_a.hdr", 0x40) else {
        return;
    };
    for held in [Held::Load, Held::SavedLighting] {
        if matches!(held, Held::SavedLighting)
            && !(load_and_wait(ctx, &ui, &a) && save_preset(ctx, &ui) && clear_and_wait(ctx, &ui))
        {
            return;
        }
        let hold = harness_support::HDR_ANSWERS.hold_next();
        let asked = match held {
            Held::Load => {
                load(&ui, &a);
                true
            }
            Held::SavedLighting => apply_preset(ctx, &ui),
        };
        if !(asked && ctx.wait_for("A's answer is held", WAIT, || hold.parked() == 1)) {
            return;
        }
        harness_support::queue_picker_cancel();
        ui.global::<ViewportModel>().invoke_env_map_choose();
        hold.release();
        if !ctx.wait_for("A's answer lands", WAIT, || !hold.kept().is_empty()) {
            return;
        }
        ctx.expect(
            hold.kept() == [true],
            "cancelled-dialog-keeps-the-map",
            format!("the answer was kept: {:?}", hold.kept()),
        );
        pump(300);
        expect_shown(ctx, &ui, Some(&a), "shown-after-a-cancelled-dialog");
        if !clear_and_wait(ctx, &ui) {
            return;
        }
    }
    ctx.check_health("cancelled dialog while a map decodes");
}

/// The worker is held on map A while B, C and D are asked for. Fails when one of them is
/// refused, or when B or C is still decoded before D.
fn queued_loads_are_not_refused(ctx: &mut Ctx<'_>) {
    if !template(ctx) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let (Some(a), Some(b), Some(c), Some(d)) = (
        write_map(ctx, "hdr_a.hdr", 0x40),
        write_map(ctx, "hdr_b.hdr", 0x60),
        write_map(ctx, "hdr_c.hdr", 0x80),
        write_map(ctx, "hdr_d.hdr", 0xc0),
    ) else {
        return;
    };
    let mark = harness_support::message_mark();
    let gate = harness_support::HDR_WORK.block();
    load(&ui, &a);
    if !ctx.wait_for("the worker holds A", WAIT, || gate.waiting() == 1) {
        return;
    }
    for map in [&b, &c, &d] {
        load(&ui, map);
        let said = harness_support::messages_since(mark);
        ctx.expect(
            !said
                .iter()
                .any(|message| message.text.starts_with("The HDR map could not be loaded")),
            "no-refusal",
            format!("the Load of {} said {said:?}", map.name),
        );
    }
    // Two passes: the running request and the one that waits. With B or C still queued, D
    // would stay behind the gate.
    gate.release_one();
    gate.release_one();
    if !ctx.wait_for("D is traced", WAIT, || traces(&d)) {
        return;
    }
    gate.release();
    expect_shown(ctx, &ui, Some(&d), "last-load-shown");
    expect_stored(ctx, Some(&d));
    ctx.check_health("several loads while one decodes");
}

/// Writes five maps and saves a lighting for each, then leaves the studio rig on screen.
fn five_saved_lightings(ctx: &mut Ctx<'_>, ui: &MainWindow) -> Option<Vec<(String, Map)>> {
    let mut saved = Vec::new();
    for (number, red) in (1..).zip([0x40_u8, 0x60, 0x80, 0xa0, 0xc0]) {
        let map = write_map(ctx, &format!("hdr_{number}.hdr"), red)?;
        if !load_and_wait(ctx, ui, &map) {
            return None;
        }
        let name = format!("Map {number}");
        let kept = ui
            .global::<ViewportModel>()
            .invoke_save_lighting(name.as_str().into(), false, true)
            .saved;
        if !ctx.expect(kept, "preset-saved", format!("{name} was not saved")) {
            return None;
        }
        saved.push((name, map));
    }
    clear_and_wait(ctx, ui).then_some(saved)
}

/// The worker is held on the first saved lighting while the other four are applied. Fails when
/// one of them is refused, or when a map that was clicked past is still decoded.
fn last_of_many_lightings_shows(ctx: &mut Ctx<'_>) {
    if !template(ctx) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let Some(saved) = five_saved_lightings(ctx, &ui) else {
        return;
    };
    let viewport = ui.global::<ViewportModel>();
    let ids: Vec<SharedString> = saved
        .iter()
        .filter_map(|(name, _)| {
            viewport
                .get_lighting_presets()
                .iter()
                .find(|preset| preset.name.as_str() == name.as_str())
                .map(|preset| preset.id)
        })
        .collect();
    let (Some((first, rest)), Some((name, last))) = (ids.split_first(), saved.last()) else {
        ctx.expect(false, "preset-listed", "no saved lighting is listed");
        return;
    };
    if !ctx.expect(
        rest.len() == 4,
        "preset-listed",
        "not all lightings are listed",
    ) {
        return;
    }
    let mark = harness_support::message_mark();
    let gate = harness_support::HDR_WORK.block();
    viewport.invoke_apply_lighting_preset(first.clone());
    if !ctx.wait_for("the worker holds the first map", WAIT, || {
        gate.waiting() == 1
    }) {
        return;
    }
    for id in rest {
        viewport.invoke_apply_lighting_preset(id.clone());
    }
    // Two passes: the first map and the fifth. With another one still queued, the fifth would
    // stay behind the gate.
    gate.release_one();
    gate.release_one();
    if !ctx.wait_for("the fifth map is traced", WAIT, || traces(last)) {
        return;
    }
    gate.release();
    pump(300);
    expect_shown(ctx, &ui, Some(last), "last-lighting-shown");
    let message = ui.get_toast_message().to_string();
    ctx.expect(
        harness_support::messages_since(mark).len() == 1
            && message == format!("Applied lighting '{name}'"),
        "one-message",
        format!(
            "{} messages, the last {message:?}",
            harness_support::messages_since(mark).len()
        ),
    );
    ctx.check_health("many lightings while one map decodes");
}

/// "Reset this tab" while A's answer is held. Fails when A lands after the reset.
fn reset_drops_a_map_on_its_way(ctx: &mut Ctx<'_>) {
    if !template(ctx) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let Some(a) = write_map(ctx, "hdr_a.hdr", 0x40) else {
        return;
    };
    let hold = harness_support::HDR_ANSWERS.hold_next();
    load(&ui, &a);
    if !ctx.wait_for("A's answer is held", WAIT, || hold.parked() == 1) {
        return;
    }
    ui.global::<ViewportModel>().invoke_reset_lighting_tab();
    hold.release();
    if !ctx.wait_for("A's answer lands", WAIT, || !hold.kept().is_empty()) {
        return;
    }
    ctx.expect(
        hold.kept() == [false],
        "reset-drops-the-map",
        format!("the answer was kept: {:?}", hold.kept()),
    );
    pump(300);
    expect_shown(ctx, &ui, None, "studio-after-the-reset");
    ctx.check_health("reset while a map decodes");
}

/// Which request's answer is held.
#[derive(Clone, Copy)]
enum Held {
    /// The Lighting tab's Load of a map.
    Load,
    /// Applying a saved lighting that names a map.
    SavedLighting,
}

/// The newer choice made while the answer is held.
#[derive(Clone, Copy)]
enum Newer {
    Load,
    Clear,
}

/// A map file the scenario wrote.
pub(super) struct Map {
    path: PathBuf,
    pub(super) name: String,
    bytes: Vec<u8>,
}

impl Map {
    pub(super) fn text(&self) -> String {
        self.path.to_string_lossy().into_owned()
    }
}

/// Writes a 1x1 Radiance picture whose red mantissa is `red`, so every map has other bytes.
pub(super) fn write_map(ctx: &mut Ctx<'_>, name: &str, red: u8) -> Option<Map> {
    let bytes = crate::support::one_pixel_hdr([red, 0x80, 0x80, 0x81]);
    let path = ctx.scratch_file(name);
    let written = fs::write(&path, &bytes);
    ctx.expect(
        written.is_ok(),
        "map-written",
        format!("{}: {written:?}", path.display()),
    )
    .then(|| Map {
        path,
        name: name.to_owned(),
        bytes,
    })
}

/// Whether the live view traces exactly `map`.
pub(super) fn traces(map: &Map) -> bool {
    harness_support::active_environment().is_some_and(|env| {
        env.has_map
            && env.source.as_deref() == Some(map.text().as_str())
            && env.bytes.as_deref() == Some(&map.bytes)
    })
}

/// Whether the live view traces the studio rig.
fn traces_studio() -> bool {
    harness_support::active_environment().is_some_and(|env| !env.has_map && env.source.is_none())
}

/// Expects the view, the status line and the Loaded flag to show `map`, or the studio rig.
pub(super) fn expect_shown(ctx: &mut Ctx<'_>, ui: &MainWindow, map: Option<&Map>, check: &str) {
    let settings = ui.global::<SettingsModel>();
    let (traced, status) = map.map_or_else(
        || (traces_studio(), String::new()),
        |map| (traces(map), format!("Loaded: {} (1\u{d7}1)", map.name)),
    );
    let shown = settings.get_env_map_status().to_string();
    let wanted_name = map.map_or_else(String::new, |map| map.name.clone());
    let name = ui.global::<ViewportModel>().get_env_map_name().to_string();
    let named = name == wanted_name;
    let flagged = settings.get_env_map_loaded() == map.is_some();
    ctx.expect(
        traced && shown == status && named && flagged,
        check,
        format!(
            "expected status {status:?}: traced as expected {traced}, status {shown:?}, name {name:?}, {:?}",
            harness_support::active_environment().map(|env| (env.has_map, env.source))
        ),
    );
}

pub(super) fn load(ui: &MainWindow, map: &Map) {
    choose_hdr_map(ui, &map.path);
}

pub(super) fn load_and_wait(ctx: &mut Ctx<'_>, ui: &MainWindow, map: &Map) -> bool {
    load(ui, map);
    ctx.wait_for(&format!("{} is traced", map.name), WAIT, || traces(map))
}

fn clear_and_wait(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    ui.global::<ViewportModel>().invoke_env_map_clear();
    ctx.wait_for("the studio rig is back", WAIT, traces_studio)
}

/// The settings file with every waiting change written; a finding and no text when that fails.
/// Only a change made before this call is in it.
fn settings_text(ctx: &mut Ctx<'_>) -> String {
    harness_support::settings_on_disk().unwrap_or_else(|why| {
        ctx.expect(false, "settings-written", why);
        String::new()
    })
}

/// The settings file names the map `wanted`, or with `None` no map. Returns whether it does.
pub(super) fn expect_stored(ctx: &mut Ctx<'_>, wanted: Option<&Map>) -> bool {
    let text = settings_text(ctx);
    let problem = source_problem(setting_line(&text), wanted.map(|map| map.name.as_str()));
    problem.is_none_or(|why| ctx.expect(false, "stored-source", why))
}

pub(super) fn save_preset(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let saved = ui
        .global::<ViewportModel>()
        .invoke_save_lighting(PRESET.into(), false, true)
        .saved;
    ctx.expect(saved, "preset-saved", "the lighting was not saved")
}

pub(super) fn apply_preset(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let viewport = ui.global::<ViewportModel>();
    let id: Option<SharedString> = viewport
        .get_lighting_presets()
        .iter()
        .find(|preset| preset.name.as_str() == PRESET)
        .map(|preset| preset.id);
    let found = id.is_some();
    if let Some(id) = id {
        viewport.invoke_apply_lighting_preset(id);
    }
    ctx.expect(found, "preset-listed", "the saved lighting is not listed")
}

/// Presses "Use this lighting for this design" and waits until the library has it.
pub(super) fn use_for_design(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let mark = harness_support::message_mark();
    ui.global::<DesignLightingModel>().invoke_use_for_design();
    ctx.wait_for("Use for Design is stored", WAIT, || {
        harness_support::messages_since(mark)
            .iter()
            .any(|message| message.text.starts_with("Saved. This design will open"))
    })
}

/// Opens the design file at `path`, discarding unsaved changes.
pub(super) fn open_design(ctx: &mut Ctx<'_>, ui: &MainWindow, path: &Path) -> bool {
    let before = harness_support::opened_designs().len();
    harness_support::queue_picker_path(path.to_path_buf());
    let editor = ui.global::<EditorModel>();
    editor.invoke_open_native();
    pump(150);
    if editor.get_unsaved_dialog_open() {
        editor.invoke_unsaved_dialog_discard();
        pump(150);
    }
    ctx.wait_for("the saved design opens", WAIT, || {
        harness_support::opened_designs().len() > before
    })
}

pub(super) fn another_template(ctx: &mut Ctx<'_>, card: Card) -> bool {
    expect_template_replacement(ctx, card, "another-design")
}

pub(super) fn template(ctx: &mut Ctx<'_>) -> bool {
    show_edit_tab(ctx.app);
    template_design(ctx, Card::First)
}

/// Holds the answer of request A, takes the newer choice, fails a third request, then lets A
/// land. Fails when a completion applies its map without checking that it is still the newest
/// choice: A's map is then traced, shown, stored and saved with the design.
fn obsolete_answer(ctx: &mut Ctx<'_>, held: Held, newer: Newer) {
    if !template(ctx) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let (Some(a), Some(b)) = (
        write_map(ctx, "hdr_a.hdr", 0x40),
        write_map(ctx, "hdr_b.hdr", 0xc0),
    ) else {
        return;
    };
    if matches!(held, Held::SavedLighting)
        && !(load_and_wait(ctx, &ui, &a) && save_preset(ctx, &ui) && clear_and_wait(ctx, &ui))
    {
        return;
    }
    let gate = harness_support::HDR_ANSWERS.hold_next();
    let asked = match held {
        Held::Load => {
            load(&ui, &a);
            true
        }
        Held::SavedLighting => apply_preset(ctx, &ui),
    };
    let parked = asked && ctx.wait_for("A's answer is held", WAIT, || gate.parked() == 1);
    let chosen = parked
        && match newer {
            Newer::Load => load_and_wait(ctx, &ui, &b),
            Newer::Clear => clear_and_wait(ctx, &ui),
        };
    if chosen {
        fail_a_third_load(ctx, &ui);
    }
    gate.release();
    if !chosen || !ctx.wait_for("A's answer lands", WAIT, || !gate.kept().is_empty()) {
        return;
    }
    ctx.expect(
        gate.kept() == [false],
        "obsolete-answer-refused",
        format!("the late answer was applied: {:?}", gate.kept()),
    );
    pump(300);
    let wanted = match newer {
        Newer::Load => Some(&b),
        Newer::Clear => None,
    };
    expect_shown(ctx, &ui, wanted, "active-after-the-late-answer");
    expect_stored(ctx, wanted);
    check_saved_design(ctx, &ui, wanted, &a);
    ctx.check_health("late HDR answer");
}

/// A load of a file that does not exist: the failure is reported for that file.
fn fail_a_third_load(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let mark = harness_support::message_mark();
    let missing = ctx.scratch_file("hdr_missing.hdr");
    choose_hdr_map(ui, &missing);
    if ctx.expect_message(mark, "error", "Could not load the HDR map") {
        let said = harness_support::messages_since(mark);
        ctx.expect(
            said.iter()
                .any(|message| message.text.contains("hdr_missing.hdr")),
            "failure-names-the-file",
            format!("{said:?}"),
        );
    }
}

/// Saves the lighting with the design, shows something else and reopens the design: it brings
/// back `wanted`, never `obsolete`.
fn check_saved_design(ctx: &mut Ctx<'_>, ui: &MainWindow, wanted: Option<&Map>, obsolete: &Map) {
    let Some(path) = save_as(ctx, "late_answer.psdd") else {
        return;
    };
    if !(use_for_design(ctx, ui) && another_template(ctx, Card::Last)) {
        return;
    }
    // Something else than what the design stored, so that reopening has to bring it back.
    let changed = if wanted.is_some() {
        clear_and_wait(ctx, ui)
    } else {
        load_and_wait(ctx, ui, obsolete)
    };
    if !(changed && open_design(ctx, ui, &path)) {
        return;
    }
    ctx.wait_for("the design's lighting shows", WAIT, || {
        wanted.map_or_else(traces_studio, traces)
    });
    pump(NOTE_PUMP_MS);
    expect_shown(ctx, ui, wanted, "reopened-design-lighting");
}

/// The two designs and the maps of [`preset_over_while_a_lookup_waits`].
struct LookupSetup {
    /// The design whose lookup is held; its row names a map that is deleted afterwards.
    x: PathBuf,
    /// The design whose lighting (`b`) shows while that lookup waits.
    y: PathBuf,
    a: Map,
    b: Map,
}

/// Design X stores map C, design Y stores map B, the normal lighting is map A, and the saved
/// lighting holds A. Y is open at the end, so the view traces B while the settings hold A.
fn lookup_setup(ctx: &mut Ctx<'_>, ui: &MainWindow) -> Option<LookupSetup> {
    let a = write_map(ctx, "hdr_a.hdr", 0x40)?;
    let b = write_map(ctx, "hdr_b.hdr", 0xc0)?;
    let deleted = write_map(ctx, "hdr_c.hdr", 0x60)?;
    if !load_and_wait(ctx, ui, &deleted) {
        return None;
    }
    let x = save_as(ctx, "lookup_x.psdd")?;
    if !(use_for_design(ctx, ui) && another_template(ctx, Card::Last)) {
        return None;
    }
    let y = save_as(ctx, "lookup_y.psdd")?;
    if !(load_and_wait(ctx, ui, &b)
        && use_for_design(ctx, ui)
        && another_template(ctx, Card::First)
        && load_and_wait(ctx, ui, &a)
        && save_preset(ctx, ui))
    {
        return None;
    }
    let removed = fs::remove_file(&deleted.path);
    ctx.expect(removed.is_ok(), "map-removed", format!("{removed:?}"));
    if !(open_design(ctx, ui, &y) && ctx.wait_for("Y's lighting shows", WAIT, || traces(&b))) {
        return None;
    }
    Some(LookupSetup { x, y, a, b })
}

/// Opens X while the library is busy and holds the answer of its lighting lookup, which has read
/// X's old row by then.
pub(super) fn hold_the_lookup(
    ctx: &mut Ctx<'_>,
    ui: &MainWindow,
    x: &Path,
) -> Option<harness_support::DeliveryHold> {
    let gate = harness_support::DESIGN_LOOKUPS.hold_next();
    let Some(hold) = harness_support::hold_design_library(HOLD_LIMIT) else {
        ctx.expect(
            false,
            "library-hold",
            "the design library could not be held",
        );
        return None;
    };
    let opened = open_design(ctx, ui, x);
    ctx.expect(
        hold.still_held(),
        "open-did-not-wait",
        "opening the design waited for the busy library",
    );
    drop(hold);
    (opened && ctx.wait_for("the lookup's answer is held", WAIT, || gate.parked() == 1))
        .then_some(gate)
}

/// While X's lookup waits, map B (Y's lighting) is saved over the saved lighting of map A,
/// reapplied and stored for X. Fails when the save takes the settings' path (A) instead of the
/// map in use, when the late lookup applies X's old row over the choice (or warns about its
/// deleted map), or when a failed reapply reports other than one warning.
fn preset_over_while_a_lookup_waits(ctx: &mut Ctx<'_>) {
    if !template(ctx) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let Some(setup) = lookup_setup(ctx, &ui) else {
        return;
    };
    let (a, b) = (&setup.a, &setup.b);
    let Some(gate) = hold_the_lookup(ctx, &ui, &setup.x) else {
        return;
    };
    // The control of the save: the view traces B while the settings hold A.
    let text = settings_text(ctx);
    ctx.expect(
        traces(b) && source_problem(setting_line(&text), Some(&a.name)).is_none(),
        "active-differs-from-settings",
        format!(
            "settings {:?} for {}",
            setting_line(&text),
            setup.y.display()
        ),
    );
    ctx.expect(
        source_problem(preset_line(&text, PRESET), Some(&a.name)).is_none(),
        "preset-holds-a-first",
        format!("the saved lighting holds {:?}", preset_line(&text, PRESET)),
    );
    let saved = save_preset(ctx, &ui) && {
        let text = settings_text(ctx);
        source_problem(preset_line(&text, PRESET), Some(&b.name))
            .is_none_or(|why| ctx.expect(false, "preset-holds-b", why))
    };
    let reapplied = saved
        && clear_and_wait(ctx, &ui)
        && apply_preset(ctx, &ui)
        && ctx.wait_for("the reapplied lighting traces B", WAIT, || traces(b));
    let stored = reapplied && use_for_design(ctx, &ui);
    let mark = harness_support::message_mark();
    gate.release();
    if !(stored && ctx.wait_for("the lookup lands", WAIT, || !gate.kept().is_empty())) {
        return;
    }
    pump(NOTE_PUMP_MS);
    ctx.expect(
        gate.kept() == [false] && harness_support::messages_since(mark).is_empty(),
        "late-lookup-dropped",
        format!(
            "applied {:?}, message {:?}",
            gate.kept(),
            ui.get_toast_message()
        ),
    );
    expect_shown(ctx, &ui, Some(b), "active-after-the-late-lookup");
    check_reopened_and_missing(ctx, &ui, &setup);
    ctx.check_health("lighting saved over while a lookup waits");
}

/// X's stored lighting brings B back. When B's file is gone, reapplying the saved lighting
/// gives exactly one warning and restores the normal environment underneath X's lighting.
fn check_reopened_and_missing(ctx: &mut Ctx<'_>, ui: &MainWindow, setup: &LookupSetup) {
    let (a, b) = (&setup.a, &setup.b);
    if !(another_template(ctx, Card::Last)
        && clear_and_wait(ctx, ui)
        && load_and_wait(ctx, ui, a)
        && open_design(ctx, ui, &setup.x)
        && ctx.wait_for("X's stored lighting traces B", WAIT, || traces(b)))
    {
        return;
    }
    pump(NOTE_PUMP_MS);
    expect_shown(ctx, ui, Some(b), "reopened-design-lighting");
    expect_stored(ctx, Some(a));
    let removed = fs::remove_file(&b.path);
    ctx.expect(removed.is_ok(), "map-removed", format!("{removed:?}"));
    let mark = harness_support::message_mark();
    if !apply_preset(ctx, ui) {
        return;
    }
    let wanted = format!("Applied lighting '{PRESET}', but its HDR map could not be reloaded");
    ctx.expect_message(mark, "warning", &wanted);
    pump(NOTE_PUMP_MS);
    let problems: Vec<_> = harness_support::messages_since(mark)
        .into_iter()
        .filter(|message| matches!(message.kind.as_str(), "error" | "warning"))
        .collect();
    ctx.expect(
        problems.len() == 1 && problems[0].text.contains("current environment is kept"),
        "one-warning",
        format!("{problems:?}"),
    );
    if ctx.wait_for("the normal environment traces A", WAIT, || traces(a)) {
        expect_shown(ctx, ui, Some(a), "normal-map-kept");
        expect_stored(ctx, Some(a));
    }
    let restored = fs::write(&b.path, &b.bytes);
    if ctx.expect(restored.is_ok(), "map-restored", format!("{restored:?}"))
        && another_template(ctx, Card::Last)
        && open_design(ctx, ui, &setup.x)
        && ctx.wait_for("the design's lighting is still B", WAIT, || traces(b))
    {
        expect_shown(ctx, ui, Some(b), "design-map-still-stored");
        expect_stored(ctx, Some(a));
    }
}
