//! Who holds the stone the viewport traces, and what a change of the holder keeps, replaces
//! and gives back.

use super::{JobStone, RenderContext, ViewColorPattern};
use pleochroma::{
    geometry::{plane::GpuFacetPlane, tool::ToolPrimitive},
    optics::materials::GemMaterial,
};
use pleochroma_net::scene::effects::SceneEffects;
use std::sync::{Arc, atomic::Ordering};

/// The viewport material state a Library selection or a job view replaces and the editor takes
/// back: see [`RenderContext::editor_material_stash`].
#[derive(Debug, Clone)]
pub struct MaterialStash {
    /// `RenderContext::material_name` at the time.
    pub name: String,
    /// `RenderContext::material_override` at the time.
    pub material_override: Option<GemMaterial>,
    /// `RenderContext::material_unresolved` at the time.
    pub unresolved: Option<String>,
}

/// Tags which subsystem last claimed `RenderContext::active_planes`/`design_gear`.
/// See [`RenderContext::claim_active_planes`] for the
/// intended write path and [`RenderContext::planes_owner`] for why this exists.
///
/// `==` also compares the editor's edit and is for "is this exactly the edit I solved"
/// (`frosting.rs`); [`Self::same_stone`] asks whether the stone is the same.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PlanesOwner {
    /// Nobody has claimed the slot since startup -- still the built-in
    /// placeholder cut [`RenderContext::default`] seeds `active_planes` with.
    #[default]
    Builtin,
    /// The editor's currently loaded/edited design, tagged with `EditorState`'s
    /// own edit generation counter so a superseded write (e.g. a background
    /// auto-solve that finished after a newer edit started) can be told apart
    /// from the current one.
    Editor {
        /// `EditorState`'s generation counter at claim time.
        generation: u64,
    },
    /// A catalogue entry, tagged by its row id so a delete-reset can
    /// check whether the row it just deleted is the one that owns the slot before
    /// resetting it.
    Catalogue {
        /// The catalogue row's database id.
        entry_id: i64,
    },
    /// A render job's own stone, shown by Load Job View and tagged by the job's id. The editor
    /// document and the Library selection are untouched; like a catalogue entry it must not be
    /// replaced silently by a late editor solve.
    Job {
        /// The render job's id.
        job_id: i64,
    },
}

impl PlanesOwner {
    /// Whether both name the same stone: the editor's design whatever its edit, the same
    /// library row, the same job, or the placeholder.
    #[must_use]
    pub const fn same_stone(self, other: Self) -> bool {
        match (self, other) {
            (Self::Builtin, Self::Builtin) | (Self::Editor { .. }, Self::Editor { .. }) => true,
            (Self::Catalogue { entry_id: held }, Self::Catalogue { entry_id: next })
            | (Self::Job { job_id: held }, Self::Job { job_id: next }) => held == next,
            _ => false,
        }
    }
}

/// Whether the stone width in force was set for another stone than the one that claims.
const fn width_is_of_another_stone(width_mm: f32, held: PlanesOwner, next: PlanesOwner) -> bool {
    width_mm > 0.0 && !held.same_stone(next)
}

/// The slot as it was before a job's view took it.
pub struct HeldStone {
    planes: Arc<Vec<GpuFacetPlane>>,
    frosted: Arc<Vec<u32>>,
    tools: Arc<Vec<ToolPrimitive>>,
    placements: Vec<(usize, usize)>,
    preform_planes: usize,
    effects: SceneEffects,
    surfaces: Vec<(GpuFacetPlane, u32)>,
    gear: Option<(u32, f64)>,
    owner: PlanesOwner,
    over_generation: Option<u64>,
    material_stash: Option<MaterialStash>,
    view_pattern: Option<ViewColorPattern>,
}

impl RenderContext {
    /// Whether a write tagged `new_owner` may overwrite the slot's current owner. Every
    /// writer uses this one rule.
    ///
    /// Two `Editor` claims arbitrate by generation, so a background auto-solve that was
    /// already stale when it finished cannot overwrite a newer edit's planes. Every other
    /// claim is allowed, including a catalogue selection over an `Editor` owner: picking a
    /// Library row is an explicit request, and the editor takes the slot back with its next
    /// load or edit.
    #[must_use]
    pub const fn may_claim_active_planes(&self, new_owner: PlanesOwner) -> bool {
        match (self.planes_owner, new_owner) {
            (
                PlanesOwner::Editor {
                    generation: current,
                },
                PlanesOwner::Editor { generation: new },
            ) => new >= current,
            _ => true,
        }
    }

    /// The write path for `active_planes`, `design_gear` and `planes_owner` together.
    /// Returns `false` and leaves every field untouched when
    /// [`Self::may_claim_active_planes`] refuses the claim, so a caller can tell a stale
    /// write from an accepted one.
    ///
    /// Does NOT set `dirty`: callers set it with their own request, so a refused claim
    /// needs no extra handling.
    pub fn claim_active_planes(
        &mut self,
        planes: Arc<Vec<GpuFacetPlane>>,
        design_gear: Option<(u32, f64)>,
        owner: PlanesOwner,
    ) -> bool {
        // A writer that hands over planes alone knows of no tools, so the stone it
        // shows is the flat one: carrying a previous design's tools over would cut a
        // different stone's notches into it. It knows of no preform either: its callers
        // hand over a stone that has none (the built-in cut, a bare plane list), so the
        // count is a real 0 and the plain ownership rule is the right one.
        self.claim_active_geometry(
            planes,
            Arc::new(Vec::new()),
            Vec::new(),
            0,
            design_gear,
            owner,
        )
    }

    /// [`Self::claim_active_planes`] for a stone that may have concave tools: the
    /// planes and tools are replaced together under the same arbitration, so a render
    /// never sees one design's planes with another's tools. `tools` is empty for a
    /// planar design.
    pub fn claim_active_geometry(
        &mut self,
        planes: Arc<Vec<GpuFacetPlane>>,
        tools: Arc<Vec<ToolPrimitive>>,
        placements: Vec<(usize, usize)>,
        preform_planes: usize,
        design_gear: Option<(u32, f64)>,
        owner: PlanesOwner,
    ) -> bool {
        if !self.may_claim_active_planes(owner) {
            return false;
        }
        if !self.planes_owner.same_stone(owner) {
            self.view_color_pattern = None;
        }
        // `stone_width_mm` survives an owner change. It may belong to the new owner or be
        // left over from the previous one, and a reset would also clear a width the cutter
        // means to keep, so this only logs.
        if width_is_of_another_stone(self.stone_width_mm, self.planes_owner, owner) {
            tracing::warn!(
                stone_width_mm = self.stone_width_mm,
                previous_owner = ?self.planes_owner,
                new_owner = ?owner,
                "active_planes' owner is changing while stone_width_mm is still set; \
                 absorption/scattering scale may now be computed against the wrong \
                 stone's measured width"
            );
        }
        self.swap_editor_material(owner);
        self.planes_owner = owner;
        self.active_planes = planes;
        self.active_preform_planes = preform_planes;
        // The frosting named planes of the previous stone: a new claim starts polished.
        // Kept as the same `Arc` when it is already empty, so re-claiming a design without
        // frosting is no scene change.
        if !self.active_frosted.is_empty() {
            self.active_frosted = Arc::new(Vec::new());
        }
        // The surface finish names planes of the previous stone too.
        self.claim_active_surfaces(Vec::new());
        // The machine follows the new owner, also when no facet word changed.
        self.sync_machine_into_effects();
        // Kept as the same `Arc` when both the old and new set are empty, so a planar
        // design re-claimed on every edit does not look like a scene change to
        // `scene_identity` (which compares `Arc` identity).
        if !(self.active_tools.is_empty() && tools.is_empty()) {
            self.active_tools = tools;
        }
        self.active_placements = placements;
        self.design_gear = design_gear;
        if !matches!(owner, PlanesOwner::Job { .. }) {
            self.job_design = None;
            self.job_fluorescence = None;
            self.job_material_width = None;
            self.job_light = None;
        }
        self.catalogue_over_generation = matches!(
            owner,
            PlanesOwner::Catalogue { .. } | PlanesOwner::Job { .. }
        )
        .then(|| {
            self.editor_generation
                .as_ref()
                .map_or(0, |generation| generation.load(Ordering::Relaxed))
        });
        true
    }

    /// Whether a Library selection or a job view took the slot after the editor's design
    /// reached `started_generation`. A background solve of that design that finishes now must
    /// leave the Library row or the job stone on the viewport. The editor's next load or edit
    /// has a newer generation and claims the slot back.
    #[must_use]
    pub fn library_took_over_since(&self, started_generation: u64) -> bool {
        matches!(
            self.planes_owner,
            PlanesOwner::Catalogue { .. } | PlanesOwner::Job { .. }
        ) && self
            .catalogue_over_generation
            .is_some_and(|floor| started_generation <= floor)
    }

    /// Sets the frosted planes of the stone [`Self::claim_active_geometry`] just claimed
    /// (indices into [`Self::active_planes`], ascending). Call it right after an accepted
    /// claim, under the same lock. The `Arc` is kept when the list is unchanged, so an edit
    /// that moves no frosted plane is no scene change. Does NOT set `dirty`, like the claim.
    pub fn claim_active_frosted(&mut self, frosted: Vec<u32>) {
        if *self.active_frosted != frosted {
            self.active_frosted = Arc::new(frosted);
        }
    }

    /// Claims the slot for a render job's stone (Load Job View): the planes, tools and
    /// placements of the job's scene, tagged [`PlanesOwner::Job`], followed by the frosted
    /// planes and the render effects the claim clears. Returns `false` and changes nothing
    /// when the claim is refused. The job has no gear data, so `design_gear` becomes `None`.
    ///
    /// The facet surface words ride inside `stone.effects`; the per-plane `surface_table`
    /// stays empty, as the job holds the finished words only. The names of the job's design
    /// are kept for the export file names ([`Self::job_design`]). Does NOT set `dirty`, like
    /// the claim.
    pub fn claim_job_geometry(&mut self, job_id: i64, stone: JobStone) -> bool {
        let JobStone {
            planes,
            tools,
            placements,
            preform_planes,
            frosted,
            effects,
            design,
        } = stone;
        if !self.claim_active_geometry(
            planes,
            tools,
            placements,
            preform_planes,
            None,
            PlanesOwner::Job { job_id },
        ) {
            return false;
        }
        self.claim_active_frosted(frosted);
        self.scene_effects = effects;
        self.job_design = Some(design);
        true
    }

    /// Remembers the slot before a job's view takes it. The view color pattern is taken out
    /// of the context (it cannot be copied); [`Self::put_stone_back`] puts it back.
    #[must_use]
    pub fn hold_stone(&mut self) -> HeldStone {
        HeldStone {
            planes: Arc::clone(&self.active_planes),
            frosted: Arc::clone(&self.active_frosted),
            tools: Arc::clone(&self.active_tools),
            placements: self.active_placements.clone(),
            preform_planes: self.active_preform_planes,
            effects: self.scene_effects.clone(),
            surfaces: self.surface_table.clone(),
            gear: self.design_gear,
            owner: self.planes_owner,
            over_generation: self.catalogue_over_generation,
            material_stash: self.editor_material_stash.clone(),
            view_pattern: self.view_color_pattern.take(),
        }
    }

    /// Gives the slot back as [`Self::hold_stone`] found it, except that the effects record
    /// takes the faceting machine in force now. Does NOT set `dirty`.
    pub fn put_stone_back(&mut self, held: HeldStone) {
        let HeldStone {
            planes,
            frosted,
            tools,
            placements,
            preform_planes,
            effects,
            surfaces,
            gear,
            owner,
            over_generation,
            material_stash,
            view_pattern,
        } = held;
        self.active_planes = planes;
        self.active_frosted = frosted;
        self.active_tools = tools;
        self.active_placements = placements;
        self.active_preform_planes = preform_planes;
        self.scene_effects = effects;
        self.surface_table = surfaces;
        self.design_gear = gear;
        self.planes_owner = owner;
        self.catalogue_over_generation = over_generation;
        self.editor_material_stash = material_stash;
        self.view_color_pattern = view_pattern;
        self.job_design = None;
        // Last: the sync reads the owner and the record that are back now.
        self.sync_machine_into_effects();
    }

    /// Keeps the editor's viewport material across a Library selection or a job view: stashed
    /// when a catalogue or job claim takes the slot from the editor (before it writes its
    /// own), and given back by the first claim that is neither, the editor's or the built-in
    /// placeholder's.
    fn swap_editor_material(&mut self, new_owner: PlanesOwner) {
        match (self.planes_owner, new_owner) {
            (
                PlanesOwner::Editor { .. },
                PlanesOwner::Catalogue { .. } | PlanesOwner::Job { .. },
            ) => {
                self.editor_material_stash = Some(MaterialStash {
                    name: self.material_name.clone(),
                    material_override: self.material_override.clone(),
                    unresolved: self.material_unresolved.clone(),
                });
            }
            (_, PlanesOwner::Editor { .. } | PlanesOwner::Builtin) => {
                self.restore_editor_material();
            }
            _ => {}
        }
    }

    /// Puts back the viewport material the editor had before a Library selection took
    /// the slot (see [`Self::editor_material_stash`]); does nothing when none is stashed.
    pub fn restore_editor_material(&mut self) {
        if let Some(stash) = self.editor_material_stash.take() {
            self.material_name = stash.name;
            self.material_override = stash.material_override;
            self.material_unresolved = stash.unresolved;
            self.dirty = true;
        }
    }

    /// Whether the planes in `active_planes` come from an older edit than
    /// `current_generation`. [`PlanesOwner::Editor`] carries the generation the planes were
    /// claimed at, so this is a direct comparison. It is `false` when the editor does not own
    /// the slot, since staleness only applies to editor edits.
    ///
    /// This only computes the flag. A caller passes the live `EditorState::generation` and
    /// shows the result in the viewport.
    #[must_use]
    pub const fn traced_planes_are_stale(&self, current_generation: u64) -> bool {
        matches!(
            self.planes_owner,
            PlanesOwner::Editor { generation } if generation != current_generation
        )
    }

    /// Carries the editor's claim on the planes forward to `generation` without touching them,
    /// for an edit that moved no plane (a finish-only edit, see `Edit::keeps_masts`): the trace
    /// on screen still describes the design, so it must not read "one edit behind". The picture
    /// stays as it is, converged or not: this does not set `dirty`.
    ///
    /// Only an [`PlanesOwner::Editor`] claim at an older generation moves. Any other owner, and a
    /// claim already at or past `generation`, is left alone. Returns whether the claim moved.
    pub const fn restamp_editor_generation(&mut self, generation: u64) -> bool {
        match self.planes_owner {
            PlanesOwner::Editor { generation: held } if held < generation => {
                self.planes_owner = PlanesOwner::Editor { generation };
                true
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_another_stone_makes_the_kept_width_doubtful() {
        let editor = |generation| PlanesOwner::Editor { generation };
        let row = |entry_id| PlanesOwner::Catalogue { entry_id };
        let job = |job_id| PlanesOwner::Job { job_id };
        let builtin = PlanesOwner::Builtin;
        for (held, next, same) in [
            (editor(1), editor(2), true),
            (editor(1), editor(1), true),
            (row(1), row(1), true),
            (row(1), row(2), false),
            (job(1), job(1), true),
            (job(1), job(2), false),
            (builtin, builtin, true),
            (editor(1), row(1), false),
            (row(1), job(1), false),
            (builtin, editor(1), false),
        ] {
            for (held, next) in [(held, next), (next, held)] {
                assert_eq!(held.same_stone(next), same, "{held:?} {next:?}");
                assert_eq!(
                    width_is_of_another_stone(6.5, held, next),
                    !same,
                    "{held:?} {next:?}"
                );
                assert!(
                    !width_is_of_another_stone(0.0, held, next),
                    "{held:?} {next:?}"
                );
            }
        }
    }
}
