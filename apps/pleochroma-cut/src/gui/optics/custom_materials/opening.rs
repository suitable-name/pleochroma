//! Opening the Material Editor: what it reads off the window thread, what the answer does and
//! how the dialog's fields are filled before the dialog shows.

use super::{
    GemDataForm,
    carried::carried_start,
    color_outdated, crystal_axis, inclusions,
    save::record_of,
    selected_material_name,
    transaction::{DraftRevision, EditorSource, fills_from_built_in, source_of},
    validation::validate_stored_material,
};
use crate::{
    MainWindow, ViewportModel,
    bridge::render_thread::RenderContext,
    gui::{
        color_pattern::{StoredSection, read_section},
        editor::native_io,
        messages::MessageKind,
        optics::{
            dialog_color::DialogColor, dispersion_editor::push_prefill,
            draft_session::DraftSession,
        },
        render::stone_width::shown_width,
        rough_colour::material_zones::push_zone_section,
        show_toast, vault_desk,
    },
};
use pleochroma_cut_core::{material::ColorMode, native::dispersion_model_from_json};
use pleochroma_editor::{
    embedded_material::EmbeddedMaterial,
    lch_color::shown_stone_width_mm,
    material_editor::{
        CUSTOM_KEEP_COLOR_INDEX, KeptFrom, carried_copy_name, dispersion::prefill_for, prefill,
    },
};
use pleochroma_vault::{db::sqlite::Database, model::material::CustomMaterialRow};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use std::sync::{Arc, Mutex};

/// What the cutter asked the editor to open on. All fields empty: the design's material.
pub(super) struct OpenRequest {
    /// The material to open on.
    source: String,
    /// The name of a new material that starts from the source's values.
    new_name: String,
    /// Whether the source opens as a copy under another name.
    as_copy: bool,
    /// The preset to load over the values once the dialog is built.
    template: String,
}

/// What the worker read. `known`: the name is a saved, a built-in or the open design's own
/// material.
#[derive(Default)]
pub(super) struct OpeningRead {
    source: EditorSource,
    row: Option<CustomMaterialRow>,
    section: StoredSection,
    known: bool,
    copy_name: String,
    draft_error: String,
}

/// What the answer of an opening does.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum OpeningAnswer {
    /// The dialog is filled and shown.
    Open,
    /// The selection moved while the library was read: ask again.
    AskAgain,
    /// Nothing opens; the cutter is told why.
    Tell(String),
}

/// The material whose values fill the editor: the named source, else the selected material.
/// `None`: the blank form, for a template that was asked for without a source.
pub(super) fn material_to_read<'a>(
    request: &'a OpenRequest,
    selected: &'a str,
) -> Option<&'a str> {
    if !request.source.is_empty() {
        Some(&request.source)
    } else if request.template.is_empty() {
        Some(selected)
    } else {
        None
    }
}

/// Reads everything the dialog shows of `name`. `embedded` is the open design's own material of
/// that name.
///
/// # Errors
///
/// The sentence for the cutter when the library cannot be read.
fn read_opening(
    db: &Database,
    name: &str,
    embedded: Option<&EmbeddedMaterial>,
    width_mm: f64,
) -> Result<OpeningRead, String> {
    read_fields(db, name, embedded, width_mm)
        .map_err(|error| format!("The library could not be read: {error:#}."))
}

fn read_fields(
    db: &Database,
    name: &str,
    embedded: Option<&EmbeddedMaterial>,
    width_mm: f64,
) -> anyhow::Result<OpeningRead> {
    let mut read = match db.get_custom_material(name)? {
        Some(row) => saved_read(db, name, row)?,
        None => embedded.map_or_else(
            || unsaved_read(name),
            |embedded| carried_read(db, embedded, width_mm),
        ),
    };
    read.section = read_section(db, name);
    Ok(read)
}

/// A saved row. A library without a file has no revision: a save of it says that it needs one.
fn saved_read(db: &Database, name: &str, first: CustomMaterialRow) -> anyhow::Result<OpeningRead> {
    let (source, row) = if db.path().is_none() {
        (source_of(name, None), Some(first))
    } else {
        let draft = DraftRevision::capture(db, name)?;
        let row = db.get_custom_material(name)?;
        draft.validate_current(db)?;
        (source_of(name, Some(draft)), row)
    };
    let draft_error = row
        .as_ref()
        .and_then(|row| validate_stored_material(row).err())
        .unwrap_or_default();
    Ok(OpeningRead {
        source,
        row,
        known: true,
        draft_error,
        ..OpeningRead::default()
    })
}

/// The open design's own material is in no library: the editor opens a copy of it, under its
/// own name or a free one.
fn carried_read(db: &Database, embedded: &EmbeddedMaterial, width_mm: f64) -> OpeningRead {
    let copy = carried_copy_name(&embedded.native_name, |name| {
        !matches!(db.get_custom_material(name), Ok(None))
    });
    let (row, source, draft_error) = carried_start(&copy, &embedded.snapshot, width_mm);
    OpeningRead {
        source,
        copy_name: row.name.clone(),
        row: Some(row),
        known: true,
        draft_error,
        ..OpeningRead::default()
    }
}

/// A built-in material, or a name nothing knows.
fn unsaved_read(name: &str) -> OpeningRead {
    let source = source_of(name, None);
    OpeningRead {
        known: matches!(source, EditorSource::BuiltIn(_)),
        source,
        ..OpeningRead::default()
    }
}

/// `asked_for` is the name that was read, `selected` the one selected now.
fn judge_opening(
    request: &OpenRequest,
    asked_for: &str,
    selected: &str,
    read: &Result<OpeningRead, String>,
) -> OpeningAnswer {
    let read = match read {
        Ok(read) => read,
        Err(sentence) => return OpeningAnswer::Tell(sentence.clone()),
    };
    if request.source.is_empty() && request.template.is_empty() && asked_for != selected {
        OpeningAnswer::AskAgain
    } else if !request.source.is_empty() && !read.known {
        OpeningAnswer::Tell(format!("{} is no longer a material.", request.source))
    } else {
        OpeningAnswer::Open
    }
}

/// Takes the answer of an opening, on the window thread.
fn land_opening(
    ui: &MainWindow,
    render_ctx: &Mutex<RenderContext>,
    drafts: &DraftSession,
    request: OpenRequest,
    asked_for: &str,
    read: Result<OpeningRead, String>,
) {
    drafts.with_drafts(|held| held.opening = false);
    match judge_opening(&request, asked_for, &selected_material_name(ui), &read) {
        OpeningAnswer::AskAgain => ui.global::<ViewportModel>().invoke_open_material_editor(),
        OpeningAnswer::Tell(sentence) => show_toast(ui, &sentence, MessageKind::Error),
        OpeningAnswer::Open => {
            if let Ok(read) = read {
                let width = shown_width(render_ctx);
                open_on_read(ui, width, drafts, request, asked_for, read);
            }
        }
    }
}

/// Puts what was read into the drafts and the dialog's fields, then shows the dialog.
fn open_on_read(
    ui: &MainWindow,
    width_mm: f32,
    drafts: &DraftSession,
    request: OpenRequest,
    asked_for: &str,
    read: OpeningRead,
) {
    let model = ui.global::<ViewportModel>();
    let OpeningRead {
        source,
        row,
        section,
        copy_name,
        draft_error,
        ..
    } = read;
    let saved_name: SharedString = row
        .as_ref()
        .filter(|_| source.saved().is_some())
        .map_or_default(|row| row.name.as_str().into());
    let from_built_in = fills_from_built_in(&source, !request.source.is_empty());
    drafts.with_drafts(|held| held.source = source);
    model.set_material_draft_error(draft_error.into());
    model.set_material_draft_source(saved_name);
    push_zone_section(ui, asked_for, &section, width_mm);
    model.set_material_editor_copy_name(copy_name.into());
    push_selected_custom_material_fields(ui, drafts, asked_for, row.as_ref(), from_built_in);
    model.set_material_editor_edit_name(request.source.into());
    model.set_material_editor_as_copy(request.as_copy);
    model.set_material_editor_new_name(request.new_name.into());
    model.set_material_editor_template(request.template.into());
    model.set_material_editor_open(true);
}

/// Fills `ViewportModel.selected_custom_material_*` from `row`, or blanks the fields for a
/// material the library does not hold; `from_built_in` fills the Simple optics of a built-in.
///
/// Reads the stored `CustomMaterialRow`, not the `GemMaterial` in the render context: the RI,
/// dispersion and absorption scalars cannot be recovered from the material they expand into
/// (see `crystal_optics::MaterialSaveFields`). `selected_custom_material_valid` is false for a
/// name that is not stored; `material_editor_dialog.slint` gates its one-time pre-fill on that
/// flag and must never assign from a stale value while it is false.
fn push_selected_custom_material_fields(
    ui: &MainWindow,
    drafts: &DraftSession,
    selected_name: &str,
    row: Option<&CustomMaterialRow>,
    from_built_in: bool,
) {
    let model = ui.global::<ViewportModel>();
    let Some(row) = row else {
        drafts.open_with_color(DialogColor::default(), None);
        crystal_axis::push_row(ui, None, selected_name);
        inclusions::push_row(ui, None);
        model.set_selected_custom_material_valid(false);
        model.set_selected_material_color_outdated(false);
        // The Gem Data section starts blank for a built-in or vanished selection.
        GemDataForm::default().push(ui);
        // The Dispersion section reads its starting state unconditionally (unlike the
        // optics fields above, which the dialog gates on `selected_custom_material_valid`),
        // so a built-in or vanished selection must not leave the previous material's model.
        push_prefill(ui, &prefill_for(None));
        if from_built_in {
            crate::gui::material_reference::push_built_in_simple_optics(ui, selected_name);
        }
        return;
    };
    push_saved_fields(ui, drafts, selected_name, row);
}

fn push_saved_fields(
    ui: &MainWindow,
    drafts: &DraftSession,
    selected_name: &str,
    row: &CustomMaterialRow,
) {
    let model = ui.global::<ViewportModel>();
    // The values the dialog opens on are the shared prefill's, as the browser's are.
    let form = prefill(Some(&record_of(row))).form;
    crystal_axis::push_row(ui, Some(row), selected_name);
    // The per-axis curves, inclusion families and play-of-color structure of the row.
    inclusions::push_row(ui, Some(row));
    // The gem data the user entered, for the Gem Data section.
    GemDataForm::from_json(row.gem_data_json.as_deref()).push(ui);
    model.set_selected_custom_material_valid(true);
    model.set_selected_custom_material_ri(form.refractive_index);
    model.set_selected_custom_material_dispersion(form.dispersion);
    model.set_selected_custom_material_birefringence(form.birefringence);
    // The shared prefill's reading: a stored value that is not above zero is not recorded, so
    // the blank field never stands for a number the save would refuse.
    model.set_selected_custom_material_specific_gravity(
        form.specific_gravity_text.parse().unwrap_or(0.0),
    );
    model.set_selected_custom_material_crystal_system_idx(form.crystal_system_index);
    model.set_selected_custom_material_optical_character_idx(form.optical_character_index);
    model.set_selected_custom_material_biaxial_delta_beta_alpha(form.biaxial_delta_beta_alpha);
    // "Custom (keep)" when the row's color matches none of the nine fixed presets. The
    // dialog's swatch row mirrors the FANTASY payload: a physics row's top-level color is
    // only the older-build fallback, so the stored `ColorMode`'s own fantasy color is used.
    let mode = row
        .color_recipe_json
        .as_deref()
        .and_then(ColorMode::from_json);
    let fantasy_rgb = mode.as_ref().map_or(row.absorption_rgb, |m| m.fantasy_rgb);
    model.set_selected_custom_material_color_idx(form.color_index);
    model.set_selected_custom_material_rgb(ModelRc::new(VecModel::from(fantasy_rgb.to_vec())));
    // The L*C*h editor opens on the row's seven-band color, and a plain re-save keeps it.
    // A material whose color depends on the direction stores its rows per ray in the same column;
    // such a row has no isotropic bands (and an older row no rays).
    let color = DialogColor {
        bands: form.body_bands.clone(),
        triple: Some(fantasy_rgb),
        rays: form.body_rays.clone(),
    };
    // "Keep" stands for this color when no swatch does.
    let kept = form.color_index == CUSTOM_KEEP_COLOR_INDEX
        || color.bands.is_some()
        || color.rays.is_some();
    drafts.open_with_color(color, kept.then_some(KeptFrom::Saved));
    // The stored text itself, not a re-serialisation of it: the dialog hands it back untouched
    // when nothing about the color changed (see `PhysicsState::mode_json`).
    model.set_selected_custom_material_color_recipe_json(form.color_recipe_json.as_str().into());
    // The "color data updated" badge: the recipe predates the catalogue's data version.
    model.set_selected_material_color_outdated(color_outdated(Some(row)));
    // The Dispersion section opens in Coefficients mode on the stored model, or in Simple mode
    // on the row's refractive index and dispersion. An unusable stored model reads as none.
    let stored_model = dispersion_model_from_json(&form.dispersion_model_json);
    push_prefill(ui, &prefill_for(stored_model.as_ref()));
}

/// Wires `ViewportModel.open_material_editor_on`, the one way the dialog is opened.
pub(super) fn setup(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    drafts: &DraftSession,
) {
    let render_ctx = Arc::clone(render_ctx);
    let drafts = drafts.clone();
    let ui_weak = ui.as_weak();
    ui.global::<ViewportModel>().on_open_material_editor_on(
        move |source: SharedString,
              new_name: SharedString,
              as_copy: bool,
              template: SharedString| {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            if ui.global::<ViewportModel>().get_material_editor_open()
                || drafts.with_drafts(|held| held.opening)
            {
                return;
            }
            let request = OpenRequest {
                source: source.into(),
                new_name: new_name.into(),
                as_copy,
                template: template.into(),
            };
            ask_opening(&ui, &render_ctx, &drafts, request);
        },
    );
}

/// Reads what only the window knows and asks the desk to read the rest. The read goes behind
/// every write asked for before it: a draft must see them.
fn ask_opening(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    drafts: &DraftSession,
    request: OpenRequest,
) {
    let selected = selected_material_name(ui);
    let Some(asked_for) = material_to_read(&request, &selected).map(str::to_owned) else {
        let nothing = Ok(OpeningRead::default());
        land_opening(ui, render_ctx, drafts, request, "", nothing);
        return;
    };
    let embedded = native_io::embedded_material_named(&asked_for);
    // 0 is the default width.
    let width = shown_stone_width_mm(shown_width(render_ctx));
    let render_ctx = Arc::clone(render_ctx);
    drafts.with_drafts(|held| held.opening = true);
    let drafts = drafts.clone();
    let name = asked_for.clone();
    vault_desk::write(
        ui,
        move |vault| vault.write(|db| read_opening(db, &name, embedded.as_ref(), width)),
        move |ui, answer| {
            let read = answer.unwrap_or_else(|lost| {
                Err(lost.sentence("The Material Editor could not be opened"))
            });
            land_opening(ui, &render_ctx, &drafts, request, &asked_for, read);
        },
    );
}

#[cfg(test)]
mod tests;
