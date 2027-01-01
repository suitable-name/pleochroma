//! A custom material's snapshot in a design file ([`CustomMaterialSnapshot`]): how its color
//! reads, how a [`GemMaterial`] is rebuilt from it, and which of its numbers are refused.

use super::{
    axis_curves::snapshot_physics_parts,
    convert::{narrow, stored_f64},
};
use crate::{
    crystal_axis::CrystalOrientation,
    material::{
        ColorMode, ColorModeError, CustomBuild, PER_MM_PATH_SCALE, RayBandRows,
        biaxial_character_from_deltas, crystal_system_from_name, custom_base,
        custom_structure_from_json, drop_beta_without_host, inclusion_families_from_json,
        is_biaxial, optical_character_from_name, per_axis_curve_problem,
        per_axis_dispersion_of_snapshot,
    },
};
use pleochroma::optics::materials::GemMaterial;
use pleochroma_formats::native::{ColorRecipeDto, CustomMaterialSnapshot, design::DesignFileError};

/// How a native snapshot's color reads: which payload the file really carries.
#[derive(Debug, Clone, PartialEq)]
pub enum SnapshotColor {
    /// No recipe: the top-level `absorption_rgb` is the color (fantasy, or a file written
    /// before physics color existed).
    Fantasy,
    /// A recipe whose fallback color still matches the top-level `absorption_rgb`, so the
    /// recipe is the color.
    Physics(ColorMode),
    /// A recipe, but the top-level `absorption_rgb` differs from the fallback the DTO recorded:
    /// an older build edited the color. Treated as fantasy-edited; the caller asks the user
    /// whether to keep the physics recipe (the [`ColorMode`] is that recipe).
    EditedElsewhere(ColorMode),
}

/// Reads `snapshot`'s color payload: see [`SnapshotColor`]. An unreadable recipe JSON is
/// treated as [`SnapshotColor::Fantasy`] (the fallback color is still there).
#[must_use]
pub fn snapshot_color(snapshot: &CustomMaterialSnapshot) -> SnapshotColor {
    let Some(dto) = &snapshot.color_recipe else {
        return SnapshotColor::Fantasy;
    };
    let Some(mode) = ColorMode::from_json(&dto.recipe_json) else {
        return SnapshotColor::Fantasy;
    };
    // A fantasy-active material renders from the top-level color, so the parked recipe is
    // ignored.
    if !mode.is_physics() {
        return SnapshotColor::Fantasy;
    }
    // Compared as `f32`, the precision `with_body_color` stores them at.
    let recorded = dto.fallback_rgb.map(narrow);
    let top_level = snapshot.body_color().unwrap_or([0.0; 3]);
    // Exact equality is meant: both sides are `f32` values stored at the same precision, so
    // equal means the snapshot was not edited (`float_cmp` is allowed in `Cargo.toml`).
    let unchanged = top_level == recorded;
    if unchanged {
        SnapshotColor::Physics(mode)
    } else {
        SnapshotColor::EditedElsewhere(mode)
    }
}

/// The DTO recording `mode` for the native file.
///
/// `fallback_rgb` is the exact value the caller
/// writes as the top-level `absorption_rgb` ([`ColorMode::fallback_rgb`]). An error when
/// the payload cannot be stored: an unreadable text would read back as "no color mode", so
/// there is no DTO to write.
///
/// # Errors
///
/// The [`ColorModeError`] of [`ColorMode::try_to_json`] (a non-finite number names its field):
/// the caller tells the user the color cannot be saved instead of dropping it.
pub fn try_color_recipe_dto(mode: &ColorMode) -> Result<ColorRecipeDto, ColorModeError> {
    Ok(ColorRecipeDto {
        recipe_json: mode.try_to_json()?,
        fallback_rgb: mode.fallback_rgb().map(stored_f64),
    })
}

const fn snapshot_error(reason: String) -> DesignFileError {
    DesignFileError::InvalidField {
        field: "material.custom",
        reason,
    }
}

/// Whether the numbers of `snapshot` can be a material: the checks a file's snapshot passes
/// before it is rebuilt by [`try_gem_material_from_custom_snapshot`].
///
/// # Errors
///
/// [`DesignFileError::InvalidField`] for `material.custom` when the mean refractive index is
/// not a finite number of at least 1 at the renderer's precision, the dispersion or
/// birefringence offset is not finite, the body color is not three finite numbers that are
/// not negative, or the biaxial delta is not finite (or is negative, for a snapshot that names
/// a biaxial character).
///
/// The built material is checked a second time by `GemMaterial::validate` in
/// [`try_gem_material_from_custom_snapshot`].
pub fn check_custom_snapshot(snapshot: &CustomMaterialSnapshot) -> Result<(), DesignFileError> {
    let mean_ri = narrow(snapshot.mean_ri);
    if !mean_ri.is_finite() || mean_ri < 1.0 {
        return Err(snapshot_error(format!(
            "mean_ri {} is not a finite number of at least 1",
            snapshot.mean_ri
        )));
    }
    if !narrow(snapshot.dispersion_delta).is_finite() {
        return Err(snapshot_error(format!(
            "dispersion_delta {} is not a finite number",
            snapshot.dispersion_delta
        )));
    }
    if !narrow(snapshot.birefringence_delta).is_finite() {
        return Err(snapshot_error(format!(
            "birefringence_delta {} is not a finite number",
            snapshot.birefringence_delta
        )));
    }
    if let Some(rgb) = snapshot.absorption_rgb
        && !rgb.map(narrow).iter().all(|v| v.is_finite() && *v >= 0.0)
    {
        return Err(snapshot_error(format!(
            "absorption_rgb {rgb:?} must be three finite numbers, none negative"
        )));
    }
    if let Some(delta) = snapshot.biaxial_delta_beta_alpha {
        let named_biaxial =
            optical_character_from_name(&snapshot.optical_character).is_some_and(is_biaxial);
        if !narrow(delta).is_finite() || (named_biaxial && delta < 0.0) {
            return Err(snapshot_error(format!(
                "biaxial_delta_beta_alpha {delta} is not a usable delta"
            )));
        }
    }
    Ok(())
}

/// One sentence for each part of `snapshot` that is left out when the material is built.
///
/// These are the parts [`try_gem_material_from_custom_snapshot`] cannot
/// use and leaves out (the file still holds it): an unusable dispersion model, per-axis curves
/// that are invalid or in the wrong order, per-ray
/// absorption rows, color recipe, inclusion table or structure text, the biaxial delta of a
/// material named biaxial when the delta is not between zero and the birefringence, and the
/// third (beta) band set of a biaxial material without a usable delta (of any material without
/// one, for a recipe).
#[must_use]
pub fn custom_snapshot_notes(snapshot: &CustomMaterialSnapshot) -> Vec<String> {
    let mut notes = Vec::new();
    if let Some(dto) = &snapshot.dispersion_model
        && super::dispersion_dto::dispersion_model_from_dto(dto).is_none()
    {
        notes.push(
            "The custom material's dispersion model is not usable; its refractive index and \
             dispersion offset are used instead."
                .to_owned(),
        );
    }
    let axis_curves = [
        &snapshot.dispersion_model_e,
        &snapshot.dispersion_model_alpha,
        &snapshot.dispersion_model_gamma,
    ];
    if axis_curves.iter().any(|curve| curve.is_some())
        && per_axis_dispersion_of_snapshot(snapshot).is_none()
    {
        notes.push(
            "The custom material's per-axis dispersion curves are not usable (a curve is \
             invalid or its partner is missing) and were left out."
                .to_owned(),
        );
    }
    notes.extend(unused_snapshot_curves_sentence(snapshot));
    if let Some(table) = &snapshot.absorption_ray_bands_per_mm
        && RayBandRows::from_table(table).is_none()
    {
        notes.push(
            "The custom material's per-ray absorption rows are not usable and were left out."
                .to_owned(),
        );
    }
    if let Some(dto) = &snapshot.color_recipe
        && ColorMode::from_json(&dto.recipe_json).is_none()
    {
        notes.push(
            "The custom material's color recipe cannot be read; its stored color is used."
                .to_owned(),
        );
    }
    if let Some(text) = snapshot.inclusions.as_deref()
        && inclusion_families_from_json(text).is_none()
    {
        notes.push(
            "The custom material's inclusion table cannot be read and was left out.".to_owned(),
        );
    }
    if let Some(text) = snapshot.structure.as_deref()
        && custom_structure_from_json(text).is_none()
    {
        notes.push("The custom material's structure cannot be read and was left out.".to_owned());
    }
    if let Some(delta) = snapshot.biaxial_delta_beta_alpha
        && optical_character_from_name(&snapshot.optical_character).is_some_and(is_biaxial)
        && biaxial_character_from_deltas(delta, snapshot.birefringence_delta).is_none()
    {
        notes.push(
            "The custom material's biaxial delta is not between zero and its birefringence and \
             was left out."
                .to_owned(),
        );
    }
    if leaves_out_a_beta_set(snapshot) {
        notes.push(
            "The custom material's third (beta) absorption band set has no biaxial delta to \
             go with it and was left out."
                .to_owned(),
        );
    }
    notes
}

/// The sentence saying that the per-axis curves `snapshot` carries are not used.
///
/// Their order is broken ([`per_axis_curve_problem`]). `None` when it carries none that the
/// material reads, or they are used. The sentence is one of [`custom_snapshot_notes`]; a front
/// end that tells of the carried material apart asks for it alone.
#[must_use]
pub fn unused_snapshot_curves_sentence(snapshot: &CustomMaterialSnapshot) -> Option<String> {
    let curves = per_axis_dispersion_of_snapshot(snapshot)?;
    let problem =
        per_axis_curve_problem(&gem_material_from_custom_snapshot("", snapshot), &curves)?;
    Some(format!(
        "The custom material's per-axis curves are not used. {problem}"
    ))
}

/// Whether the build drops a third (beta) band set of the color `snapshot` renders with.
fn leaves_out_a_beta_set(snapshot: &CustomMaterialSnapshot) -> bool {
    let (from_recipe, holds_beta) = match snapshot_color(snapshot) {
        SnapshotColor::Physics(mode) => (
            true,
            mode.resolve_tensor()
                .beta_ray
                .is_some_and(|bands| !bands.is_empty()),
        ),
        SnapshotColor::Fantasy | SnapshotColor::EditedElsewhere(_) => (
            false,
            snapshot
                .absorption_ray_bands_per_mm
                .as_ref()
                .and_then(RayBandRows::from_table)
                .is_some_and(|rays| rays.is_biaxial()),
        ),
    };
    if !holds_beta {
        return false;
    }
    let material = gem_material_from_custom_snapshot("", snapshot);
    // Rows of three directions do not fit a material that is not biaxial, so they are ignored
    // as a whole there; a recipe applies to any material and loses only its beta set.
    material.biaxial_delta_beta_alpha.is_none()
        && (from_recipe || is_biaxial(material.optical_character))
}

/// Reconstructs a session-local [`GemMaterial`] from a design file's custom-material snapshot.
///
/// It builds the material from the numbers as they are, without the checks of
/// [`check_custom_snapshot`]; [`try_gem_material_from_custom_snapshot`] runs them first. Not
/// checked: the crate's readers call [`try_gem_material_from_custom_snapshot`].
///
/// This function reads the snapshot; the build order itself is `CustomBuild::build` in
/// `crate::material`, which `LibraryMaterial::gem_material` calls too. Where the two sources
/// differ (the test for an active recipe, the rule for the seven-band rows) each keeps its own
/// rule, named in a comment at the call.
///
/// Used for a material name that resolves against no catalogue this build has (see
/// [`CustomMaterialSnapshot`]). The caller registers the result under the design's
/// `material.name`, so the real optics survive instead of falling back to
/// [`GemMaterial::diamond`].
///
/// The body color is [`CustomMaterialSnapshot::absorption_rgb`]. A snapshot with none restores
/// colorless (`[0.0; 3]`). The crystal system and optical character come from the snapshot's
/// name strings when recognised, as a library row's do. An empty or unknown name keeps what
/// [`GemMaterial::new_custom`] infers from the sign of `birefringence_delta`. The exception is a
/// usable [`CustomMaterialSnapshot::biaxial_delta_beta_alpha`], which sets the biaxial character
/// by [`biaxial_character_from_deltas`], because the delta is only written for biaxial
/// materials. A parsed name still wins, and a delta that the rule rejects changes nothing.
/// As for a library row, the delta reaches the material only for a biaxial character and only
/// when that rule accepts it (zero, a negative number or more than the birefringence is left
/// out, and [`custom_snapshot_notes`] says so), and a biaxial material holds the magnitude of its
/// birefringence, whatever sign the file stored.
///
/// Per-axis curves in the wrong order ([`per_axis_curve_problem`]) are left out, and
/// [`custom_snapshot_notes`] says so.
///
/// A biaxial material saved without its delta restores with the biaxial character and no delta.
/// The biaxial-only physics (per-axis curves, second-axis data) stays off until the material is
/// saved again from a library row that has the delta.
///
/// Per-ray rows ([`CustomMaterialSnapshot::absorption_ray_bands_per_mm`]) that fit the optical
/// character color the stone per direction with `with_library_ray_bands`, as a library row
/// does. They win over the isotropic rows. A third (beta) set without a usable biaxial delta is
/// dropped and the other two stay, as for a library row.
///
/// A physics recipe renders from its stored `resolved_bands`, never a re-resolve. If an older
/// build edited the top-level color ([`SnapshotColor::EditedElsewhere`]), this restores the
/// edited color. Use [`try_gem_material_from_custom_snapshot_keeping_recipe`] to keep the recipe.
///
/// A usable [`CustomMaterialSnapshot::dispersion_model`] rebuilds the material from that curve
/// (`GemMaterial::new_custom_with_dispersion`). Without one, or when
/// [`pleochroma::optics::dispersion::DispersionModel::validate`] refuses it, the Cauchy fit of
/// `mean_ri` and `dispersion_delta` is used.
#[must_use]
pub fn gem_material_from_custom_snapshot(
    name: &str,
    snapshot: &CustomMaterialSnapshot,
) -> GemMaterial {
    let birefringence = narrow(snapshot.birefringence_delta);
    let color = snapshot.body_color().unwrap_or([0.0, 0.0, 0.0]);
    let base = custom_base(
        name,
        snapshot
            .dispersion_model
            .as_ref()
            .and_then(super::dispersion_dto::dispersion_model_from_dto),
        narrow(snapshot.mean_ri),
        narrow(snapshot.dispersion_delta),
        birefringence,
        color,
    );
    // Names win over `new_custom`'s inference, as in a library row
    // (`LibraryMaterial::gem_material`). Without a usable name, a biaxial delta picks the
    // biaxial character. The rule reads the stored `f64` values as they are (a row reads its
    // safe `f32` values, widened).
    let delta_rule =
        |delta: f64| biaxial_character_from_deltas(delta, snapshot.birefringence_delta);
    let named = optical_character_from_name(&snapshot.optical_character);
    let from_delta = || snapshot.biaxial_delta_beta_alpha.and_then(delta_rule);
    // The default crystal axis, when the file carries both angles. It is baked in as a library
    // row bakes it, so the axis renders without the row. A number that is not finite is no angle,
    // as for a library row (`LibraryMaterial::default_orientation`).
    let (tilt, azimuth, second) = snapshot.default_orientation();
    let finite = |angle: Option<f32>| angle.filter(|angle| angle.is_finite());
    let orientation = finite(tilt).zip(finite(azimuth)).map(|(tilt, azimuth)| {
        CrystalOrientation::from_angles(
            f64::from(tilt),
            f64::from(azimuth),
            finite(second).map(f64::from),
        )
    });
    // The render-physics data (per-axis curves, inclusion families, a named structure) is
    // applied last by the shared build, as `with_snapshot_physics` applies it.
    let (per_axis, families, structure) = snapshot_physics_parts(snapshot);
    // The stored delta is passed on only when the optic-sign rule accepts it, as a library row
    // passes its own (`LibraryMaterial::gem_material`). Where the two sources still differ, this
    // adapter keeps the file's reading: a recipe is active only for `SnapshotColor::Physics` (an
    // edited top-level color is not one), and the seven-band rows are the stored rows as they
    // are (the build drops an unusable row, a row refuses the whole list).
    // The per-ray rows win over the isotropic rows, as in a library row, but only when they fit
    // the optical character; a table that does not fit is ignored, never applied with the wrong
    // number of rays. The bands are per millimetre, and the render setup picks the real scale.
    let physics_tensor = match snapshot_color(snapshot) {
        SnapshotColor::Physics(mode) => Some(mode.resolve_tensor()),
        SnapshotColor::Fantasy | SnapshotColor::EditedElsewhere(_) => None,
    };
    let mut material = CustomBuild {
        base,
        crystal_system: crystal_system_from_name(&snapshot.crystal_system),
        optical_character: named.or_else(from_delta),
        biaxial_delta: snapshot
            .biaxial_delta_beta_alpha
            .filter(|&delta| delta_rule(delta).is_some())
            .map(narrow),
        physics_tensor,
        ray_bands: snapshot
            .absorption_ray_bands_per_mm
            .as_ref()
            .and_then(RayBandRows::from_table),
        bands: snapshot.absorption_bands(),
        orientation,
        per_axis,
        families,
        structure,
    }
    .build();
    // Curves whose order is broken are left out, as for a library row; the load note says so
    // (`custom_snapshot_notes`).
    if per_axis.is_some_and(|curves| per_axis_curve_problem(&material, &curves).is_some()) {
        material.uniaxial_extraordinary_dispersion = None;
        material.biaxial_principal_dispersion = None;
    }
    material
}

/// Reconstructs a session-local [`GemMaterial`] from a snapshot that passes
/// [`check_custom_snapshot`] and builds a material that passes `GemMaterial::validate`.
///
/// The material is built as the crate-private builder builds it.
///
/// # Errors
///
/// The error of [`check_custom_snapshot`], or [`DesignFileError::InvalidField`] for
/// `material.custom` with the text of the [`pleochroma::optics::materials::MaterialProblem`] the
/// built material fails (`GemMaterial::validate`).
pub fn try_gem_material_from_custom_snapshot(
    name: &str,
    snapshot: &CustomMaterialSnapshot,
) -> Result<GemMaterial, DesignFileError> {
    check_custom_snapshot(snapshot)?;
    let material = gem_material_from_custom_snapshot(name, snapshot);
    material
        .validate()
        .map_err(|problem| snapshot_error(problem.to_string()))?;
    Ok(material)
}

/// Like [`try_gem_material_from_custom_snapshot`], but a recipe wins even when an older build
/// edited the top-level color (the user's "keep physics recipe" choice).
///
/// # Errors
///
/// The error of [`check_custom_snapshot`], or [`DesignFileError::InvalidField`] for
/// `material.custom` with the text of the [`pleochroma::optics::materials::MaterialProblem`] the
/// built material fails (`GemMaterial::validate`).
pub fn try_gem_material_from_custom_snapshot_keeping_recipe(
    name: &str,
    snapshot: &CustomMaterialSnapshot,
) -> Result<GemMaterial, DesignFileError> {
    let mut mat = try_gem_material_from_custom_snapshot(name, snapshot)?;
    if let SnapshotColor::EditedElsewhere(mode) = snapshot_color(snapshot) {
        mat = mat.with_chromophore_absorption(mode.resolve_tensor());
        // The recipe's bands are per millimetre and take the path scale of every other
        // per-millimetre color, as an active recipe does in the shared build. The edited color
        // the material was built with first is a triple in model units, with another scale.
        mat.absorption_path_scale = PER_MM_PATH_SCALE;
        drop_beta_without_host(&mut mat);
    }
    Ok(mat)
}
