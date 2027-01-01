//! The custom-material editor's callbacks: the name probe, the outdated-color badge, the
//! opening of the dialog (in `opening`) and the save and delete buttons. The save and delete
//! logic is in `save`. The rules, prefill and texts are the editor crate's `material_editor`,
//! shared with the browser.

mod carried;
mod crystal_axis;
mod curves;
mod gem_data_form;
mod inclusions;
mod landing;
mod opening;
mod rules;
pub(super) mod save;
pub(in crate::gui) mod transaction;
mod validation;

use crate::gui::messages::MessageKind;
use super::{
    dialog_color::DialogColor,
    dispersion_editor::setup_dispersion_callbacks,
    draft_session::{DraftSession, Drafts, PatternColorMerge},
};
use crate::{
    DispersionEditorModel, EditorModel, MainWindow, SettingsModel, ViewportModel, Zoning,
    bridge::render_thread::{PlanesOwner, RenderContext},
    gui::{
        background::Question, color_pattern::StoredSection, is_c_axis_override_available,
        refresh_material_options,
        render::{
            material::{ExplicitApply, apply_explicit_material},
            stone_width::shown_width,
        },
        show_toast, startup_settings::show_traced_material, vault_desk,
    },
};
use pleochroma::optics::chromophore::ChromophoreCatalogue;
use pleochroma_cut_core::material::{
    ColorMode, absorption_bands_from_json, absorption_ray_bands_from_json,
};
use pleochroma_editor::material_editor::{form::CUSTOM_KEEP_COLOR_INDEX, saved_toast};
use pleochroma_vault::{db::sqlite::Database, model::material::CustomMaterialRow};
use slint::{ComponentHandle, SharedString};
use std::sync::{Arc, Mutex};
use transaction::{DraftRevision, DraftWitness, EditorSource, source_after_template};
use validation::validate_stored_material;

pub(super) fn known_material_keys(stored: &str, known: &str) -> bool {
    validation::known_keys(stored, known)
}

use gem_data_form::GemDataForm;
#[cfg(test)]
use save::apply_custom_material_save;
#[cfg(test)]
use save::{apply_custom_material_delete, record_of};
use save::{
    CustomMaterialForm, DELETE_NEEDS_ITS_NAME, DELETE_NOT_SAVED, SavedCustomMaterial, commit_job,
    delete_job, name_problem, select_in_library_view,
};

/// What Save and Delete say when the dialog is not open.
const EDITOR_CLOSED: &str = "Open the Material Editor first.";

/// Why the open editor cannot delete, `None` when it can. A material this version cannot edit
/// can still be deleted.
fn delete_refusal(source: &EditorSource, typed: &str) -> Option<&'static str> {
    match source.saved() {
        Some(draft) if draft.name.eq_ignore_ascii_case(typed.trim()) => None,
        Some(_) => Some(DELETE_NEEDS_ITS_NAME),
        None => Some(DELETE_NOT_SAVED),
    }
}

/// Judges the current name and says why Delete is off. Uses the same name rule as Save
/// ([`name_problem`]) and reads no library.
fn judge_name(ui: &MainWindow, drafts: &DraftSession, typed: &str) {
    let trimmed = typed.trim();
    let taken = crate::gui::editor::native_io::embedded_material_aliases();
    // A blank name has its own instruction on the Save button.
    let problem = (!trimmed.is_empty())
        .then(|| name_problem(trimmed, &taken))
        .flatten();
    let model = ui.global::<ViewportModel>();
    model.set_material_name_problem(problem.unwrap_or_default().into());
    let refusal = drafts.with_drafts(|held| delete_refusal(&held.source, trimmed));
    model.set_material_delete_blocked(refusal.unwrap_or_default().into());
    model.set_material_name_is_blank(trimmed.is_empty());
    let source = model.get_material_draft_source();
    model.set_material_name_matches_source(
        !source.is_empty() && source.eq_ignore_ascii_case(trimmed),
    );
}

/// Judges the name on each edit and keeps it available while the worker holds the drafts.
fn setup_material_name_probe(ui: &MainWindow, drafts: &DraftSession) {
    let drafts = drafts.clone();
    let ui_weak = ui.as_weak();
    ui.global::<ViewportModel>()
        .on_material_name_edited(move |name: SharedString| {
            if let Some(ui) = ui_weak.upgrade() {
                judge_name(&ui, &drafts, &name);
                drafts.note_typed_name(name);
            }
        });
}

/// The name of the material on the view; `""` when nothing is traced. A change of it runs
/// `changed view_material_name`, which asks for the badge.
fn selected_material_name(ui: &MainWindow) -> String {
    ui.global::<ViewportModel>()
        .get_view_material_name()
        .to_string()
}

/// Whether the row's color recipe predates the color data. `false` without a row, without a
/// recipe and for a text that is none.
fn color_outdated(row: Option<&CustomMaterialRow>) -> bool {
    row.and_then(|row| row.color_recipe_json.as_deref())
        .and_then(ColorMode::from_json)
        .is_some_and(|mode| mode.data_outdated(ChromophoreCatalogue::global()))
}

/// The witness of the revision the material dialog displayed, while it shows `name`.
pub(in crate::gui) fn pattern_witness(drafts: &DraftSession, name: &str) -> Option<DraftWitness> {
    drafts.with_drafts(|held| {
        held.source
            .saved()
            .filter(|draft| draft.name.eq_ignore_ascii_case(name))
            .map(DraftRevision::witness)
    })
}

/// Accept the newly committed color fields while leaving uncommitted optics alone.
pub(in crate::gui) fn accept_pattern_revision(
    ui: &MainWindow,
    drafts: &DraftSession,
    original: &DraftWitness,
    accepted: &DraftRevision,
    bands_json: Option<&str>,
) {
    let updated = drafts.with_drafts(|held| {
        held.source
            .saved_mut()
            .is_some_and(|draft| draft.accept_pattern_revision(original, accepted))
    });
    if updated && let Some(json) = bands_json {
        merge_pattern_color(ui, drafts, json);
    }
}

fn merge_pattern_color(ui: &MainWindow, drafts: &DraftSession, json: &str) {
    let color = DialogColor {
        bands: absorption_bands_from_json(json),
        triple: Some([0.0; 3]),
        rays: absorption_ray_bands_from_json(json),
    };
    let (physics, replaced) = match drafts.merge_pattern_color(color) {
        PatternColorMerge::Replaced(physics) => (physics, true),
        PatternColorMerge::Kept(physics) => (physics, false),
    };
    if let Some(state) = physics {
        super::physics_ui::push_pattern_color(ui, &state);
    }
    if !replaced {
        super::physics_ui::push_keep(ui, drafts);
        show_toast(
            ui,
            "The color you changed in the Material Editor is kept. The base color of the \
             pattern was not taken over.",
            MessageKind::Info,
        );
        return;
    }
    let model = ui.global::<crate::PhysicscolorModel>();
    model.set_fantasy_idx(CUSTOM_KEEP_COLOR_INDEX);
    model.set_fantasy_serial(model.get_fantasy_serial().wrapping_add(1));
    super::physics_ui::push_keep(ui, drafts);
}

/// Refresh only the pattern and zoning panel after an accepted pattern operation.
pub(in crate::gui) fn refresh_draft_pattern(
    ui: &MainWindow,
    name: &str,
    section: &StoredSection,
    render_ctx: &Mutex<RenderContext>,
) {
    let model = ui.global::<ViewportModel>();
    if !model.get_material_editor_open()
        || model.get_material_draft_source().eq_ignore_ascii_case(name)
    {
        let width = shown_width(render_ctx);
        crate::gui::rough_colour::material_zones::push_zone_section(ui, name, section, width);
    }
}

/// Wires `ViewportModel::selected_material_changed`: the only value the closed editor's window
/// shows of the selected material is its "color data updated" badge. The row is read off the
/// window thread.
fn setup_selected_material_callback(ui: &MainWindow) {
    let question = Question::default();
    let ui_weak = ui.as_weak();
    ui.global::<ViewportModel>()
        .on_selected_material_changed(move || {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            let name = selected_material_name(&ui);
            vault_desk::read(
                &ui,
                question.ask(),
                move |vault| vault.read(|db| db.get_custom_material(&name)),
                |ui: &MainWindow, answer| {
                    let row = answer.ok().and_then(Result::ok).flatten();
                    ui.global::<ViewportModel>()
                        .set_selected_material_color_outdated(color_outdated(row.as_ref()));
                },
            );
        });
}

/// Shows the material of the library row on the picture: the Material list's choice, the
/// Crystal Axis control and the Stone tab's material facts.
fn show_row_facts(ui: &MainWindow, render_ctx: &Arc<Mutex<RenderContext>>) {
    let (name, custom, gem_data, gravity, c_axis_available) = {
        let ctx = RenderContext::lock(render_ctx);
        if !matches!(ctx.planes_owner, PlanesOwner::Catalogue { .. }) {
            return;
        }
        (
            ctx.material_name.clone(),
            Arc::clone(&ctx.custom_materials),
            Arc::clone(&ctx.custom_material_gem_data),
            Arc::clone(&ctx.custom_material_specific_gravity),
            ctx.material_override
                .as_ref()
                .is_some_and(is_c_axis_override_available),
        )
    };
    show_traced_material(ui, &name);
    ui.global::<SettingsModel>()
        .set_c_axis_override_available(c_axis_available);
    let shown = (!name.is_empty()).then_some(name.as_str());
    crate::gui::editor::push_gem_card(ui, shown, &custom, &gem_data, &gravity);
}

/// Whether an explicit apply put the material on the picture: the design took it, or a library
/// design is shown in it. A busy design and a render job's view took nothing.
const fn applied_somewhere(answer: ExplicitApply) -> bool {
    matches!(answer, ExplicitApply::Design | ExplicitApply::Library)
}

/// The success half of the save callback's result handling: refreshes the material combo and
/// crystal-axis availability, syncs the viewport selection when the save also applied, and
/// shows the toast. Kept out of [`setup_custom_material_callbacks`] to stay under clippy's
/// function-length lint.
fn handle_saved_custom_material(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    outcome: &SavedCustomMaterial,
) {
    refresh_material_options(ui, &outcome.custom_list);
    crate::gui::material_reference::materials_changed();
    if outcome.row_changed {
        show_row_facts(ui, render_ctx);
    }
    // A plain "Save" leaves the live render's material untouched, so the
    // crystal-axis control (which tracks that selection) is only refreshed when the
    // save also applied.
    // "Save & Apply" is an explicit choice of the stone's material, so it is the DESIGN's
    // material, set as ONE undoable design edit -- never a hidden preview (a preview is only
    // started from the Stone tab's "Preview as..."). The design is asked first: nothing of the
    // picture or the panel changes for a refused apply (toasted; do not claim "and applied").
    // With a library design on the viewport there is no design to edit, so the material becomes
    // the library view selection. Called with the render context unlocked.
    let was_previewing = ui.global::<ViewportModel>().get_previewing();
    let applied = outcome.apply_requested && {
        let answer = apply_explicit_material(ui, &outcome.trimmed_name, None);
        if answer == ExplicitApply::Library {
            select_in_library_view(&mut RenderContext::lock(render_ctx), &outcome.trimmed_name);
        }
        applied_somewhere(answer)
    };
    if applied && let Some(c_axis_available) = outcome.c_axis_available {
        ui.global::<SettingsModel>()
            .set_c_axis_override_available(c_axis_available);
    }
    // The saved definition reaches the open design's picture through the design.
    ui.global::<EditorModel>().invoke_resync_render_material();
    // No GPU caveat in this toast: a biaxial material stays GPU-supported unless its band count
    // or zoning declines the GPU path (`gpu_material_decline`).
    // The editor floats over every page (the palette opens it anywhere), but the material it
    // saved shows in the side panel's Stone tab and on the stone. Saved from the Cutting
    // Instructions or the Files tab, the Design place is brought forward with that Stone tab open.
    // In the Design place nothing moves: the stone is on screen and the panel is as the cutter
    // left it.
    if ui.get_active_tab() != crate::gui::commands::TAB_3D {
        crate::gui::commands::open_stone_properties(ui);
    }

    // The SG is read back from the carat-weight side channel, so the toast confirms it arrived.
    let said = saved_toast(
        &outcome.trimmed_name,
        outcome.overwrote_existing,
        applied,
        outcome.specific_gravity.map(pleochroma::cast::f64_to_f32),
    );
    let said = crate::gui::render::material::with_view_follows(ui, was_previewing, said);
    show_toast(ui, &said, MessageKind::Success);
    crate::gui::rough_colour::material_zones::tell_zone_problems(ui, render_ctx);
}

/// Wires `Zoning::template_chosen`: the zones of a new material are those of the template that
/// was picked, and the Color Pattern section shows them. A template is a built-in material with
/// no row, so nothing is read from the library.
fn setup_template_source_callback(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    drafts: &DraftSession,
) {
    let drafts = drafts.clone();
    let render_ctx = Arc::clone(render_ctx);
    let ui_weak = ui.as_weak();
    ui.global::<Zoning>()
        .on_template_chosen(move |name: SharedString| {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            let replaced = drafts.with_drafts(|held| {
                let Some(source) = source_after_template(&held.source, &name) else {
                    return false;
                };
                held.source = source;
                true
            });
            if replaced {
                crate::gui::rough_colour::material_zones::push_zone_section(
                    &ui,
                    &name,
                    &StoredSection::default(),
                    shown_width(&render_ctx),
                );
            }
        });
}

/// Wires the material editor's callbacks: name probe, badge, opening, dispersion, inclusions,
/// color patterns and variants, save, delete and close.
pub(in crate::gui) fn setup_custom_material_callbacks(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    db: &Arc<Mutex<Database>>,
    drafts: &DraftSession,
) {
    setup_material_name_probe(ui, drafts);
    setup_selected_material_callback(ui);
    opening::setup(ui, render_ctx, drafts);
    setup_template_source_callback(ui, render_ctx, drafts);
    crate::gui::color_pattern::setup_pattern_callbacks(ui, render_ctx, db, drafts);
    setup_dispersion_callbacks(ui);
    inclusions::setup_callbacks(ui);
    curves::setup(ui);
    rules::setup(ui);
    super::color_variants_section::setup(ui, render_ctx);
    let physics_state = super::physics_ui::setup_physics_callbacks(ui, render_ctx, drafts);
    setup_save_callback(ui, render_ctx, physics_state, drafts);
    setup_delete_callback(ui, render_ctx, drafts);
    landing::setup(ui, render_ctx, drafts);
    ui.global::<ViewportModel>().invoke_selected_material_changed();
}

/// What the material editor settles before a save: the color recipe JSON the save carries, the
/// physics editor's own.
///
/// `None` after a toast told why the save cannot go on: a draft that has an error, a physics
/// color that cannot be read, or the Color Pattern window still open.
fn color_recipe_for_save(
    ui: &MainWindow,
    physics_state: &super::physics_ui::SharedState,
) -> Option<SharedString> {
    let model = ui.global::<ViewportModel>();
    let error = model.get_material_draft_error();
    if !error.is_empty() {
        show_toast(ui, error.as_str(), MessageKind::Error);
        return None;
    }
    let color_recipe_json = match save_color(physics_state) {
        Ok(json) => json.into(),
        Err(message) => {
            show_toast(ui, &message, MessageKind::Error);
            return None;
        }
    };
    if ui.global::<crate::Zoning>().get_pattern_editor_open() {
        show_toast(ui, "Close the Color Pattern window before saving.", MessageKind::Error);
        return None;
    }
    Some(color_recipe_json)
}

/// Whether the editor must not start a save or delete now: one is on its way, or a color
/// pattern is being read or written.
fn library_answer_pending(ui: &MainWindow) -> bool {
    ui.global::<ViewportModel>().get_material_saving()
        || ui.global::<crate::Zoning>().get_pattern_opening()
}

/// Reads what only the window knows, takes the drafts and asks the desk to commit `form`.
/// `approved` is the destination the cutter allowed to be replaced.
fn start_save(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    drafts: &DraftSession,
    form: CustomMaterialForm,
    approved: Option<DraftRevision>,
) {
    let width = RenderContext::lock(render_ctx).stone_width_mm;
    let taken = drafts.with_drafts(std::mem::take);
    ui.global::<ViewportModel>().set_material_saving(true);
    let render_ctx = Arc::clone(render_ctx);
    let drafts = drafts.clone();
    vault_desk::write(
        ui,
        move |vault| vault.write(|db| commit_job(db, form, taken, approved, width)),
        move |ui, answer| landing::land_save(ui, &render_ctx, &drafts, answer),
    );
}

fn setup_save_callback(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    physics_state: super::physics_ui::SharedState,
    drafts: &DraftSession,
) {
    let drafts = drafts.clone();
    let render_ctx_save = render_ctx.clone();
    let ui_weak_save = ui.as_weak();
    ui.global::<ViewportModel>().on_save_custom_material(
        move |name: SharedString,
              ri: f32,
              disp: f32,
              biref: f32,
              color_idx: i32,
              crystal_system_idx: i32,
              optical_character_idx: i32,
              biaxial_delta_beta_alpha: f32,
              specific_gravity: f32,
              apply_to_live_render: bool| {
            let Some(ui) = ui_weak_save.upgrade() else {
                return;
            };
            if library_answer_pending(&ui) {
                return;
            }
            if !ui.global::<ViewportModel>().get_material_editor_open() {
                show_toast(&ui, EDITOR_CLOSED, MessageKind::Error);
                return;
            }
            let section = ui.global::<DispersionEditorModel>();
            let dispersion_model_json = section.get_save_json();
            section.set_save_json(SharedString::default());
            let Some(color_recipe_json) = color_recipe_for_save(&ui, &physics_state) else {
                return;
            };
            let form = CustomMaterialForm {
                name,
                taken_names: crate::gui::editor::native_io::embedded_material_aliases(),
                ri,
                disp,
                biref,
                color_idx,
                crystal_system_idx,
                optical_character_idx,
                biaxial_delta_beta_alpha,
                specific_gravity,
                apply_to_live_render,
                color_recipe_json,
                dispersion_model_json,
                body_bands: drafts.color().bands,
                body_rays: drafts.color().rays,
                default_axis: crystal_axis::read_form(&ui),
                physics: inclusions::read_form(&ui),
                gem_data: GemDataForm::read(&ui),
                relative_to_stone: crate::gui::rough_colour::material_zones::relative_choice(&ui),
            };
            start_save(&ui, &render_ctx_save, &drafts, form, None);
        },
    );
}

fn setup_delete_callback(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    drafts: &DraftSession,
) {
    let drafts = drafts.clone();
    let render_ctx_del = render_ctx.clone();
    let ui_weak_del = ui.as_weak();
    ui.global::<ViewportModel>()
        .on_delete_custom_material(move |name: SharedString| {
            let Some(ui) = ui_weak_del.upgrade() else {
                return;
            };
            if library_answer_pending(&ui) {
                return;
            }
            let model = ui.global::<ViewportModel>();
            if !model.get_material_editor_open() {
                show_toast(&ui, EDITOR_CLOSED, MessageKind::Error);
                return;
            }
            let trimmed = name.trim();
            // The confirmation may still carry the saved name after the draft was renamed.
            // A freshly opened draft without a name edit uses the source name.
            let typed = drafts.last_typed_name();
            let refusal = drafts.with_drafts(|held| {
                delete_refusal(&held.source, trimmed).or_else(|| {
                    typed.as_ref().and_then(|name| delete_refusal(&held.source, name))
                })
            });
            if let Some(refusal) = refusal {
                show_toast(&ui, refusal, MessageKind::Error);
                return;
            }
            let taken = drafts.with_drafts(std::mem::take);
            model.set_material_saving(true);
            let name = trimmed.to_owned();
            let asked = name.clone();
            let render_ctx = Arc::clone(&render_ctx_del);
            let drafts = drafts.clone();
            vault_desk::write(
                &ui,
                move |vault| vault.write(|db| delete_job(db, &asked, taken)),
                move |ui, answer| landing::land_delete(ui, &render_ctx, &drafts, &name, answer),
            );
        });
}

/// The color JSON a save writes, asked of the state at save time.
///
/// # Errors
///
/// The sentence for the user: a color calculation is still running, or the field that holds a
/// value that is not a number.
fn save_color(state: &super::physics_ui::SharedState) -> Result<String, String> {
    let state = state
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if state.solving {
        return Err("Wait for the color calculation to finish.".to_owned());
    }
    state
        .try_mode_json()
        .map_err(|error| pleochroma_editor::material_editor::color_refusal(&error))
}

#[cfg(test)]
mod color_refusal_tests;
#[cfg(test)]
mod physics_tests;
#[cfg(test)]
pub(super) mod tests;
