//! Scenarios: a design's own material data on the desktop, through variants and the Material
//! Editor.
//!
//! What a material holds is read back from a Save As of the design (the file carries the data
//! in use). The index a compare window's picture is traced with cannot be read from the
//! harness; the picture compare is checked by the window opening without the document taking the
//! variant's material.

mod built_in_zones;
mod damaged_start;
mod design_name;
mod held_save;
mod zoned_tick;

use super::{
    Scenario,
    editor::{Card, expect_template_replacement, show_edit_tab, template_design},
    existing_install,
    files::save_as,
};
use crate::support::{
    Ctx,
    app::{pump, wait_until},
    driving,
    effects::Credit,
    material_editor::{Values, open_on_design, save_new},
};
use pleochroma_cut::{
    EditorModel, LibraryModel, MainWindow, VariantsModel, ViewportModel,
    harness_routes::control::Control, harness_support,
};
use pleochroma_cut_core::{
    material::pattern::{
        ColorPattern, PatternAxis, TemplateId, encode_pattern, template as pattern_template,
    },
    native::{CustomMaterialSnapshot, DesignExtras, design_from_str, design_to_string},
};
use pleochroma_editor::color_pattern::records::uniform_pattern_from_bands;
use pleochroma_vault::db::sqlite::Database;
use slint::{ComponentHandle, Model};
use std::{fs, path::Path, time::Duration};

/// The library material the variant is saved in.
const PROBE: &str = "Trace Probe";
/// The material a design file carries, held by no library.
const CARRIED: &str = "Carried Probe";
/// The name the design selects [`CARRIED`] by.
const CARRIED_SELECTED: &str = "Carried Probe (from design file)";
/// The own material of a second design file.
const SECOND: &str = "Carried Other";
/// How long a library action may take.
const SETTLE: Duration = Duration::from_secs(30);
/// The component whose buttons the scenarios press.
const EDITOR: &str = "MaterialEditorDialog";

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "variants_keep_their_material_data",
            seed: existing_install,
            run: variant_keeps_its_data,
        },
        Scenario {
            name: "library_and_disk_open_keep_their_own_materials",
            seed: existing_install,
            run: library_and_disk_open_keep_their_own_materials,
        },
        Scenario {
            name: "a_name_of_the_open_design_is_refused_in_the_field",
            seed: existing_install,
            run: design_name::a_name_of_the_open_design_is_refused_in_the_field,
        },
        Scenario {
            name: "material_editor_copies_a_files_material",
            seed: existing_install,
            run: editor_copies_a_files_material,
        },
        Scenario {
            name: "material_editor_copies_a_files_bicolor_material",
            seed: existing_install,
            run: editor_copies_a_files_bicolor_material,
        },
        Scenario {
            name: "material_editor_reads_the_second_designs_material",
            seed: existing_install,
            run: editor_reads_the_second_designs_material,
        },
        Scenario {
            name: "the_material_editor_saves_while_the_library_is_held",
            seed: existing_install,
            run: held_save::the_material_editor_saves_while_the_library_is_held,
        },
        Scenario {
            name: "a_ticked_zone_setting_asks_in_the_app",
            seed: existing_install,
            run: zoned_tick::a_ticked_zone_setting_asks_in_the_app,
        },
        Scenario {
            name: "a_copy_of_a_built_in_with_zones",
            seed: existing_install,
            run: built_in_zones::a_copy_of_a_built_in_with_zones,
        },
        Scenario {
            name: "a_template_does_not_inherit_the_zones_of_the_selection",
            seed: existing_install,
            run: built_in_zones::a_template_does_not_inherit_the_zones_of_the_selection,
        },
        Scenario {
            name: "the_start_says_that_a_material_is_damaged",
            seed: existing_install,
            run: damaged_start::the_start_says_that_a_material_is_damaged,
        },
    ]
}

/// A template design on screen.
fn template(ctx: &mut Ctx<'_>) -> Option<MainWindow> {
    show_edit_tab(ctx.app);
    template_design(ctx, Card::First).then(|| ctx.app.ui().clone_strong())
}

/// Opens the editor on the design's material. The dialog shows once the library was read off
/// the window thread.
fn open_editor(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    ctx.expect(
        open_on_design(ui),
        "editor-open",
        "the material editor did not open",
    )
}

/// Saves the isotropic library material `name` with index `ri` through the editor's callback.
fn save_material(ui: &MainWindow, name: &str, ri: f32) -> bool {
    let saved = request_material_save(ui, name, ri);
    pump(500);
    saved
}

fn request_material_save(ui: &MainWindow, name: &str, ri: f32) -> bool {
    let values = Values {
        ri,
        gravity: 3.5,
        ..Values::default()
    };
    save_new(ui, name, &values)
}

/// Waits until no save of the Material Editor is on its way.
fn saved_answer_is_there(ui: &MainWindow) -> bool {
    let viewport = ui.global::<ViewportModel>();
    wait_until(SETTLE, || !viewport.get_material_saving())
}

fn apply(ui: &MainWindow, name: &str) -> bool {
    let applied = ui
        .global::<EditorModel>()
        .invoke_apply_named_material(name.into(), 0.0)
        == 0;
    pump(500);
    applied
}

fn selected_name() -> Option<String> {
    harness_support::editor_design().and_then(|design| design.material.name)
}

/// The material name a Save As states and the data it carries.
fn carried_by_save(ctx: &mut Ctx<'_>, file: &str) -> Option<(String, f64, bool)> {
    let path = save_as(ctx, file)?;
    material_in_file(&path)
}

fn material_in_file(path: &Path) -> Option<(String, f64, bool)> {
    let loaded = design_from_str(&fs::read_to_string(path).ok()?).ok()?;
    let data = loaded.restorable_custom_material?;
    Some((
        loaded.design.material.name?,
        data.mean_ri,
        data.pattern.is_some(),
    ))
}

fn expect_saved(ctx: &mut Ctx<'_>, file: &str, name: &str, ri: f64, step: &str) -> bool {
    let found = carried_by_save(ctx, file);
    let held = found
        .as_ref()
        .is_some_and(|(held, index, _)| held == name && (index - ri).abs() < 1e-3);
    ctx.expect(
        held,
        "own-material-saved-data",
        format!("{step}: expected {name} at {ri}, the file has {found:?}"),
    )
}

/// Saves the open design as the variant `name` and returns the variant's key.
fn save_variant(ui: &MainWindow, name: &str) -> Option<slint::SharedString> {
    ui.global::<EditorModel>().set_inspector_tab(4);
    let variants = ui.global::<VariantsModel>();
    variants.set_view(1);
    variants.invoke_refresh();
    pump(300);
    variants.invoke_begin_save(-1);
    pump(50);
    variants.set_form_name(name.into());
    variants.invoke_submit_form();
    let listed = || variants.get_rows().iter().find(|row| row.name == name);
    wait_until(SETTLE, || !variants.get_busy() && listed().is_some());
    listed().map(|row| row.key)
}

/// Fails if a variant opens or compares on the library's material after the library changed,
/// or opening it changes the library's.
fn variant_keeps_its_data(ctx: &mut Ctx<'_>) {
    let Some(ui) = template(ctx) else {
        return;
    };
    let ready = save_material(&ui, PROBE, 1.70) && apply(&ui, PROBE);
    let key = ready.then(|| save_variant(&ui, "Base")).flatten();
    let changed = save_material(&ui, PROBE, 1.85);
    let Some(key) = key.filter(|_| changed) else {
        ctx.expect(
            false,
            "own-material-setup",
            format!(
                "no variant on the probe: saved and applied {ready}, changed {changed}, the \
                 design selects {:?}, {} variants listed",
                selected_name(),
                ui.global::<VariantsModel>().get_rows().row_count()
            ),
        );
        return;
    };
    let alias = format!("{PROBE} (from design file)");

    let variants = ui.global::<VariantsModel>();
    variants.set_compare_first(0);
    variants.set_compare_second(1);
    variants.invoke_compare_pictures();
    let shown = wait_until(SETTLE, || harness_support::compare_window().is_some());
    ctx.expect(
        shown && harness_support::render_material().is_some_and(|text| !text.contains(&alias)),
        "own-material-compare",
        format!("{:?}", harness_support::render_material()),
    );

    variants.invoke_open_variant(key);
    let opened = wait_until(SETTLE, || {
        selected_name().as_deref() == Some(alias.as_str())
    });
    ctx.expect(
        opened,
        "own-material-open",
        format!("the design selects {:?}", selected_name()),
    );
    expect_saved(ctx, "variant.psdd", PROBE, 1.70, "the opened variant");
    ctx.expect(
        apply(&ui, PROBE),
        "own-material-library",
        "the library's material cannot be applied",
    );
    expect_saved(ctx, "library.psdd", PROBE, 1.85, "the library's material");
    ctx.check_health("variant with its own material data");
}

/// Loads the saved design after changing its library material, then opens the original file.
fn library_and_disk_open_keep_their_own_materials(ctx: &mut Ctx<'_>) {
    const TITLE: &str = "Material precedence probe";
    const ORIGINAL: &str = "trace-probe-original.psdd";

    let Some(ui) = template(ctx) else { return };
    let editor = ui.global::<EditorModel>();
    let db_path = harness_support::database_path();
    let Ok(db) = Database::open_read_only(&db_path.to_string_lossy()) else {
        ctx.expect(
            false,
            "material-library-read",
            "The test library could not be opened.",
        );
        return;
    };
    editor.invoke_commit_design_title(TITLE.into());
    if !ctx.wait_for("the probe design has its own title", SETTLE, || {
        editor.get_design_title() == TITLE
    }) || !set_library_probe(ctx, &ui, &db, 1.70)
    {
        return;
    }
    let applied = editor.invoke_apply_named_material(PROBE.into(), 0.0) == 0;
    if !ctx.expect(
        applied,
        "material-selected",
        "The design could not take the original material.",
    ) || !ctx.wait_for("the probe material is selected", SETTLE, || {
        selected_name().as_deref() == Some(PROBE)
    }) {
        return;
    }
    let Some(original) = save_as(ctx, ORIGINAL) else {
        return;
    };
    if !check_original_material(ctx, &original)
        || !set_library_probe(ctx, &ui, &db, 1.80)
        || !check_original_material(ctx, &original)
        || !expect_template_replacement(ctx, Card::Last, "template-replaced")
        || !ctx.wait_for("a different design is open", SETTLE, || {
            editor.get_design_title() != TITLE
        })
        || !select_probe(ctx, &ui, &db, TITLE, ORIGINAL)
    {
        return;
    }

    editor.invoke_load_selected();
    let loaded = || {
        editor.get_design_title() == TITLE
            && selected_name().as_deref() == Some(PROBE)
            && ui.global::<ViewportModel>().get_shows_editor_design()
    };
    if finish_probe_open(
        ctx,
        &ui,
        "Load Selected opens the probe on its library material",
        loaded,
    ) {
        expect_saved(
            ctx,
            "trace-probe-library.psdd",
            PROBE,
            1.80,
            "Load Selected",
        );
    }
    check_original_material(ctx, &original);

    harness_support::queue_picker_path(original.clone());
    editor.invoke_open_native();
    let alias = format!("{PROBE} (from design file)");
    if finish_probe_open(
        ctx,
        &ui,
        "Open restores the probe's original material",
        || editor.get_design_title() == TITLE && selected_name().as_deref() == Some(alias.as_str()),
    ) {
        expect_saved(ctx, "trace-probe-disk.psdd", PROBE, 1.70, "Open");
    }
    check_original_material(ctx, &original);
    ctx.check_health("opening a library design and its original file");
}

fn set_library_probe(ctx: &mut Ctx<'_>, ui: &MainWindow, db: &Database, ri: f32) -> bool {
    ctx.expect(
        request_material_save(ui, PROBE, ri),
        "material-library-save",
        format!("The library would not save the probe at {ri:.2}."),
    ) && ctx.wait_for("the new material index is stored", SETTLE, || {
        db.get_custom_material(PROBE)
            .ok()
            .flatten()
            .is_some_and(|row| (row.refractive_index - ri).abs() < 1e-3)
    })
}

fn check_original_material(ctx: &mut Ctx<'_>, path: &Path) -> bool {
    let found = material_in_file(path);
    ctx.expect(
        found
            .as_ref()
            .is_some_and(|(name, ri, _)| name == PROBE && (ri - 1.70).abs() < 1e-3),
        "original-material-saved",
        format!("Expected the original disk file to carry {PROBE} at 1.70, found {found:?}."),
    )
}

fn select_probe(
    ctx: &mut Ctx<'_>,
    ui: &MainWindow,
    db: &Database,
    title: &str,
    file: &str,
) -> bool {
    let library = ui.global::<LibraryModel>();
    library.invoke_filters_changed();
    let matching = || {
        library
            .get_diagram_list()
            .iter()
            .filter(|row| row.title == title)
            .collect::<Vec<_>>()
    };
    if !ctx.wait_for("the probe design appears in the library", SETTLE, || {
        !matching().is_empty()
    }) {
        return false;
    }
    let rows = matching();
    let [row] = rows.as_slice() else {
        return ctx.expect(
            false,
            "material-library-row",
            format!("Expected one probe design, found {}.", rows.len()),
        );
    };
    let attached = db
        .get_diagram_full(i64::from(row.id))
        .ok()
        .flatten()
        .and_then(|record| {
            record
                .attached_files
                .into_iter()
                .find(|attachment| attachment.name == file)
        })
        .and_then(|attachment| String::from_utf8(attachment.content).ok())
        .and_then(|text| design_from_str(&text).ok());
    if !ctx.expect(
        attached.is_some_and(|loaded| {
            loaded.design.material.name.as_deref() == Some(PROBE)
                && loaded
                    .restorable_custom_material
                    .is_some_and(|data| (data.mean_ri - 1.70).abs() < 1e-3)
        }),
        "material-library-attachment",
        format!("The probe row did not hold {file} with its original material."),
    ) {
        return false;
    }
    library.invoke_select_diagram(row.id);
    ctx.wait_for(
        "the probe design is the committed selection",
        SETTLE,
        || {
            library.get_current_detail().id == row.id
                && library
                    .get_current_files()
                    .iter()
                    .any(|attachment| attachment.name == file)
        },
    )
}

fn finish_probe_open(
    ctx: &mut Ctx<'_>,
    ui: &MainWindow,
    label: &str,
    opened: impl Fn() -> bool,
) -> bool {
    let editor = ui.global::<EditorModel>();
    if !ctx.wait_for(label, SETTLE, || {
        editor.get_unsaved_dialog_open() || opened()
    }) {
        return false;
    }
    if editor.get_unsaved_dialog_open() {
        editor.invoke_unsaved_dialog_discard();
    }
    ctx.wait_for(label, SETTLE, opened)
}

/// Writes the open design with the data of a material `native` of index `ri` and a pattern,
/// and opens it.
fn open_carried_design(ctx: &Ctx<'_>, ui: &MainWindow, native: &str, ri: f64) -> bool {
    let pattern = uniform_pattern_from_bands(vec![[520.0, 40.0, 0.2]], 7.0);
    open_patterned_design(ctx, ui, native, ri, &pattern)
}

/// [`open_carried_design`] with the pattern `pattern`.
fn open_patterned_design(
    ctx: &Ctx<'_>,
    ui: &MainWindow,
    native: &str,
    ri: f64,
    pattern: &ColorPattern,
) -> bool {
    let Some(mut design) = harness_support::editor_design() else {
        return false;
    };
    design.material.name = Some(native.to_owned());
    design.material.refractive_index_override = None;
    let mut snapshot = CustomMaterialSnapshot::new(ri, 0.017, 0.0, None, "Cubic", "Isotropic");
    snapshot.pattern = encode_pattern(pattern).ok();
    let extras = DesignExtras {
        custom_material: Some(&snapshot),
        ..DesignExtras::default()
    };
    let path = ctx.scratch_file(&format!("{native}.psdd"));
    let written =
        design_to_string(&design, None, &extras).is_ok_and(|text| fs::write(&path, text).is_ok());
    if !written {
        return false;
    }
    harness_support::queue_picker_path(path);
    let editor = ui.global::<EditorModel>();
    editor.invoke_open_native();
    pump(150);
    if editor.get_unsaved_dialog_open() {
        editor.invoke_unsaved_dialog_discard();
        pump(150);
    }
    let selected = format!("{native} (from design file)");
    let opened = wait_until(SETTLE, || {
        selected_name().as_deref() == Some(selected.as_str())
    });
    pump(500);
    opened
}

/// Presses the button labelled `label` inside `component`; a missing one is a finding. The
/// caller says whether the press had its effect.
fn press_in(ctx: &mut Ctx<'_>, component: &str, label: &str) -> Option<Credit> {
    match driving::press(ctx.app, Control::named(label).inside_component(component)) {
        Ok(credit) => {
            pump(250);
            Some(credit)
        }
        Err(why) => {
            ctx.expect(false, "control-missing", why);
            None
        }
    }
}

/// The Material Editor's name field.
fn name_field(ctx: &Ctx<'_>) -> Option<String> {
    ctx.app
        .main_view()
        .root
        .query_descendants()
        .match_accessible_label("Material Name")
        .find_first()
        .and_then(|field| field.accessible_value())
        .map(|value| value.to_string())
}

/// Fails if the editor on a file's material does not open a new material of its name, loses
/// its index or pattern on Save, or replaces the document's own material.
fn editor_copies_a_files_material(ctx: &mut Ctx<'_>) {
    let Some(ui) = template(ctx) else {
        return;
    };
    let opened = open_carried_design(ctx, &ui, CARRIED, 1.768);
    if !ctx.expect(
        opened,
        "own-material-setup",
        "the design with its own material did not open",
    ) {
        return;
    }
    let viewport = ui.global::<ViewportModel>();
    if !open_editor(ctx, &ui) {
        return;
    }
    let name = name_field(ctx);
    ctx.expect(
        name.as_deref() == Some(CARRIED),
        "own-material-editor-name",
        format!("the name field holds {name:?}"),
    );
    // A new material counts as edited: Cancel asks before it closes.
    match driving::press(ctx.app, Control::named("Cancel").inside_component(EDITOR)) {
        Ok(cancel) => match driving::press(ctx.app, Control::named("Discard")) {
            Ok(discard) => {
                cancel.verified();
                let closed = !viewport.get_material_editor_open();
                discard.judge(closed);
                ctx.expect(
                    closed,
                    "own-material-editor-discarded",
                    "Discard left the editor open",
                );
            }
            Err(why) => {
                cancel.failed();
                ctx.expect(
                    false,
                    "own-material-editor-new",
                    format!("Cancel did not ask before it closed a new material: {why}"),
                );
            }
        },
        Err(why) => {
            ctx.expect(false, "control-missing", why);
        }
    }
    pump(300);
    if !open_editor(ctx, &ui) {
        return;
    }
    let save = press_in(ctx, EDITOR, "Save");
    saved_answer_is_there(&ui);
    viewport.set_material_editor_open(false);
    pump(500);

    ctx.expect(
        selected_name().as_deref() == Some(CARRIED_SELECTED)
            && harness_support::render_material()
                .is_some_and(|text| text.contains(CARRIED_SELECTED)),
        "own-material-kept",
        format!("the design selects {:?}", selected_name()),
    );
    // The library now holds the copy: a design on it is saved with the file's data.
    let applied = apply(&ui, CARRIED);
    ctx.expect(
        applied,
        "own-material-record",
        "no library material was saved",
    );
    if let Some(credit) = save {
        credit.judge(applied);
    }
    let found = carried_by_save(ctx, "copy.psdd");
    ctx.expect(
        found.as_ref().is_some_and(|(held, index, patterned)| {
            held == CARRIED && (index - 1.768).abs() < 1e-3 && *patterned
        }),
        "own-material-record-data",
        format!("{found:?}"),
    );
    ctx.check_health("material editor on a file's material");
}

/// Fails if the library copy of a file's bicolor material loses its zones.
fn editor_copies_a_files_bicolor_material(ctx: &mut Ctx<'_>) {
    let Some(ui) = template(ctx) else {
        return;
    };
    let mut pattern = pattern_template(TemplateId::Bicolor, PatternAxis::TABLE_NORMAL);
    for at in pattern.unsolved_colors() {
        if !pattern.set_color_bands(at, vec![[520.0, 40.0, 0.2]]) {
            ctx.expect(
                false,
                "own-material-setup",
                "the pattern colors could not be set",
            );
            return;
        }
    }
    if !ctx.expect(
        open_patterned_design(ctx, &ui, CARRIED, 1.768, &pattern),
        "own-material-setup",
        "the design with its own material did not open",
    ) {
        return;
    }
    let viewport = ui.global::<ViewportModel>();
    if !open_editor(ctx, &ui) {
        return;
    }
    let save = press_in(ctx, EDITOR, "Save & Apply");
    let saved = save.is_some() && saved_answer_is_there(&ui);
    viewport.set_material_editor_open(false);
    pump(500);
    let zoned = Database::new(harness_support::database_path().to_str())
        .is_ok_and(|db| matches!(db.load_material_zoning(CARRIED), Ok(Some(_))));
    let copied = saved && zoned && selected_name().as_deref() == Some(CARRIED);
    if let Some(credit) = save {
        credit.judge(copied);
    }
    ctx.expect(
        copied,
        "own-material-copy-zones",
        format!(
            "saved {saved}, zones {zoned}, the design selects {:?}",
            selected_name()
        ),
    );
    ctx.check_health("material editor on a file's bicolor material");
}

/// Fails if the editor, opened on a second design whose own material stands at the same place
/// in the material list as the first one's, still holds the first one's values.
fn editor_reads_the_second_designs_material(ctx: &mut Ctx<'_>) {
    let Some(ui) = template(ctx) else {
        return;
    };
    let viewport = ui.global::<ViewportModel>();
    let first = open_carried_design(ctx, &ui, CARRIED, 1.768);
    let first_place = viewport.get_selected_material_index();
    if !open_editor(ctx, &ui) {
        return;
    }
    let first_name = name_field(ctx);
    viewport.set_material_editor_open(false);
    pump(300);
    let second = open_carried_design(ctx, &ui, SECOND, 1.65);
    let second_place = viewport.get_selected_material_index();
    if !ctx.expect(
        first && second && first_name.as_deref() == Some(CARRIED) && first_place == second_place,
        "own-material-setup",
        format!("opened {first}/{second}, places {first_place}/{second_place}, {first_name:?}"),
    ) {
        return;
    }
    if !open_editor(ctx, &ui) {
        return;
    }
    let name = name_field(ctx);
    ctx.expect(
        name.as_deref() == Some(SECOND),
        "own-material-editor-second-name",
        format!("the name field holds {name:?}"),
    );
    // The dialog's index is read from the record its Save creates.
    let save = press_in(ctx, EDITOR, "Save");
    let saved = save.is_some() && saved_answer_is_there(&ui);
    viewport.set_material_editor_open(false);
    pump(500);
    let recorded = saved && apply(&ui, SECOND);
    ctx.expect(
        recorded,
        "own-material-record",
        "no library material of the second name was saved",
    );
    if let Some(credit) = save {
        credit.judge(recorded);
    }
    expect_saved(ctx, "second.psdd", SECOND, 1.65, "the second design's copy");
    ctx.check_health("material editor on a second design's material");
}
