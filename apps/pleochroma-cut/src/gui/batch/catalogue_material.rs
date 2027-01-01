//! How the library chooses materials for previews, tilt curves and refractive-index ranges.
//!
//! A library row takes the library's material of the named species, with design overrides.
//! The material data of its file fills in only when the library lacks that material.
//! Without a resolved name or embedded data, a usable index can select a built-in.
//! That pick is written once; a stored pick that no built-in material answers to is made again.
//! A design with neither a usable material nor a matching index is marked unresolved.
//!
//! The batch sizes the material on the design's full plane list at its own girdle width.
//! The library detail view applies the same material rule.

use super::{
    stored_materials::StoredMaterials,
    material_choice::{Picked, pick_balanced_material},
    preview::RI_MATCH_TOLERANCE,
};
use crate::{
    bridge::preview_render::untraceable_text,
    gui::{editor::CataloguePlanes, library::own_writes},
};
use pleochroma::{optics::materials::GemMaterial, render_setup};
use pleochroma_cut_core::{material::MaterialSelection, native::CustomMaterialSnapshot};
use pleochroma_editor::{
    embedded_material::embedded_optics,
    material_lookup::{EditorMaterialLookup, MaterialProblem, resolve_stone_material},
    stone_orientation::orientation_override,
};
use pleochroma_vault::{
    db::sqlite::Database,
    model::{
        material_match::RiPresetCandidate,
        preview::{PreviewMaterialSource, PreviewMaterialState},
    },
};
use std::sync::{Mutex, PoisonError};
use tracing::debug;

/// How a catalogue design's traced material was decided: `DesignFile` when the design's
/// file names it (the editor's own rule), `RefractiveIndex` for the balanced pick among
/// the materials that fit the design's index, persisted write-once.
pub type CatalogueMaterialSource = PreviewMaterialSource;

/// A catalogue design's traced material, sized, and how it was decided.
#[derive(Debug, Clone)]
pub struct CatalogueMaterial {
    /// The material to trace, already sized for the design's girdle width.
    pub material: GemMaterial,
    /// The name persisted as the design's preview material: the design file's material
    /// name, or the refractive-index pick's.
    pub name: String,
    /// How [`Self::name`] was decided.
    pub source: CatalogueMaterialSource,
    /// The girdle width in millimetres the material was sized with; `0.0` is "not
    /// set". The fingerprint of the cached result names it.
    pub girdle_mm: f64,
}

/// The material state given by a design file.
#[derive(Debug)]
pub enum FileMaterial {
    /// The file names no material.
    Unnamed,
    /// The resolved host with the design's own overrides.
    Found {
        /// The name the design states.
        name: String,
        /// The optics ready to size for the design.
        material: Box<GemMaterial>,
    },
    /// The name or index in the file cannot be used.
    Refused(MaterialProblem),
}

/// The reason a library row has no usable material.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Untraceable {
    /// The design names no material and states no usable index.
    NoMaterial,
    /// Its index matches no built-in.
    NoMatch,
    /// Its named material is absent or unusable.
    NotInLibrary(String),
    /// Its material cannot take the design's index override.
    IndexDoesNotFit(String),
    /// Its material has Physics color data, which the Ray-Traced renderer does not draw.
    NeedsPathTraced,
}

impl Untraceable {
    fn name(&self) -> Option<&str> {
        match self {
            Self::NotInLibrary(name) | Self::IndexDoesNotFit(name) => Some(name),
            Self::NoMaterial | Self::NoMatch | Self::NeedsPathTraced => None,
        }
    }
}

/// Resolves the name in the design file against the library, then against its embedded data.
/// The material carries the design's overrides before the render-time stone scaling.
#[must_use]
pub fn design_file_material(
    selection: &MaterialSelection,
    snapshot: Option<&CustomMaterialSnapshot>,
    custom: &[GemMaterial],
    girdle_width: Option<f64>,
) -> FileMaterial {
    let Some(name) = selection.name.as_deref().filter(|name| !name.trim().is_empty()) else {
        return FileMaterial::Unnamed;
    };
    let lookup = EditorMaterialLookup::new(custom);
    let width = girdle_width.unwrap_or(7.0);
    let material = match (resolve_stone_material(selection, 0.0, &lookup), snapshot) {
        (Ok(resolved), _) => resolved.rendered(width),
        (Err(problem @ MaterialProblem::IndexDoesNotFit { .. }), _) => {
            return FileMaterial::Refused(problem);
        }
        (Err(MaterialProblem::InvalidRefractiveIndex(index)), _)
            if render_setup::find_material(custom, name).is_some() =>
        {
            return FileMaterial::Refused(MaterialProblem::IndexDoesNotFit {
                material: name.to_owned(),
                index,
            });
        }
        (Err(_), Some(snapshot)) => {
            let Ok(rebuilt) = embedded_optics(name, snapshot, girdle_width) else {
                return FileMaterial::Refused(MaterialProblem::NotInCatalog(name.to_owned()));
            };
            if let Some(index) = selection.refractive_index_override
                && !selection.index_override_fits(&rebuilt)
            {
                return FileMaterial::Refused(MaterialProblem::IndexDoesNotFit {
                    material: name.to_owned(),
                    index,
                });
            }
            selection.apply_overrides_at_width(rebuilt, width)
        }
        (Err(_), None) => return FileMaterial::Refused(MaterialProblem::NotInCatalog(name.to_owned())),
    };
    FileMaterial::Found { name: name.to_owned(), material: Box::new(material) }
}

/// The inputs of the refractive-index pick of [`catalogue_material_checked`].
#[derive(Clone, Copy)]
pub struct RiPick<'a> {
    /// The built-in materials the pick chooses from.
    pub candidates: &'a [RiPresetCandidate],
    /// The refractive index the pick aims at.
    pub target_ri: Option<f64>,
    /// Asked before every trace of the pick; `true` ends it.
    pub cancel: &'a (dyn Fn() -> bool + Sync),
}

/// What [`catalogue_material_checked`] decided.
#[derive(Debug, Clone)]
pub enum CheckedMaterial {
    /// The material, and the revision stamp read under the lock hold of the last write: the
    /// stamp a result computed from this material is saved under. The material's own writes
    /// (`Database::set_preview_material`, `ensure_preview_material_by`) move the stamp when
    /// they change what is stored, so this is the expected stamp after them, not the one the
    /// caller read before.
    Material {
        /// The sized material.
        material: Box<CatalogueMaterial>,
        /// The stamp after the material's writes.
        stamp: Option<i64>,
    },
    /// The row was marked as having no material to trace.
    Untraceable(Untraceable),
    /// The stamp moved by something other than this call's writes: the design was replaced or
    /// edited, or another lane stored its material, since the caller read the record. Nothing was
    /// written after the move; the caller skips the design, a later pass resolves it afresh.
    Moved,
    /// The batch was cancelled during the pick; nothing of the pick was stored.
    Cancelled,
}

/// Writes and sizes the resolved file material.
fn design_file_material_checked(
    db: &Mutex<Database>,
    entry_id: i64,
    read_at: Option<i64>,
    resolved: &CataloguePlanes,
    name: String,
    material: GemMaterial,
) -> anyhow::Result<CheckedMaterial> {
    let DesignFileStore::Stored(stamp) =
        store_design_file_material(db, entry_id, read_at, resolved, &name)?
    else {
        return Ok(CheckedMaterial::Moved);
    };
    let girdle_mm = resolved.girdle_diameter_mm.unwrap_or(0.0);
    Ok(CheckedMaterial::Material {
        material: Box::new(CatalogueMaterial {
            material: sized(material, girdle_mm, resolved),
            name,
            source: CatalogueMaterialSource::DesignFile,
            girdle_mm,
        }),
        stamp,
    })
}

/// The material `resolved`'s design is traced in by a batch, sized, with its name and
/// provenance stored in the design's `diagram_previews` row. See the module doc for the rule.
///
/// `materials` is the library's materials, read once per batch; `pick` holds the inputs of the
/// refractive-index pick and the cancel hook. Persistence: a design-file material is written
/// over whatever the row held (`Database::set_preview_material`, with the size and
/// `DesignFile`); the refractive-index pick stays write-once
/// (`Database::ensure_preview_material_by`), unless the stored name is no material of this
/// build: then it is replaced. A name an earlier design-file resolution left
/// behind does not count as a pick: the write of the new state replaces it. Only the size is
/// recorded beside a pick that stands. A design that names no material therefore gets a preview
/// material stored by every batch that resolves it (previews, tilt curves, the RI range).
///
/// # Locking
///
/// The balanced pick traces rays (seconds per design), so the database lock is never held
/// while rays are traced. The pick runs in three steps: read what the row holds under the
/// lock, measure the candidates without it, persist under the lock. When two lanes pick for one
/// design, the first one stores its material and the other gets [`CheckedMaterial::Moved`]: it
/// reads the design again, or leaves it to a later pass.
///
/// # The revision stamp
///
/// The material's writes move the stamp when they change what is stored (a first pick, a changed
/// design-file material, a pick that replaces an older one): a design's record carries the material,
/// so a revision token taken before such a write must not validate after it. A caller that saves
/// a cached result under the stamp it read BEFORE this call (`save_tilt_curves`,
/// `save_preview_images`: compare-and-swap on `updated_at`) would then see its own write as "the
/// design changed" and have its result refused. This function therefore checks `read_at` under
/// the lock before every write (a moved stamp is [`CheckedMaterial::Moved`]: the design really
/// changed, nothing is written) and returns the stamp read under the lock after the last write,
/// which the caller saves under. A change by someone else between two lock holds is caught by
/// the next check; one before the first by `read_at` itself.
///
/// # Answers
///
/// A material; nothing to trace it in ([`CheckedMaterial::Untraceable`]); the design moved on
/// ([`CheckedMaterial::Moved`]); the pick was cancelled ([`CheckedMaterial::Cancelled`]).
/// [`Untraceable::NeedsPathTraced`] is never answered here: it depends on the renderer, which
/// this function does not know.
///
/// # Errors
///
/// The database error of a persisting or reading call, or a stored zoning that cannot be used.
pub fn catalogue_material_checked(
    db: &Mutex<Database>,
    entry_id: i64,
    read_at: Option<i64>,
    resolved: &CataloguePlanes,
    materials: &StoredMaterials,
    pick: RiPick<'_>,
) -> anyhow::Result<CheckedMaterial> {
    let girdle_mm = resolved.girdle_diameter_mm.unwrap_or(0.0);
    let scaled = zoned_for_design(materials, resolved, f64::from(render_width_mm(girdle_mm)))?;
    let custom = scaled.as_ref().map_or_else(|| materials.materials(), std::slice::from_ref);
    let file = resolved.material.as_ref().map_or(FileMaterial::Unnamed, |selection| {
        design_file_material(
            selection,
            resolved.custom_material.as_ref(),
            custom,
            resolved.girdle_diameter_mm,
        )
    });
    let target_ri = pick.target_ri;
    match file {
        FileMaterial::Found { name, material } => {
            return design_file_material_checked(db, entry_id, read_at, resolved, name, *material);
        }
        FileMaterial::Refused(problem) => {
            if resolved.custom_material.is_some() || target_ri.is_none() {
                let why = match problem {
                    MaterialProblem::IndexDoesNotFit { material, .. } => Untraceable::IndexDoesNotFit(material),
                    MaterialProblem::NotInCatalog(name) => Untraceable::NotInLibrary(name),
                    _ => Untraceable::NoMaterial,
                };
                return store_untraceable(db, entry_id, read_at, why, materials, target_ri);
            }
            debug!(entry_id, %problem, "using the design's refractive-index pick");
        }
        FileMaterial::Unnamed => {}
    }
    let Some(target_ri) = target_ri else {
        return store_untraceable(db, entry_id, read_at, Untraceable::NoMaterial, materials, None);
    };
    pick_catalogue_material(db, entry_id, read_at, resolved, materials, pick, target_ri)
}

fn pick_catalogue_material(
    db: &Mutex<Database>,
    entry_id: i64,
    read_at: Option<i64>,
    resolved: &CataloguePlanes,
    materials: &StoredMaterials,
    pick: RiPick<'_>,
    target_ri: f64,
) -> anyhow::Result<CheckedMaterial> {
    let stored = {
        let guard = lock(db);
        if !stamp_is(&guard, entry_id, read_at)? {
            return Ok(CheckedMaterial::Moved);
        }
        picked_before(guard.get_preview_material_state(entry_id)?)
    };
    // A stored name that no built-in material answers to is compared anew and written over.
    let held = stored.is_some();
    let known = stored.filter(|name| render_setup::find_material(&[], name).is_some());
    let replaces = held && known.is_none();
    // Trace candidates without holding the library lock.
    let picked = known.map_or_else(
        || pick_balanced_material(target_ri, pick.candidates, RI_MATCH_TOLERANCE, &resolved.planes, pick.cancel),
        Picked::Name,
    );
    let chosen = match picked {
        Picked::Cancelled => return Ok(CheckedMaterial::Cancelled),
        Picked::Name(name) => Some(name),
        Picked::NoFit => None,
    };
    let PickStore::Stored { name, stamp } = store_pick(
        db,
        entry_id,
        read_at,
        chosen.as_deref(),
        replaces,
        resolved,
        pick,
    )?
    else {
        return Ok(CheckedMaterial::Moved);
    };
    let Some(name) = name else {
        return store_untraceable(db, entry_id, stamp, Untraceable::NoMatch, materials, Some(target_ri));
    };
    let Some(material) = render_setup::find_material(&[], &name).cloned() else {
        return store_untraceable(
            db, entry_id, stamp, Untraceable::NotInLibrary(name), materials, Some(target_ri),
        );
    };
    let girdle_mm = resolved.girdle_diameter_mm.unwrap_or(0.0);
    Ok(CheckedMaterial::Material {
        material: Box::new(CatalogueMaterial {
            material: sized(material, girdle_mm, resolved),
            name,
            source: CatalogueMaterialSource::RefractiveIndex,
            girdle_mm,
        }),
        stamp,
    })
}

fn store_untraceable(
    db: &Mutex<Database>,
    entry_id: i64,
    read_at: Option<i64>,
    why: Untraceable,
    materials: &StoredMaterials,
    target_ri: Option<f64>,
) -> anyhow::Result<CheckedMaterial> {
    let guard = lock(db);
    if !stamp_is(&guard, entry_id, read_at)? {
        return Ok(CheckedMaterial::Moved);
    }
    let name = why.name();
    let fingerprint = untraceable_text(name, materials.stamp(name), target_ri);
    own_writes::keeping_design(&guard, &[entry_id], || {
        guard.set_unresolved_preview_material(entry_id, name, &fingerprint)
    })?;
    Ok(CheckedMaterial::Untraceable(why))
}

/// The name an earlier index pick stored; a name from the design file and a mark count as none.
fn picked_before(state: PreviewMaterialState) -> Option<String> {
    state
        .name
        .filter(|_| state.source == CatalogueMaterialSource::RefractiveIndex)
}

/// What the last lock hold of [`catalogue_material_checked`] did.
enum PickStore {
    /// The stamp moved: nothing was written.
    Moved,
    /// The name that is stored now (`None`: nothing fits), and the stamp after the write.
    Stored {
        name: Option<String>,
        stamp: Option<i64>,
    },
}

/// Stores the index pick and stone width under the library lock.
///
/// A pick that is there stands (the first write wins) and only the size is stored. A name from
/// the design file or a mark is written over in one write, and so is a pick that `replaces`
/// names as unknown to this build. With no name chosen nothing is written.
fn store_pick(
    db: &Mutex<Database>,
    entry_id: i64,
    still: Option<i64>,
    chosen: Option<&str>,
    replaces: bool,
    resolved: &CataloguePlanes,
    pick: RiPick<'_>,
) -> anyhow::Result<PickStore> {
    let guard = lock(db);
    if !stamp_is(&guard, entry_id, still)? {
        return Ok(PickStore::Moved);
    }
    let state = guard.get_preview_material_state(entry_id)?;
    let overwrites = replaces || state.source != CatalogueMaterialSource::RefractiveIndex;
    let standing = picked_before(state).filter(|_| !replaces);
    let girdle = resolved.girdle_diameter_mm;
    let name = own_writes::keeping_design(&guard, &[entry_id], || -> anyhow::Result<_> {
        if let Some(name) = standing {
            guard.set_preview_girdle_mm(entry_id, girdle)?;
            return Ok(Some(name));
        }
        let (Some(chosen), Some(target_ri)) = (chosen, pick.target_ri) else {
            return Ok(None);
        };
        if overwrites {
            guard.set_preview_material(
                entry_id,
                chosen,
                girdle,
                CatalogueMaterialSource::RefractiveIndex,
            )?;
            return Ok(Some(chosen.to_owned()));
        }
        let stored = guard.ensure_preview_material_by(
            entry_id,
            target_ri,
            pick.candidates,
            RI_MATCH_TOLERANCE,
            &mut |shortlist| {
                shortlist
                    .iter()
                    .position(|candidate| candidate.name == chosen)
                    .unwrap_or(0)
            },
        )?;
        if stored.is_some() {
            guard.set_preview_girdle_mm(entry_id, girdle)?;
        }
        Ok(stored)
    })?;
    Ok(PickStore::Stored {
        name,
        stamp: guard.entry_updated_at(entry_id)?,
    })
}

/// Stores the design file's material `name` for `entry_id` under the lock and returns the stamp
/// read after the write. Answers [`DesignFileStore::Moved`], and writes nothing, when the design
/// moved on.
fn store_design_file_material(
    db: &Mutex<Database>,
    entry_id: i64,
    read_at: Option<i64>,
    resolved: &CataloguePlanes,
    name: &str,
) -> anyhow::Result<DesignFileStore> {
    let guard = lock(db);
    if !stamp_is(&guard, entry_id, read_at)? {
        return Ok(DesignFileStore::Moved);
    }
    own_writes::keeping_design(&guard, &[entry_id], || {
        guard.set_preview_material(
            entry_id,
            name,
            resolved.girdle_diameter_mm,
            CatalogueMaterialSource::DesignFile,
        )
    })?;
    Ok(DesignFileStore::Stored(guard.entry_updated_at(entry_id)?))
}

/// What [`store_design_file_material`] did.
enum DesignFileStore {
    /// The stamp moved: nothing was written.
    Moved,
    /// The material was written; the stamp read after the write.
    Stored(Option<i64>),
}

/// The library's material that `resolved`'s design names, with its stored zones installed at the
/// design's own width. `None` when the design names no material, the library has none of that name
/// (the file's own data is drawn then), or the material has no zones. A copy of the material in the
/// design file changes nothing: the library's material is drawn whenever it exists.
///
/// # Errors
///
/// The stored row cannot be used.
fn zoned_for_design(
    materials: &StoredMaterials,
    resolved: &CataloguePlanes,
    girdle_mm: f64,
) -> anyhow::Result<Option<GemMaterial>> {
    let Some(name) = resolved
        .material
        .as_ref()
        .and_then(|selection| selection.name.as_deref())
        .filter(|name| !name.trim().is_empty())
    else {
        return Ok(None);
    };
    let Some(found) = materials.materials()
        .iter()
        .find(|material| material.name.eq_ignore_ascii_case(name))
    else {
        return Ok(None);
    };
    let mut material = found.clone();
    Ok(materials.install_zones(&mut material, girdle_mm)?.then_some(material))
}

/// Whether `entry_id` still exists and carries the stamp `stamp`. A deleted design has moved on:
/// that is an answer, not a read error.
fn stamp_is(db: &Database, entry_id: i64, stamp: Option<i64>) -> anyhow::Result<bool> {
    Ok(db.entries_updated_at(&[entry_id])?.get(&entry_id) == Some(&stamp))
}

/// The database, whatever a panicked lane left it in.
fn lock(db: &Mutex<Database>) -> std::sync::MutexGuard<'_, Database> {
    db.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Keep the catalogue's original f64 for the fingerprint. The renderer uses zero
/// for an unset width, including a positive value that underflows or overflows
/// when rounded to its precision.
fn render_width_mm(girdle_mm: f64) -> f32 {
    let width = pleochroma::cast::f64_to_f32(girdle_mm);
    if width.is_finite() && width > 0.0 {
        width
    } else {
        0.0
    }
}

/// `material` sized for a stone of `girdle_mm` (`0.0`: not set) on `resolved`'s planes.
///
/// The WHOLE plane list goes in, preform planes included: that is what the live loop
/// (`RenderContext::active_planes`, the editor's `design_to_gpu_planes`) and the exports
/// measure the stone width from, and the pick of
/// [`pick_balanced_material`] has always scored on the same list.
fn sized(material: GemMaterial, girdle_mm: f64, resolved: &CataloguePlanes) -> GemMaterial {
    // Oriented as the design's file orients its stone (its own Crystal Axis, when it sets
    // one); a custom material's stored default axis is already part of the material. A design
    // that sets none gives `None`, which is exactly `material_for_stone`.
    let orientation = orientation_override(&resolved.render_effects, &material);
    let mut oriented = render_setup::material_for_stone_oriented(
        material,
        render_width_mm(girdle_mm),
        &resolved.planes,
        orientation,
    );
    // A color pattern that follows the Crystal Axis turns its zones to the axis the stone now
    // has; every other material is untouched.
    crate::gui::color_pattern::follow::reframe_material(&mut oriented);
    oriented
}



#[cfg(test)]
mod tests;
#[cfg(test)]
mod untraceable_tests;
