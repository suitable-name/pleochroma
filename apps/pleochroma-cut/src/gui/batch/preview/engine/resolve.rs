//! A batch item's resolved design: its geometry, material and render physics, read
//! from the catalogue row -- the shared prelude both the local and the remote lane need.

use super::{BatchContext, PREVIEW_MAX_BOUNCES, RecordRevision, ray, target_ri_for_design};
use crate::{
    bridge::{
        preview_render::{self, PreviewJob},
        render_effects::{design_scene_effects, words_for_planes},
    },
    gui::{
        background::guarded,
        batch::{
            UnusableGeometry,
            catalogue_material::{
                CheckedMaterial, RiPick, Untraceable, catalogue_material_checked,
            },
            frosting_scan::{render_inputs_digest_with, stored_material, unread_frosting},
            remote_phases::raised,
            skipped_designs::skip_geometry,
        },
        editor::CataloguePlanes,
    },
};
use pleochroma::{
    geometry::{plane::GpuFacetPlane, tool::ToolPrimitive},
    optics::{fluorescence::Fluorescence, materials::GemMaterial},
};
use pleochroma_net::scene::effects::SceneEffects;
use std::sync::{Arc, OnceLock, PoisonError, atomic::AtomicBool};
use tracing::debug;

/// One design's resolved geometry and material: the prelude both lanes need before rendering.
/// Whoever claims a design resolves it once for all views it claimed.
pub(in crate::gui::batch::preview) struct ResolvedDesign {
    pub(in crate::gui::batch::preview) title: String,
    pub(in crate::gui::batch::preview) planes: Vec<GpuFacetPlane>,
    /// The concave tools cut into `planes` (`CataloguePlanes::render_tools`); empty for a
    /// planar design.
    pub(in crate::gui::batch::preview) tools: Vec<ToolPrimitive>,
    /// The planes the design frosts (ascending indices into `planes`), traced frosted by a
    /// traced preview, locally and remotely; empty for a polished design and for the solid
    /// stand-in, which is flat shaded.
    pub(in crate::gui::batch::preview) frosted: Vec<u32>,
    /// Whether the design frosts its girdle band (`render_effects.girdle_frosted`); `false` for
    /// the solid stand-in.
    pub(in crate::gui::batch::preview) girdle_frosted: bool,
    /// The design's render physics (`bridge::render_effects::design_scene_effects`: its
    /// inclusions, play-of-color, surface finish and abraded edge, with the user's faceting
    /// machine); the default record for a design that sets none and for the solid stand-in.
    pub(in crate::gui::batch::preview) effects: SceneEffects,
    pub(in crate::gui::batch::preview) material: GemMaterial,
    /// Physics color data from the catalog used to resolve the material.
    pub(in crate::gui::batch::preview) physics_color: Option<Arc<Fluorescence>>,
    /// The record version `planes` and `material` were resolved from; hand it to
    /// `finish_item_at_revision` with the rendered bytes so a result from a superseded
    /// record is never saved.
    pub(in crate::gui::batch::preview) revision: RecordRevision,
    /// The camera distance that fits `planes`, filled by [`Self::preview_distance`].
    distance: OnceLock<f32>,
}

impl ResolvedDesign {
    /// The camera distance that fits the stone, worked out on the first call only.
    #[must_use]
    pub(in crate::gui::batch::preview) fn preview_distance(&self) -> f32 {
        *self
            .distance
            .get_or_init(|| preview_render::preview_distance(&self.planes))
    }

    /// The render job of this design at the batch's size and sample count.
    #[must_use]
    pub(in crate::gui::batch::preview) fn job(&self, ctx: &BatchContext<'_>) -> PreviewJob<'_> {
        PreviewJob {
            engine: ctx.engine,
            planes: &self.planes,
            tools: &self.tools,
            frosted: &self.frosted,
            girdle_frosted: self.girdle_frosted,
            effects: &self.effects,
            material: &self.material,
            physics_color: self.physics_color.as_ref(),
            size: ctx.preview_size,
            spp: ctx.preview_spp,
            max_bounces: PREVIEW_MAX_BOUNCES,
            optics: ctx.optics,
            distance: self.preview_distance(),
        }
    }
}

/// `full`'s facet planes for a preview render, and the planes its design frosts.
///
/// The planes come with the material and stone size the design file records -- the design file
/// first, the angle table only as the fallback
/// (`gui::batch::record_planes_with_frosting_for_batch`, shared with the tilt batch and the
/// library detail view). Both the local and the remote lane get their planes here, through
/// [`resolve_design`]; a remote render ships these planes in its scene, so the worker never
/// resolves a record itself.
///
/// The second value is the design's frosted planes: the ascending indices into the returned
/// planes the design frosts, the form `PreviewJob::frosted` takes. Empty for a polished
/// design and on the angle-table path.
pub(in crate::gui::batch::preview) fn record_planes_with_frosting(
    ctx: &BatchContext<'_>,
    full: &pleochroma_vault::model::entry::FullDiagramRecord,
) -> Result<(CataloguePlanes, Vec<u32>), UnusableGeometry> {
    crate::gui::batch::record_planes_with_frosting_for_batch(full, ctx.angle_table_entries)
}

/// Resolves `entry_id`'s geometry and preview material, or `None` if either step comes
/// up empty (malformed/unreadable row, unreconstructable geometry, or no material could
/// be matched/assigned).
///
/// The material is the one `gui::batch::catalogue_material::catalogue_material_checked` decides:
/// the design file's own (its overrides applied), else the refractive-index pick, sized by
/// the design's girdle width -- the stone the editor and the exports show. A remote
/// lane ships this sized material in its scene unchanged. A raised `cancel` ends the material
/// pick and gives `None`.
pub(in crate::gui::batch::preview) fn resolve_design(
    ctx: &BatchContext<'_>,
    entry_id: i64,
    cancel: &AtomicBool,
) -> Option<ResolvedDesign> {
    guarded("resolving a design for its previews", || {
        #[cfg(test)]
        if let Some(hook) = ctx.on_resolve {
            hook(entry_id);
        }
        resolve_design_with(ctx, entry_id, cancel, || read_record(ctx, entry_id))
    })
    .unwrap_or_else(|text| {
        ctx.note_unread(format!("entry {entry_id} could not be prepared: {text}"));
        None
    })
}

/// How many times a design whose revision moved while its material was resolved is read again.
///
/// The movement is usually benign: the design's other view, resolved on a sibling lane at the same
/// time, stored the design's material first, and that write advances the stamp. Reading the record
/// again resolves what is stored now. A design that keeps moving was really edited or
/// reimported and is skipped.
const MOVED_RETRIES: usize = 3;

/// The design's material resolution saw its revision stamp move: nothing was written after it.
struct Moved;

/// `entry_id`'s record and its revision stamp, read under one lock hold so the stamp describes
/// exactly this record. `None` when either read fails.
fn read_record(
    ctx: &BatchContext<'_>,
    entry_id: i64,
) -> Option<(
    pleochroma_vault::model::entry::FullDiagramRecord,
    Option<i64>,
)> {
    let guard = ctx.db.lock().unwrap_or_else(PoisonError::into_inner);
    let full = guard.get_diagram_full(entry_id);
    let updated_at = guard.entry_updated_at(entry_id);
    // The record holds the frosting, so a frosting that cannot be read fails the whole record.
    let frosting_fault = full
        .is_err()
        .then(|| unread_frosting(&guard, entry_id))
        .flatten();
    drop(guard);
    match (full, updated_at) {
        (Ok(Some(full)), Ok(updated_at)) => Some((full, updated_at)),
        // The row is gone: nothing failed to read.
        (Ok(None), _) => None,
        (Err(e), _) | (_, Err(e)) => {
            ctx.note_unread(frosting_fault.map_or_else(
                || format!("the record of entry {entry_id} could not be read: {e:#}"),
                |(_, sentence)| format!("entry {entry_id}: {sentence}"),
            ));
            None
        }
    }
}

/// [`resolve_design`] with the record read through `read` (called again after a [`Moved`]).
fn resolve_design_with(
    ctx: &BatchContext<'_>,
    entry_id: i64,
    cancel: &AtomicBool,
    mut read: impl FnMut() -> Option<(
        pleochroma_vault::model::entry::FullDiagramRecord,
        Option<i64>,
    )>,
) -> Option<ResolvedDesign> {
    for attempt in 0..=MOVED_RETRIES {
        let (full, updated_at) = read()?;
        match resolve_record(ctx, entry_id, cancel, full, updated_at) {
            Ok(resolved) => return resolved,
            Err(Moved) => {
                debug!(
                    attempt,
                    "The design of entry {entry_id} changed while its material was resolved"
                );
            }
        }
    }
    None
}

/// One attempt of [`resolve_design`] on `full`, read at the revision `updated_at`.
fn resolve_record(
    ctx: &BatchContext<'_>,
    entry_id: i64,
    cancel: &AtomicBool,
    full: pleochroma_vault::model::entry::FullDiagramRecord,
    updated_at: Option<i64>,
) -> Result<Option<ResolvedDesign>, Moved> {
    // The record, its frosting included, was read at `updated_at`. A change of the design or of its
    // frosting since then moves that stamp, and the material step or the save refuses the picture.
    // The digest covers the inputs that do not move it: the crystal axis, the surface finish, the
    // edge, the inclusion effects and the material's optics.
    let Some(before) = captured_inputs(ctx, entry_id) else {
        return Ok(None);
    };
    let (resolved, frosted) = match record_planes_with_frosting(ctx, &full) {
        Ok(planes) => planes,
        Err(why) => {
            skip_geometry(ctx.db, &ctx.skipped, &full, updated_at, &why);
            return Ok(None);
        }
    };

    if ctx.solid {
        let revision = RecordRevision::Stamp(updated_at, before.digest);
        return Ok(solid_stand_in(full.title, resolved, revision));
    }
    let target_ri = target_ri_for_design(&full);
    // The material pick traces rays, so `catalogue_material_checked` takes the database lock itself, only
    // for its reads and writes.
    // The material's own writes move the revision stamp: the stamp read above is checked against
    // and replaced by the one after them, so the preview's compare-and-swap is keyed on the stamp
    // the material was resolved at, and a design replaced meanwhile is skipped.
    let cancelled = raised(cancel);
    let chosen = catalogue_material_checked(
        ctx.db,
        entry_id,
        updated_at,
        &resolved,
        ctx.materials,
        RiPick {
            candidates: ctx.material_candidates,
            target_ri,
            cancel: &cancelled,
        },
    );
    let (chosen, updated_at) = match chosen {
        Ok(CheckedMaterial::Material { material, stamp }) => (*material, stamp),
        Ok(CheckedMaterial::Untraceable(why)) => {
            ctx.skipped.note(entry_id, why);
            return Ok(None);
        }
        Ok(CheckedMaterial::Cancelled) => return Ok(None),
        Ok(CheckedMaterial::Moved) => return Err(Moved),
        Err(e) => {
            ctx.note_unread(format!(
                "the preview material of entry {entry_id} could not be chosen: {e}"
            ));
            return Ok(None);
        }
    };

    if ray::refuses(ctx.engine, ctx.materials, &chosen.material.name) {
        ctx.skipped.note(entry_id, Untraceable::NeedsPathTraced);
        return Ok(None);
    }
    let physics_color = ctx.materials.physics_color(&chosen.material.name);
    // The pick may have stored the material (the name the digest keys the axis on): then the
    // digest is taken again under it; with the same name the early digest stands.
    let Some(after) = captured_inputs(ctx, entry_id) else {
        return Ok(None);
    };
    let inputs_digest = if after.material_name == before.material_name {
        before.digest
    } else {
        after.digest
    };
    let girdle_frosted = resolved.render_effects.girdle_frosted;
    // The silk, play-of-color, surface finish and abraded edge the design file states.
    let effects = design_scene_effects(
        &resolved.render_effects,
        Some(&chosen.material),
        words_for_planes(&resolved.surface_table, &resolved.planes),
        &ctx.machine,
    );
    Ok(Some(ResolvedDesign {
        title: full.title,
        planes: resolved.planes,
        tools: resolved.render_tools,
        frosted,
        girdle_frosted,
        effects,
        material: chosen.material,
        physics_color,
        revision: RecordRevision::Stamp(updated_at, inputs_digest),
        distance: OnceLock::new(),
    }))
}

/// The solid picture's design: flat shaded, so no finish and no material show.
fn solid_stand_in(
    title: String,
    resolved: CataloguePlanes,
    revision: RecordRevision,
) -> Option<ResolvedDesign> {
    // Never shown: the traced preview picks the design's real material when it is rendered.
    let material = GemMaterial::by_name("Diamond")?;
    Some(ResolvedDesign {
        title,
        planes: resolved.planes,
        tools: resolved.render_tools,
        frosted: Vec::new(),
        girdle_frosted: false,
        effects: SceneEffects::default(),
        material,
        physics_color: None,
        revision,
        distance: OnceLock::new(),
    })
}


/// The stored render inputs a picture of `entry_id` is rendered with, as of now
/// (`frosting_scan::render_inputs_digest_with` under the material state just persisted): carried with
/// the revision and compared again when the picture is saved. `None`, logged with the
/// input that failed, when one of them cannot be read: the design is then not rendered.
fn captured_inputs(ctx: &BatchContext<'_>, entry_id: i64) -> Option<CapturedInputs> {
    let guard = ctx.db.lock().unwrap_or_else(PoisonError::into_inner);
    let read = stored_material(&guard, entry_id).and_then(|material| {
        let digest = render_inputs_digest_with(
            &guard,
            entry_id,
            ctx.materials.stamp(material.name.as_deref()),
            &ctx.machine,
        )?;
        Ok(CapturedInputs {
            material_name: material.name,
            digest,
        })
    });
    drop(guard);
    read.map_err(|sentence| ctx.note_unread(format!("entry {entry_id}: {sentence}")))
        .ok()
}

/// The stored-inputs digest of a design and the material name it was keyed on.
struct CapturedInputs {
    material_name: Option<String>,
    digest: u64,
}

#[cfg(test)]
mod tests;
