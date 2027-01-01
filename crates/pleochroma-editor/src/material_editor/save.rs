//! Resolving a material editor save: the form and the stored record become the record to store
//! and the live material the render traces.
//!
//! [`resolve_material_save`] performs every check and every derivation a save runs before the
//! library is touched. The vault write, the color zones and the render context stay in the
//! desktop app; both dialogs call it.

use pleochroma::{
    cast::f64_to_f32,
    optics::materials::{CrystalSystem, GemMaterial, OpticalCharacter},
};
use pleochroma_cut_core::{
    CrystalOrientation,
    material::{
        ColorMode, ColorModeError, DirectionRows, RayBandRows, absorption_bands_from_json,
        absorption_bands_to_json, absorption_ray_bands_from_json, absorption_ray_bands_to_json,
        crystal_system_name, custom_structure_from_json, inclusion_families_from_json,
        optical_character_name, per_axis_curve_problem, per_axis_dispersion_from_json,
        per_axis_dispersion_to_json, rows_for_character, with_custom_physics,
        with_custom_structure, with_default_orientation, with_library_bands,
        with_library_ray_bands,
    },
    native::dispersion_model_to_json,
};

use crate::{
    loading::{NumberExprError, eval_number},
    material::custom_material_name_problem,
    material_editor::{
        axis::DefaultAxisForm,
        curves::{CurvesForm, any_ray_changed},
        dispersion::model_from_save_json,
        form::{
            CUSTOM_KEEP_COLOR_INDEX, Keep, MaterialForm, SYSTEM_NOT_RECORDED,
            absorption_rgb_for_color_index, apply_classification, crystal_system_from_index,
        },
        optics::{SPECIFIC_GRAVITY_SENTENCE, index_problem, optics_problem},
        record::LibraryMaterialRecord,
        zone_colors::swatch_rows,
    },
};

/// What a material editor save resolves to: the record to store and the material the render
/// traces.
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedSave {
    /// The record the library stores.
    pub record: LibraryMaterialRecord,
    /// The live material the saved record describes: its default orientation baked into the
    /// axes and its per-axis curves, inclusion families and play-of-color structure applied.
    pub material: GemMaterial,
    /// Whether a coefficient model was typed in the Dispersion section.
    pub typed_coefficients: bool,
    /// Whether the save stores per-axis curves the cutter changed: neither the Cauchy fit the
    /// Curves switch starts from nor the curves the stored record already held.
    pub axis_curve_changed: bool,
    /// The recorded specific gravity, or `None` when none was entered.
    pub specific_gravity: Option<f32>,
    /// Whether the stored color recipe is a physics color.
    pub is_physics: bool,
    /// The body color the save puts into stored color zones and a stored pattern (their base):
    /// the single band rows the save stores, else those of a swatch that changed the stored
    /// color. `None` for an unchanged color, per-direction rows or a physics color.
    pub zone_bands: Option<Vec<[f32; 3]>>,
}

impl ResolvedSave {
    /// The color of the saved record as rows for a base zone: its band column, else the rows
    /// of its stored color triple. `None` for a column with rows per direction, and the base
    /// zone then stays.
    #[must_use]
    pub fn base_rows(&self) -> Option<Vec<[f32; 3]>> {
        self.record.absorption_bands_json.as_deref().map_or_else(
            || Some(swatch_rows(self.record.absorption_rgb)),
            absorption_bands_from_json,
        )
    }
}

/// Resolves `form` against the record `stored` it was filled from: every check and derivation
/// a material editor save runs.
///
/// `stored` is the record the dialog opened on, `None` for a new material. A [`Keep::Stored`]
/// field keeps `stored`'s column, or none without a stored record; the keep swatch
/// ([`CUSTOM_KEEP_COLOR_INDEX`]) without a color recipe keeps the stored color triple, and
/// without rows in the form keeps the stored band column. Per-ray rows that do not fit the
/// new optical character are converted ([`rows_for_character`]).
///
/// # Errors
///
/// The sentence for the user when the name is refused ([`custom_material_name_problem`]), the
/// optical character contradicts the birefringence or the biaxial delta ([`optics_problem`]),
/// the dispersion curve of an index and dispersion without coefficients cannot have that index
/// ([`index_problem`]), one ray would have a refractive index of 1 or less,
/// the dispersion model or the color recipe cannot be used, a per-axis curve cannot be used
/// or the curves lie in the wrong order ([`per_axis_curve_problem`]),
/// the crystal system index is invalid, bands cannot be stored, the colors of the directions
/// cannot be joined into one or the specific gravity is not a number above 0 and up to 30.
pub fn resolve_material_save(
    form: &MaterialForm,
    stored: Option<&LibraryMaterialRecord>,
) -> Result<ResolvedSave, String> {
    let name = form.name.trim();
    let system = check_form(name, form)?;
    let typed_coefficients = has_typed_coefficients(form);
    let dispersion_model = model_from_save_json(&form.dispersion_model_json)?;
    let (ri, disp) = dispersion_model
        .as_ref()
        .map_or((form.refractive_index, form.dispersion), |model| {
            (model.n_d(), model.delta_f_c())
        });
    let dispersion_model_text = dispersion_model.as_ref().map(dispersion_model_to_json);
    let color = resolve_color(&form.color_recipe_json, form.color_index, stored)?;
    let mut material = dispersion_model.map_or_else(
        || GemMaterial::new_custom(name, ri, disp, form.birefringence, color.abs_rgb),
        |model| {
            GemMaterial::new_custom_with_dispersion(name, model, form.birefringence, color.abs_rgb)
        },
    );
    if let Some(mode) = color.mode.as_ref().filter(|mode| mode.is_physics()) {
        material = material.with_chromophore_absorption(mode.resolve_tensor());
    }
    apply_classification(&mut material, form);
    let BodyColorRows {
        bands: band_rows,
        rays: ray_rows,
    } = body_color_rows(form, material.optical_character, color.is_physics)?;
    let (material, bands_json) = with_body_bands(material, band_rows.as_deref())?;
    let (mut material, ray_json) = with_body_rays(material, ray_rows.as_ref())?;
    let mut absorption_bands_json = ray_json.or(bands_json);
    // The keep swatch without rows in the form keeps the stored band column whole.
    if absorption_bands_json.is_none()
        && !color.is_physics
        && form.body_rays.is_none()
        && form.color_index == CUSTOM_KEEP_COLOR_INDEX
        && let Some(text) = kept_band_column(stored, material.optical_character)
    {
        material = with_kept_bands(material, &text);
        absorption_bands_json = Some(text);
    }
    let specific_gravity = parse_specific_gravity(&form.specific_gravity_text)?;
    let (tilt, azimuth, second) =
        resolve_axis(form.default_axis, stored, material.optical_character);
    let orientation = orientation_of(tilt, azimuth, second);
    let per_axis_dispersion_json = resolve_curves(&form.curves, &material, stored)?;
    let record = LibraryMaterialRecord {
        name: name.to_owned(),
        refractive_index: ri,
        dispersion: disp,
        birefringence: form.birefringence,
        absorption_rgb: color.abs_rgb,
        crystal_system: system.map(|system| crystal_system_name(system).to_owned()),
        optical_character: Some(optical_character_name(material.optical_character).to_owned()),
        biaxial_delta_beta_alpha: material.biaxial_delta_beta_alpha,
        per_axis_dispersion_json,
        specific_gravity,
        color_recipe_json: color.color_json,
        dispersion_model_json: dispersion_model_text,
        absorption_bands_json,
        c_axis_tilt_deg: tilt,
        c_axis_azimuth_deg: azimuth,
        c_axis_second_azimuth_deg: second,
        inclusion_families_json: keep_text(&form.families, stored, |record| {
            record.inclusion_families_json.as_deref()
        }),
        structure_json: keep_text(&form.structure, stored, |record| {
            record.structure_json.as_deref()
        }),
        gem_data_json: keep_text(&form.gem_data, stored, |record| {
            record.gem_data_json.as_deref()
        }),
    };
    let axis_curve_changed = curves_changed(form, &record, stored);
    let zone_bands = zone_bands_of(
        form,
        stored,
        &record,
        color.is_physics,
        band_rows.as_deref(),
        ray_rows.as_ref(),
    );
    let material = apply_render_physics(material, orientation, &record);
    if !material.principal_indices_exceed_one() {
        return Err(
            "One ray of this material would have a refractive index of 1 or less. Raise the \
             refractive index or use a smaller birefringence."
                .to_owned(),
        );
    }
    Ok(ResolvedSave {
        record,
        material,
        typed_coefficients,
        axis_curve_changed,
        specific_gravity,
        is_physics: color.is_physics,
        zone_bands,
    })
}

/// Whether the form holds a typed coefficient model.
fn has_typed_coefficients(form: &MaterialForm) -> bool {
    !form.dispersion_model_json.trim().is_empty()
}

/// The checks a save makes before it builds anything: the name, the crystal system index, the
/// optics and, without coefficients, the index. Returns the chosen crystal system.
fn check_form(name: &str, form: &MaterialForm) -> Result<Option<CrystalSystem>, String> {
    if let Some(problem) = custom_material_name_problem(name) {
        return Err(problem);
    }
    let system = crystal_system_from_index(form.crystal_system_index);
    if system.is_none() && form.crystal_system_index != SYSTEM_NOT_RECORDED {
        return Err("Choose a crystal system or Not recorded.".to_owned());
    }
    if let Some(problem) = optics_problem(
        form.optical_character_index,
        form.birefringence,
        form.biaxial_delta_beta_alpha,
    ) {
        return Err(problem.to_owned());
    }
    if !has_typed_coefficients(form)
        && let Some(problem) = index_problem(form.refractive_index, form.dispersion)
    {
        return Err(problem.to_owned());
    }
    Ok(system)
}

/// [`ResolvedSave::zone_bands`]: the form's `band_rows`, else the rows of a swatch that
/// changed the stored color of a material that is no physics color.
fn zone_bands_of(
    form: &MaterialForm,
    stored: Option<&LibraryMaterialRecord>,
    record: &LibraryMaterialRecord,
    is_physics: bool,
    band_rows: Option<&[[f32; 3]]>,
    ray_rows: Option<&RayBandRows>,
) -> Option<Vec<[f32; 3]>> {
    let swatch_changed = !is_physics
        && form.color_index != CUSTOM_KEEP_COLOR_INDEX
        && ray_rows.is_none()
        && stored.is_some_and(|stored| {
            stored.absorption_rgb.map(f32::to_bits) != record.absorption_rgb.map(f32::to_bits)
        });
    band_rows
        .map(<[[f32; 3]]>::to_vec)
        .or_else(|| swatch_changed.then(|| swatch_rows(record.absorption_rgb)))
}

/// The absorption rows of the body color, in the shape the material carries them.
#[derive(Default)]
struct BodyColorRows {
    /// The plain rows.
    bands: Option<Vec<[f32; 3]>>,
    /// One row set per direction.
    rays: Option<RayBandRows>,
}

/// The body color of `form` in the shape a material of `character` carries: plain rows, or one
/// row set per direction. Nothing for a physics color.
///
/// # Errors
///
/// The sentence for directions whose mean needs too many bands.
fn body_color_rows(
    form: &MaterialForm,
    character: OpticalCharacter,
    is_physics: bool,
) -> Result<BodyColorRows, String> {
    if is_physics {
        return Ok(BodyColorRows::default());
    }
    let bands = || form.body_bands.clone().filter(|rows| !rows.is_empty());
    let Some(rays) = form.body_rays.as_ref() else {
        return Ok(BodyColorRows {
            bands: bands(),
            rays: None,
        });
    };
    match rows_for_character(rays, character) {
        Some(DirectionRows::PerRay(rays)) => Ok(BodyColorRows {
            bands: bands(),
            rays: Some(rays),
        }),
        Some(DirectionRows::Single(rows)) => Ok(BodyColorRows {
            bands: (!rows.is_empty()).then_some(rows),
            rays: None,
        }),
        None => Err(
            "The colors of the directions cannot be joined into one. Pick a color for this \
             material."
                .to_owned(),
        ),
    }
}

/// The color of a material as the dialog left it.
struct ResolvedColor {
    /// The recipe with the chosen fantasy swatch applied; `None` without a recipe.
    mode: Option<ColorMode>,
    /// What an older build reads as `absorption_rgb`.
    abs_rgb: [f32; 3],
    /// The color payload to store.
    color_json: Option<String>,
    /// Whether the recipe is a physics color.
    is_physics: bool,
}

/// Reads the dialog's color recipe and swatch row into the stored color of a material.
///
/// The dialog hands over the full `ColorMode` JSON whenever the material has (or had) a
/// recipe: both payloads are persisted, and saving while fantasy is active keeps the recipe.
/// The keep swatch leaves a recipe's own color alone and, without a recipe, keeps the stored
/// triple.
fn resolve_color(
    color_recipe_json: &str,
    color_index: i32,
    stored: Option<&LibraryMaterialRecord>,
) -> Result<ResolvedColor, String> {
    let input_json = color_recipe_json.trim();
    let parsed = ColorMode::from_json(input_json);
    if !input_json.is_empty() && parsed.is_none() {
        return Err("The material's color recipe cannot be read.".to_owned());
    }
    let mut mode = parsed.clone();
    if let Some(mode) = mode.as_mut()
        && color_index != CUSTOM_KEEP_COLOR_INDEX
    {
        // A chosen swatch, also the all-zero Clear one: `fantasy_chosen` keeps it colorless
        // when the mode is switched to Fantasy later.
        mode.set_fantasy_rgb(absorption_rgb_for_color_index(color_index));
    }
    if mode.is_none() && color_index == CUSTOM_KEEP_COLOR_INDEX && stored.is_none() {
        return Err(
            "The original custom color is unavailable. Reopen the material editor.".to_owned(),
        );
    }
    let abs_rgb = mode.as_ref().map_or_else(
        || {
            if color_index == CUSTOM_KEEP_COLOR_INDEX {
                stored.map_or([0.0; 3], |record| record.absorption_rgb)
            } else {
                absorption_rgb_for_color_index(color_index)
            }
        },
        ColorMode::fallback_rgb,
    );
    // A payload the swatch row left alone is stored exactly as it came: re-serialising it
    // could change the last digit of an amount, and saving without a change must not rewrite
    // the material (the physics editor may be hidden, so nobody asked for a change).
    let color_json = color_payload(mode.as_ref(), parsed.as_ref(), input_json)?;
    let is_physics = mode.as_ref().is_some_and(ColorMode::is_physics);
    Ok(ResolvedColor {
        mode,
        abs_rgb,
        color_json,
        is_physics,
    })
}

/// The color payload to store: `input_json` as it came when the swatch row left `mode` equal
/// to `parsed`, else `mode` re-serialised; `None` without a recipe.
fn color_payload(
    mode: Option<&ColorMode>,
    parsed: Option<&ColorMode>,
    input_json: &str,
) -> Result<Option<String>, String> {
    match mode {
        None => Ok(None),
        Some(mode) if parsed == Some(mode) => Ok(Some(input_json.to_string())),
        Some(mode) => mode
            .try_to_json()
            .map(Some)
            .map_err(|error| color_refusal(&error)),
    }
}

/// The sentence for a color that cannot be stored; it names what is wrong.
#[must_use]
pub fn color_refusal(error: &ColorModeError) -> String {
    match error {
        ColorModeError::NonFinite { field } => {
            format!("The color cannot be saved: it has a value that is not a number in {field}.")
        }
        ColorModeError::Unreadable(reason) => format!("The color cannot be saved: {reason}."),
    }
}

/// `material` with the seven-band `rows` applied, and the JSON they are stored as. `Err` when
/// they cannot be stored: too many, or not reproduced by the JSON.
fn with_body_bands(
    material: GemMaterial,
    rows: Option<&[[f32; 3]]>,
) -> Result<(GemMaterial, Option<String>), String> {
    let bands_json = rows.and_then(absorption_bands_to_json);
    let Some(rows) = rows else {
        return Ok((material, bands_json));
    };
    let max = pleochroma::optics::materials::variants::MAX_VARIANT_BANDS;
    if rows.len() > max
        || bands_json
            .as_deref()
            .and_then(absorption_bands_from_json)
            .as_deref()
            != Some(rows)
    {
        return Err("The material's absorption bands cannot be stored.".to_owned());
    }
    Ok((with_library_bands(material, rows), bands_json))
}

/// `material` with the per-direction band `rays` applied, and the JSON they are stored as.
/// `Err` when they exceed the supported count or cannot be stored.
fn with_body_rays(
    material: GemMaterial,
    rays: Option<&RayBandRows>,
) -> Result<(GemMaterial, Option<String>), String> {
    let ray_json = rays.and_then(absorption_ray_bands_to_json);
    let Some(rays) = rays else {
        return Ok((material, ray_json));
    };
    let max = pleochroma::optics::materials::variants::MAX_VARIANT_BANDS;
    if rays.o.len() > max
        || rays.e.len() > max
        || rays.beta.as_ref().is_some_and(|bands| bands.len() > max)
    {
        return Err(
            "The material's per-direction absorption bands exceed the supported count.".to_owned(),
        );
    }
    if ray_json.is_none() {
        return Err("The material's absorption bands cannot be stored.".to_owned());
    }
    Ok((with_library_ray_bands(material, rays), ray_json))
}

/// The stored band column a keep-swatch save may keep for a material of `character`: not
/// per-ray rows made for another number of rays, which the row could not be reopened with.
fn kept_band_column(
    stored: Option<&LibraryMaterialRecord>,
    character: OpticalCharacter,
) -> Option<String> {
    let text = stored?.absorption_bands_json.as_deref()?;
    let misfit = absorption_ray_bands_from_json(text).is_some_and(|rays| !rays.fits(character));
    (!misfit).then(|| text.to_owned())
}

/// `material` colored by a stored band column the keep swatch kept without the form carrying
/// the rows: the per-ray rows when they fit the material's optical character, else the
/// seven-band rows. Text that cannot be read leaves the material as it is.
fn with_kept_bands(material: GemMaterial, text: &str) -> GemMaterial {
    if let Some(rays) = absorption_ray_bands_from_json(text)
        && rays.fits(material.optical_character)
    {
        return with_library_ray_bands(material, &rays);
    }
    match absorption_bands_from_json(text) {
        Some(rows) => with_library_bands(material, &rows),
        None => material,
    }
}

/// Why a specific-gravity field's `text` cannot be saved, `None` for one that can: blank, or a
/// number above 0 and up to 30.
#[must_use]
pub fn specific_gravity_problem(text: &str) -> Option<String> {
    parse_specific_gravity(text).err()
}

/// The specific gravity a field's `text` records; `None` for a blank text and for one that
/// cannot be saved.
#[must_use]
pub fn specific_gravity_value(text: &str) -> Option<f32> {
    parse_specific_gravity(text).ok().flatten()
}

/// What a dialog without a specific-gravity field says before a save that removes the stored
/// one, whose text is `text`; `None` when the save keeps it.
#[must_use]
pub fn removed_gravity_note(text: &str) -> Option<String> {
    specific_gravity_problem(text).map(|_| {
        format!(
            "This material's stored specific gravity ({}) is not usable. Saving removes it.",
            text.trim()
        )
    })
}

/// The form a dialog without a specific-gravity field saves: `form`, with a stored specific
/// gravity that cannot be saved left unrecorded ([`removed_gravity_note`] says so beforehand).
#[must_use]
pub fn without_unusable_gravity(form: &MaterialForm) -> MaterialForm {
    let mut saved = form.clone();
    if specific_gravity_problem(&saved.specific_gravity_text).is_some() {
        saved.specific_gravity_text.clear();
    }
    saved
}

/// The recorded specific gravity of `text`: `None` for a blank field, the number when it is
/// above 0.0001 and at most 30. Read by [`eval_number`]: a decimal comma and arithmetic are
/// fine.
///
/// # Errors
///
/// The dialog's sentence when the text is not a number above 0 and up to 30, and what to type
/// when it mixes a decimal comma and a point.
fn parse_specific_gravity(text: &str) -> Result<Option<f32>, String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    match eval_number(trimmed, None) {
        Ok(value) => {
            let value = f64_to_f32(value);
            if value.is_finite() && value > 0.0 && value <= 30.0 {
                Ok((value > 0.0001).then_some(value))
            } else {
                Err(SPECIFIC_GRAVITY_SENTENCE.to_owned())
            }
        }
        Err(error @ NumberExprError::CommaDecimal { .. }) => {
            Err(error.message("Specific gravity", trimmed))
        }
        Err(_) => Err(SPECIFIC_GRAVITY_SENTENCE.to_owned()),
    }
}

/// The per-axis curves column a save writes: [`Keep::Stored`] keeps the stored record's text
/// verbatim (`None` without a stored record); [`Keep::Set`] resolves the form's curves for
/// the optical character of `material` and stores their JSON (`None` in the Simple mode and
/// for an isotropic material).
///
/// # Errors
///
/// The sentence [`CurvesForm::resolve`] gives when a curve the character needs is not a
/// usable model, and the one of [`per_axis_curve_problem`] when `material` cannot use the
/// curves. Kept curves the stored record could not use either do not block the save.
fn resolve_curves(
    keep: &Keep<CurvesForm>,
    material: &GemMaterial,
    stored: Option<&LibraryMaterialRecord>,
) -> Result<Option<String>, String> {
    let text = match keep {
        Keep::Stored => stored.and_then(|record| record.per_axis_dispersion_json.clone()),
        Keep::Set(curves) => {
            let resolved = curves.resolve(material.optical_character)?;
            resolved.as_ref().and_then(per_axis_dispersion_to_json)
        }
    };
    if let Some(curves) = text.as_deref().and_then(per_axis_dispersion_from_json)
        && let Some(problem) = per_axis_curve_problem(material, &curves)
    {
        let unused_before = matches!(keep, Keep::Stored)
            && stored.is_some_and(|record| record.as_library().unused_curves_sentence().is_some());
        if !unused_before {
            return Err(format!(
                "{problem} Check the Per-Axis Curves section and try again."
            ));
        }
    }
    Ok(text)
}

/// Whether `record` holds a per-axis curve the cutter changed: a ray that is neither what its
/// fields were last filled with ([`MaterialForm::curves_filled`]) nor what `stored` held.
fn curves_changed(
    form: &MaterialForm,
    record: &LibraryMaterialRecord,
    stored: Option<&LibraryMaterialRecord>,
) -> bool {
    let held = stored.and_then(|stored| stored.per_axis_dispersion_json.as_deref());
    record
        .per_axis_dispersion_json
        .as_deref()
        .is_some_and(|written| any_ray_changed(written, &form.curves_filled, held))
}

/// The three stored c-axis columns a save writes: the stored record's verbatim for
/// [`Keep::Stored`], the form's axis resolved for the material's optical character for
/// [`Keep::Set`].
fn resolve_axis(
    keep: Keep<DefaultAxisForm>,
    stored: Option<&LibraryMaterialRecord>,
    character: OpticalCharacter,
) -> (Option<f32>, Option<f32>, Option<f32>) {
    match keep {
        Keep::Stored => stored.map_or((None, None, None), |record| {
            (
                record.c_axis_tilt_deg,
                record.c_axis_azimuth_deg,
                record.c_axis_second_azimuth_deg,
            )
        }),
        Keep::Set(axis) => {
            let axis = axis.resolved(character);
            (axis.tilt, axis.azimuth, axis.second)
        }
    }
}

/// The default orientation the three stored columns describe: tilt and azimuth both stored
/// and finite, with the Second Axis turn riding along when it is finite.
fn orientation_of(
    tilt: Option<f32>,
    azimuth: Option<f32>,
    second: Option<f32>,
) -> Option<CrystalOrientation> {
    let tilt = tilt.filter(|value| value.is_finite())?;
    let azimuth = azimuth.filter(|value| value.is_finite())?;
    let second = second.filter(|value| value.is_finite()).map(f64::from);
    Some(CrystalOrientation::from_angles(
        f64::from(tilt),
        f64::from(azimuth),
        second,
    ))
}

/// The text a save writes for a column that may be kept from the stored record.
///
/// [`Keep::Stored`] copies the stored column verbatim (`None` without a stored record);
/// [`Keep::Set`] stores its text verbatim and clears the column for a blank text or `None`.
fn keep_text(
    keep: &Keep<Option<String>>,
    stored: Option<&LibraryMaterialRecord>,
    column: impl FnOnce(&LibraryMaterialRecord) -> Option<&str>,
) -> Option<String> {
    match keep {
        Keep::Stored => stored.and_then(|record| column(record).map(str::to_owned)),
        Keep::Set(text) => text.clone().filter(|value| !value.trim().is_empty()),
    }
}

/// `material` with its default orientation baked into the axes, then the per-axis curves,
/// inclusion families and play-of-color structure the record's texts hold.
///
/// Curves the material cannot use are left off, as the library row leaves them
/// off. [`resolve_curves`] has refused every such curve a save must not keep.
fn apply_render_physics(
    material: GemMaterial,
    orientation: Option<CrystalOrientation>,
    record: &LibraryMaterialRecord,
) -> GemMaterial {
    let per_axis = record
        .per_axis_dispersion_json
        .as_deref()
        .and_then(per_axis_dispersion_from_json)
        .filter(|curves| per_axis_curve_problem(&material, curves).is_none());
    let families = record
        .inclusion_families_json
        .as_deref()
        .and_then(inclusion_families_from_json);
    let structure = record
        .structure_json
        .as_deref()
        .and_then(custom_structure_from_json);
    let material = with_default_orientation(material, orientation);
    let material = with_custom_physics(material, per_axis, families.as_deref(), orientation);
    with_custom_structure(material, structure.as_ref())
}

#[cfg(test)]
mod tests {
    use super::{ColorMode, ColorModeError, color_payload, color_refusal};
    use pleochroma::optics::chromophore::ColorRecipe;

    const NOT_A_NUMBER: &str =
        "The color cannot be saved: it has a value that is not a number in last_recipe.strength.";

    #[test]
    fn a_color_that_cannot_be_stored_is_refused_in_one_sentence() {
        let non_finite = color_refusal(&ColorModeError::NonFinite {
            field: "last_recipe.strength",
        });
        assert_eq!(non_finite, NOT_A_NUMBER);
        let unreadable = color_refusal(&ColorModeError::Unreadable("bad text".into()));
        assert_eq!(unreadable, "The color cannot be saved: bad text.");
        for sentence in [&non_finite, &unreadable] {
            assert_eq!(sentence.matches("cannot be").count(), 1, "{sentence}");
        }

        let mode = ColorMode::fantasy([0.1, 0.2, 0.3]);
        let changed = ColorMode::fantasy([0.3, 0.2, 0.1]);
        assert_eq!(color_payload(None, None, ""), Ok(None));
        assert_eq!(
            color_payload(Some(&mode), Some(&mode), "as it came"),
            Ok(Some("as it came".to_string()))
        );
        assert_eq!(
            color_payload(Some(&changed), Some(&mode), "as it came"),
            Ok(Some(changed.try_to_json().expect("a finite color")))
        );
        let mut recipe = ColorRecipe::new("corundum", 1);
        recipe.strength = f64::NAN;
        let broken = ColorMode::physics(recipe, [0.0; 3]);
        assert_eq!(
            color_payload(Some(&broken), None, ""),
            Err(NOT_A_NUMBER.to_string())
        );
    }
}
