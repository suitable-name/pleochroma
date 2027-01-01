//! The storage API of rough color.
//!
//! Every function the Rough color UI calls to save, load and delete a plan's color, photos,
//! pose choices, a material's zones and a render job's zones.
//!
//! All functions take the vault [`Database`] (callers hold the `Mutex` guard) and return an
//! `anyhow::Result`; "nothing stored" is `Ok(None)` / an empty collection, never an error, and a
//! stored text that does not parse is an `Err` with a sentence the UI can show. Reads work on a
//! read-only database (and on one no build has written to yet, which simply has nothing).
//!
//! The vault tables are opaque to the vault; the formats are those of
//! `pleochroma_cut_core::rough_plan::zoned_plan` (JSON for zones and fit, packed bytes for
//! photos). See the parent module for the flows these functions serve.
//!
//! # Function index
//!
//! | area | functions |
//! |---|---|
//! | rough color | `save_rough_colour_if_unchanged` (fixtures), [`load_rough_colour`] |
//! | photos | [`photos_of_rows`] (written with the color) |
//! | pose choice | [`load_pose_choices`] (written by the pose job) |
//! | material zones | [`load_material_zoning`] |
//! | material zones | [`with_stored_zoning`] |
//! | material zones | [`attach_zoning_reporting`], [`apply_stored_zoning`] |
//! | adopt | [`stage_adoption`] |
//! | render jobs | [`attach_job_zoning`], [`complete_job_zoning`], [`delete_job_zoning`] |
//! | housekeeping | [`prune_orphans`] |

use anyhow::{Context, Result, bail};
use pleochroma::optics::{materials::GemMaterial, zoning::ZonedAbsorption};
use pleochroma_cut_core::rough_plan::{
    photometry::ResampledImage,
    zoned_plan::{
        PhotoBlobRef, PhotoEncoding, RoughColour, ZONING_FORMAT_VERSION, blobs_from_resampled,
        check_version, decode_zoned, encode_zoned, resampled_from_blobs,
    },
};
use pleochroma_editor::color_pattern::records::{install_decoded_zoning, install_zoning};
use pleochroma_net::SceneState;
use pleochroma_render_jobs::{RenderJobFile, format_for};
use pleochroma_vault::{
    db::sqlite::Database,
    model::{
        material::material_name_key,
        zoning::{MaterialZoningRow, RoughColourPhotoRow, RoughColourRow},
    },
};
use std::collections::{BTreeMap, HashMap};
use tracing::warn;

// ---- rough color ----------------------------------------------------------------------------

/// The rough color of plan `plan_id`, or `None` when it has none.
///
/// # Errors
///
/// The vault read fails, the row was written by a newer build, or its zones do not parse or do
/// not validate.
pub fn load_rough_colour(db: &Database, plan_id: i64) -> Result<Option<RoughColour>> {
    db.load_rough_colour(plan_id)?
        .map(|row| rough_colour_of(row, plan_id))
        .transpose()
}

/// [`load_rough_colour`] for a caller that needs the zones only: `fit_json` is empty and the
/// fit report, which is large, is not read from the vault. Never save the result back.
///
/// # Errors
///
/// As [`load_rough_colour`].
pub fn load_rough_colour_zones(db: &Database, plan_id: i64) -> Result<Option<RoughColour>> {
    db.load_rough_colour_zones(plan_id)?
        .map(|row| rough_colour_of(row, plan_id))
        .transpose()
}

/// The color a stored row holds: its version checked and its zones decoded and validated.
pub(super) fn rough_colour_of(row: RoughColourRow, plan_id: i64) -> Result<RoughColour> {
    let frame = || format!("The color of saved plan {plan_id} cannot be used");
    check_version(row.version).with_context(frame)?;
    let zoned = decode_zoned(&row.zoned_json).with_context(frame)?;
    Ok(RoughColour {
        zoned,
        fit_json: row.fit_json,
        version: row.version,
        created: row.created,
    })
}

/// Replaces the rough color of plan `plan_id` and its cached photos in ONE transaction, only
/// while the plan, its color and photos are still `expected`.
///
/// What is written is the new color, the photos of `views` (`(rig view, working-resolution
/// image)` pairs) and nothing else: photo rows of views that `views` omits are removed, so a
/// re-Accept never leaves a stale view behind. An empty `views` stores the color with no cached
/// photos. Pose choices are untouched. This is the one-call form the test fixtures and the UI
/// harness seed store with; the wizard's Accept encodes with the library unlocked and calls the
/// same checked writer.
///
/// The comparison and the write are one transaction. Returns what the plan holds afterwards, or
/// `None` when it changed meanwhile (nothing is then written).
///
/// # Errors
///
/// The zones fail validation, an image is too large or inconsistent, or the vault write fails
/// (nothing is then changed).
#[cfg(any(test, feature = "ui-harness"))]
pub fn save_rough_colour_if_unchanged(
    db: &Database,
    plan_id: i64,
    colour: &RoughColour,
    views: &[(u32, &ResampledImage)],
    expected: &pleochroma_vault::model::zoning::ColourRevision,
) -> Result<Option<pleochroma_vault::model::zoning::ColourRevision>> {
    let (row, photos) = colour_rows(plan_id, colour, views)?;
    db.replace_rough_colour_if_unchanged(&row, &photos, expected)
}

/// The vault rows of a color and its photos, encoded and validated before any transaction.
///
/// Encoding works on the images alone: call it with the library unlocked.
pub(super) fn colour_rows(
    plan_id: i64,
    colour: &RoughColour,
    views: &[(u32, &ResampledImage)],
) -> Result<(RoughColourRow, Vec<RoughColourPhotoRow>)> {
    let row = RoughColourRow {
        plan_id,
        zoned_json: encode_zoned(&colour.zoned)?,
        fit_json: colour.fit_json.clone(),
        version: ZONING_FORMAT_VERSION,
        created: colour.created,
    };
    let mut photos = Vec::new();
    for &(view, image) in views {
        for blob in blobs_from_resampled(image)? {
            photos.push(RoughColourPhotoRow {
                plan_id,
                view,
                kind: blob.kind,
                width: blob.width,
                height: blob.height,
                encoding: blob.encoding.as_str().to_string(),
                data: blob.data,
            });
        }
    }
    Ok((row, photos))
}

// ---- cached photos ---------------------------------------------------------------------------

/// The stored rows of view `view`'s cached photos; empty when it is not cached. Tests read one
/// view with it.
///
/// # Errors
///
/// The vault read fails.
#[cfg(test)]
pub fn view_photo_rows(db: &Database, plan_id: i64, view: u32) -> Result<Vec<RoughColourPhotoRow>> {
    db.rough_colour_photos_where(plan_id, |stored| stored == view)
}

/// The working-resolution image the rows of view `view` hold, or `None` when there are none.
///
/// # Errors
///
/// The cached blobs are damaged (the message says which).
pub fn photos_of_rows(view: u32, rows: &[RoughColourPhotoRow]) -> Result<Option<ResampledImage>> {
    if rows.is_empty() {
        return Ok(None);
    }
    let image = resampled_from_blobs(&blob_refs(view, rows)?)
        .with_context(|| format!("The cached photos of view {view} cannot be used"))?;
    Ok(Some(image))
}

/// The rows of view `view` as blobs that borrow their bytes.
///
/// # Errors
///
/// A row has an encoding this build does not know.
pub(super) fn blob_refs(
    view: u32,
    rows: &[RoughColourPhotoRow],
) -> Result<Vec<PhotoBlobRef<'_>>> {
    rows.iter()
        .map(|row| {
            let Some(encoding) = PhotoEncoding::parse(&row.encoding) else {
                bail!(
                    "The cached {} image of view {view} has an unknown encoding '{}'",
                    row.kind,
                    row.encoding
                );
            };
            Ok(PhotoBlobRef {
                kind: &row.kind,
                width: row.width,
                height: row.height,
                encoding,
                data: &row.data,
            })
        })
        .collect()
}

/// The stored rows of every cached view of the plan that is not among `fitted`, ordered by view.
///
/// A fit restored from the plan (not refit) re-saves the plan's results unchanged, so the photos
/// of views the current rig no longer has, or that were not prepared in this window, must not be
/// dropped by the Accept's replace. A genuine refit does not
/// ask: its views supersede the older set. The rows are stored again as they are.
///
/// # Errors
///
/// The vault read fails.
pub fn kept_photo_rows(
    db: &Database,
    plan_id: i64,
    fitted: &[u32],
) -> Result<Vec<RoughColourPhotoRow>> {
    db.rough_colour_photos_where(plan_id, |view| !fitted.contains(&view))
}

/// The rig views of plan `plan_id` that have cached photos, ascending.
///
/// # Errors
///
/// The vault read fails.
#[cfg(test)]
pub fn cached_views(db: &Database, plan_id: i64) -> Result<Vec<u32>> {
    let views: std::collections::BTreeSet<u32> = db
        .list_rough_colour_photos(plan_id)?
        .into_iter()
        .map(|meta| meta.view)
        .collect();
    Ok(views.into_iter().collect())
}

// ---- pose choice -----------------------------------------------------------------------------

/// The stored pose choices of one plan: `(layout_index, stone_index)` to pose index. Only
/// non-canonical choices are present; a missing key means pose `0`.
pub type PoseChoices = BTreeMap<(u32, u32), u8>;

/// The stored pose choices of plan `plan_id`.
///
/// # Errors
///
/// The vault read fails.
pub fn load_pose_choices(db: &Database, plan_id: i64) -> Result<PoseChoices> {
    Ok(db
        .stone_pose_choices(plan_id)?
        .into_iter()
        .map(|row| ((row.layout_index, row.stone_index), row.pose))
        .collect())
}

// ---- material zones --------------------------------------------------------------------------

/// The zones stored for a custom material.
#[derive(Debug, Clone, PartialEq)]
pub struct StoredZoning {
    /// The zones. In mm for an adopted material; for a "relative to stone" library material the
    /// geometry of a stone one unit wide (scale it with
    /// `pleochroma_cut_core::rough_plan::zoned_plan::resolve_relative`).
    pub zoning: ZonedAbsorption,
    /// Whether the geometry scales with the stone's width.
    pub relative_to_stone: bool,
}

/// The zones stored for custom material `material_name` (compared ASCII case-insensitively), or
/// `None`.
///
/// # Errors
///
/// The vault read fails, the row was written by a newer build, or its zones are unusable.
pub fn load_material_zoning(db: &Database, material_name: &str) -> Result<Option<StoredZoning>> {
    let Some(row) = db.load_material_zoning(material_name)? else {
        return Ok(None);
    };
    stored_zoning_of(&row).map(Some)
}

/// The zones of a stored row: its version checked and its zones decoded and validated.
///
/// # Errors
///
/// The row was written by a newer build, or its zones are unusable.
pub fn stored_zoning_of(row: &MaterialZoningRow) -> Result<StoredZoning> {
    let frame = || format!("The zones of '{}' cannot be used", row.material_name);
    check_version(row.version).with_context(frame)?;
    let zoning = decode_zoned(&row.zoned_json).with_context(frame)?;
    Ok(StoredZoning {
        zoning,
        relative_to_stone: row.relative_to_stone,
    })
}

/// Installs the stored zones of `material` on it in place.
///
/// The install is the editor's [`install_zoning`], which the browser uses too. Returns `Ok(true)` when zones were installed and `Ok(false)` when
/// none are stored (the material is untouched).
///
/// A "relative to stone" row is scaled to `stone_width_mm` first (`0.0` or less means the default
/// stone width).
///
/// # Errors
///
/// A stored row cannot be used: the vault read fails, the row was written by a newer build, its
/// zones do not parse or validate, or a relative row cannot be scaled to the width. The message is
/// a sentence for the user; `material` is left unchanged, so the caller decides whether to keep
/// the base color silently (a list load must not stop on one damaged row) or to tell the person.
pub fn apply_stored_zoning(
    db: &Database,
    material: &mut GemMaterial,
    stone_width_mm: f64,
) -> Result<bool> {
    let Some(row) = db.load_material_zoning(&material.name)? else {
        return Ok(false);
    };
    apply_zoning_row(&row, material, stone_width_mm)
}

/// [`apply_stored_zoning`] for a stored row already read (a batch reads its rows once, at
/// launch, and installs them per design).
///
/// # Errors
///
/// As [`apply_stored_zoning`], without the vault read.
pub fn apply_zoning_row(
    row: &MaterialZoningRow,
    material: &mut GemMaterial,
    stone_width_mm: f64,
) -> Result<bool> {
    check_version(row.version)
        .with_context(|| format!("The zones of '{}' cannot be used", material.name))?;
    // A color pattern that follows the Crystal Axis is turned to the material's own axis there
    // (the design's axis is applied by the live render's hook, `follow::axis_applied`).
    install_zoning(
        material,
        &row.zoned_json,
        row.relative_to_stone,
        stone_width_mm,
    )
    .map_err(anyhow::Error::msg)?;
    Ok(true)
}

/// `material` with its stored zones installed (see [`apply_stored_zoning`]), or `material`
/// unchanged when none are stored.
///
/// A row that cannot be used is logged and the material is returned unzoned, so one damaged row
/// never stops the material list from loading. Callers that can tell the person use
/// [`apply_stored_zoning`] or [`attach_zoning_reporting`] instead.
#[must_use]
pub fn with_stored_zoning(
    db: &Database,
    mut material: GemMaterial,
    stone_width_mm: f64,
) -> GemMaterial {
    if let Err(error) = apply_stored_zoning(db, &mut material, stone_width_mm) {
        warn!("Zones of '{}' not used: {error:#}", material.name);
    }
    material
}

/// Where a batch reads the stored material zones from: ONE listing of every row. The vault is
/// the only production source; a test counts the reads through its own implementation.
pub trait ZoningRows {
    /// Every stored `material_zoning` row.
    ///
    /// # Errors
    ///
    /// The vault read fails.
    fn all_zonings(&self) -> Result<Vec<MaterialZoningRow>>;
}

impl ZoningRows for Database {
    fn all_zonings(&self) -> Result<Vec<MaterialZoningRow>> {
        self.all_material_zonings()
    }
}

/// `rows` by ASCII-lowercased material name (the vault compares names `COLLATE NOCASE`).
#[must_use]
pub fn zoning_rows_by_name(rows: Vec<MaterialZoningRow>) -> HashMap<String, MaterialZoningRow> {
    rows.into_iter()
        .map(|row| (material_name_key(&row.material_name), row))
        .collect()
}

/// What [`attach_zoning_reporting`] did to a material list.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AttachReport {
    /// How many materials gained zones.
    pub attached: usize,
    /// The zones, as stored, of the materials that scale with the stone, keyed by
    /// `material_name_key`.
    pub relative: BTreeMap<String, ZonedAbsorption>,
    /// The materials whose stored zones could not be used (they stay in their base color), as
    /// `(material name, sentence)`; show the first as a toast.
    pub skipped: Vec<(String, String)>,
}

/// [`apply_stored_zoning`] for a whole list of custom materials, in place, reporting both the
/// materials that gained zones and the ones whose rows were unusable.
///
/// Called wherever the application builds its custom-material list (startup, the
/// material editor's save), so every later `find_material` returns a zoned material.
///
/// One query per material is avoided for the common case of no zoned materials: when the vault
/// holds no `material_zoning` rows at all the list is left alone. A list that cannot be read
/// reports one skipped entry with an empty name.
pub fn attach_zoning_reporting(
    db: &Database,
    materials: &mut [GemMaterial],
    stone_width_mm: f64,
) -> AttachReport {
    attach_zoning_from(db, materials, stone_width_mm)
}

/// [`attach_zoning_reporting`] over any [`ZoningRows`] source: one listing, then each material
/// takes its row from the name map (no per-material read).
pub fn attach_zoning_from(
    source: &impl ZoningRows,
    materials: &mut [GemMaterial],
    stone_width_mm: f64,
) -> AttachReport {
    let mut report = AttachReport::default();
    let rows = match source.all_zonings() {
        Ok(rows) if rows.is_empty() => return report,
        Ok(rows) => zoning_rows_by_name(rows),
        Err(error) => {
            warn!("Material zones could not be listed: {error:#}");
            report.skipped.push((
                String::new(),
                format!("The color zones could not be read: {error:#}"),
            ));
            return report;
        }
    };
    for material in &mut *materials {
        let key = material_name_key(&material.name);
        let Some(row) = rows.get(&key) else {
            continue;
        };
        let stored = match stored_zoning_of(row) {
            Ok(stored) => stored,
            Err(error) => {
                warn!("Zones of '{}' not used: {error:#}", material.name);
                report
                    .skipped
                    .push((material.name.clone(), format!("{error:#}")));
                continue;
            }
        };
        if stored.relative_to_stone {
            report.relative.insert(key, stored.zoning.clone());
        }
        let before = material.zoning.is_some();
        match install_decoded_zoning(
            material,
            &stored.zoning,
            stored.relative_to_stone,
            stone_width_mm,
        ) {
            Ok(()) => {
                if !before && material.zoning.is_some() {
                    report.attached += 1;
                }
            }
            Err(sentence) => {
                warn!("Zones of '{}' not used: {sentence}", material.name);
                // A row that scales is told by the sizing of the list, which runs next.
                if !stored.relative_to_stone {
                    report.skipped.push((material.name.clone(), sentence));
                }
            }
        }
    }
    report
}

// ---- adopt -----------------------------------------------------------------------------------

// The adoption itself (staging, commit, rollback) lives in `adopt_store`.
pub use super::adopt_store::{
    AdoptRequest, CommittedAdoption, HostMaterial, StagedAdoption, refusal_text, stage_adoption,
};
/// The staging fixtures, for the tests of the callers of an adoption.
#[cfg(test)]
pub(in crate::gui) use super::adopt_store::tests as adopt_fixtures;

// ---- render jobs -----------------------------------------------------------------------------

/// Puts the zones persisted for job `job_id` back on `scene`'s material when the job runs.
/// Returns whether zones were attached (`false`: none stored, the scene renders as its base
/// zone).
///
/// # Errors
///
/// The vault read fails or the stored zones are unusable; the caller should fail the job with
/// the message rather than render it without its zones.
pub fn attach_job_zoning(db: &Database, job_id: i64, scene: &mut SceneState) -> Result<bool> {
    let Some((version, text)) = db.load_render_job_zoning(job_id)? else {
        return Ok(false);
    };
    check_version(version)
        .with_context(|| format!("The color zones of render job {job_id} cannot be used"))?;
    let zoning = decode_zoned(&text)
        .with_context(|| format!("The color zones of render job {job_id} cannot be used"))?;
    scene.material.zoning = Some(zoning);
    Ok(true)
}

/// Completes `job` (queue row `job_id`) with the zones a legacy queue row kept in the side
/// table.
///
/// Those rows kept their zones only in the side table, and a job file made from them would
/// render the base zone alone.
///
/// A job that already holds its zones ([`RenderJobFile::zoning`]) is left as it is. Otherwise
/// the side table's zones, if any, move into the job's own field and its format follows, so
/// the job renders (and is exported) with them. Returns whether zones were attached.
///
/// # Errors
///
/// The vault read fails or the stored zones are unusable; the caller should fail the job with
/// the message rather than render it without its zones.
pub fn complete_job_zoning(db: &Database, job_id: i64, job: &mut RenderJobFile) -> Result<bool> {
    if job.zoning.is_some() {
        return Ok(false);
    }
    let attached = attach_job_zoning(db, job_id, &mut job.scene)?;
    job.move_scene_zoning_to_file();
    job.format = format_for(job);
    Ok(attached)
}

/// Forgets the zones of job `job_id`.
///
/// # Errors
///
/// The vault write fails.
pub fn delete_job_zoning(db: &Database, job_id: i64) -> Result<usize> {
    db.delete_render_job_zoning(job_id)
}

// ---- housekeeping ----------------------------------------------------------------------------

/// Removes the side-table rows whose owner (saved plan, custom material, render job) is gone.
///
/// The side tables carry no foreign keys, so deleting an owner cannot
/// cascade into them; call this at startup. Returns how many rows went.
///
/// # Errors
///
/// The vault write fails.
pub fn prune_orphans(db: &Database) -> Result<usize> {
    // Saved color variants are deliberately not pruned here: see `color_variant_store`.
    db.prune_zoning_orphans()
}
