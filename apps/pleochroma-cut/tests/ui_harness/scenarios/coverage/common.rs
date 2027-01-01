//! The helpers that the rows and states of the coverage tables share.
//!
//! What a helper decides (which option of a list is meant, whether a row is held view-only) is a
//! plain function in `harness_effects::judges::rows`; the general hands are those of the kit.

use super::{super::dialogs, setups::wait_editor_design};
use crate::support::{
    Ctx,
    app::{pump, wait_until},
    query::WindowView,
    reach,
    waits::WORKER,
};
use pleochroma_cut::{
    EditorModel, LibraryModel, MainWindow, ParametersModel, SettingsModel, VerdictModel,
    ViewportModel,
    harness_effects::judges::{
        rows::{HeldRow, option_named},
        states::replaced_entry,
    },
    harness_support,
};
use pleochroma_cut_core::{
    Design,
    native::{DesignExtras, design_to_string},
};
use slint::{ComponentHandle, LogicalSize, Model};
use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};
use uiprobe::{AccessibleRole, ElementHandle};

/// A row position as the `int` of a callback.
pub(super) fn at(index: usize) -> i32 {
    i32::try_from(index).unwrap_or(i32::MAX)
}

/// Saves a material `name` of refractive index `index` through the open material editor and
/// says whether the library stored it.
pub(super) fn save_probe(ui: &MainWindow, name: &str, index: f32) -> bool {
    crate::support::save_over(ui, |viewport| {
        viewport.invoke_save_custom_material(
            name.into(),
            index,
            0.02,
            -0.008,
            0,
            3,
            2,
            0.0,
            3.9,
            false,
        );
    })
}

/// The Design place over the open design with the Stone tab showing, so the Stone tab's controls
/// apply to it.
pub(super) fn show_stone_tab(ui: &MainWindow) {
    ui.set_active_tab(0);
    ui.invoke_active_tab_changed();
    ui.global::<ParametersModel>().invoke_show_panel(1);
    pump(150);
}

/// Hands the open design the material `wanted` and waits for nothing. The one place that applies
/// a material by name in the rows and states.
///
/// # Errors
///
/// The app has no such material, or the design did not take it.
pub(super) fn give_material(ui: &MainWindow, wanted: &str) -> Result<(), String> {
    let options: Vec<String> = ui
        .global::<ViewportModel>()
        .get_material_options()
        .iter()
        .map(String::from)
        .collect();
    let name = option_named(&options, wanted)
        .and_then(|place| options.get(place))
        .ok_or_else(|| format!("the app offers no material called {wanted:?}"))?;
    let code = ui
        .global::<EditorModel>()
        .invoke_apply_named_material(name.as_str().into(), 0.0);
    if code != 0 {
        return Err(format!("the design did not take {name} (answer {code})"));
    }
    Ok(())
}

/// Waits until no Stone tab edit waits for its commit.
///
/// # Errors
///
/// The edit did not land in time.
pub(super) fn effects_settled(ui: &MainWindow) -> Result<(), String> {
    let editor = ui.global::<EditorModel>();
    reach(
        "the Stone tab edit waiting for its commit has landed",
        WORKER,
        || !editor.get_live_effect_edit_pending(),
    )
}

/// Gives the open design the built-in material called `wanted` (the Stone tab's Material pick) and
/// waits for the solve it starts.
///
/// # Errors
///
/// The design is not on the picture, the app has no such material, the design did not take it, or
/// a wait ran out.
pub(super) fn design_on(ui: &MainWindow, wanted: &str) -> Result<(), String> {
    show_stone_tab(ui);
    let viewport = ui.global::<ViewportModel>();
    reach("the editor's design is on the picture", WORKER, || {
        viewport.get_shows_editor_design()
    })?;
    give_material(ui, wanted)?;
    let editor = ui.global::<EditorModel>();
    reach("the solve after the material change has ended", WORKER, || {
        !editor.get_solve_running()
    })?;
    effects_settled(ui)?;
    pump(300);
    Ok(())
}

/// [`design_on`], and the Stone tab offers a Crystal Axis for the material.
///
/// # Errors
///
/// As [`design_on`], or the Stone tab offers no Crystal Axis.
pub(super) fn design_with_axis(ui: &MainWindow, wanted: &str) -> Result<(), String> {
    design_on(ui, wanted)?;
    let settings = ui.global::<SettingsModel>();
    reach(
        &format!("the Stone tab offers a Crystal Axis for {wanted}"),
        WORKER,
        || settings.get_c_axis_override_available(),
    )
}

/// Waits until no solve runs and the verdict of the last one has landed.
///
/// # Errors
///
/// The solve or the verdict did not end in time.
pub(super) fn settle_design(ui: &MainWindow) -> Result<(), String> {
    let editor = ui.global::<EditorModel>();
    let verdict = ui.global::<VerdictModel>();
    reach("the solve has ended", WORKER, || !editor.get_solve_running())?;
    pump(400);
    reach("the verdict of the last solve has landed", WORKER, || {
        !editor.get_solve_running() && !verdict.get_busy() && !verdict.get_stale()
    })?;
    pump(200);
    Ok(())
}

/// Puts one index of "Crown Main" between two teeth (12 becomes 12.4), as the Indices field does.
///
/// # Errors
///
/// There is no such tier or index, or the design did not take the entry in time.
pub(super) fn index_between_teeth(ui: &MainWindow) -> Result<(), String> {
    let editor = ui.global::<EditorModel>();
    let (place, row) = editor
        .get_tiers()
        .iter()
        .enumerate()
        .find(|(_, tier)| tier.name.as_str() == "Crown Main")
        .ok_or("there is no Crown Main tier")?;
    let indices = replaced_entry(&row.indices_full, "12", "12.4")
        .ok_or_else(|| format!("Crown Main has no index 12: {:?}", row.indices_full))?;
    let text = if row.constraint_share {
        format!("{}%", row.constraint_text).into()
    } else {
        row.constraint_text.clone()
    };
    editor.invoke_save_tier(
        at(place),
        row.angle_full,
        row.constraint_kind,
        text,
        row.name,
        indices.as_str().into(),
    );
    reach("the design has the index 12.4", WORKER, || {
        editor.get_tiers().iter().any(|tier| {
            tier.name.as_str() == "Crown Main" && tier.indices_full.contains("12.4")
        })
    })
}

/// An `Err` with `message` unless `condition` holds.
pub(super) fn require(condition: bool, message: &str) -> Result<(), String> {
    condition.then_some(()).ok_or_else(|| message.to_owned())
}

/// Saves the open design as `file_name` in the profile's working folder, through Save As.
///
/// # Errors
///
/// An old file cannot be removed, or the design was not saved in time.
pub(super) fn save_design(ui: &MainWindow, file_name: &str) -> Result<PathBuf, String> {
    let dir = std::env::current_dir()
        .map_err(|error| format!("cannot find the working directory: {error}"))?;
    let path = dir.join(file_name);
    // An earlier pass may have left this profile file behind; Save As would ask to overwrite.
    if path.exists() {
        fs::remove_file(&path)
            .map_err(|error| format!("cannot remove {}: {error}", path.display()))?;
    }
    effects_settled(ui)?;
    let editor = ui.global::<EditorModel>();
    require(editor.get_has_design(), "Save As needs an open design")?;
    require(
        !editor.get_write_confirm_open() && !editor.get_unsaved_dialog_open(),
        "a file question was already open before Save As",
    )?;
    require(harness_support::pending_picker_answers() == 0, "an older picker answer was still queued")?;
    let mark = harness_support::message_mark();
    harness_support::queue_picker_path(path.clone());
    editor.invoke_save_native_as();
    let saved = wait_for_native_save(&editor, &path, file_name);
    let picker_pending = harness_support::pending_picker_answers();
    harness_support::clear_picker_answers();
    saved.map_err(|why| {
        let messages: Vec<_> = harness_support::messages_since(mark).into_iter()
            .map(|message| message.text)
            .collect();
        format!(
            "Save As {} failed. {why}. Picker answers pending {picker_pending}, recorded save \
             {:?}, current path {:?}, dirty {}. Messages: {messages:?}",
            path.display(),
            editor.get_last_saved_path(),
            harness_support::restart_design_file(),
            editor.get_is_dirty(),
        )
    })?;
    pump(300);
    Ok(path)
}

fn wait_for_native_save(editor: &EditorModel<'_>, path: &Path, file_name: &str) -> Result<(), String> {
    let written = || fs::metadata(path).is_ok_and(|meta| meta.len() > 0);
    // The harness gives the picker its answer during the Save As callback.
    require(
        harness_support::pending_picker_answers() == 0,
        "the Save As callback did not consume its picker answer",
    )?;
    reach(&format!("Save As {file_name:?} writes bytes or asks a question"), WORKER, || {
        written() || editor.get_write_confirm_open()
    })?;
    if editor.get_write_confirm_open() {
        return Err(format!("the app asks {:?} ({})",
            editor.get_write_confirm_heading(), editor.get_write_confirm_message()));
    }
    let wanted = path.display().to_string();
    reach(&format!("the design records its new file {file_name:?}"), WORKER, || {
        editor.get_last_saved_path().as_str() == wanted
            && harness_support::restart_design_file().as_deref() == Some(path)
            && !editor.get_is_dirty()
            && !editor.get_write_confirm_open()
            && !editor.get_unsaved_dialog_open()
    })
}

/// The first gallery design with a Girdle Width of 7.5 mm.
pub(super) fn fixture_design() -> Result<Design, String> {
    let mut design =
        pleochroma_editor::templates::gallery_design(1).map_err(|error| error.to_string())?;
    design.girdle_diameter_mm = Some(7.5);
    Ok(design)
}

/// Writes `design` to the scratch file `file_name` in the native format.
pub(super) fn write_fixture(
    ctx: &Ctx<'_>,
    file_name: &str,
    design: &Design,
) -> Result<PathBuf, String> {
    let path = ctx.scratch_file(file_name);
    let text = design_to_string(design, None, &DesignExtras::default())
        .map_err(|error| error.to_string())?;
    fs::write(&path, text)
        .map_err(|error| format!("could not write fixture {}: {error}", path.display()))?;
    Ok(path)
}

/// A window tall enough that nothing is scrolled out of view.
pub(super) fn tall(ui: &MainWindow) {
    ui.window().set_size(LogicalSize::new(1366.0, 3200.0));
    pump(300);
}

/// Opens the native file at `path` and waits until it is shown, clean and without undo history.
pub(super) fn open_fixture(ui: &MainWindow, path: &Path) -> Result<(), String> {
    tall(ui);
    let editor = ui.global::<EditorModel>();
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or("invalid fixture name")?;
    require(
        !editor.get_write_confirm_open() && !editor.get_unsaved_dialog_open(),
        "a file question was already open before File Open",
    )?;
    require(harness_support::pending_picker_answers() == 0, "an older picker answer was still queued")?;
    let mark = harness_support::message_mark();
    let seen = harness_support::opened_designs().len();
    let viewport = ui.global::<ViewportModel>();
    harness_support::queue_picker_path(path.to_owned());
    editor.invoke_open_native();
    let landed = reach(
        "the native fixture is open and clean in the Design place",
        Duration::from_secs(15),
        || {
            editor.get_write_confirm_open()
                || editor.get_unsaved_dialog_open()
                || (harness_support::pending_picker_answers() == 0
                    && ui.get_loaded_design_name().as_str() == name
                    && harness_support::restart_design_file().as_deref() == Some(path)
                    && viewport.get_shows_editor_design()
                    && !editor.get_is_dirty()
                    && !editor.get_can_undo())
        },
    );
    let pending = harness_support::pending_picker_answers();
    harness_support::clear_picker_answers();
    let all_opened = harness_support::opened_designs();
    let opened = all_opened.get(seen..).unwrap_or_default();
    if landed.is_ok()
        && !editor.get_write_confirm_open()
        && !editor.get_unsaved_dialog_open()
        && opened == [path.display().to_string()]
    {
        return Ok(());
    }
    let messages: Vec<_> = harness_support::messages_since(mark).into_iter()
        .map(|message| message.text)
        .collect();
    Err(format!(
        "File Open {} failed. Wait {landed:?}, opened {opened:?}, picker answers pending {pending}, \
         current path {:?}, loaded name {:?}, view owner {}, dirty {}, undo {}, unsaved question \
         {} {:?}, write question {} {:?} ({}). Messages: {messages:?}",
        path.display(),
        harness_support::restart_design_file(),
        ui.get_loaded_design_name(),
        viewport.get_view_owner(),
        editor.get_is_dirty(),
        editor.get_can_undo(),
        editor.get_unsaved_dialog_open(),
        editor.get_unsaved_dialog_message(),
        editor.get_write_confirm_open(),
        editor.get_write_confirm_heading(),
        editor.get_write_confirm_message(),
    ))
}

/// The enabled element of the main window labelled `label` with one of `roles`.
pub(super) fn enabled_control(
    ui: &MainWindow,
    label: &str,
    roles: &[AccessibleRole],
) -> Option<ElementHandle> {
    WindowView::of("MainWindow", ui)
        .by_label(label)
        .into_iter()
        .find(|element| {
            element
                .accessible_role()
                .is_some_and(|role| roles.contains(&role))
                && element.accessible_enabled() != Some(false)
        })
}

/// Clicks library row `id` while the open design has unsaved changes, and waits until the row's
/// own stone is on the picture, view-only.
///
/// # Errors
///
/// What is on screen instead.
pub(super) fn show_held_row(ui: &MainWindow, id: i32) -> Result<(), String> {
    let library = ui.global::<LibraryModel>();
    let viewport = ui.global::<ViewportModel>();
    library.invoke_select_diagram(id);
    let row = || HeldRow {
        wanted: id,
        selected: library.get_selected_entry_id(),
        view_only_reason: viewport.get_view_only_reason(),
        view_owner: viewport.get_view_owner(),
        geometry_ready: library.get_detail_geometry_ready(),
    };
    if wait_until(Duration::from_secs(10), || row().problem().is_none()) {
        return Ok(());
    }
    row().problem().map_or(Ok(()), Err)
}

/// A library design on the picture: edits the open design, then clicks the second row. Returns at
/// once when the picture already shows a library row.
///
/// # Errors
///
/// The open design could not be edited, the library lists no second design, or the row is not held.
pub(in crate::scenarios) fn library_view(ui: &MainWindow) -> Result<(), String> {
    if ui.global::<ViewportModel>().get_view_owner() == 2 {
        return Ok(());
    }
    wait_editor_design(ui)?;
    require(
        dialogs::nudge_first_tier(ui),
        "the first tier of the open design could not be edited",
    )?;
    let id = ui
        .global::<LibraryModel>()
        .get_diagram_list()
        .row_data(1)
        .map(|row| row.id)
        .ok_or("the library lists no second design")?;
    show_held_row(ui, id)
}
