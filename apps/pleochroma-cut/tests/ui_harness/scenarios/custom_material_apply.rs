//! Scenario: saving and applying a custom material leaves the traced material as the design
//! has it.
//!
//! A plain "Save" and a "Save & Apply" of the material the design already uses keep the design's
//! own index on the picture; a refused "Save & Apply" of another material changes nothing of the
//! design, the picture or the panel; the same one then goes through as one undoable edit.
//! Saving a material leaves a library design and a job's view on the picture as they are.

use super::{
    Scenario,
    color_intent::stone_tab,
    design_helpers::{text_field, type_into},
    editor::{Card, expect_template_replacement, show_edit_tab, template_design},
    existing_install,
    files::save_as,
};
use crate::support::{
    Ctx, SettingsSeed,
    app::{pump, wait_until},
    driving::stroke,
    material_editor::{Values, delete, save_new},
};
use pleochroma_cut::{
    EditorModel, LibraryModel, MainWindow, PreferencesModel, RenderJobsModel, SettingsModel,
    ViewportModel, harness_support,
};
use slint::{ComponentHandle, Model, platform::Key};
use std::{fs, time::Duration};

/// The isotropic material the design uses.
const USED: &str = "Trace Probe";
/// The uniaxial material whose apply is refused first.
const OTHER: &str = "Trace Other";
/// The index typed for the design, which the saved definition does not carry.
const TYPED_RI: &str = "1.80";

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "custom_material_apply_keeps_the_designs_picture",
            seed: existing_install,
            run: apply_keeps_the_designs_picture,
        },
        Scenario {
            name: "deleting_the_materials_of_the_open_design_says_so_at_once",
            seed: existing_install,
            run: deleting_the_materials_of_the_open_design_says_so_at_once,
        },
        Scenario {
            name: "the_view_keeps_what_it_shows_when_a_material_is_saved",
            seed: existing_install,
            run: the_view_keeps_what_it_shows_when_a_material_is_saved,
        },
        Scenario {
            name: "custom_ri_asks_for_the_index_in_both_interfaces",
            seed: existing_install,
            run: custom_ri_asks_for_the_index_in_both_interfaces,
        },
        Scenario {
            name: "custom_ri_left_blank_changes_nothing",
            seed: existing_install,
            run: custom_ri_left_blank_changes_nothing,
        },
        Scenario {
            name: "a_material_that_exists_nowhere_is_not_named",
            seed: existing_install,
            run: a_material_that_exists_nowhere_is_not_named,
        },
        Scenario {
            name: "a_deleted_remembered_material_is_told_once",
            seed: existing_install,
            run: a_deleted_remembered_material_is_told_once,
        },
    ]
}

/// The label of the index field.
const RI_FIELD: &str = "Refractive Index Override";

/// A sapphire design with the Stone tab showing, and the last row of the Material list.
fn sapphire_asking(ctx: &mut Ctx<'_>) -> Option<(MainWindow, i32)> {
    let ui = stone_tab(ctx)?;
    let editor = ui.global::<EditorModel>();
    let answer = editor.invoke_apply_named_material("Sapphire".into(), 0.0);
    let solved = wait_until(Duration::from_secs(30), || !editor.get_solve_running());
    pump(300);
    let last = i32::try_from(editor.get_material_combo_options().row_count())
        .ok()
        .map(|rows| rows - 1);
    ctx.expect(
        answer == 0 && solved && last.is_some(),
        "sapphire",
        format!("material answer {answer}, solved {solved}"),
    )
    .then(|| (ui.clone_strong(), last.unwrap_or_default()))
}

/// The Material list's row named `name`.
fn material_row(ui: &MainWindow, name: &str) -> i32 {
    ui.global::<EditorModel>()
        .get_material_combo_options()
        .iter()
        .position(|option| option.as_str() == name)
        .and_then(|row| i32::try_from(row).ok())
        .unwrap_or_default()
}

/// In both interfaces the pick asks, the typed index is one undo step, and one Undo gives the
/// sapphire back.
fn custom_ri_asks_for_the_index_in_both_interfaces(ctx: &mut Ctx<'_>) {
    let Some((ui, last)) = sapphire_asking(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    for simple in [true, false] {
        ui.global::<PreferencesModel>().set_simple_mode(simple);
        pump(300);
        let before = harness_support::editor_design_dump();
        editor.invoke_material_picked(last);
        pump(400);
        ctx.expect(
            editor.get_custom_ri_pending() && harness_support::editor_design_dump() == before,
            "the-pick-only-asks",
            format!("simple {simple}"),
        );
        let typed = type_into(ctx, text_field(RI_FIELD), "1.66");
        ctx.expect(
            typed && harness_support::editor_design_dump() == before,
            "no-step-before-enter",
            format!("simple {simple}, typed {typed}"),
        );
        stroke(ui.window(), Key::Return);
        pump(400);
        let material = harness_support::editor_design().map(|design| design.material);
        ctx.expect(
            material.is_some_and(|material| {
                material.name.is_none() && material.refractive_index_override == Some(1.66)
            }) && editor.get_material_title() == "Custom RI",
            "the-index-is-the-material",
            format!(
                "simple {simple}, the card reads {}",
                editor.get_material_title()
            ),
        );
        editor.invoke_undo();
        pump(400);
        ctx.expect(
            harness_support::editor_design_dump() == before
                && editor.get_material_title() == "Sapphire"
                && editor.get_material_combo_index() == material_row(&ui, "Sapphire")
                && !editor.get_custom_ri_pending(),
            "one-undo-gives-the-sapphire",
            format!(
                "simple {simple}, the card reads {}",
                editor.get_material_title()
            ),
        );
    }
    ctx.check_health("a custom index typed");
}

/// Escape, a pick of a material and an Undo of an earlier edit end the question without a
/// change.
fn custom_ri_left_blank_changes_nothing(ctx: &mut Ctx<'_>) {
    let Some((ui, last)) = sapphire_asking(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    ui.global::<PreferencesModel>().set_simple_mode(true);
    pump(300);
    let sapphire = harness_support::editor_design_dump();
    let unchanged =
        || !editor.get_custom_ri_pending() && harness_support::editor_design_dump() == sapphire;

    editor.invoke_material_picked(last);
    pump(400);
    stroke(ui.window(), Key::Escape);
    pump(400);
    ctx.expect(
        unchanged(),
        "escape",
        "Escape changed the design or kept the question",
    );

    editor.invoke_material_picked(last);
    pump(400);
    editor.invoke_material_picked(material_row(&ui, "Sapphire"));
    pump(400);
    ctx.expect(
        unchanged(),
        "own-row",
        "picking the material changed the design",
    );

    editor.invoke_material_picked(material_row(&ui, "Ruby"));
    pump(400);
    editor.invoke_material_picked(last);
    pump(400);
    editor.invoke_undo();
    pump(400);
    ctx.expect(
        unchanged(),
        "undo",
        "an Undo kept the question or changed more",
    );
    ctx.check_health("a custom index left blank");
}

/// Deleting the design's own material leaves no picture of another one; deleting a previewed
/// material ends the preview.
fn deleting_the_materials_of_the_open_design_says_so_at_once(ctx: &mut Ctx<'_>) {
    let Some(ui) = prepare(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    let viewport = ui.global::<ViewportModel>();
    if !ctx.expect(
        delete(&ui, USED),
        "deleted",
        "the design's material was not deleted",
    ) {
        return;
    }
    let refused = wait_until(Duration::from_secs(30), || {
        viewport
            .get_trace_refusal()
            .contains("is not in the library")
    });
    let traced = viewport.get_traced_material_name();
    ctx.expect(
        refused && traced != "Diamond" && traced != OTHER,
        "deleted-material-refused",
        format!("refused {refused}, the traced material is {traced:?}"),
    );

    let quartz = editor.invoke_apply_named_material("Quartz".into(), 0.0) == 0;
    pump(500);
    viewport.invoke_preview_material_chosen(OTHER.into());
    let shown = wait_until(Duration::from_secs(30), || viewport.get_previewing());
    if !ctx.expect(
        quartz && shown,
        "preview",
        format!("quartz {quartz}, shown {shown}"),
    ) {
        return;
    }
    let deleted = delete(&ui, OTHER);
    pump(500);
    let render = harness_support::render_material();
    ctx.expect(
        deleted
            && !viewport.get_previewing()
            && render
                .as_ref()
                .is_some_and(|text| text.starts_with("Quartz|")),
        "preview-ended",
        format!("deleted {deleted}, the picture is {render:?}"),
    );
    ctx.check_health("deleting the materials of the open design");
}

/// Saves the open design, which has its own index on [`USED`], so that the library lists it,
/// replaces the design and selects the row. Returns the row's picture.
fn show_the_design_as_a_library_row(ctx: &mut Ctx<'_>, ui: &MainWindow) -> Option<String> {
    const TITLE: &str = "Saved view probe";
    let settle = Duration::from_secs(30);
    let editor = ui.global::<EditorModel>();
    let library = ui.global::<LibraryModel>();
    editor.invoke_commit_design_title(TITLE.into());
    if !ctx.wait_for("the design has its title", settle, || {
        editor.get_design_title() == TITLE
    }) {
        return None;
    }
    save_as(ctx, "saved-view-probe.psdd")?;
    if !expect_template_replacement(ctx, Card::Last, "template-replaced") {
        return None;
    }
    library.invoke_filters_changed();
    let listed = || {
        library
            .get_diagram_list()
            .iter()
            .find(|row| row.title == TITLE)
    };
    if !ctx.wait_for("the library lists the design", settle, || {
        listed().is_some()
    }) {
        return None;
    }
    let row = listed()?;
    library.invoke_select_diagram(row.id);
    let viewport = ui.global::<ViewportModel>();
    let own = format!("{USED}|Some(");
    let shown = || {
        viewport.get_view_owner() == 2
            && harness_support::render_material().is_some_and(|text| text.starts_with(&own))
    };
    if !ctx.wait_for("the row is on the picture in its material", settle, shown) {
        return None;
    }
    pump(500);
    harness_support::render_material()
}

/// A library row keeps its own index when its material is saved again; a job's view keeps the
/// job's material, and the row gets the new material when the view ends.
fn the_view_keeps_what_it_shows_when_a_material_is_saved(ctx: &mut Ctx<'_>) {
    let Some(ui) = prepare(ctx) else {
        return;
    };
    let Some(row) = show_the_design_as_a_library_row(ctx, &ui) else {
        return;
    };
    let saved = save(&ui, USED, false, false);
    let after = harness_support::render_material();
    ctx.expect(
        saved && after.as_deref() == Some(row.as_str()),
        "library-row-keeps-its-index",
        format!("saved {saved}: before {row:?}, after {after:?}"),
    );

    let jobs = ui.global::<RenderJobsModel>();
    let before = jobs.get_rows().row_count();
    // Queuing a still asks for the folder its pictures go to.
    let folder = ctx.scratch_file("still-jobs");
    if !ctx.expect(
        fs::create_dir_all(&folder).is_ok(),
        "export-folder",
        "the folder for the still pictures could not be made",
    ) {
        return;
    }
    harness_support::queue_picker_path(folder);
    jobs.invoke_add_still_jobs(32, 32, 1, 0, 0, 4);
    let settle = Duration::from_secs(30);
    if !ctx.wait_for("a still job is queued", settle, || {
        jobs.get_rows().row_count() > before
    }) {
        return;
    }
    let Some(job) = jobs.get_rows().row_data(before).map(|queued| queued.id) else {
        return;
    };
    jobs.invoke_load_job_view(job);
    if !ctx.wait_for("the job's view shows", settle, || {
        jobs.get_job_view_id() == job
    }) {
        return;
    }
    pump(300);
    let viewed = harness_support::render_material();
    let changed = Values {
        dispersion: 0.03,
        gravity: 3.5,
        ..Values::default()
    };
    let saved = save_new(&ui, USED, &changed);
    pump(500);
    let during = harness_support::render_material();
    // The list of names in the text is the same: only a new material would change it.
    ctx.expect(
        saved && jobs.get_job_view_id() == job && during == viewed,
        "job-view-keeps-its-material",
        format!("saved {saved}: before {viewed:?}, after {during:?}"),
    );
    jobs.invoke_back_to_my_view();
    pump(500);
    let back = harness_support::render_material();
    let own = format!("{USED}|Some(");
    ctx.expect(
        back.as_ref()
            .is_some_and(|text| text.starts_with(&own) && *text != row),
        "row-gets-the-new-material",
        format!("before the view {row:?}, after it {back:?}"),
    );
    ctx.check_health("the view while a material is saved");
}

/// A design file whose material is nowhere names none, also after a material is saved.
fn a_material_that_exists_nowhere_is_not_named(ctx: &mut Ctx<'_>) {
    let Some(ui) = prepare(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    let viewport = ui.global::<ViewportModel>();
    let quartz = editor.invoke_apply_named_material("Quartz".into(), 0.0) == 0;
    pump(500);
    let Some(saved) = save_as(ctx, "nowhere-source.psdd") else {
        return;
    };
    let text = fs::read_to_string(&saved).unwrap_or_default();
    let path = ctx.scratch_file("nowhere.psdd");
    let written = text.contains("\"Quartz\"")
        && fs::write(&path, text.replace("\"Quartz\"", "\"Mystery\"")).is_ok();
    if !ctx.expect(
        quartz && written,
        "nowhere-file",
        format!("quartz {quartz}, written {written}"),
    ) {
        return;
    }
    let mark = harness_support::message_mark();
    ui.invoke_open_recent_native_file(path.display().to_string().into());
    let refused = wait_until(Duration::from_secs(30), || {
        !viewport.get_trace_refusal().is_empty() && viewport.get_traced_material_name().is_empty()
    });
    let unnamed = || {
        viewport.get_selected_material_index() == -1
            && viewport.get_traced_material_name().is_empty()
            && viewport.get_traced_material_text() == "No Material"
    };
    ctx.expect(
        refused && unnamed(),
        "nowhere-not-named",
        format!(
            "refused {refused}, the chip names {:?}",
            viewport.get_traced_material_text()
        ),
    );
    let said = format!(
        "Loaded '{}'. material not recognized as a built-in preset",
        path.display()
    );
    ctx.expect_message(mark, "warning", &said);
    let stored = save(&ui, "Trace Later", false, false);
    ctx.expect(
        stored && unnamed(),
        "nowhere-still-not-named",
        format!(
            "saved {stored}, the chip names {:?}",
            viewport.get_traced_material_text()
        ),
    );
    ctx.check_health("a material that exists nowhere");
}

/// A start that falls back from a material that is gone stores the fallback, so the next
/// start says nothing.
fn a_deleted_remembered_material_is_told_once(ctx: &mut Ctx<'_>) {
    const NOTICE: &str = "Material 'Gone' no longer exists; using Diamond.";
    let seed = SettingsSeed::Raw(
        "[settings]\nselected_material = \"Gone\"\n\n[settings.update_check]\nenabled = false\n"
            .to_owned(),
    );
    let mark = harness_support::message_mark();
    if let Err(error) = ctx.app.relaunch_with(ctx.profile, &seed, |_| Ok(())) {
        ctx.expect(false, "remembered-relaunch", error);
        return;
    }
    ctx.expect_message(mark, "info", NOTICE);
    let stored = || fs::read_to_string(harness_support::settings_path()).unwrap_or_default();
    if !ctx.wait_for("the fallback is stored", Duration::from_secs(15), || {
        !stored().contains("Gone")
    }) {
        return;
    }
    let mark = harness_support::message_mark();
    if !ctx.restart("second start", || Ok(())) {
        return;
    }
    pump(1000);
    let said = harness_support::messages_since(mark);
    ctx.expect(
        !said
            .iter()
            .any(|message| message.text.contains("no longer exists")),
        "told-once",
        format!("{said:?}"),
    );
    ctx.check_health("two starts after a deleted remembered material");
}

/// Saves the material `name` through the material editor's callback.
fn save(ui: &MainWindow, name: &str, uniaxial: bool, apply: bool) -> bool {
    let (ri, biref, system, character) = if uniaxial {
        (1.77, -0.008, 3, 2)
    } else {
        (1.70, 0.0, 0, 0)
    };
    let values = Values {
        ri,
        birefringence: biref,
        system,
        character,
        gravity: 3.5,
        apply,
        ..Values::default()
    };
    let saved = save_new(ui, name, &values);
    pump(500);
    saved
}

/// What a refused apply must leave as it was.
#[derive(Debug, PartialEq)]
struct Kept {
    design: Option<String>,
    render: Option<String>,
    selected: String,
    c_axis_available: bool,
}

fn kept(ui: &MainWindow) -> Kept {
    let viewport = ui.global::<ViewportModel>();
    let selected = usize::try_from(viewport.get_selected_material_index())
        .ok()
        .and_then(|index| viewport.get_material_options().row_data(index))
        .map_or_default(String::from);
    Kept {
        design: harness_support::editor_design_dump(),
        render: harness_support::render_material(),
        selected,
        c_axis_available: ui.global::<SettingsModel>().get_c_axis_override_available(),
    }
}

/// A template design on [`USED`] with [`TYPED_RI`], and [`OTHER`] saved beside it.
fn prepare(ctx: &mut Ctx<'_>) -> Option<MainWindow> {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return None;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    let viewport = ui.global::<ViewportModel>();
    let ready = wait_until(Duration::from_secs(30), || {
        !editor.get_solve_running() && viewport.get_shows_editor_design()
    });
    let saved = save(&ui, USED, false, false) && save(&ui, OTHER, true, false);
    let used = editor.invoke_apply_named_material(USED.into(), 0.0) == 0;
    pump(500);
    let _ = editor.invoke_commit_ri_override(TYPED_RI.into());
    pump(500);
    let typed = harness_support::editor_design().is_some_and(|design| {
        design.material.name.as_deref() == Some(USED)
            && design.material.refractive_index_override.is_some()
    });
    ctx.expect(
        ready && saved && used && typed,
        "design-on-the-probe",
        format!("ready {ready}, saved {saved}, applied {used}, typed index {typed}"),
    )
    .then_some(ui)
}

/// Saving the design's own material again leaves the picture as the design has it.
fn expect_same_picture(ctx: &mut Ctx<'_>, ui: &MainWindow, apply: bool) {
    let before = kept(ui);
    let saved = save(ui, USED, false, apply);
    let after = kept(ui);
    ctx.expect(
        saved && after.render == before.render && after.design == before.design,
        "re-save-keeps-the-designs-picture",
        format!("apply {apply}, saved {saved}: before {before:?}, after {after:?}"),
    );
}

/// The refused apply, then the control that goes through.
fn refuse_then_apply(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let before = kept(ui);
    let mark = harness_support::message_mark();
    let fault = harness_support::refuse_next_material_apply();
    let saved = save(ui, OTHER, true, true);
    let refused = kept(ui);
    drop(fault);
    ctx.expect(
        saved && refused == before,
        "refused-apply-changes-nothing",
        format!("saved {saved}: before {before:?}, after {refused:?}"),
    );
    ctx.expect_message(mark, "error", "the edit cannot be applied to this design");
    let saved = save(ui, OTHER, true, true);
    let applied = kept(ui);
    let traced = applied
        .render
        .as_ref()
        .is_some_and(|render| render.starts_with(&format!("{OTHER}|")));
    ctx.expect(
        saved && traced && applied.selected == OTHER && applied.c_axis_available,
        "apply-goes-through",
        format!("saved {saved}: {applied:?}"),
    );
    ui.global::<EditorModel>().invoke_undo();
    pump(500);
    ctx.expect(
        harness_support::editor_design_dump() == before.design,
        "apply-is-one-undo-step",
        "one Undo did not restore the design from before the apply",
    );
}

/// An Optimize run of the design, which names a material of the cutter's own list, ends in a
/// pattern measurement.
fn expect_a_pattern_measurement(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let editor = ui.global::<EditorModel>();
    let before = harness_support::latest_pattern_run();
    editor.set_optimize_budget_text("40".into());
    editor.invoke_optimize(
        editor.get_optimize_weight_windowing(),
        editor.get_optimize_weight_extinction(),
        editor.get_optimize_weight_tilt_brilliance(),
        editor.get_optimize_weight_yield(),
        editor.get_optimize_weight_tone(),
    );
    let ended = wait_until(Duration::from_mins(20), || !editor.get_optimize_running());
    pump(500);
    let after = harness_support::latest_pattern_run();
    ctx.expect(
        ended && after > before,
        "pattern-of-an-own-material",
        format!(
            "ended {ended}, pattern run {before:?} then {after:?}: {}",
            editor.get_optimize_status()
        ),
    );
}

/// Fails when a save drops the design's typed index from the
/// picture, or when a refused apply changes the design, the picture, the selected material or
/// the crystal-axis control.
fn apply_keeps_the_designs_picture(ctx: &mut Ctx<'_>) {
    let Some(ui) = prepare(ctx) else {
        return;
    };
    expect_same_picture(ctx, &ui, false);
    expect_same_picture(ctx, &ui, true);
    refuse_then_apply(ctx, &ui);
    expect_a_pattern_measurement(ctx, &ui);
    ctx.check_health("custom material saved and applied");
}
