//! Scenarios: the Material Editor's Save and Delete belong to the dialog that is open. Its own
//! color edits do not refuse its Save, a closed editor writes nothing, and the reasons Save is
//! off are the sentences of the save.

use super::{
    Scenario,
    editor::{Card, show_edit_tab, template_design},
    existing_install,
    settle_typed::editor_element,
};
use crate::support::{
    Ctx,
    app::{pump, wait_until},
    driving, material_editor,
    material_editor::{Values, save_new, save_over},
};
use pleochroma::optics::chromophore::ColorRecipe;
use pleochroma_cut_core::material::ColorMode;
use pleochroma_cut::{
    ColorVariantsModel, EditorModel, MainWindow, ViewportModel, harness_routes::control::Control,
    harness_support,
};
use pleochroma_vault::db::sqlite::Database;
use slint::{ComponentHandle, Model};
use std::time::Duration;
use uiprobe::AccessibleRole;

/// The material of the color edit scenario.
const PROBE: &str = "Draft Probe";
/// The material of the closed editor scenario.
const MINE: &str = "Mine";
/// How long a library action may take.
const SETTLE: Duration = Duration::from_secs(30);

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "material_editor_saves_after_a_color_edit",
            seed: existing_install,
            run: the_editor_saves_after_a_color_was_duplicated,
        },
        Scenario {
            name: "a_closed_editor_saves_and_deletes_nothing_in_the_app",
            seed: existing_install,
            run: a_closed_editor_saves_and_deletes_nothing_in_the_app,
        },
        Scenario {
            name: "selecting_and_typing_never_touch_the_library_on_the_window_thread",
            seed: existing_install,
            run: selecting_and_typing_never_touch_the_library_on_the_window_thread,
        },
        Scenario {
            name: "the_editor_opens_while_the_library_is_held",
            seed: existing_install,
            run: the_editor_opens_while_the_library_is_held,
        },
        Scenario {
            name: "a_declined_overwrite_changes_nothing",
            seed: existing_install,
            run: a_declined_overwrite_changes_nothing,
        },
        Scenario {
            name: "delete_is_offered_for_a_material_with_unknown_data",
            seed: existing_install,
            run: delete_is_offered_for_a_material_with_unknown_data,
        },
        Scenario {
            name: "an_index_too_low_for_the_dispersion_blocks_save",
            seed: existing_install,
            run: an_index_too_low_for_the_dispersion_blocks_save,
        },
        Scenario {
            name: "the_gem_fields_show_the_reasons_of_the_save",
            seed: existing_install,
            run: the_gem_fields_show_the_reasons_of_the_save,
        },
        Scenario {
            name: "the_outdated_color_badge_follows_a_save",
            seed: existing_install,
            run: the_outdated_color_badge_follows_a_save,
        },
    ]
}

/// Opens and names a new custom material so Save can judge the fields under test.
fn open_named_draft(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    if !ctx.expect(
        material_editor::open_on(ui, ""),
        "material-editor-opens",
        "the Material Editor did not open on a new custom material",
    ) {
        return false;
    }
    let name = Control::named("Material Name")
        .role(AccessibleRole::TextInput)
        .inside_component("MaterialEditorDialog");
    match driving::type_into(ctx.app, name, "Harness Optics") {
        Ok(credit) => {
            credit.verified();
            true
        }
        Err(why) => ctx.expect(false, "material-name", why),
    }
}

/// Changes an optics slider through its accessible control and reads the new value back.
fn set_optic(ctx: &mut Ctx<'_>, label: &str, wanted: f32) -> bool {
    let Some(slider) = editor_element(ctx.app, label, Some(AccessibleRole::Slider)) else {
        return ctx.expect(false, "material-optics", format!("no slider named {label}"));
    };
    slider.set_accessible_value(wanted.to_string());
    pump(150);
    let shown = slider.accessible_value();
    ctx.expect(
        shown
            .as_ref()
            .and_then(|value| value.parse::<f32>().ok())
            .is_some_and(|value| (value - wanted).abs() < 0.0001),
        "material-optics",
        format!("{label} reads {shown:?}, expected {wanted}"),
    )
}

/// Whether Save is off and its description says `sentence`.
fn save_is_off_because(ctx: &Ctx<'_>, sentence: &str) -> bool {
    let controls = ctx.app.main_view().controls();
    controls
        .iter()
        .rev()
        .find(|control| control.role == AccessibleRole::Button && control.label == "Save")
        .is_some_and(|save| {
            !save.enabled
                && save
                    .handle
                    .accessible_description()
                    .is_some_and(|said| said.contains(sentence))
        })
}

fn an_index_too_low_for_the_dispersion_blocks_save(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    if !open_named_draft(ctx, &ui)
        || !set_optic(ctx, "Refractive Index (nd):", 1.30)
        || !set_optic(ctx, "Dispersion (Fire ΔnF-C):", 0.21)
    {
        return;
    }
    let off = save_is_off_because(ctx, "This refractive index is too low for this dispersion.");
    ctx.expect(off, "index-too-low", "Save does not name the index");
    ctx.check_health("index too low for the dispersion");
}

fn the_gem_fields_show_the_reasons_of_the_save(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    if !open_named_draft(ctx, &ui) {
        return;
    }
    let care = Control::named("Care").role(AccessibleRole::TextInput);
    let reached = driving::scroll_to(ctx.app, "MaterialEditorDialog", care);
    if !ctx.expect(reached.is_ok(), "control-missing", format!("{reached:?}")) {
        return;
    }
    // 201 characters, the last one a letter and a combining accent.
    let note = format!("{}e\u{301}", "a".repeat(199));
    match driving::type_into(ctx.app, care, &note) {
        Ok(credit) => {
            pump(200);
            let sentence = "The care note can be at most 200 characters.";
            let off = save_is_off_because(ctx, sentence);
            credit.judge(off);
            ctx.expect(off, "care-too-long", "the long note does not block Save");
            let at_row = !ctx.app.main_view().by_label(sentence).is_empty();
            ctx.expect(at_row, "care-sentence-missing", "the Care row does not say why");
        }
        Err(error) => {
            ctx.expect(false, "control-missing", error);
        }
    }
    ctx.check_health("gem fields");
}

fn library() -> Option<Database> {
    Database::new(harness_support::database_path().to_str()).ok()
}

/// Presses the enabled button labelled exactly `label`, the topmost when there are several.
fn press(ctx: &Ctx<'_>, label: &str) -> bool {
    let controls = ctx.app.main_view().controls();
    let button = controls.iter().rev().find(|control| {
        control.role == AccessibleRole::Button && control.enabled && control.label == label
    });
    if let Some(button) = button {
        button.handle.invoke_accessible_default_action();
        pump(200);
    }
    button.is_some()
}

/// The key of the first row the Color Variants section lists.
fn first_key(colors: &ColorVariantsModel<'_>) -> slint::SharedString {
    colors
        .get_rows()
        .row_data(0)
        .map_or_default(|row| row.key)
}

/// Gives [`PROBE`] a saved color: a custom material has no row to duplicate yet, so a copy of
/// a built-in's color is stored under its name.
fn give_a_color(ctx: &mut Ctx<'_>, ui: &MainWindow, db: &Database) -> bool {
    let colors = ui.global::<ColorVariantsModel>();
    colors.invoke_opened("Diamond".into());
    pump(200);
    colors.invoke_duplicate_requested(first_key(&colors));
    let listed = || {
        db.load_color_variants_of_material("Diamond")
            .unwrap_or_default()
    };
    if !ctx.wait_for("a color of Diamond is stored", SETTLE, || listed().len() == 1) {
        return false;
    }
    let Some(mut row) = listed().into_iter().next() else {
        return false;
    };
    row.key = "user.draft-probe-first".into();
    row.material_name = PROBE.into();
    row.label = "First".into();
    ctx.expect(
        db.save_color_variant(&row).is_ok(),
        "color-fixture",
        "the color of the probe could not be stored",
    )
}

/// The wired dialog: its Save after its own Duplicate.
fn the_editor_saves_after_a_color_was_duplicated(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let Some(db) = library() else {
        ctx.expect(false, "library", "the test library could not be opened");
        return;
    };
    let stored = save_new(&ui, PROBE, &Values::default());
    if !ctx.expect(stored, "probe-saved", "the probe was not saved")
        || !give_a_color(ctx, &ui, &db)
    {
        return;
    }
    let viewport = ui.global::<ViewportModel>();
    let colors = ui.global::<ColorVariantsModel>();
    let applied = ui
        .global::<EditorModel>()
        .invoke_apply_named_material(PROBE.into(), 0.0)
        == 0;
    pump(500);
    viewport.invoke_open_material_editor();
    if !ctx.expect(applied, "probe-applied", "the design did not take the probe")
        || !ctx.wait_for("the editor lists the color", SETTLE, || {
            viewport.get_material_editor_open() && colors.get_rows().row_count() == 1
        })
    {
        return;
    }
    let mark = harness_support::message_mark();
    colors.invoke_duplicate_requested(first_key(&colors));
    if !ctx.wait_for("the copy is listed", SETTLE, || {
        colors.get_rows().row_count() == 2
    }) {
        return;
    }
    if !ctx.expect(press(ctx, "Save"), "save-button", "no enabled Save button")
        || !ctx.wait_for("the save is answered", SETTLE, || {
            !viewport.get_material_saving()
        })
    {
        return;
    }
    // The material is already saved, so the save asks before it replaces it.
    pump(300);
    let asked = viewport.get_material_overwrite_asked() == PROBE && press(ctx, "Overwrite");
    if !ctx.expect(asked, "overwrite-asked", "Save did not ask before it replaced")
        || !ctx.wait_for("the replacement is answered", SETTLE, || {
            !viewport.get_material_saving()
        })
    {
        return;
    }
    pump(300);
    let errors: Vec<String> = harness_support::messages_since(mark)
        .into_iter()
        .filter(|message| message.kind == "error")
        .map(|message| message.text)
        .collect();
    let mut labels: Vec<String> = db
        .load_color_variants_of_material(PROBE)
        .unwrap_or_default()
        .into_iter()
        .map(|row| row.label)
        .collect();
    labels.sort();
    ctx.expect(
        !viewport.get_material_editor_open() && errors.is_empty() && labels == ["First", "First Copy"],
        "save-after-color-edit",
        format!("errors {errors:?}, colors {labels:?}"),
    );
    ctx.check_health("material editor save after a color edit");
}

/// Saves [`MINE`] with index 1.768.
fn saved_mine(ctx: &mut Ctx<'_>) -> Option<MainWindow> {
    let ui = ctx.app.ui().clone_strong();
    let values = Values {
        ri: 1.768,
        ..Values::default()
    };
    ctx.expect(
        save_new(&ui, MINE, &values),
        "probe-saved",
        "the probe was not saved",
    )
    .then_some(ui)
}

/// The stored index of [`MINE`], `None` when the library holds none.
fn stored_index() -> Option<f32> {
    library()
        .and_then(|db| db.get_custom_material(MINE).ok().flatten())
        .map(|row| row.refractive_index)
}

/// The selection, the opening and the typed name ask the library off the window thread.
fn selecting_and_typing_never_touch_the_library_on_the_window_thread(ctx: &mut Ctx<'_>) {
    let Some(ui) = saved_mine(ctx) else {
        return;
    };
    let viewport = ui.global::<ViewportModel>();
    let _ = harness_support::take_window_thread_work();
    viewport.invoke_selected_material_changed();
    viewport.invoke_open_material_editor_on(MINE.into(), "".into(), false, "".into());
    let opened = wait_until(SETTLE, || viewport.get_material_editor_open());
    viewport.invoke_material_name_edited("Mine 2".into());
    pump(500);
    let work = harness_support::take_window_thread_work();
    ctx.expect(
        opened && work.is_empty(),
        "window-thread-work",
        format!("opened {opened}, work on the window thread: {work:?}"),
    );
    ctx.check_health("selecting and typing in the material editor");
}

/// While another thread holds the library the window answers; the editor opens afterwards.
fn the_editor_opens_while_the_library_is_held(ctx: &mut Ctx<'_>) {
    let Some(ui) = saved_mine(ctx) else {
        return;
    };
    let viewport = ui.global::<ViewportModel>();
    let Some(hold) = harness_support::hold_design_library(Duration::from_secs(20)) else {
        ctx.expect(false, "library-hold", "the design library could not be held");
        return;
    };
    viewport.invoke_open_material_editor_on(MINE.into(), "".into(), false, "".into());
    viewport.invoke_open_material_editor_on(MINE.into(), "".into(), false, "".into());
    pump(200);
    let waited = hold.still_held() && !viewport.get_material_editor_open();
    drop(hold);
    let opened = wait_until(SETTLE, || viewport.get_material_editor_open());
    ctx.expect(
        waited && opened,
        "editor-opens-after-the-library",
        format!("waited {waited}, opened {opened}"),
    );
    ctx.check_health("material editor opening with the library held");
}

/// "Cancel" on the overwrite question writes nothing and keeps the dialog; "Overwrite" stores.
fn a_declined_overwrite_changes_nothing(ctx: &mut Ctx<'_>) {
    let Some(ui) = saved_mine(ctx) else {
        return;
    };
    let viewport = ui.global::<ViewportModel>();
    viewport.invoke_open_material_editor_on("".into(), "".into(), false, "Custom".into());
    if !ctx.wait_for("the blank editor is open", SETTLE, || {
        viewport.get_material_editor_open()
    }) {
        return;
    }
    viewport.invoke_material_name_edited(MINE.into());
    let save = || {
        viewport.invoke_save_custom_material(
            MINE.into(),
            1.9,
            0.018,
            0.0,
            0,
            0,
            0,
            0.0,
            0.0,
            false,
        );
        wait_until(SETTLE, || !viewport.get_material_saving())
    };
    let asked = save() && viewport.get_material_overwrite_asked() == MINE;
    viewport.invoke_overwrite_declined();
    pump(300);
    let kept = viewport.get_material_editor_open()
        && stored_index().is_some_and(|index| (index - 1.768).abs() < 1e-6);
    ctx.expect(
        asked && kept,
        "declined-overwrite",
        format!("asked {asked}, kept {kept}"),
    );
    let again = save() && viewport.get_material_overwrite_asked() == MINE;
    viewport.invoke_overwrite_confirmed();
    let closed = wait_until(SETTLE, || !viewport.get_material_editor_open());
    let stored = stored_index();
    ctx.expect(
        again && closed && stored.is_some_and(|index| (index - 1.9).abs() < 1e-6),
        "confirmed-overwrite",
        format!("asked {again}, closed {closed}, stored {stored:?}"),
    );
    ctx.check_health("declined overwrite");
}

/// A stored row this version cannot edit can still be deleted.
fn delete_is_offered_for_a_material_with_unknown_data(ctx: &mut Ctx<'_>) {
    let Some(ui) = saved_mine(ctx) else {
        return;
    };
    let spoiled = rusqlite::Connection::open(harness_support::database_path()).and_then(|db| {
        db.execute(
            "UPDATE custom_gem_materials SET inclusion_families_json = 'not json' WHERE name = ?1",
            [MINE],
        )
    });
    let opened = material_editor::open_on(&ui, MINE);
    if !ctx.expect(
        matches!(spoiled, Ok(1)) && opened,
        "fixtures",
        format!("spoiled {spoiled:?}, opened {opened}"),
    ) {
        return;
    }
    pump(300);
    let asked = press(ctx, "Delete");
    pump(600);
    let confirmed = asked && press(ctx, "Delete");
    let gone = wait_until(SETTLE, || stored_index().is_none());
    ctx.expect(
        confirmed && gone,
        "unknown-data-deleted",
        format!("asked {asked}, confirmed {confirmed}, gone {gone}"),
    );
    ctx.check_health("delete of a material with unknown data");
}

/// Gives [`MINE`] a color recipe of data version 0.
fn age_the_recipe() -> bool {
    let mut recipe = ColorRecipe::new("corundum", 0);
    recipe.set_amount("Cr", 0.3);
    let Ok(json) = ColorMode::physics(recipe, [0.0; 3]).try_to_json() else {
        return false;
    };
    let changed = rusqlite::Connection::open(harness_support::database_path()).and_then(|db| {
        db.execute(
            "UPDATE custom_gem_materials SET color_recipe_json = ?1 WHERE name = ?2",
            [json.as_str(), MINE],
        )
    });
    matches!(changed, Ok(1))
}

/// The badge of the selected material is read again when the dialog closes: a save with a fixed
/// color takes it away.
fn the_outdated_color_badge_follows_a_save(ctx: &mut Ctx<'_>) {
    let Some(ui) = saved_mine(ctx) else {
        return;
    };
    let viewport = ui.global::<ViewportModel>();
    let listed = viewport
        .get_material_options()
        .iter()
        .any(|option| option.as_str() == MINE);
    let aged = age_the_recipe();
    if !ctx.expect(
        listed && aged,
        "fixtures",
        format!("listed {listed}, aged {aged}"),
    ) {
        return;
    }
    if viewport.get_shows_editor_design() {
        viewport.invoke_preview_material_chosen(MINE.into());
    } else {
        viewport.invoke_library_material_chosen(MINE.into());
    }
    // The blank form clears the badge as it opens; the selection is read again behind it.
    let opened = material_editor::open_on(&ui, "");
    viewport.invoke_selected_material_changed();
    let outdated = wait_until(SETTLE, || viewport.get_selected_material_color_outdated());
    if !ctx.expect(
        opened && outdated,
        "badge-shown",
        format!("opened {opened}, outdated {outdated}"),
    ) {
        return;
    }
    viewport.invoke_material_name_edited(MINE.into());
    let saved = save_over(&ui, |viewport| {
        viewport.invoke_save_custom_material(
            MINE.into(),
            1.768,
            0.01,
            0.0,
            3,
            0,
            0,
            0.0,
            0.0,
            false,
        );
    });
    let cleared = wait_until(SETTLE, || {
        !viewport.get_material_editor_open() && !viewport.get_selected_material_color_outdated()
    });
    ctx.expect(
        saved && cleared,
        "badge-follows-the-save",
        format!("saved {saved}, cleared {cleared}"),
    );
    ctx.check_health("outdated color badge after a save");
}

/// The wired callbacks refuse without an open editor.
fn a_closed_editor_saves_and_deletes_nothing_in_the_app(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let values = Values {
        ri: 1.768,
        ..Values::default()
    };
    if !ctx.expect(
        save_new(&ui, MINE, &values),
        "probe-saved",
        "the probe was not saved",
    ) {
        return;
    }
    let viewport = ui.global::<ViewportModel>();
    viewport.set_material_editor_open(false);
    pump(200);
    let mark = harness_support::message_mark();
    viewport.invoke_save_custom_material(
        MINE.into(),
        1.9,
        0.018,
        0.0,
        0,
        0,
        0,
        0.0,
        0.0,
        false,
    );
    viewport.invoke_delete_custom_material(MINE.into());
    pump(300);
    let refusals = harness_support::messages_since(mark)
        .into_iter()
        .filter(|message| message.text == "Open the Material Editor first.")
        .count();
    let index = library().and_then(|db| {
        db.get_custom_material(MINE)
            .ok()
            .flatten()
            .map(|row| row.refractive_index)
    });
    ctx.expect(
        refusals == 2 && index.is_some_and(|index| (index - 1.768).abs() < 1e-6),
        "closed-editor-writes-nothing",
        format!("{refusals} refusals, the stored index is {index:?}"),
    );
    // One for the save, one for the delete.
    ctx.expect_message(mark, "error", "Open the Material Editor first.");
    ctx.expect_message(mark, "error", "Open the Material Editor first.");
    ctx.check_health("closed material editor");
}
