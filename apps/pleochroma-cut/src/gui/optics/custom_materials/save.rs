//! Saving and deleting a custom material: the checks, the database write and the update of the
//! render context's own copy behind the material editor's two buttons. No Slint in here.
//!
//! The checks and derivations of a save are the editor crate's
//! [`resolve_material_save`], which the browser's dialog calls too. This module converts the
//! desktop dialog's values into its form, adds the desktop's own sections and writes the
//! resolved record.

mod publication;
#[cfg(test)]
mod tests;

use publication::{AuthoredDispersion, PersistedOptics, publish_saved_material};
#[cfg(test)]
pub(super) use publication::{DeletedCustomMaterial, forget_traced};
pub(super) use publication::{
    SavedCustomMaterial, publish_deleted_material, select_in_library_view,
};

use super::{
    super::draft_session::Drafts,
    gem_data_form::GemDataForm,
    inclusions::{PhysicsForm, SectionTexts, section_texts},
    transaction::{
        DraftRevision, EditorSource, SideRows, copy_variants, variant_rows, write_material,
    },
};
#[cfg(test)]
use super::transaction::source_of;
use crate::{
    bridge::render_thread::RenderContext,
    gui::{
        optics::crystal_optics::{
            MaterialSaveFields, custom_gem_data_from_columns, material_params,
        },
        rough_colour::material_zones::{self, SaveZones},
    },
};
use pleochroma::optics::{
    fluorescence::Fluorescence,
    materials::{GemMaterial, OpticalCharacter},
    zoning::ZonedAbsorption,
};
use pleochroma_cut_core::material::{RayBandRows, crystal_system_from_name};
use pleochroma_editor::{
    embedded_material::embedded_name_problem,
    material::custom_material_name_problem,
    material_editor::{
        CarriedMaterial, DefaultAxisForm, LibraryMaterialRecord, MaterialForm, ResolvedSave,
        check_zoning_fits, curves::curves_keep, form::Keep, kept_side, optical_character_from_index,
        recipe_fluorescence, resolve_material_save, save_failed_text,
    },
};
use pleochroma_vault::{
    db::sqlite::{ColorVariantRows, Database},
    model::{
        material::CustomMaterialRow,
        zoning::{MaterialColorVariantRow, MaterialPatternRow, MaterialZoningRow},
    },
};
use rusqlite::Connection;
use slint::SharedString;
use std::sync::{Arc, Mutex};
#[cfg(test)]
use std::sync::PoisonError;

/// Why a delete is refused that does not name the saved material the dialog shows.
pub(super) const DELETE_NEEDS_ITS_NAME: &str =
    "Delete removes the saved material this editor was opened on. Put its name back first.";

/// Why a delete is refused when the dialog shows no saved material.
pub(super) const DELETE_NOT_SAVED: &str = "This material is not saved yet.";

/// The dialog's values, read on the window thread before the save job starts.
pub(in crate::gui::optics) struct CustomMaterialForm {
    /// The material name field, not yet trimmed.
    pub(super) name: SharedString,
    /// The names the open design uses for its own materials.
    pub(super) taken_names: Vec<String>,
    /// The refractive index field.
    pub(super) ri: f32,
    /// The dispersion field.
    pub(super) disp: f32,
    /// The birefringence field.
    pub(super) biref: f32,
    /// The swatch-color combo's selected index.
    pub(super) color_idx: i32,
    /// The crystal-system combo's selected index.
    pub(super) crystal_system_idx: i32,
    /// The optical-character combo's selected index.
    pub(super) optical_character_idx: i32,
    /// The biaxial delta/beta/alpha field (meaningful only for the two biaxial
    /// optical characters -- see [`editor_form`]).
    pub(super) biaxial_delta_beta_alpha: f32,
    /// The specific-gravity number field, `0.0` meaning "not recorded" -- see
    /// [`editor_form`] for how that sentinel becomes a blank field rather than a
    /// literal zero-density material.
    pub(super) specific_gravity: f32,
    /// Whether this save should also switch the live render's selected
    /// material, rather than only writing the database/in-memory
    /// custom-material list. `false` lets a cutter create or correct a custom
    /// material without disturbing whatever the viewport is currently showing.
    pub(super) apply_to_live_render: bool,
    /// The serialized physics color recipe or color mode JSON string.
    pub(super) color_recipe_json: SharedString,
    /// The Dispersion section's model as JSON (`DispersionEditorModel.save_json`), blank
    /// for the plain refractive-index-and-dispersion path. A usable model replaces `ri` and
    /// `disp` with its own `n_d` and `n_F - n_C`.
    pub(super) dispersion_model_json: SharedString,
    /// The seven-band body color of the path-aware L*C*h editor (`gui::optics::dialog_color`),
    /// `None` when the color came from a preset or the material has none. Ignored while the
    /// physics color is the active mode (the recipe colors the material then). The legacy
    /// triple is written either way.
    pub(super) body_bands: Option<Vec<[f32; 3]>>,
    /// The per-direction body color of a uniaxial or biaxial material (the color editor's rows,
    /// `gui::optics::dialog_color`), `None` for the single color above. Used only when its
    /// directions fit the optical character the form chooses (two for a uniaxial one, three for a
    /// biaxial one); otherwise the legacy triple colors the material. Ignored while the physics
    /// color is the active mode.
    pub(super) body_rays: Option<RayBandRows>,
    /// The Crystal Axis row's default direction (`DefaultAxisForm::default()` = Not Set). Dropped
    /// for an isotropic material and, without a biaxial character, its Second Axis.
    pub(super) default_axis: DefaultAxisForm,
    /// The per-axis curves, the inclusion families and the play-of-color structure the dialog
    /// holds; a blank section clears the column.
    pub(super) physics: PhysicsForm,
    /// The Gem Data section's entries; a blank section clears the column.
    pub(super) gem_data: GemDataForm,
    /// The "Zone Geometry Relative to Stone Size" check box: `None` when the dialog did not
    /// draw it, and the stored zones then keep their form.
    pub(super) relative_to_stone: Option<bool>,
}

/// Exercises the same transaction outside the material editor, as a dialog opened on the form's
/// name would.
#[cfg(test)]
pub(super) fn apply_custom_material_save(
    db: &Arc<Mutex<Database>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    form: CustomMaterialForm,
) -> Result<SavedCustomMaterial, String> {
    let name = form.name.trim().to_owned();
    let guard = db.lock().unwrap_or_else(PoisonError::into_inner);
    let capture = || {
        DraftRevision::capture(&guard, &name)
            .map_err(|error| save_failed_text(&name, &format!("{error:#}")))
    };
    let mut source = source_of(&name, Some(capture()?));
    let destination = capture()?;
    drop(guard);
    save_with_draft(db, render_ctx, form, &mut source, destination)
}

/// The job and the publication of a save, one after the other.
#[cfg(test)]
pub(super) fn save_with_draft(
    db: &Arc<Mutex<Database>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    form: CustomMaterialForm,
    source: &mut EditorSource,
    destination: DraftRevision,
) -> Result<SavedCustomMaterial, String> {
    let width = RenderContext::lock(render_ctx).stone_width_mm;
    let guard = db.lock().unwrap_or_else(PoisonError::into_inner);
    let committed = commit_material(&guard, form, source, Some(destination), width)?.stored();
    super::super::color_variant_store::forget_last_read(&committed.name);
    drop(guard);
    Ok(committed.publish(render_ctx))
}

/// A save as a worker runs it: it needs nothing of the window thread. The drafts come back
/// with the outcome.
pub(super) fn commit_job(
    db: &Database,
    form: CustomMaterialForm,
    mut taken: Drafts,
    approved: Option<DraftRevision>,
    width: f32,
) -> (Drafts, Result<SaveStep, String>) {
    let committed = commit_material(db, form, &mut taken.source, approved, width);
    if let Ok(SaveStep::Stored(committed)) = &committed {
        super::super::color_variant_store::forget_last_read(&committed.name);
    }
    (taken, committed)
}

/// A delete as a worker runs it, on the displayed draft. The answer says whether the material
/// existed.
pub(super) fn delete_job(
    db: &Database,
    name: &str,
    mut taken: Drafts,
) -> (Drafts, Result<bool, String>) {
    let deleted = taken.source.saved_mut().map_or_else(
        || Err(DELETE_NOT_SAVED.to_owned()),
        |draft| delete_with_draft(db, name, draft),
    );
    (taken, deleted)
}

/// What a save did.
pub(super) enum SaveStep {
    /// The material was written.
    Stored(Box<CommittedMaterial>),
    /// The name is taken: nothing was written.
    AsksOverwrite {
        form: Box<CustomMaterialForm>,
        destination: DraftRevision,
    },
}

#[cfg(test)]
impl SaveStep {
    /// The written material of a save that did not ask.
    pub(super) fn stored(self) -> CommittedMaterial {
        match self {
            Self::Stored(committed) => *committed,
            Self::AsksOverwrite { .. } => panic!("the save asks about overwriting"),
        }
    }
}

pub(super) struct CommittedMaterial {
    name: String,
    optics: PersistedOptics,
    overwrote_existing: bool,
    apply: bool,
}

impl CommittedMaterial {
    pub(super) fn publish(self, render_ctx: &Arc<Mutex<RenderContext>>) -> SavedCustomMaterial {
        publish_saved_material(
            render_ctx,
            &self.name,
            self.optics,
            self.overwrote_existing,
            self.apply,
        )
    }
}

/// Writes `form` over the material of its name, or says that the name is taken: `approved` is
/// the destination the cutter allowed to be replaced.
///
/// # Errors
///
/// The sentence for the cutter when nothing was written.
pub(super) fn commit_material(
    db: &Database,
    form: CustomMaterialForm,
    source: &mut EditorSource,
    approved: Option<DraftRevision>,
    width: f32,
) -> Result<SaveStep, String> {
    if let Some(problem) = name_problem(&form.name, &form.taken_names) {
        return Err(problem);
    }
    let trimmed = form.name.trim().to_owned();
    let (destination, asks) = destination_of(db, &trimmed, approved)?;
    if asks {
        let form = Box::new(form);
        return Ok(SaveStep::AsksOverwrite { form, destination });
    }
    let apply = form.apply_to_live_render;
    let is_copy = is_copy(source, &trimmed);
    let is_saved = source.saved().is_some();
    let zone_source = source.material_name().to_owned();
    let carried = match source {
        EditorSource::Carried(carried) => Some(carried_rows(carried)),
        EditorSource::Blank | EditorSource::BuiltIn(_) | EditorSource::Saved(_) => None,
    };
    // The check box was not drawn for the copy of a file's material.
    let relative_to_stone = if carried.is_some() {
        None
    } else {
        form.relative_to_stone
    };
    let mut captured;
    let draft = if let Some(draft) = source.saved_mut() {
        draft
    } else {
        // Read as it is now: `verify_target` inside the write refuses a destination that
        // changed since it was asked about, and says to check the name.
        captured = DraftRevision::capture(db, &trimmed)
            .map_err(|error| save_failed_text(&trimmed, &format!("{error:#}")))?;
        &mut captured
    };
    let destination_identity = draft.identity();
    let result = draft.write(db, |conn, expected| {
        destination.verify_target(conn, &trimmed, &destination_identity)?;
        let (stored, side) = match carried {
            Some((row, side)) => (Some(row), side),
            None if is_saved => (
                db.get_custom_material(&zone_source)?,
                expected.side.clone(),
            ),
            None => (None, SideRows::default()),
        };
        let overwrote = if is_copy {
            db.get_custom_material(&trimmed)?.is_some()
        } else {
            expected.material.is_some()
        };
        if let Some(row) = &stored {
            super::validate_stored_material(row).map_err(anyhow::Error::msg)?;
        }
        let resolved = resolve_dialog(form, &trimmed, stored.as_ref())?;
        // Another material is replaced: what it has of its own stays.
        let replaced = is_copy && overwrote;
        let (side, kept_own) = kept_rows(replaced.then(|| destination.side()), &side);
        let (variants, copies) = kept_colors(
            conn,
            replaced.then_some(trimmed.as_str()),
            is_saved.then_some(zone_source.as_str()),
            is_copy,
        )?;
        // The zones of a built-in and the check box belong to the material the dialog showed.
        let request = SaveZones {
            name: &trimmed,
            source: if kept_own { "" } else { &zone_source },
            bands: None,
            relative_to_stone: if kept_own { None } else { relative_to_stone },
            stone_width_mm: width,
        };
        let inputs = SaveMaterial {
            side,
            request,
            variants,
            is_copy: copies,
            kept_own,
        };
        let material = persist_material(conn, resolved, inputs)?;
        Ok((material, overwrote))
    });
    let (optics, overwrote_existing) =
        result.map_err(|error| save_failed_text(&trimmed, &format!("{error:#}")))?;
    Ok(SaveStep::Stored(Box::new(CommittedMaterial {
        name: trimmed,
        optics,
        overwrote_existing,
        apply,
    })))
}

/// The destination of a save under `name`, and whether the cutter has to be asked first: an
/// approved one is taken as it is, else it is read now and asks when a material has the name.
fn destination_of(
    db: &Database,
    name: &str,
    approved: Option<DraftRevision>,
) -> Result<(DraftRevision, bool), String> {
    if let Some(destination) = approved {
        return Ok((destination, false));
    }
    let destination = DraftRevision::capture(db, name)
        .map_err(|error| save_failed_text(name, &format!("{error:#}")))?;
    let asks = destination.has_material();
    Ok((destination, asks))
}

/// Whether the save makes another material than the one the dialog was opened on.
fn is_copy(source: &EditorSource, name: &str) -> bool {
    source
        .saved()
        .is_none_or(|draft| !draft.name.eq_ignore_ascii_case(name))
}

/// The zones and the color pattern a save stores, which are one unit: those of the replaced
/// material `own` when it has any, else those of the material the dialog showed. The flag says
/// whether they are the replaced material's.
fn kept_rows(own: Option<&SideRows>, shown: &SideRows) -> (SideRows, bool) {
    let holds = |side: &SideRows| side.zoning.is_some() || side.pattern.is_some();
    let is_own = own.is_some_and(holds);
    let kept = kept_side(own, Some(shown), holds)
        .cloned()
        .unwrap_or_default();
    (kept, is_own)
}

/// The saved colors a save checks, and whether it copies them to the saved name: those of the
/// `replaced` material when it has some (they are checked and stay), else those of the material
/// `shown` in the dialog.
fn kept_colors(
    conn: &Connection,
    replaced: Option<&str>,
    shown: Option<&str>,
    is_copy: bool,
) -> anyhow::Result<(Vec<MaterialColorVariantRow>, bool)> {
    if let Some(name) = replaced {
        let own = variant_rows(conn, name)?;
        if !own.is_empty() {
            return Ok((own, false));
        }
    }
    let shown = shown
        .map(|name| variant_rows(conn, name))
        .transpose()?
        .unwrap_or_default();
    Ok((shown, is_copy))
}

/// The row, the zones and the pattern a copy of a file's material starts from.
fn carried_rows(carried: &CarriedMaterial) -> (CustomMaterialRow, SideRows) {
    let name = &carried.record.name;
    let pattern = carried
        .pattern
        .as_ref()
        .map(|(text, version)| MaterialPatternRow {
            material_name: name.clone(),
            version: *version,
            pattern_json: text.clone(),
        });
    let zoning = carried
        .zoning
        .as_ref()
        .map(|(text, relative, version)| MaterialZoningRow {
            material_name: name.clone(),
            relative_to_stone: *relative,
            version: *version,
            zoned_json: text.clone(),
        });
    (
        row_of(carried.record.clone()),
        SideRows { zoning, pattern },
    )
}

/// Why a material cannot be saved under `name`, `None` when it can: the shared name rule of
/// both dialogs, and the desktop's refusal of the names the open design uses for its own
/// materials (`taken`). The name is trimmed first.
pub(super) fn name_problem(name: &str, taken: &[String]) -> Option<String> {
    let trimmed = name.trim();
    custom_material_name_problem(trimmed).or_else(|| {
        embedded_name_problem(trimmed, taken.iter().map(String::as_str)).map(str::to_owned)
    })
}

/// The record of a material that has no vault row (a design file's own), as the row the
/// dialog is filled from.
pub(super) fn row_of(record: LibraryMaterialRecord) -> CustomMaterialRow {
    CustomMaterialRow {
        name: record.name,
        refractive_index: record.refractive_index,
        dispersion: record.dispersion,
        birefringence: record.birefringence,
        absorption_rgb: record.absorption_rgb,
        crystal_system: record.crystal_system,
        optical_character: record.optical_character,
        biaxial_delta_beta_alpha: record.biaxial_delta_beta_alpha,
        per_axis_dispersion_json: record.per_axis_dispersion_json,
        specific_gravity: record.specific_gravity,
        color_recipe_json: record.color_recipe_json,
        dispersion_model_json: record.dispersion_model_json,
        absorption_bands_json: record.absorption_bands_json,
        c_axis_tilt_deg: record.c_axis_tilt_deg,
        c_axis_azimuth_deg: record.c_axis_azimuth_deg,
        c_axis_second_azimuth_deg: record.c_axis_second_azimuth_deg,
        inclusion_families_json: record.inclusion_families_json,
        structure_json: record.structure_json,
        gem_data_json: record.gem_data_json,
    }
}

/// A vault row as the owned record the shared save and prefill read.
pub(super) fn record_of(row: &CustomMaterialRow) -> LibraryMaterialRecord {
    LibraryMaterialRecord {
        name: row.name.clone(),
        refractive_index: row.refractive_index,
        dispersion: row.dispersion,
        birefringence: row.birefringence,
        absorption_rgb: row.absorption_rgb,
        crystal_system: row.crystal_system.clone(),
        optical_character: row.optical_character.clone(),
        biaxial_delta_beta_alpha: row.biaxial_delta_beta_alpha,
        per_axis_dispersion_json: row.per_axis_dispersion_json.clone(),
        specific_gravity: row.specific_gravity,
        color_recipe_json: row.color_recipe_json.clone(),
        dispersion_model_json: row.dispersion_model_json.clone(),
        absorption_bands_json: row.absorption_bands_json.clone(),
        c_axis_tilt_deg: row.c_axis_tilt_deg,
        c_axis_azimuth_deg: row.c_axis_azimuth_deg,
        c_axis_second_azimuth_deg: row.c_axis_second_azimuth_deg,
        inclusion_families_json: row.inclusion_families_json.clone(),
        structure_json: row.structure_json.clone(),
        gem_data_json: row.gem_data_json.clone(),
    }
}

/// The dialog's values as the form both dialogs save through, under the already checked
/// `name`. A section that was refused is [`Keep::Stored`].
fn editor_form(
    form: CustomMaterialForm,
    name: &str,
    sections: SectionTexts,
    gem_data: Keep<Option<String>>,
    stored_curves: Option<&str>,
) -> MaterialForm {
    let character = optical_character_from_index(form.optical_character_idx)
        .unwrap_or(OpticalCharacter::Isotropic);
    let curves = curves_keep(form.physics.curves, stored_curves, character);
    let curves_filled = form.physics.curves_filled;
    MaterialForm {
        name: name.to_owned(),
        refractive_index: form.ri,
        dispersion: form.disp,
        birefringence: form.biref,
        color_index: form.color_idx,
        crystal_system_index: form.crystal_system_idx,
        optical_character_index: form.optical_character_idx,
        biaxial_delta_beta_alpha: form.biaxial_delta_beta_alpha,
        specific_gravity_text: if form.specific_gravity == 0.0 {
            String::new()
        } else {
            form.specific_gravity.to_string()
        },
        color_recipe_json: form.color_recipe_json.into(),
        dispersion_model_json: form.dispersion_model_json.into(),
        body_bands: form.body_bands,
        body_rays: form.body_rays,
        default_axis: Keep::Set(form.default_axis),
        curves,
        curves_filled,
        families: sections.families,
        structure: sections.structure,
        gem_data,
    }
}

/// The dialog's values resolved by the shared save rules of both dialogs.
///
/// The desktop's own sections (families, structure and gem data) are turned into JSON text
/// first. A refusal of theirs is returned only when the shared rules accept the rest, so both
/// dialogs report the same first refusal.
fn resolve_dialog(
    form: CustomMaterialForm,
    name: &str,
    source: Option<&CustomMaterialRow>,
) -> anyhow::Result<ResolvedSave> {
    let sections = section_texts(&form.physics);
    // Keys of the source row that this build does not read are kept.
    let gem_data = form
        .gem_data
        .to_json(source.and_then(|row| row.gem_data_json.as_deref()));
    let shared = editor_form(
        form,
        name,
        sections.clone().unwrap_or_default(),
        gem_data
            .as_ref()
            .map_or(Keep::Stored, |json| Keep::Set(Some(json.clone()))),
        source.and_then(|row| row.per_axis_dispersion_json.as_deref()),
    );
    let record = source.map(record_of);
    let resolved = resolve_material_save(&shared, record.as_ref()).map_err(anyhow::Error::msg)?;
    sections.map_err(anyhow::Error::msg)?;
    gem_data.map_err(anyhow::Error::msg)?;
    Ok(resolved)
}

struct SaveMaterial<'a> {
    side: SideRows,
    request: SaveZones<'a>,
    /// The colors the save checks ([`kept_colors`]), read in this transaction.
    variants: Vec<MaterialColorVariantRow>,
    /// Whether `variants` are copied to the saved name.
    is_copy: bool,
    /// Whether `side` is the replaced material's own, whose base zone takes the saved color.
    kept_own: bool,
}

/// Writes the zones, the color pattern and the variants of a saved material: the side rows
/// update against `material` (which they may change), the zones must suit its optical character,
/// every one of `variants`, read in this transaction, must decode against it, and they are copied
/// when `is_copy`. The finished material must be one the renderer can draw. Returns the zones as
/// stored when they scale with the stone.
fn write_side_rows(
    conn: &Connection,
    mut side: SideRows,
    zones: &SaveZones<'_>,
    material: &mut GemMaterial,
    variants: &[MaterialColorVariantRow],
    is_copy: bool,
) -> anyhow::Result<Option<ZonedAbsorption>> {
    let relative_zones = side.update(zones, material)?;
    if let Some(row) = &side.zoning {
        check_zoning_fits(&row.zoned_json, material.optical_character)
            .map_err(anyhow::Error::msg)?;
    }
    side.write_zones(conn, zones.name)?;
    side.write_pattern(conn, zones.name)?;
    for variant in variants {
        super::super::color_variant_store::decode_checked(variant, material)?;
    }
    if is_copy {
        copy_variants(conn, variants, zones.name)?;
    }
    material
        .validate()
        .map_err(|problem| anyhow::anyhow!("The material cannot be drawn: {problem}."))?;
    Ok(relative_zones)
}

fn persist_material(
    conn: &Connection,
    resolved: ResolvedSave,
    inputs: SaveMaterial<'_>,
) -> anyhow::Result<PersistedOptics> {
    // Read before `resolved` is taken apart.
    let base_rows = inputs.kept_own.then(|| resolved.base_rows()).flatten();
    let ResolvedSave {
        record,
        mut material,
        typed_coefficients,
        axis_curve_changed,
        is_physics,
        zone_bands,
        ..
    } = resolved;
    let SaveMaterial {
        side,
        request,
        variants,
        is_copy,
        kept_own,
    } = inputs;
    let bands = if kept_own { base_rows } else { zone_bands };
    if is_physics
        && (side.zoning.is_some()
            || side.pattern.is_some()
            || material_zones::built_in_zoning(request.source).is_some())
    {
        anyhow::bail!(pleochroma_editor::material_editor::PHYSICS_WITH_PATTERN_SENTENCE);
    }
    // The record is already resolved: it holds the kept values too.
    let fields = MaterialSaveFields {
        ri: record.refractive_index,
        dispersion: record.dispersion,
        birefringence: record.birefringence,
        absorption_rgb: record.absorption_rgb,
        specific_gravity: record.specific_gravity,
        color_recipe_json: record.color_recipe_json.as_deref(),
        dispersion_model_json: record.dispersion_model_json.as_deref(),
        absorption_bands_json: record.absorption_bands_json.as_deref(),
        c_axis_tilt_deg: record.c_axis_tilt_deg,
        c_axis_azimuth_deg: record.c_axis_azimuth_deg,
        c_axis_second_azimuth_deg: record.c_axis_second_azimuth_deg,
        per_axis_dispersion_json: record.per_axis_dispersion_json.as_deref(),
        inclusion_families_json: record.inclusion_families_json.as_deref(),
        structure_json: record.structure_json.as_deref(),
        gem_data_json: record.gem_data_json.as_deref(),
    };
    let recorded_system = record
        .crystal_system
        .as_deref()
        .and_then(crystal_system_from_name);
    let params = material_params(&material, &fields, recorded_system);
    write_material(conn, &params)?;
    let specific_gravity = params.specific_gravity.map(f64::from);
    let gem_data = custom_gem_data_from_columns(params.gem_data_json, params.crystal_system);
    let glow = recipe_fluorescence(record.color_recipe_json.as_deref())
        .unwrap_or_else(|| Fluorescence::new(Vec::new()));
    let relative_zones = write_side_rows(
        conn,
        side,
        &SaveZones {
            bands: bands.as_deref(),
            ..request
        },
        &mut material,
        &variants,
        is_copy,
    )?;
    Ok(PersistedOptics {
        material,
        relative_zones,
        is_physics,
        glow,
        specific_gravity,
        gem_data,
        authored: AuthoredDispersion {
            typed_coefficients,
            axis_curve_changed,
        },
    })
}

/// Deletes `name` as the dialog does, for unit tests: captures the draft, runs the transaction
/// and publishes. `Err` carries the message to toast on a blank name or database failure.
#[cfg(test)]
pub(super) fn apply_custom_material_delete(
    db: &Arc<Mutex<Database>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    name: &str,
) -> Result<DeletedCustomMaterial, String> {
    if name.is_empty() {
        return Err("No material name given to delete.".to_string());
    }
    let guard = db.lock().unwrap_or_else(PoisonError::into_inner);
    let mut draft = DraftRevision::capture(&guard, name)
        .map_err(|error| format!("Could not delete '{name}': {error:#}"))?;
    let existed = delete_with_draft(&guard, name, &mut draft)?;
    drop(guard);
    Ok(publish_deleted_material(render_ctx, name, existed))
}

pub(super) fn delete_with_draft(
    db: &Database,
    name: &str,
    draft: &mut DraftRevision,
) -> Result<bool, String> {
    if !draft.name.eq_ignore_ascii_case(name) {
        return Err(DELETE_NEEDS_ITS_NAME.to_owned());
    }
    let existed = draft
        .write(db, |conn, current| {
            if current.material.is_none() {
                return Ok(false);
            }
            ColorVariantRows::new(conn).delete_of_material(name)?;
            conn.execute(
                "DELETE FROM material_pattern WHERE material_name = ?1",
                [name],
            )?;
            conn.execute(
                "DELETE FROM material_zoning WHERE material_name = ?1",
                [name],
            )?;
            conn.execute(
                "DELETE FROM custom_gem_materials WHERE name = ?1 COLLATE NOCASE",
                [name],
            )?;
            Ok(true)
        })
        .map_err(|error| format!("Could not delete '{name}': {error:#}"))?;
    if existed {
        super::super::color_variant_store::forget_last_read(name);
    }
    Ok(existed)
}
