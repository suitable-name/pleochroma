//! Scenarios: Save, Export, the timers of Trials and of the autosave, the picture's Color control
//! and the opening of a design with a saved lighting while another thread holds the design
//! library.

mod library_edit;
mod library_export;
mod metadata;
mod width;
mod zoning;

use super::{
    Scenario,
    coverage::rows_color::save_variant,
    editor::{Card, duplicate_first_tier, show_edit_tab, template_design, tier_count},
    existing_install,
    files::save_as,
    hdr_lighting::{WAIT, another_template, open_design, use_for_design},
};
use crate::support::{Ctx, app::pump};
use pleochroma_cut::{
    BatchModel, BodyColorEditorModel, ColorEditorHost, DesignLightingModel, EditorModel, LibraryModel, MainWindow,
    SettingsModel, TrialsModel, VariantsModel, ViewportModel, harness_support,
};
use pleochroma_formats::native::design::DESIGN_EXTENSION;
use pleochroma_vault::db::sqlite::{CustomMaterialParams, Database};
use slint::{ComponentHandle, Model};
use std::{
    fs,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

/// How long the library is held at the longest; only reached when something is wrong.
const HOLD_LIMIT: Duration = Duration::from_secs(20);

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    let mut all = vec![
        Scenario {
            name: "save_and_export_while_the_library_is_held",
            seed: existing_install,
            run: save_and_export_while_the_library_is_held,
        },
        Scenario {
            name: "tilt_batch_does_not_wait_for_a_held_library",
            seed: existing_install,
            run: tilt_batch_does_not_wait_for_a_held_library,
        },
        Scenario {
            name: "trials_ask_the_library_nothing_on_the_window_thread",
            seed: existing_install,
            run: the_editor_asks_the_library_nothing_on_the_window_thread,
        },
        Scenario {
            name: "refreshing_the_color_control_does_not_touch_the_library",
            seed: existing_install,
            run: refreshing_the_color_control_does_not_touch_the_library,
        },
        Scenario {
            name: "a_design_opens_while_the_library_is_held",
            seed: existing_install,
            run: a_design_opens_while_the_library_is_held,
        },
        Scenario {
            name: "the_autosave_sees_a_stored_material_and_never_waits",
            seed: existing_install,
            run: the_autosave_sees_a_stored_material_and_never_waits,
        },
    ];
    all.extend(library_edit::scenarios());
    all.extend(library_export::scenarios());
    all.extend(metadata::scenarios());
    all.extend(width::scenarios());
    all.extend(zoning::scenarios());
    all
}

/// The exposure the saved lighting of the design holds, and the one of the normal lighting.
const OWN_EXPOSURE: f32 = 2.0;
const NORMAL_EXPOSURE: f32 = 1.0;

fn set_exposure(ui: &MainWindow, exposure: f32) {
    let settings = ui.global::<SettingsModel>();
    settings.set_exposure_val(exposure);
    settings.invoke_exposure_changed(exposure);
    pump(300);
}

/// A design file with a saved lighting; another design is open afterwards, under the normal
/// lighting.
fn design_with_its_own_lighting(ctx: &mut Ctx<'_>, ui: &MainWindow) -> Option<std::path::PathBuf> {
    let path = save_as(ctx, "vault_lighting.psdd")?;
    set_exposure(ui, OWN_EXPOSURE);
    if !(use_for_design(ctx, ui) && another_template(ctx, Card::Last)) {
        return None;
    }
    set_exposure(ui, NORMAL_EXPOSURE);
    Some(path)
}

/// Waits for the saved lighting of the open design.
fn saved_lighting_shows(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let lighting = ui.global::<DesignLightingModel>();
    let settings = ui.global::<SettingsModel>();
    ctx.wait_for("the saved lighting of the design shows", WAIT, || {
        lighting.get_has_saved()
            && (settings.get_exposure_val() - OWN_EXPOSURE).abs() < f32::EPSILON
    })
}

fn expect_no_window_thread_work(ctx: &mut Ctx<'_>) {
    let work = harness_support::take_window_thread_work();
    ctx.expect(
        work.is_empty(),
        "no-window-thread-work",
        format!("the window thread did blocking work: {work:?}"),
    );
}

/// Opening a design with a saved lighting does not wait for the library. Fails when the row is
/// read on the window thread, or when the lighting is lost.
fn a_design_opens_while_the_library_is_held(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let Some(path) = design_with_its_own_lighting(ctx, &ui) else {
        return;
    };
    let _ = harness_support::take_window_thread_work();
    let Some(hold) = harness_support::hold_design_library(HOLD_LIMIT) else {
        ctx.expect(
            false,
            "library-hold",
            "the design library could not be held",
        );
        return;
    };
    let opened = open_design(ctx, &ui, &path);
    let marker = event_loop_marker(ctx);
    ctx.expect(
        opened && marker && hold.still_held(),
        "open-window-thread",
        "opening the design waited for the design library",
    );
    drop(hold);
    if !saved_lighting_shows(ctx, &ui) {
        return;
    }
    expect_no_window_thread_work(ctx);

    if !another_template(ctx, Card::First) {
        return;
    }
    let _ = harness_support::take_window_thread_work();
    if !(open_design(ctx, &ui, &path) && saved_lighting_shows(ctx, &ui)) {
        return;
    }
    expect_no_window_thread_work(ctx);
    ctx.check_health("a design with its own lighting and a held library");
}

/// The names of the recovery files.
fn recovery_files() -> Vec<String> {
    let folder = harness_support::settings_path();
    let mut names: Vec<String> = folder
        .parent()
        .and_then(|folder| fs::read_dir(folder).ok())
        .map_or_else(Vec::new, |entries| {
            entries
                .filter_map(Result::ok)
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                .filter(|name| name.ends_with(".autosave.psdd"))
                .collect()
        });
    names.sort();
    names
}

/// Stores a material through a connection the app does not know of.
pub(super) fn store_material_elsewhere(ctx: &mut Ctx<'_>) -> bool {
    let stored = Database::new(harness_support::database_path().to_str()).and_then(|library| {
        library.save_custom_material(&CustomMaterialParams {
            name: "Stored Later",
            refractive_index: 1.6,
            dispersion: 0.014,
            birefringence: 0.0,
            absorption_rgb: [0.0; 3],
            crystal_system: None,
            optical_character: None,
            biaxial_delta_beta_alpha: None,
            per_axis_dispersion_json: None,
            specific_gravity: None,
            color_recipe_json: None,
            dispersion_model_json: None,
            absorption_bands_json: None,
            c_axis_tilt_deg: None,
            c_axis_azimuth_deg: None,
            c_axis_second_azimuth_deg: None,
            inclusion_families_json: None,
            structure_json: None,
            gem_data_json: None,
        })
    });
    ctx.expect(stored.is_ok(), "material-stored", format!("{stored:?}"))
}

/// An autosave tick returns while the library is held and writes after the release; a material
/// stored by another connection leads to a new recovery file. Fails when the tick reads the
/// library itself, or asks for the revision on a connection of its own.
fn the_autosave_sees_a_stored_material_and_never_waits(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    if let Err(why) = duplicate_first_tier(ctx.app) {
        ctx.expect(false, "duplicate-tier", why);
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    if !ctx.wait_for("the solve of the edit ends", WAIT, || {
        !editor.get_solve_running()
    }) {
        return;
    }
    pump(300);
    let _ = harness_support::take_window_thread_work();
    let Some(hold) = harness_support::hold_design_library(HOLD_LIMIT) else {
        ctx.expect(
            false,
            "library-hold",
            "the design library could not be held",
        );
        return;
    };
    // Past the two minutes of the autosave timer.
    pump(121_000);
    let marker = event_loop_marker(ctx);
    ctx.expect(
        marker && hold.still_held(),
        "autosave-window-thread",
        "the autosave tick waited for the design library",
    );
    let early = recovery_files();
    ctx.expect(
        early.is_empty(),
        "autosave-waits",
        format!("recovery files while the library is held: {early:?}"),
    );
    drop(hold);
    if !ctx.wait_for("the released autosave writes its file", WAIT, || {
        recovery_files().len() == 1
    }) {
        return;
    }
    let first = recovery_files();
    if !store_material_elsewhere(ctx) {
        return;
    }
    pump(121_000);
    ctx.wait_for("the stored material gives a new recovery file", WAIT, || {
        let now = recovery_files();
        now.len() == 1 && now != first
    });
    expect_no_window_thread_work(ctx);
    ctx.check_health("autosave with the library held");
}

/// The press of Tilt Batch returns while another thread holds the library; the worker reads and
/// writes it after the release.
fn tilt_batch_does_not_wait_for_a_held_library(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) || save_as(ctx, "tilt_held.psdd").is_none() {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let batch = ui.global::<BatchModel>();
    pump(500);
    let _ = harness_support::take_window_thread_work();
    let Some(hold) = harness_support::hold_design_library(HOLD_LIMIT) else {
        ctx.expect(
            false,
            "library-hold",
            "the design library could not be held",
        );
        return;
    };
    ui.global::<EditorModel>()
        .invoke_compute_tilt_curves_for_open_design();
    let marker = event_loop_marker(ctx);
    ctx.expect(
        marker && hold.still_held() && batch.get_tilt_visible(),
        "tilt-press-window-thread",
        "the press waited for the design library",
    );
    drop(hold);
    ctx.wait_for("the tilt run ends", Duration::from_secs(300), || {
        batch.get_tilt_done()
    });
    let summary = batch.get_tilt_summary();
    ctx.expect(
        summary.starts_with("Saved the tilt curves of this design"),
        "tilt-stored-after-release",
        format!("the run reported {summary:?}"),
    );
    let work = harness_support::take_window_thread_work();
    ctx.expect(
        work.is_empty(),
        "no-window-thread-work",
        format!("the window thread did blocking work: {work:?}"),
    );
    batch.invoke_tilt_close();
    ctx.check_health("tilt batch with the library held");
}

/// The name of the saved color the Color control lists.
pub(super) const HELD_COLOR: &str = "Harness Held";

/// The rows of the picture's Color control.
fn color_rows(ui: &MainWindow) -> Vec<String> {
    ui.global::<ViewportModel>()
        .get_render_color_row_labels()
        .iter()
        .map(String::from)
        .collect()
}

/// Gives the design a sapphire and saves a color of it as [`HELD_COLOR`] through the color
/// editor; `false` records the finding.
pub(super) fn save_sapphire_color(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let editor = ui.global::<EditorModel>();
    let answer = editor.invoke_apply_named_material("Sapphire".into(), 0.0);
    if !ctx.expect(
        answer == 0,
        "color-material",
        format!("the design did not take Sapphire (answer {answer})"),
    ) {
        return false;
    }
    ctx.wait_for(
        "the solve of the sapphire ends",
        Duration::from_secs(15),
        || !editor.get_solve_running(),
    );
    pump(300);
    let colour = ui.global::<BodyColorEditorModel>();
    colour.invoke_open_requested(ColorEditorHost::StoneTab);
    if !ctx.wait_for(
        "the color editor has its first solve",
        Duration::from_secs(30),
        || colour.get_has_solution() && !colour.get_busy(),
    ) {
        return false;
    }
    let saved = save_variant(ui, HELD_COLOR);
    pump(500);
    ctx.expect(saved, "color-saved", "the color was not saved")
}

/// The Color control refreshes from the window's own lists: with the library held, a refresh
/// returns, and a material that was not read yet shows its built-in colors.
fn refreshing_the_color_control_does_not_touch_the_library(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    if !save_sapphire_color(ctx, &ui) {
        return;
    }
    // The preview needs a design of another material.
    let editor = ui.global::<EditorModel>();
    let answer = editor.invoke_apply_named_material("Spinel".into(), 0.0);
    ctx.expect(
        answer == 0,
        "color-design-material",
        format!("the design did not take Spinel (answer {answer})"),
    );
    pump(500);
    let viewport = ui.global::<ViewportModel>();
    viewport.invoke_preview_material_chosen("Sapphire".into());
    if !ctx.wait_for(
        "the control lists the saved color",
        Duration::from_secs(15),
        || color_rows(&ui).iter().any(|row| row == HELD_COLOR),
    ) {
        return;
    }
    pump(500);
    let _ = harness_support::take_window_thread_work();
    for _ in 0..10 {
        viewport.invoke_render_color_refresh();
    }
    let Some(hold) = harness_support::hold_design_library(HOLD_LIMIT) else {
        ctx.expect(
            false,
            "library-hold",
            "the design library could not be held",
        );
        return;
    };
    viewport.invoke_preview_material_chosen("Ruby".into());
    viewport.invoke_render_color_refresh();
    let marker = event_loop_marker(ctx);
    let rows = color_rows(&ui);
    ctx.expect(
        marker && hold.still_held(),
        "color-refresh-window-thread",
        "the window thread waited for the design library",
    );
    drop(hold);
    ctx.expect(
        rows.len() > 1 && rows[0] == "Material Default" && !rows.iter().any(|r| r == HELD_COLOR),
        "color-rows-built-in",
        format!("the rows of a material not read yet are {rows:?}"),
    );
    let work = harness_support::take_window_thread_work();
    ctx.expect(
        work.is_empty(),
        "no-window-thread-work",
        format!("the window thread did blocking work: {work:?}"),
    );
    ctx.check_health("color control with the library held");
}

/// The custom material of the trial.
const HELD_MATERIAL: &str = "Held Quartz";

/// Saves [`HELD_MATERIAL`] at `index` and applies it to the design.
fn save_material(ui: &MainWindow, index: f32) -> bool {
    let values = crate::support::material_editor::Values {
        ri: index,
        gravity: 3.5,
        apply: true,
        ..Default::default()
    };
    let saved = crate::support::material_editor::save_new(ui, HELD_MATERIAL, &values);
    pump(500);
    saved
}

/// A held library does not stop the timers of Trials, and an edit of a material reaches the
/// kept trials.
fn the_editor_asks_the_library_nothing_on_the_window_thread(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    if !ctx.expect(
        save_material(&ui, 1.54),
        "material-saved",
        "the custom material was not saved",
    ) {
        return;
    }
    ui.global::<EditorModel>().set_inspector_tab(4);
    ui.global::<VariantsModel>().set_view(2);
    pump(500);
    let trials = ui.global::<TrialsModel>();
    let _ = harness_support::take_window_thread_work();
    let Some(hold) = harness_support::hold_design_library(HOLD_LIMIT) else {
        ctx.expect(
            false,
            "library-hold",
            "the design library could not be held",
        );
        return;
    };
    trials.invoke_keep_trial();
    pump(2000);
    ctx.expect(
        hold.still_held(),
        "trials-window-thread",
        "the window thread waited for the design library",
    );
    drop(hold);
    pump(500);
    ctx.expect(
        trials.get_rows().row_count() == 1,
        "trial-kept",
        format!("the table holds {} trials", trials.get_rows().row_count()),
    );
    ctx.expect(
        save_material(&ui, 1.60),
        "material-edited",
        "the edit of the material was not saved",
    );
    ctx.wait_for(
        "the trial reads as out of date",
        Duration::from_secs(15),
        || trials.get_rescore_needed(),
    );
    let work = harness_support::take_window_thread_work();
    ctx.expect(
        work.is_empty(),
        "no-window-thread-work",
        format!("the window thread did blocking work: {work:?}"),
    );
    ctx.check_health("trials with the library held");
}

/// The design has a library row, so Save, Export and the Library exports
/// read the vault. With the library held, the real callbacks return, an event-loop marker runs and
/// nothing is written; the release then gives one preparation, off the window thread, of the design
/// as it was at Save, and one file per export. Fails if the preparation, the source stamp, the
/// Library export's vault path or row check, or the attachment export's vault check (the `.asc` of
/// a row that stores one) is read on the window thread: the marker then only runs after the
/// holder's limit released the library.
fn save_and_export_while_the_library_is_held(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    let Some(path) = save_as(ctx, &format!("held.{DESIGN_EXTENSION}")) else {
        return;
    };
    if let Err(why) = duplicate_first_tier(ctx.app) {
        ctx.expect(false, "duplicate-tier", why);
        return;
    }
    pump(300);
    let ui = ctx.app.ui().clone_strong();
    save_while_held(ctx, &ui, &path);
    export_while_held(ctx, &ui);
    if select_saved_row(ctx, &ui) {
        library_export_while_held(ctx, &ui, "library-held.asc");
        library_export_while_held(ctx, &ui, "library-held.gcs");
    }
}

/// Selects the catalogue row Save As made (the only one of this library) and waits for its
/// detail; `false` records the finding.
pub(super) fn select_saved_row(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let library = ui.global::<LibraryModel>();
    library.invoke_filters_changed();
    if !ctx.wait_for(
        "the library lists the saved design",
        Duration::from_secs(15),
        || library.get_diagram_list().row_count() > 0,
    ) {
        return false;
    }
    let Some(row) = library.get_diagram_list().row_data(0) else {
        return false;
    };
    library.invoke_select_diagram(row.id);
    ctx.wait_for(
        "the saved design is the committed selection",
        Duration::from_secs(15),
        || library.get_current_detail().id == row.id && library.get_current_files().row_count() > 0,
    )
}

/// The Library export named by the extension of `file_name`, started while the library is held.
/// The `.asc` of the saved row leaves as its stored attachment, the `.gcs` is built from it.
fn library_export_while_held(ctx: &mut Ctx<'_>, ui: &MainWindow, file_name: &str) {
    let library = ui.global::<LibraryModel>();
    let gcs = Path::new(file_name)
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("gcs"));
    let target = ctx.scratch_file(file_name);
    harness_support::clear_picker_answers();
    harness_support::queue_picker_path(target.clone());
    let reads = harness_support::export_vault_reads();
    // A search still waiting for its pause would count as one of the export.
    pump(500);
    let searches = library.get_local_search_request();
    let Some(hold) = harness_support::hold_design_library(HOLD_LIMIT) else {
        ctx.expect(
            false,
            "library-hold",
            "the design library could not be held",
        );
        return;
    };
    if gcs {
        library.invoke_export_gcs();
    } else {
        library.invoke_export_asc();
    }
    if !ctx.wait_for(
        "the Library export reaches its vault read",
        Duration::from_secs(15),
        || harness_support::export_vault_reads() > reads,
    ) {
        return;
    }
    let marker = event_loop_marker(ctx);
    ctx.expect(
        marker && hold.still_held() && !target.exists(),
        "library-export-window-thread",
        format!("the window thread waited for the design library, or {file_name} exists"),
    );
    drop(hold);
    let written = target.clone();
    if !ctx.wait_for(
        "the released Library export writes the file",
        Duration::from_secs(15),
        move || written.exists(),
    ) {
        return;
    }
    pump(300);
    let request_now = library.get_local_search_request();
    ctx.expect(
        request_now == searches,
        "library-export-refresh",
        format!("the export of {file_name} searched the library again"),
    );
    let text = fs::read_to_string(&target).unwrap_or_default();
    let reads_back = if gcs {
        pleochroma_formats::gcs::parse_gcs(&text).is_ok()
    } else {
        pleochroma_formats::asc::parse_asc(&text).is_ok()
    };
    ctx.expect(
        reads_back,
        "library-export-file",
        format!("{file_name} does not read back"),
    );
    let siblings = target
        .parent()
        .and_then(|folder| fs::read_dir(folder).ok())
        .map_or(0, |entries| {
            entries
                .filter_map(Result::ok)
                .filter(|entry| entry.file_name().to_string_lossy().starts_with(file_name))
                .count()
        });
    ctx.expect(
        siblings == 1,
        "library-export-one-file",
        format!("{siblings} files are named after {file_name}"),
    );
    ctx.check_health("Library export with the library held");
}

/// Posts a marker to the event loop and waits for it; `false` when it did not run.
pub(super) fn event_loop_marker(ctx: &mut Ctx<'_>) -> bool {
    let ran = Arc::new(AtomicBool::new(false));
    let slot = Arc::clone(&ran);
    let posted = slint::invoke_from_event_loop(move || slot.store(true, Ordering::SeqCst));
    ctx.expect(
        posted.is_ok(),
        "event-marker",
        "the marker could not be posted to the event loop",
    ) && ctx.wait_for(
        "the window thread handles an event while the library is held",
        Duration::from_secs(15),
        move || ran.load(Ordering::SeqCst),
    )
}

fn save_while_held(ctx: &mut Ctx<'_>, ui: &MainWindow, path: &Path) {
    let editor = ui.global::<EditorModel>();
    let before = fs::read(path).unwrap_or_default();
    let tiers_at_save = tier_count(ui);
    let preparations = harness_support::save_preparation_threads().len();
    let Some(hold) = harness_support::hold_design_library(HOLD_LIMIT) else {
        ctx.expect(
            false,
            "library-hold",
            "the design library could not be held",
        );
        return;
    };
    editor.invoke_save_native();
    if !ctx.wait_for(
        "the Save preparation reaches its vault read",
        Duration::from_secs(15),
        || harness_support::save_preparation_threads().len() == preparations + 1,
    ) {
        return;
    }
    let marker = event_loop_marker(ctx);
    ctx.expect(
        marker && hold.still_held(),
        "save-window-thread",
        "the window thread waited for the design library during Save",
    );
    ctx.expect(
        harness_support::save_preparation_threads().last() != Some(&std::thread::current().id()),
        "save-preparation-thread",
        "the Save was prepared on the window thread",
    );
    ctx.expect(
        fs::read(path).unwrap_or_default() == before,
        "save-blocked",
        "the file was written although its preparation waits for the library",
    );
    // An edit made now is not part of the Save that is being prepared.
    if let Err(why) = duplicate_first_tier(ctx.app) {
        ctx.expect(false, "duplicate-tier", why);
        return;
    }
    pump(200);
    drop(hold);
    let target = path.to_path_buf();
    if !ctx.wait_for(
        "the released Save writes the file",
        Duration::from_secs(15),
        move || fs::read(&target).is_ok_and(|bytes| bytes != before),
    ) {
        return;
    }
    pump(300);
    ctx.expect(
        harness_support::save_preparation_threads().len() == preparations + 1,
        "save-prepared-once",
        "one Save was not prepared exactly once",
    );
    let saved = fs::read_to_string(path)
        .ok()
        .and_then(|text| pleochroma_cut_core::native::design_from_str(&text).ok());
    ctx.expect(
        saved.is_some_and(|saved| saved.design.tiers.len() == tiers_at_save),
        "save-revision",
        "the file does not hold the design as it was when Save started",
    );
    ctx.expect(
        editor.get_is_dirty(),
        "save-dirty",
        "the edit made during the Save is shown as saved",
    );
    ctx.check_health("Save with the library held");
}

fn export_while_held(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let editor = ui.global::<EditorModel>();
    let target = ctx.scratch_file("held.asc");
    harness_support::queue_picker_path(target.clone());
    let Some(hold) = harness_support::hold_design_library(HOLD_LIMIT) else {
        ctx.expect(
            false,
            "library-hold",
            "the design library could not be held",
        );
        return;
    };
    editor.invoke_export_asc();
    let marker = event_loop_marker(ctx);
    ctx.expect(
        marker && hold.still_held() && !target.exists(),
        "export-window-thread",
        "the window thread waited for the design library during Export",
    );
    drop(hold);
    let written = target.clone();
    if !ctx.wait_for(
        "the released Export writes the file",
        Duration::from_secs(15),
        move || written.exists(),
    ) {
        return;
    }
    pump(300);
    let stamped = fs::read_to_string(&target)
        .ok()
        .and_then(|text| pleochroma_formats::asc::parse_asc(&text).ok())
        .and_then(|read| pleochroma_vault::local::parse_source_stamp(&read.footnotes));
    ctx.expect(
        stamped.is_some(),
        "export-stamp",
        "the export lost the source row's stamp",
    );
    ctx.check_health("Export with the library held");
}
