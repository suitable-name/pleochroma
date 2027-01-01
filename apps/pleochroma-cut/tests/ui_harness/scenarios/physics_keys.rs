//! Scenarios on a custom physics material.
//!
//! A fresh profile holds no physics material, so every scenario first makes one the way a cutter
//! does: the Material Editor's host and mode, a name, Save.
//!
//! `chromophore_add_popup_keys_and_focus` drives the "+ Add" popup of the physics section with
//! real keys (Down and Up move the ring, Enter adds, Escape closes, a click outside closes) and
//! proves after each way out that the keyboard focus is back on the "+ Add" chip: Enter on the
//! chip opens the popup again and a second Enter adds the next item.
//!
//! `a_garnet_mix_step_keeps_the_typed_dispersion` moves the Almandine slider of a garnet after a
//! key step on the Dispersion slider, and again in the Coefficients mode: neither is written over.
//!
//! `material_default_clear_survives_reload` gives a design that physics material plus a color
//! override, presses Material Default, saves the design, opens it again and expects the override
//! to stay cleared.
//!
//! `material_default_clear_is_one_undo_step` does the same on a design opened from its library
//! row: the clear is one history step that one Undo takes back whole. It then shows that row
//! view-only and checks that the dispersion chip never shows the data of a material other than
//! the one on show.

mod closing;
mod library_dispersion;
mod mix;
mod native_round_trip;
mod question;
mod small_window;

use super::{
    Scenario,
    color_intent::{press_any, reveal_in_sidebar, stone_tab, tile_label},
    editor::{Card, expect_template_replacement, replace_template},
    existing_install,
    files::save_as,
    vault_held_save::select_saved_row,
};
use crate::support::{
    Ctx, ElementHandle, HarnessApp,
    app::{pump, wait_until},
    driving::{self, stroke},
};
use pleochroma_cut::{
    EditorModel, HistoryModel, MainWindow, ParametersModel, PhysicscolorModel, SettingsModel,
    ViewportModel, harness_routes::control::Control, harness_support,
};
use slint::{
    ComponentHandle, LogicalPosition, Model,
    platform::{Key, PointerEventButton, WindowEvent},
};
use std::time::Duration;
use uiprobe::AccessibleRole;

/// The name of the physics material the scenarios make.
const MATERIAL: &str = "Harness Physics Ruby";
const FILE_MATERIAL: &str = "Harness Physics Ruby (from design file)";
/// The label of the chip that opens the popup.
const ADD_CHIP: &str = "+ Add";

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "chromophore_add_popup_keys_and_focus",
            seed: existing_install,
            run: add_popup_keys_and_focus,
        },
        Scenario {
            name: "every_control_of_the_physics_section_lies_inside_the_dialog",
            seed: existing_install,
            run: small_window::every_control_lies_inside_the_dialog,
        },
        Scenario {
            name: "recipe_undo_works_after_a_cancelled_question",
            seed: existing_install,
            run: question::recipe_undo_works_after_a_cancelled_question,
        },
        Scenario {
            name: "a_garnet_mix_step_keeps_the_typed_dispersion",
            seed: existing_install,
            run: mix::a_garnet_mix_step_keeps_the_typed_dispersion,
        },
        Scenario {
            name: "material_default_clear_survives_reload",
            seed: existing_install,
            run: material_default_clear_survives_reload,
        },
        Scenario {
            name: "material_default_clear_is_one_undo_step",
            seed: existing_install,
            run: material_default_clear_is_one_undo_step,
        },
        Scenario {
            name: "closing_the_material_editor_ends_the_color_search",
            seed: existing_install,
            run: closing::closing_the_material_editor_ends_the_color_search,
        },
    ]
}

/// Makes `MATERIAL` with the dialog's controls: the editor on Ruby, the Physics pill, the typed
/// name and Save, which closes the editor.
///
/// Returns the five draft values the dialog showed when Save was pressed; `None` after the
/// finding of the step that failed.
fn make_physics_material(ctx: &mut Ctx<'_>) -> Option<Vec<f32>> {
    // A build without the physics editor hides the pill and the recipe section.
    let section = harness_support::hold_physics_section();
    let ui = ctx.app.ui().clone_strong();
    let opened = crate::support::material_editor::open_on(&ui, "Ruby");
    if !ctx.expect(
        opened,
        "physics-editor",
        "the Material Editor did not open on Ruby",
    ) {
        return None;
    }
    let corundum = pleochroma::optics::chromophore::ChromophoreCatalogue::global()
        .hosts
        .iter()
        .position(|host| host.id == "corundum")
        .and_then(|index| i32::try_from(index).ok());
    let physics = ui.global::<PhysicscolorModel>();
    let pill = Control::named("Physics").inside_component("MaterialEditorDialog");
    let pressed = driving::scroll_to(ctx.app, "MaterialEditorDialog", pill)
        .and_then(|()| driving::press(ctx.app, pill));
    let mode = match pressed {
        Ok(credit) => credit,
        Err(why) => {
            ctx.expect(false, "physics-pill", why);
            return None;
        }
    };
    let solved = ctx.wait_for(
        "the physics color is solved",
        Duration::from_secs(60),
        || physics.get_active() && !physics.get_solving(),
    );
    mode.judge(solved);
    let host = physics.get_host_index();
    if !solved
        || !ctx.expect(
            Some(host) == corundum,
            "physics-host",
            format!("Ruby opened on host row {host}, corundum is {corundum:?}"),
        )
    {
        return None;
    }
    let field = Control::named("Material Name")
        .role(AccessibleRole::TextInput)
        .inside_component("MaterialEditorDialog");
    let typed = driving::scroll_to(ctx.app, "MaterialEditorDialog", field)
        .and_then(|()| driving::type_into(ctx.app, field, MATERIAL));
    let name = match typed {
        Ok(credit) => credit,
        Err(why) => {
            ctx.expect(false, "physics-name", why);
            return None;
        }
    };
    let shown: Vec<f32> = physics.get_draft_values().iter().take(5).collect();
    let button = Control::named("Save").inside_component("MaterialEditorDialog");
    let save = match driving::press(ctx.app, button) {
        Ok(credit) => credit,
        Err(why) => {
            name.failed();
            ctx.expect(false, "physics-save", why);
            return None;
        }
    };
    let viewport = ui.global::<ViewportModel>();
    let stored = ctx.wait_for(
        "the physics material is saved",
        Duration::from_secs(30),
        || {
            !viewport.get_material_saving()
                && viewport
                    .get_material_options()
                    .iter()
                    .any(|option| option.as_str() == MATERIAL)
        },
    );
    if !stored {
        name.failed();
        save.failed();
        return None;
    }
    name.verified();
    save.verified();
    pump(200);
    drop(section);
    Some(shown)
}

/// Opens the editor on `MATERIAL` again, which the save closed.
fn reopen_on_material(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let opened = crate::support::material_editor::open_on(ui, MATERIAL);
    pump(200);
    ctx.expect(
        opened,
        "physics-material-reopened",
        "the Material Editor did not open on the saved material",
    )
}

/// The Body Color list index of the generic color preset `label`; `None` when the list does
/// not offer it (a material's own variants come before the generic presets, and a variant
/// belongs to its host, so only a generic preset carries over to another material).
fn generic_preset_row(ui: &MainWindow, label: &str) -> Option<i32> {
    let options = ui.global::<EditorModel>().get_body_color_options();
    (0..options.row_count())
        .find(|&index| {
            options
                .row_data(index)
                .is_some_and(|row| row.as_str() == label)
        })
        .and_then(|index| i32::try_from(index).ok())
}

/// The "+ Add" chip (role Button) inside the Material Editor dialog, while it lies in the
/// visible clip; `None` when the dialog or the chip is scrolled out of the clip.
fn material_editor_add_chip(app: &HarnessApp) -> Option<ElementHandle> {
    let dialog = app
        .main_view()
        .root
        .query_descendants()
        .match_inherits("MaterialEditorDialog")
        .find_first()?;
    dialog
        .query_descendants()
        .match_accessible_role(AccessibleRole::Button)
        .match_accessible_label(ADD_CHIP)
        .find_first()
}

/// Scrolls the Material Editor dialog's body down until its "+ Add" chip is enumerated.
fn reveal_in_material_editor(app: &HarnessApp) -> bool {
    for _ in 0..40 {
        if material_editor_add_chip(app).is_some() {
            return true;
        }
        let Some(dialog) = app
            .main_view()
            .root
            .query_descendants()
            .match_inherits("MaterialEditorDialog")
            .find_first()
        else {
            return false;
        };
        let Some(area) = dialog
            .query_descendants()
            .match_inherits("ScrollView")
            .find_all()
            .into_iter()
            .max_by(|a, b| {
                let (sa, sb) = (a.size(), b.size());
                (sa.width * sa.height).total_cmp(&(sb.width * sb.height))
            })
        else {
            return false;
        };
        area.scroll(0.0, -400.0);
        pump(200);
    }
    material_editor_add_chip(app).is_some()
}

/// Presses the "+ Add" chip with its accessible action, which opens the popup.
fn open_add_popup(app: &HarnessApp) -> bool {
    let Some(chip) = material_editor_add_chip(app) else {
        return false;
    };
    chip.invoke_accessible_default_action();
    pump(250);
    true
}

/// With the menu open (it rests on the first enabled item): Down and Up, to prove they move
/// and come back, then Enter. `false` when the menu offers no enabled item.
fn add_first_enabled_by_keys(ui: &MainWindow) -> bool {
    let options = ui.global::<PhysicscolorModel>().get_add_options();
    if !options.iter().any(|option| option.enabled) {
        return false;
    }
    stroke(ui.window(), Key::DownArrow);
    stroke(ui.window(), Key::UpArrow);
    stroke(ui.window(), Key::Return);
    true
}

/// A click at `(x, y)` of the main window.
fn click_at(ui: &MainWindow, x: f32, y: f32) {
    let position = LogicalPosition::new(x, y);
    ui.window().dispatch_event(WindowEvent::PointerPressed {
        position,
        button: PointerEventButton::Left,
    });
    ui.window().dispatch_event(WindowEvent::PointerReleased {
        position,
        button: PointerEventButton::Left,
    });
    pump(200);
}

/// The keys of the "+ Add" popup and the focus after every way out.
///
/// Fails when the popup entries cannot be reached by key, or a closed popup leaves the focus
/// nowhere: Enter on the chip then does nothing, so the second Enter below adds nothing.
fn add_popup_keys_and_focus(ctx: &mut Ctx<'_>) {
    // A build without the physical-color feature hides the physics section on every push of the
    // view; hold it shown, as a build with the feature has it.
    let section = harness_support::hold_physics_section();
    let Some(ui) = stone_tab(ctx) else {
        return;
    };
    let made = make_physics_material(ctx);
    ctx.expect(
        made.is_some(),
        "physics-material-saved",
        "the Material Editor did not save a physics material",
    );
    let Some(shown) = made else {
        return;
    };
    if !reopen_on_material(ctx, &ui) {
        return;
    }
    let physics = ui.global::<PhysicscolorModel>();
    let stored: Vec<f32> = physics.get_draft_values().iter().take(5).collect();
    ctx.expect(
        shown.len() == 5
            && stored.len() == 5
            && shown.iter().zip(&stored).all(|(a, b)| (a - b).abs() < 1e-4),
        "physics-material-values",
        format!("the dialog showed {shown:?} and the saved material holds {stored:?}"),
    );
    if !physics.get_show_physics_section() {
        physics.set_show_physics_section(true);
        pump(150);
    }
    let rows = || physics.get_rows().row_count();
    let original = small_window::recipe_ids(&physics);
    let start = rows();
    ctx.expect(
        reveal_in_material_editor(ctx.app) && open_add_popup(ctx.app),
        "add-chip-pressed",
        "the + Add chip is not shown in the physics section",
    );
    // Escape closes without adding.
    stroke(ui.window(), Key::Escape);
    ctx.expect(
        rows() == start,
        "escape-adds-nothing",
        format!("Escape changed the recipe from {start} to {} rows", rows()),
    );
    // Focus is on the chip: Enter opens the popup again, the keys add an item.
    stroke(ui.window(), Key::Return);
    ctx.expect(
        add_first_enabled_by_keys(&ui) && rows() == start + 1,
        "keys-add-an-item",
        format!(
            "after Escape, Enter and the item keys the recipe has {} rows, wanted {}",
            rows(),
            start + 1
        ),
    );
    // Enter closed the popup; the focus is on the chip again.
    stroke(ui.window(), Key::Return);
    ctx.expect(
        add_first_enabled_by_keys(&ui) && rows() == start + 2,
        "focus-back-after-enter",
        format!(
            "after adding by Enter the chip did not reopen the popup: {} rows, wanted {}",
            rows(),
            start + 2
        ),
    );
    // A click outside closes the popup; the focus is on the chip again.
    ctx.expect(
        reveal_in_material_editor(ctx.app) && open_add_popup(ctx.app),
        "add-chip-pressed-again",
        "the + Add chip disappeared",
    );
    click_at(&ui, 2.0, 2.0);
    stroke(ui.window(), Key::Return);
    ctx.expect(
        add_first_enabled_by_keys(&ui) && rows() == start + 3,
        "focus-back-after-click-outside",
        format!(
            "after a click outside the chip did not reopen the popup: {} rows, wanted {}",
            rows(),
            start + 3
        ),
    );
    small_window::list_in_a_small_window(ctx, &ui, &original);
    drop(section);
    ctx.check_health("chromophore add popup keys and focus");
}

/// The Stone tab's Material list index of `MATERIAL`.
fn material_row(ui: &MainWindow) -> Option<i32> {
    let wanted = MATERIAL.to_lowercase();
    ui.global::<EditorModel>()
        .get_material_combo_options()
        .iter()
        .position(|option| option.to_lowercase().contains(&wanted))
        .and_then(|index| i32::try_from(index).ok())
}

/// Gives the design the physics material together with a generic
/// color: an override that conflicts with the material's own color. Returns the label of the
/// Material Default tile; `None` records the finding.
fn make_override_conflict(ctx: &mut Ctx<'_>, ui: &MainWindow) -> Option<String> {
    pump(300);
    let editor = ui.global::<EditorModel>();
    // Row 1 is the template material's own variant, which stays with its host; a generic preset
    // carries over when the same pick switches the design to the physics material.
    let (Some(default), Some(preset_row), Some(row)) = (
        tile_label(ui, 0),
        generic_preset_row(ui, "Yellow"),
        material_row(ui),
    ) else {
        ctx.expect(
            false,
            "setup",
            "no Body Color tiles, no generic preset or no physics material in the list",
        );
        return None;
    };
    // The generic color first, on the stone that lists it; the material pick then carries it.
    editor.invoke_body_color_picked(preset_row);
    if !ctx.expect(
        wait_until(Duration::from_secs(5), || {
            editor.get_body_color_index() == preset_row
        }),
        "override-conflict",
        "the design did not take the generic color",
    ) {
        return None;
    }
    editor.invoke_material_picked(row);
    if !ctx.wait_for(
        "the solve of the new material ends",
        Duration::from_secs(8),
        || !editor.get_solve_running(),
    ) {
        return None;
    }
    pump(300);
    ctx.expect(
        editor.get_design_material_is_physics() && editor.get_physics_override_conflict(),
        "override-conflict",
        format!(
            "the design is not a physics material with an override (physics {}, conflict {})",
            editor.get_design_material_is_physics(),
            editor.get_physics_override_conflict()
        ),
    )
    .then_some(default)
}

/// Presses the Material Default tile and waits until the conflict is gone; `false` records the
/// finding.
fn press_material_default(ctx: &mut Ctx<'_>, ui: &MainWindow, default: &str) -> bool {
    ctx.expect(
        reveal_in_sidebar(ctx.app, default) && press_any(ctx.app, default),
        "default-pressed",
        format!(
            "the Material Default tile was not pressable on the physics material (side panel tab {})",
            ui.global::<ParametersModel>().get_panel_tab()
        ),
    );
    let editor = ui.global::<EditorModel>();
    ctx.wait_for(
        "Material Default clears the override",
        Duration::from_secs(8),
        || !editor.get_physics_override_conflict() && !editor.get_solve_running(),
    )
}

/// Material Default on a physics material clears the color override for good: the saved
/// design opens without it.
///
/// Fails when the Material Default tile is locked on a physics material, so the override
/// (and its warning) can never be cleared by the user.
fn material_default_clear_survives_reload(ctx: &mut Ctx<'_>) {
    let Some(ui) = stone_tab(ctx) else {
        return;
    };
    let made = make_physics_material(ctx).is_some();
    if !ctx.expect(
        made,
        "physics-material-saved",
        "the Material Editor did not save a physics material",
    ) {
        return;
    }
    let Some(default) = make_override_conflict(ctx, &ui) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    if !press_material_default(ctx, &ui, &default) {
        return;
    }
    ctx.expect(
        !editor.get_physics_override_conflict() && editor.get_body_color_index() == 0,
        "override-cleared",
        "Material Default did not clear the override",
    );
    let Some(mut expected) = harness_support::editor_design() else {
        ctx.expect(false, "saved", "there is no physics design to save");
        return;
    };
    let file_name = "physics_default.psdd";
    let Some((saved, stamp)) = native_round_trip::save_and_verify_first(ctx, file_name, &expected)
    else {
        return;
    };
    expected.material.name = Some(FILE_MATERIAL.to_owned());
    let expected = format!("{expected:#?}");
    let optics = || {
        (
            editor.get_effective_ri_text(),
            editor.get_material_dispersion_text(),
        )
    };
    let original_optics = optics();
    // Another design, then open the saved one.
    if let Err(why) = replace_template(ctx.app, Card::Last) {
        ctx.expect(false, "another-design", why);
        return;
    }
    if !ctx.expect(
        !editor.get_design_material_is_physics(),
        "another-design-is-plain",
        "the other design still has a physics material",
    ) {
        return;
    }
    harness_support::queue_picker_path(ctx.scratch_file(file_name));
    editor.invoke_open_native();
    pump(150);
    if editor.get_unsaved_dialog_open() {
        editor.invoke_unsaved_dialog_discard();
        pump(150);
    }
    let reopened = ctx.wait_for(
        "Open restores the physics design",
        Duration::from_secs(15),
        || editor.get_design_material_is_physics() && !editor.get_solve_running(),
    );
    pump(300);
    if !ctx.expect(
        reopened,
        "reopened",
        "the saved design did not open as a physics material",
    ) {
        return;
    }
    let read = harness_support::editor_design_dump();
    let loaded_optics = optics();
    ctx.expect(
        read.as_deref() == Some(expected.as_str())
            && !original_optics.0.is_empty()
            && loaded_optics == original_optics,
        "reopened-design-is-the-saved-one",
        format!(
            "expected {expected}, opened {read:?}, optics {original_optics:?} -> {loaded_optics:?}"
        ),
    );
    ctx.expect(
        !editor.get_physics_override_conflict() && editor.get_body_color_index() == 0,
        "override-stays-cleared",
        format!(
            "after reopening the design reads color tile {} with conflict {}",
            editor.get_body_color_index(),
            editor.get_physics_override_conflict()
        ),
    );
    if ctx.wait_for(
        &format!("the reopened file binds to library row {}", stamp.entry_id),
        Duration::from_secs(15),
        || harness_support::editor_source_entry_id() == Some(stamp.entry_id),
    ) {
        native_round_trip::verify_resaved(ctx, saved, &stamp);
    }
    ctx.check_health("material default clear survives reload");
}

/// `EditorModel.inspector_tab` of the History tab.
const HISTORY_TAB: i32 = 4;

/// The Crystal Axis override the scenario sets before the clear, in degrees.
const AXIS: (f32, f32) = (30.0, 60.0);

/// What the clear and its undo must move, or leave alone, as the live models show it.
#[derive(Debug, PartialEq)]
struct Facts {
    design: Option<String>,
    conflict: bool,
    color_index: i32,
    material_index: i32,
    axis: (bool, f32, f32),
    dispersion: String,
}

fn facts(ui: &MainWindow) -> Facts {
    let editor = ui.global::<EditorModel>();
    let settings = ui.global::<SettingsModel>();
    Facts {
        design: harness_support::editor_design_dump(),
        conflict: editor.get_physics_override_conflict(),
        color_index: editor.get_body_color_index(),
        material_index: editor.get_material_combo_index(),
        axis: (
            settings.get_c_axis_override_enabled(),
            settings.get_c_axis_tilt_deg(),
            settings.get_c_axis_azimuth_deg(),
        ),
        dispersion: editor.get_gem_dispersion().to_string(),
    }
}

/// `(position, step count)` of the History panel.
fn history(ui: &MainWindow) -> (i32, i32) {
    pump(500);
    let history = ui.global::<HistoryModel>();
    (history.get_current_position(), history.get_step_count())
}

/// Turns the Crystal Axis override on at [`AXIS`] and waits until the design holds it.
fn set_axis_override(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let settings = ui.global::<SettingsModel>();
    if !ctx.expect(
        settings.get_c_axis_override_available(),
        "axis-available",
        "the physics material offers no Crystal Axis override",
    ) {
        return false;
    }
    settings.set_c_axis_override_enabled(true);
    settings.invoke_c_axis_override_changed(true);
    settings.set_c_axis_tilt_deg(AXIS.0);
    settings.set_c_axis_azimuth_deg(AXIS.1);
    settings.invoke_c_axis_angles_changed(AXIS.0, AXIS.1);
    let editor = ui.global::<EditorModel>();
    ctx.wait_for(
        "the design holds the axis override",
        Duration::from_secs(10),
        || !editor.get_live_effect_edit_pending() && design_axis_is_set(),
    )
}

fn design_axis_is_set() -> bool {
    harness_support::editor_design().is_some_and(|design| {
        let effects = design.render_effects;
        effects.c_axis_override_enabled
            && (effects.c_axis_tilt_deg - f64::from(AXIS.0)).abs() < 1e-6
            && (effects.c_axis_azimuth_deg - f64::from(AXIS.1)).abs() < 1e-6
    })
}

/// Saves the conflicting design (which files its library row), shows another design and opens
/// the row again.
fn reopen_from_the_library(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    if save_as(ctx, "conflict.psdd").is_none() {
        return false;
    }
    let editor = ui.global::<EditorModel>();
    if !expect_template_replacement(ctx, Card::Last, "another-design") || !select_saved_row(ctx, ui)
    {
        return false;
    }
    // The new design counts as unsaved, so the selected row is only shown. Load Selected
    // opens it, past the question about that design.
    editor.invoke_load_selected();
    pump(300);
    if editor.get_unsaved_dialog_open() {
        editor.invoke_unsaved_dialog_discard();
    }
    let opened = wait_until(Duration::from_secs(20), || {
        editor.get_physics_override_conflict() && design_axis_is_set()
    });
    ctx.expect(
        opened,
        "library-design-opens",
        format!(
            "conflict {}, axis held {}, view-only reason {}, the design selects {:?}",
            editor.get_physics_override_conflict(),
            design_axis_is_set(),
            ui.global::<ViewportModel>().get_view_only_reason(),
            harness_support::editor_design().and_then(|design| design.material.name)
        ),
    )
}

/// On a conflicting design opened from the library, Material
/// Default is one history step, and one Undo brings back the whole design: override, material,
/// Crystal Axis and dispersion. Fails when the clear leaves the conflict, takes several steps or
/// none, or when its undo restores other material data.
fn material_default_clear_is_one_undo_step(ctx: &mut Ctx<'_>) {
    let Some(ui) = stone_tab(ctx) else {
        return;
    };
    let made = make_physics_material(ctx).is_some();
    if !ctx.expect(
        made,
        "physics-material-saved",
        "the Material Editor did not save a physics material",
    ) {
        return;
    }
    let Some(default) = make_override_conflict(ctx, &ui) else {
        return;
    };
    if !(set_axis_override(ctx, &ui) && reopen_from_the_library(ctx, &ui)) {
        return;
    }
    let editor = ui.global::<EditorModel>();
    editor.set_inspector_tab(HISTORY_TAB);
    let viewport = ui.global::<ViewportModel>();
    if !ctx.wait_for(
        "the reopened design is solved",
        Duration::from_secs(60),
        || !editor.get_solve_running() && viewport.get_shows_editor_design(),
    ) {
        return;
    }
    pump(300);
    // Load Selected shows the Tiers tab a turn after the design is in: the Stone tab, where the
    // Material Default tile is, is picked after that.
    ui.global::<ParametersModel>().invoke_show_panel(1);
    pump(300);
    let before = facts(&ui);
    let steps = history(&ui);
    ctx.expect(
        before.conflict && before.axis == (true, AXIS.0, AXIS.1) && !before.dispersion.is_empty(),
        "conflict-as-opened",
        format!("{before:?}"),
    );
    if !press_material_default(ctx, &ui, &default) {
        return;
    }
    let cleared = facts(&ui);
    let after = history(&ui);
    ctx.expect(
        !cleared.conflict
            && cleared.color_index == 0
            && cleared.design != before.design
            && cleared.axis == before.axis
            && cleared.material_index == before.material_index
            && cleared.dispersion == before.dispersion,
        "clear-moves-the-color-only",
        format!("before {before:?}, after {cleared:?}"),
    );
    ctx.expect(
        after == (steps.0 + 1, steps.1 + 1),
        "clear-is-one-step",
        format!("history (position, steps) {steps:?} became {after:?}"),
    );
    editor.invoke_undo();
    if !ctx.wait_for(
        "Undo brings the override back",
        Duration::from_secs(30),
        || editor.get_physics_override_conflict() && !editor.get_solve_running(),
    ) {
        return;
    }
    pump(300);
    let undone = facts(&ui);
    ctx.expect(
        undone == before,
        "undo-restores-everything",
        format!("before {before:?}, after Undo {undone:?}"),
    );
    ctx.expect(
        history(&ui).0 == steps.0,
        "undo-takes-the-step-back",
        format!("history stands at {:?}, was {steps:?}", history(&ui)),
    );
    library_dispersion::check_library_dispersion_waits(ctx, &ui);
    ctx.check_health("material default clear is one undo step");
}
