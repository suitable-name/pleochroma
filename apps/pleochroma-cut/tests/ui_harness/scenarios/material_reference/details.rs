//! Scenarios of the Material Reference's details page. The rows of "Designs that work here" are
//! designs of the local library, so they follow the library the main window shows. Its
//! "Duplicate as Custom..." takes nothing from the material the design uses.

use super::{
    super::{
        editor::{Card, show_edit_tab, template_design},
        library::ensure_library_open,
        vault_held_save::event_loop_marker,
        verdict_range::fixture as ri_fixture,
    },
    in_reference, open_on, open_window, press_escape, press_key, window_view,
};
use crate::support::{
    Ctx, app::{DEFAULT_SIZE, pump}, driving, fixtures::FixtureDesign, material_editor,
};
use pleochroma_cut::{
    ColorVariantsModel, EditorModel, InclusionFamiliesModel, LibraryModel, MainWindow,
    MaterialReferenceModel, MaterialReferenceWindow, RemoteWorkerModel, SolverState, ViewportModel,
    gui::harness_source_entry_id, harness_routes::control::Control, harness_support,
};
use pleochroma::optics::{
    absorption::{AbsorptionBand, AbsorptionTensor},
    materials::variants::VariantTensorRows,
};
use pleochroma_editor::ri_range::{
    GRID_FIRST_N, GRID_LAST_N, HIGH_BOUND_CALIBRATED, RiSource, RiStatement, THRESHOLD_VERSION,
    n0_key, range_text, stored_key,
};
use pleochroma_vault::{
    db::sqlite::Database,
    model::{ri_range::StoredRiRange, zoning::MaterialColorVariantRow},
};
use slint::{
    ComponentHandle as _, LogicalPosition, LogicalSize, Model as _,
    platform::{Key, PointerEventButton, WindowEvent},
};
use std::time::Duration;
use uiprobe::AccessibleRole;

/// The material the design uses in the duplicate scenario.
const OWN: &str = "My Tourmaline";
/// How long a library action may take.
const SETTLE: Duration = Duration::from_secs(30);

/// What a click on a design says while a remote library shows.
const LOCAL_ONLY: &str =
    "This design is in your local library. Switch to the local library to open it.";

/// The wired app frees the rows on a switch of the library, and refuses a click that reaches the
/// window while a remote library shows.
pub(super) fn the_rows_follow_a_real_switch_of_the_library(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let Some(window) = open_on(ctx, &ui, "Sapphire") else {
        ctx.expect(
            false,
            "mr-links-window",
            "the Material Reference window did not open",
        );
        return;
    };
    let model = window.global::<MaterialReferenceModel>();
    let remote = ui.global::<RemoteWorkerModel>();

    // Set by hand, so that the switch has something to change.
    model.set_designs_linked(false);
    // The pick of the library that is shown changes nothing: leave it first.
    let _ = harness_support::browse_remote_library(&ui, "127.0.0.1:1");
    remote.invoke_switch_library_source(-1);
    let linked = ctx.wait_for(
        "the rows are linked again",
        Duration::from_secs(10),
        || model.get_designs_linked(),
    );
    ctx.expect(
        linked,
        "mr-links-follow-switch",
        "switching the library source did not link the design rows again",
    );

    remote.set_library_is_remote(true);
    let library = ui.global::<LibraryModel>();
    let before = (
        library.get_requested_entry_id(),
        library.get_selected_entry_id(),
    );
    let mark = harness_support::message_mark();
    model.invoke_design_clicked(7);
    pump(200);
    let after = (
        library.get_requested_entry_id(),
        library.get_selected_entry_id(),
    );
    ctx.expect(
        before == after,
        "mr-remote-design-not-asked",
        format!("a design click under a remote library moved the ids from {before:?} to {after:?}"),
    );
    let said: Vec<String> = harness_support::messages_since(mark)
        .into_iter()
        .filter(|message| message.window == "MaterialReferenceWindow")
        .map(|message| message.text)
        .collect();
    ctx.expect(
        said == [LOCAL_ONLY],
        "mr-remote-design-refused",
        format!("the window said {said:?}"),
    );
    // The next scenario starts on the local library.
    remote.set_library_is_remote(false);
}

/// Presses the enabled button `label`, the topmost when there are several. False without one.
fn press(ctx: &Ctx<'_>, label: &str) -> bool {
    let controls = ctx.app.main_view().controls();
    let button = controls.iter().rev().find(|control| {
        control.role == AccessibleRole::Button && control.enabled && control.label == label
    });
    let Some(button) = button else {
        return false;
    };
    button.handle.invoke_accessible_default_action();
    pump(200);
    true
}

/// Presses Save in the editor, confirms the question about a name that is taken, and waits for
/// the answer.
fn press_save(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    if !press(ctx, "Save") {
        return false;
    }
    let viewport = ui.global::<ViewportModel>();
    // Only a save over a stored material asks, once the library was read.
    if !ctx.wait_for("the save job answers", SETTLE, || !viewport.get_material_saving()) {
        return false;
    }
    pump(200);
    if !viewport.get_material_overwrite_asked().is_empty() && !press(ctx, "Overwrite") {
        return false;
    }
    let closed = ctx.wait_for("the save is answered", SETTLE, || {
        !viewport.get_material_saving() && !viewport.get_material_editor_open()
    });
    pump(200);
    closed
}

/// Stores [`OWN`] with zones, a pattern, gem data, one inclusion family and one saved color.
fn store_own_material(ctx: &mut Ctx<'_>, ui: &MainWindow, db: &Database) -> bool {
    let seeded = harness_support::seed_relative_zoned_material(OWN);
    if !ctx.expect(seeded.is_ok(), "own-seeded", format!("{seeded:?}"))
        || !ctx.expect(
            material_editor::open_on(ui, OWN),
            "own-editor",
            "the editor did not open on the own material",
        )
    {
        return false;
    }
    ui.global::<InclusionFamiliesModel>().invoke_add_family();
    let viewport = ui.global::<ViewportModel>();
    viewport.set_gem_data_mohs_from("7".into());
    viewport.set_gem_data_mohs_to("7.5".into());
    viewport.set_gem_data_care("Keep away from steam.".into());
    pump(300);
    let saved = press_save(ctx, ui);
    if !ctx.expect(saved, "own-saved", "the own material was not saved") {
        return false;
    }

    // A custom material has no color of its own to duplicate yet, so a copy of a built-in's
    // color is stored under its name.
    let colors = ui.global::<ColorVariantsModel>();
    colors.invoke_opened("Diamond".into());
    pump(200);
    let first = colors.get_rows().row_data(0).map(|row| row.key);
    colors.invoke_duplicate_requested(first.unwrap_or_default());
    let listed = || {
        db.load_color_variants_of_material("Diamond")
            .unwrap_or_default()
    };
    if !ctx.wait_for("a color of Diamond is stored", SETTLE, || listed().len() == 1) {
        return false;
    }
    let Some(mut color) = listed().into_iter().next() else {
        return false;
    };
    color.key = "user.own-tourmaline".into();
    color.material_name = OWN.into();
    color.label = "Own".into();
    ctx.expect(
        db.save_color_variant(&color).is_ok(),
        "own-color",
        "the color of the own material could not be stored",
    )
}

/// From the Material Reference to the stored row: the copy of a preset carries nothing of the
/// material the design uses.
pub(super) fn a_duplicated_preset_takes_nothing_from_the_designs_material(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let Ok(db) = Database::new(harness_support::database_path().to_str()) else {
        ctx.expect(false, "library", "the test library could not be opened");
        return;
    };
    if !store_own_material(ctx, &ui, &db) {
        return;
    }
    let applied = ui
        .global::<EditorModel>()
        .invoke_apply_named_material(OWN.into(), 0.0)
        == 0;
    pump(500);
    if !ctx.expect(applied, "own-applied", "the design did not take the own material") {
        return;
    }

    let Some(window) = open_on(ctx, &ui, "Sapphire") else {
        ctx.expect(false, "mr-duplicate-window", "the Material Reference did not open");
        return;
    };
    window
        .global::<MaterialReferenceModel>()
        .invoke_duplicate_as_custom("Sapphire".into());
    let viewport = ui.global::<ViewportModel>();
    let open = ctx.wait_for("the editor opens", SETTLE, || {
        viewport.get_material_editor_open()
    });
    if !ctx.expect(open, "duplicate-editor", "the Material Editor did not open") {
        return;
    }
    pump(300);
    let name = ctx
        .app
        .main_view()
        .controls()
        .iter()
        .find(|control| {
            control.role == AccessibleRole::TextInput && control.label == "Material Name"
        })
        .and_then(|control| control.handle.accessible_value());
    let mohs = viewport.get_gem_data_mohs_from();
    let care = viewport.get_gem_data_care();
    let families = ui.global::<InclusionFamiliesModel>().get_rows().row_count();
    ctx.expect(
        name.as_deref() == Some("Custom Sapphire") && mohs.is_empty() && care.is_empty() && families == 0,
        "duplicate-fields",
        format!("name {name:?}, Mohs {mohs:?}, care {care:?}, {families} inclusion families"),
    );
    let saved = press_save(ctx, &ui);
    if ctx.expect(saved, "duplicate-saved", "the copy was not saved") {
        check_copy_is_clean(ctx, &db);
    }
    ctx.check_health("duplicate of a preset");
}

/// From the Material Reference to the stored row: the copy of a gem keeps its specific
/// gravity, also where a preset template is loaded over the values.
pub(super) fn a_duplicated_gem_is_saved_with_its_weight(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let Ok(db) = Database::new(harness_support::database_path().to_str()) else {
        ctx.expect(false, "library", "the test library could not be opened");
        return;
    };
    let Some(window) = open_on(ctx, &ui, "Peridot") else {
        ctx.expect(false, "mr-weight-window", "the Material Reference did not open");
        return;
    };
    let viewport = ui.global::<ViewportModel>();
    for (gem, expected) in [("Peridot", 3.34_f32), ("Topaz", 3.53)] {
        window
            .global::<MaterialReferenceModel>()
            .invoke_duplicate_as_custom(gem.into());
        let open = ctx.wait_for("the editor opens", SETTLE, || {
            viewport.get_material_editor_open()
        });
        if !ctx.expect(open, "weight-editor", "the Material Editor did not open") {
            return;
        }
        pump(300);
        let saved = press_save(ctx, &ui);
        if !ctx.expect(saved, "weight-saved", "the copy was not saved") {
            return;
        }
        let stored = db
            .get_custom_material(&format!("Custom {gem}"))
            .ok()
            .flatten()
            .and_then(|row| row.specific_gravity);
        ctx.expect(
            stored.is_some_and(|weight| (weight - expected).abs() < 0.005),
            "duplicate-weight",
            format!("{gem}: the stored specific gravity is {stored:?}"),
        );
    }
    ctx.check_health("duplicate of a gem");
}

/// How long the library is held at the longest.
const HOLD_LIMIT: Duration = Duration::from_secs(20);

/// The wired list of designs: ignore one, take it back, and a range the editor stores.
pub(super) fn the_open_list_follows_the_library(ctx: &mut Ctx<'_>) {
    let designs = match ri_fixture::library_squares() {
        Ok(designs) => designs,
        Err(why) => {
            ctx.expect(false, "mr-list-fixtures", why);
            return;
        }
    };
    if !ctx.relaunch_with_library(&designs) {
        return;
    }
    show_edit_tab(ctx.app);
    let ui = ctx.app.ui().clone_strong();
    let library = ui.global::<LibraryModel>();
    let ids_for_fixtures = || {
        designs.iter().filter_map(|design| {
            let url = format!("local://{}", design.file_name);
            library.get_diagram_list().iter()
                .find(|row| row.row_url.as_str() == url && row.title.as_str() == design.title)
                .map(|row| row.id)
        }).collect::<Vec<_>>()
    };
    let listed = ctx.wait_for("the library lists the three compact cuts", SETTLE, || {
        ids_for_fixtures().len() == designs.len()
    });
    let ids = ids_for_fixtures();
    let Ok(db) = Database::new(harness_support::database_path().to_str()) else {
        ctx.expect(false, "library", "the test library could not be opened");
        return;
    };
    if !ctx.expect(listed, "mr-list-designs", format!("the library lists {ids:?}")) {
        return;
    }
    for &id in &ids[..2] {
        let stored = db.put_ri_range(&StoredRiRange {
            entry_id: i64::from(id),
            planes_hash: 0,
            threshold_version: i64::from(THRESHOLD_VERSION),
            n_low: Some(1.5),
            n_high: None,
            n0_e4: None,
        });
        if !ctx.expect(stored.is_ok(), "mr-list-range", format!("{stored:?}")) {
            return;
        }
    }
    let Some(window) = open_on(ctx, &ui, "Sapphire") else {
        ctx.expect(false, "mr-list-window", "the Material Reference did not open");
        return;
    };
    let model = window.global::<MaterialReferenceModel>();
    model.invoke_row_opened(model.get_selected());
    let rows = || model.get_design_rows().iter().map(|row| row.id).collect::<Vec<_>>();
    let shows_ranges_for = |expected: &[i32]| {
        let shown = rows();
        shown.len() == expected.len() && expected.iter().all(|id| shown.contains(id))
    };
    if !ctx.wait_for("the two measured designs work", SETTLE, || shows_ranges_for(&ids[..2])) {
        return;
    }
    library.invoke_toggle_ignored(ids[0]);
    if !ctx.wait_for("the ignored design leaves", SETTLE, || rows() == [ids[1]]) {
        return;
    }
    if let Err(why) = reveal_ignored_design(ctx, &ui, ids[0]) {
        ctx.expect(false, "mr-show-ignored", why);
        return;
    }
    if !ctx.expect(rows() == [ids[1]], "mr-list-ignored", format!("rows {:?}", rows())) {
        return;
    }
    library.invoke_toggle_ignored(ids[0]);
    if !ctx.wait_for("the same design comes back", SETTLE, || shows_ranges_for(&ids[..2])) {
        return;
    }

    // Selecting a clean local row opens it after its detail commits and the selection rests.
    // Wait for that path to settle rather than issuing a second Load against the pending detail.
    let third = ids[2];
    let absent = db.ri_range(i64::from(third));
    if !ctx.expect(matches!(&absent, Ok(None)), "mr-list-third-untraced", format!("{absent:?}")) {
        return;
    }
    observe_third_range(ctx, &ui, &db, third, &designs[2], &model, || {
        shows_ranges_for(&ids[..3])
    });
    ctx.check_health("the list of designs follows the library");
}

/// The selected local row must get its own measured range and appear in Sapphire's list.
fn observe_third_range(
    ctx: &mut Ctx<'_>,
    ui: &MainWindow,
    db: &Database,
    id: i32,
    source: &FixtureDesign,
    reference: &MaterialReferenceModel<'_>,
    appears_in_reference: impl Fn() -> bool,
) {
    let library = ui.global::<LibraryModel>();
    let editor = ui.global::<EditorModel>();
    let entry = i64::from(id);
    let mark = harness_support::message_mark();
    library.invoke_select_diagram(id);
    if !ctx.wait_for("the third design opens and solves", SETTLE, || {
        library.get_selected_entry_id() == id
            && harness_source_entry_id() == Some(entry)
            && editor.get_solve_state() == SolverState::Solved
    }) {
        ctx.expect(false, "mr-list-third-open-stage", format!(
            "selected {}, source {:?}; {}",
            library.get_selected_entry_id(), harness_source_entry_id(), ri_fixture::stages(ui),
        ));
        return;
    }
    let shown = ctx.wait_for("the editor stores the third design's range", SETTLE, appears_in_reference);
    let stored = db.ri_range(entry);
    let verified = match &stored {
        Ok(Some(row)) => check_third_range(row, id, source, reference),
        Ok(None) => Err("the selected row has no stored range".to_owned()),
        Err(why) => Err(why.to_string()),
    };
    ctx.expect(shown && verified.is_ok(), "mr-list-third-range-stage", format!(
        "stored {stored:?}, verification {verified:?}; {}; messages {:?}",
        ri_fixture::stages(ui), harness_support::messages_since(mark),
    ));
}

fn check_third_range(
    row: &StoredRiRange,
    id: i32,
    source: &FixtureDesign,
    reference: &MaterialReferenceModel<'_>,
) -> Result<(), String> {
    let live = harness_support::editor_design().ok_or("the editor has no design")?;
    let (stone, sapphire_ri) = ri_fixture::checked_library_stone(&live, source)?;
    let hash = i64::from_ne_bytes(stored_key(stone.finished()).to_ne_bytes());
    let index = n0_key(sapphire_ri);
    if row.entry_id != i64::from(id) || row.threshold_version != i64::from(THRESHOLD_VERSION)
        || row.planes_hash != hash || row.n0_e4 != Some(index)
    {
        return Err(format!("expected row {id}, version {THRESHOLD_VERSION}, hash {hash}, index {index}"));
    }
    let low = row.n_low.filter(|low| (GRID_FIRST_N..=sapphire_ri).contains(low))
        .ok_or("the low bound must be finite and include Sapphire")?;
    if row.n_high.is_some_and(|high| !(sapphire_ri..=GRID_LAST_N).contains(&high)) {
        return Err(format!("the trace's high bound {:?} excludes its own index", row.n_high));
    }
    let statement = RiStatement {
        low,
        high: if HIGH_BOUND_CALIBRATED { row.n_high } else { None },
        source: RiSource::Estimate,
    };
    let expected = format!("RI {} (estimate)", range_text(&statement));
    let shown = reference.get_design_rows().iter().find(|displayed| displayed.id == id)
        .ok_or("the exact ID is absent from the reference list")?;
    if shown.title.as_str() != source.title || shown.range.as_str() != expected {
        return Err(format!("row {id} displays {:?}, {:?}; expected {:?}, {expected:?}",
            shown.title, shown.range, source.title));
    }
    Ok(())
}

/// Makes the ignored row reachable for its real take-back action.
fn reveal_ignored_design(ctx: &mut Ctx<'_>, ui: &MainWindow, id: i32) -> Result<(), String> {
    // At 1800px the Advanced Filters popover shows the toggle below the range controls.
    ctx.app.set_size(DEFAULT_SIZE.0, 1800);
    ensure_library_open(ctx);
    let filters = driving::press(ctx.app, Control::named("Filters"))?;
    let shown = ctx.app.main_view().has("Advanced Filters");
    filters.judge(shown);
    if !shown {
        return Err("Filters did not open the Advanced Filters popover".into());
    }
    let toggle = driving::press(ctx.app, Control::named("Show Ignored Designs"))?;
    let library = ui.global::<LibraryModel>();
    let listed = crate::support::reach("the library lists the exact ignored row", SETTLE, || {
        library.get_show_ignored()
            && library.get_diagram_list().iter().any(|row| row.id == id && row.ignored)
    });
    toggle.drives("LibraryModel.filters_changed").judge(listed.is_ok());
    let close = driving::press(ctx.app, Control::named("Close the Filters"))?;
    let closed = !ctx.app.main_view().has("Advanced Filters");
    close.judge(closed);
    if !closed {
        return Err("the Advanced Filters popover stayed open".into());
    }
    listed
}

/// The page is built off the window thread, and an edit builds no more than it changed.
pub(super) fn the_page_is_built_while_the_library_is_held(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    let solved = ctx.wait_for("the first solve ends", SETTLE, || !editor.get_solve_running());
    ctx.expect(solved, "mr-page-solve", "the first solve did not end");
    let Some(window) = open_on(ctx, &ui, "Sapphire") else {
        ctx.expect(false, "mr-page-window", "the Material Reference did not open");
        return;
    };
    let model = window.global::<MaterialReferenceModel>();
    let Some(hold) = harness_support::hold_design_library(HOLD_LIMIT) else {
        ctx.expect(false, "library-hold", "the design library could not be held");
        return;
    };
    let _ = harness_support::take_window_thread_work();
    model.invoke_row_opened(model.get_selected());
    let marker = event_loop_marker(ctx);
    let work = harness_support::take_window_thread_work();
    let shown = ctx.wait_for("the page shows", SETTLE, || model.get_page() == 1);
    ctx.expect(
        marker && shown && work.is_empty() && hold.still_held(),
        "mr-page-held",
        format!("marker {marker}, shown {shown}, window thread work {work:?}"),
    );
    drop(hold);
    pump(500);

    let counts = || harness_support::material_reference_work().unwrap_or_default();
    let (_, pages, weights) = counts();
    let weight = model.get_weight_design();
    editor.invoke_nudge_angle(0, 0.5);
    let moved = ctx.wait_for("the weight follows the angle", SETTLE, || {
        !editor.get_solve_running() && model.get_weight_design() != weight
    });
    ctx.expect(
        moved && counts().1 == pages && counts().2 > weights,
        "mr-page-angle",
        format!("moved {moved}, counts {:?}", counts()),
    );
    editor.invoke_commit_stone_width("8".into());
    let rebuilt = ctx.wait_for("the page follows the width", SETTLE, || counts().1 > pages);
    pump(500);
    ctx.expect(
        rebuilt && counts().1 == pages + 1,
        "mr-page-width",
        format!("rebuilt {rebuilt}, counts {:?}", counts()),
    );
    ctx.check_health("the details page follows the design");
}

/// Opens the window on the material of the last table row, which lies below the visible part
/// of the list. The window is hidden in between, so the second opening is by name.
fn open_on_last_row(ctx: &mut Ctx<'_>, ui: &MainWindow) -> Option<(MaterialReferenceWindow, String)> {
    let first = open_on(ctx, ui, "Diamond")?;
    let rows = first.global::<MaterialReferenceModel>().get_rows();
    let last = rows
        .row_data(rows.row_count().checked_sub(1)?)?
        .name
        .to_string();
    press_escape(first.window());
    let window = open_on(ctx, ui, &last)?;
    Some((window, last))
}

/// Whether the table shows the row of `material`: a row out of sight has no element.
fn row_is_shown(window: &MaterialReferenceWindow, material: &str) -> bool {
    let start = format!("{material}, ");
    window_view(window)
        .labels()
        .iter()
        .any(|label| label.starts_with(&start))
}

/// The way to the details and back through "All Materials" keeps the place in the table.
pub(super) fn all_materials_returns_to_the_same_place(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let Some((window, last)) = open_on_last_row(ctx, &ui) else {
        ctx.expect(false, "mr-place-window", "the Material Reference did not open");
        return;
    };
    let model = window.global::<MaterialReferenceModel>();
    let place = model.get_table_offset();
    model.invoke_row_opened(model.get_selected());
    let shown = ctx.wait_for("the page shows", SETTLE, || model.get_page() == 1);
    if !ctx.expect(shown, "mr-place-page", "the details page did not show") {
        return;
    }
    pump(300);
    let button = in_reference(Control::named("All Materials"));
    let credit = ctx.press_or_drive(button, |_| model.invoke_back());
    pump(300);
    let returned = model.get_page() == 0;
    if let Some(credit) = credit {
        credit.drives("MaterialReferenceModel.back").judge(returned);
    }
    ctx.expect(
        returned,
        "mr-place-back",
        "All Materials did not return to the table",
    );
    let back = model.get_table_offset();
    ctx.expect(
        place < 0.0 && (back - place).abs() < 0.5 && row_is_shown(&window, &last),
        "mr-place-kept",
        format!("the table was at {place} and returned to {back}"),
    );
    ctx.check_health("the table after All Materials");
}

/// A window opened on a material far down the table shows its row.
pub(super) fn the_chosen_material_is_in_view_when_the_window_opens(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let Some((window, last)) = open_on_last_row(ctx, &ui) else {
        ctx.expect(false, "mr-view-window", "the Material Reference did not open");
        return;
    };
    let offset = window.global::<MaterialReferenceModel>().get_table_offset();
    ctx.expect(
        offset < 0.0 && row_is_shown(&window, &last),
        "mr-view-row",
        format!("the row of {last:?} is out of sight, the table is at {offset}"),
    );
    ctx.check_health("the table opened on its last material");
}

/// Choose a row, open it with Enter, and close the window with Escape.
pub(super) fn escape_closes_the_material_reference_from_the_details(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let Some(window) = open_on(ctx, &ui, "Sapphire") else {
        ctx.expect(false, "mr-escape-window", "the Material Reference did not open");
        return;
    };
    let model = window.global::<MaterialReferenceModel>();
    press_key(window.window(), Key::Return);
    let shown = ctx.wait_for("Enter opens the details", SETTLE, || model.get_page() == 1);
    if !ctx.expect(shown, "mr-escape-page", "Enter did not open the details page") {
        return;
    }
    pump(300);
    press_escape(window.window());
    ctx.expect(
        open_window().is_none(),
        "mr-escape-details",
        "Escape on the details page did not close the window",
    );
    ctx.check_health("Material Reference closed from the details");
}

/// Clicks the middle of the row of the color variant `label` with the pointer, which gives the
/// row the keyboard. False without such a row.
fn click_variant(window: &MaterialReferenceWindow, label: &str) -> bool {
    let view = window_view(window);
    let row = view.by_label(label).into_iter().find(|element| {
        element.accessible_role() == Some(AccessibleRole::RadioButton)
            && element.size().height > 0.0
    });
    let Some(row) = row else {
        return false;
    };
    let (origin, size) = (row.absolute_position(), row.size());
    let position = LogicalPosition::new(
        origin.x + size.width / 2.0,
        origin.y + size.height / 2.0,
    );
    let button = PointerEventButton::Left;
    let target = window.window();
    target.dispatch_event(WindowEvent::PointerMoved { position });
    target.dispatch_event(WindowEvent::PointerPressed { position, button });
    target.dispatch_event(WindowEvent::PointerReleased { position, button });
    pump(300);
    true
}

/// Stores a saved color of Sapphire, as the main window would.
fn save_sapphire_color(db: &Database, key: &str, label: &str) -> Result<(), String> {
    let absorption = AbsorptionTensor::uniaxial(
        vec![AbsorptionBand::new(420.0, 40.0, 0.1)],
        vec![AbsorptionBand::new(480.0, 40.0, 0.1)],
    );
    db.save_color_variant(&MaterialColorVariantRow {
        key: key.into(),
        material_name: "Sapphire".into(),
        label: label.into(),
        version: 1,
        variant_json: serde_json::json!({
            "unit": "per_mm", "reference_path_mm": 7.0,
            "absorption": VariantTensorRows::from_tensor(&absorption),
        })
        .to_string(),
        created_utc: String::new(),
        updated_utc: String::new(),
    })
    .map_err(|error| format!("{error:#}"))
}

/// A color saved in the main window while the page is open leaves the keyboard on its row.
pub(super) fn a_color_saved_meanwhile_does_not_shift_the_choice(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let Ok(db) = Database::new(harness_support::database_path().to_str()) else {
        ctx.expect(false, "library", "the test library could not be opened");
        return;
    };
    // Saved colors are listed by label after the built-in ones, so a color saved later can
    // only move another saved row.
    let held = save_sapphire_color(&db, "user.z-held", "Z Held");
    if !ctx.expect(held.is_ok(), "mr-color-held", format!("{held:?}")) {
        return;
    }
    let Some(window) = open_on(ctx, &ui, "Sapphire") else {
        ctx.expect(false, "mr-color-window", "the Material Reference did not open");
        return;
    };
    // Tall enough for the whole page, so that the last row is in sight.
    window
        .window()
        .set_size(LogicalSize::new(1180.0, 2400.0));
    let model = window.global::<MaterialReferenceModel>();
    model.invoke_row_opened(model.get_selected());
    let shown = ctx.wait_for("the page shows", SETTLE, || model.get_page() == 1);
    if !ctx.expect(shown, "mr-color-page", "the details page did not show") {
        return;
    }
    pump(300);
    let count = model.get_variant_rows().row_count();
    let Some(last) = count
        .checked_sub(1)
        .and_then(|row| model.get_variant_rows().row_data(row))
    else {
        ctx.expect(false, "mr-color-rows", "the page lists no color");
        return;
    };
    if !ctx.expect(
        last.key == "user.z-held" && click_variant(&window, last.label.as_str()),
        "mr-color-click",
        format!("no saved row to click, the last one is {:?}", last.label),
    ) {
        return;
    }

    let saved = save_sapphire_color(&db, "user.meanwhile", "A Meanwhile");
    if !ctx.expect(saved.is_ok(), "mr-color-saved", format!("{saved:?}")) {
        return;
    }
    harness_support::material_reference_materials_changed();
    let listed = ctx.wait_for("the saved color is listed", SETTLE, || {
        model.get_variant_rows().row_count() == count + 1
    });
    ctx.expect(listed, "mr-color-listed", "the saved color did not arrive");
    // Another row is shown, so that Return on the focused row has something to choose.
    let other = model.get_variant_rows().row_data(0).map(|row| row.key);
    model.invoke_variant_selected(other.unwrap_or_default());
    pump(500);
    press_key(window.window(), Key::Return);
    let back = ctx.wait_for("Return chooses the row again", SETTLE, || {
        model.get_selected_variant() == last.key
    });
    ctx.expect(
        back,
        "mr-color-keyboard",
        format!(
            "Return on the row chose {:?}, not {:?}",
            model.get_selected_variant(),
            last.key
        ),
    );
    ctx.check_health("a color saved while the page is open");
}

/// The stored row of the copy and what hangs on it.
fn check_copy_is_clean(ctx: &mut Ctx<'_>, db: &Database) {
    let copy = "Custom Sapphire";
    let row = db.get_custom_material(copy).ok().flatten();
    let clean_row = row.as_ref().is_some_and(|row| {
        row.gem_data_json.as_deref().is_none_or(str::is_empty)
            && row.inclusion_families_json.is_none()
            && row.structure_json.is_none()
    });
    ctx.expect(clean_row, "duplicate-row", format!("the stored row is {row:?}"));
    let zoned = !matches!(db.load_material_zoning(copy), Ok(None));
    let patterned = !matches!(db.load_material_pattern(copy), Ok(None));
    let colors = db
        .load_color_variants_of_material(copy)
        .unwrap_or_default()
        .len();
    ctx.expect(
        !zoned && !patterned && colors == 0,
        "duplicate-side-rows",
        format!("zones {zoned}, pattern {patterned}, {colors} saved color(s)"),
    );
}
