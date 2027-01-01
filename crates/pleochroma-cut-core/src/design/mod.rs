//! A design: a preform plus editable cutting instructions of *authored
//! constraints*, and the derivation from that state down to a renderable solid.
//!
//! # Constraints, not masts
//!
//! A faceter does not think "cut this facet to depth 0.6499" -- they think "this
//! facet meets the junction of those three." The mast number a `.asc` file records
//! is the *output* of that intent, not the intent itself. [`ConstraintTier`] runs
//! that forwards instead: the constraint
//! ([`pleochroma::geometry::meet_solver::MeetConstraint`], the exact three-case enum
//! the solver classifies real schedules into) is the field a tier's own mutation
//! methods touch; a tier has no mast field, the mast is produced by [`Design::solve`]
//! on demand. A design imported from a file carries the file's masts as
//! [`MeetConstraint::ScaleReference`] constraints ([`Design::from_asc_schedule`] pins
//! every tier), which solve back to those same masts. This is what makes the editor CAD
//! instead of a text form over `.asc` fields.
//!
//! # Scale anchoring
//!
//! Meet-vertex incidence has a real, corpus-measured blind spot: it cannot recover a
//! block's (crown/pavilion/girdle) own translation along its normal, because a
//! coherent shift of every plane in a block preserves every vertex the block's own
//! facets pass through (see `pleochroma::geometry::meet_solver`'s module docs, "What
//! meets alone cannot determine"). A block therefore needs exactly one
//! [`MeetConstraint::ScaleReference`] tier -- a real authored dimension, matching a
//! real schedule's own "Set stone size"/"Level girdle" instructions -- or
//! [`Design::solve`] cannot produce a mast for anything in that block at all.
//!
//! This crate deliberately does not use
//! [`pleochroma::geometry::meet_solver::apply_ratio_anchors`] (the corpus tool's
//! estimate-from-printed-ratios fallback, 10-40% error): an in-progress editor design
//! has no printed ratios to estimate from either, so the only input it could be fed
//! here would itself be another guess. [`Design::from_asc_schedule`] instead pins
//! every tier to its own real recorded mast (not a fitted ratio), so every block of an
//! imported design is anchored -- see that function's doc comment. A block of a design
//! built in the editor gets no anchor manufactured:
//! [`Design::solve`] reports exactly which block(s) are missing one via
//! [`MissingAnchor`], and the editor must ask the user for a real
//! `MeetConstraint::ScaleReference` tier rather than silently picking a number.
//!
//! A crown or pavilion block can also be anchored without a number: a tier cut to a
//! [`TierTarget::CenterPoint`] is placed by the program, which moves the whole block along
//! the axis and so changes no stone (see the `targets` module docs, "Center points"). A
//! depth, a girdle thickness or a table width stated on one of its tiers anchors the block
//! like a scale reference.

pub mod concave;
mod construct;
mod cut_meets;
pub mod cutting_order;
mod decimal;
pub mod effects_spec;
mod export;
pub mod facet_text;
mod frosting;
pub mod girdle_band;
pub mod girdle_level;
pub mod hinge;
pub mod labelling;
mod missing_anchor;
mod relation;
pub mod render_effects;
mod solve;
mod solve_error;
pub mod surface;
mod targets;
#[cfg(test)]
pub(crate) mod tests;
pub(crate) mod tier;
mod tier_id;
#[cfg(test)]
pub(crate) mod timing_support;

pub use concave::{
    ConcaveTableRow, ConcaveTier, ConcaveTierError, ConcaveTool, TierRef, ToolMotion,
    UnknownToolCode,
};
pub use construct::{FreshDesignError, FreshDesignSpec};
pub use cut_meets::{
    CutMeet, CutMeetAnchor, CutMeets, DEFAULT_SNAP_MAX_MOVE_FRACTION, MEET_TOLERANCE_FRACTION,
    MeetPickBlock, MeetPickLoss, MeetPickState, MeetPlace, MeetTarget, PickCorner, PickedFacet,
    SnapMove, SnapReport, StoneWalk, TierMeetPick, TierMeetPickMap,
};
pub use effects_spec::{EdgeAbrasionEffects, InclusionEffects, StructureEffects};
pub(crate) use export::meet_name_is_asc_safe;
pub use export::{
    AlignedMasts, CONCAVE_FOOTNOTE_MARKER, ConcaveFrame, ConcaveResolveError, CutPlane,
    DesignPlanes, FlatAndTools, PlaneSource, ProvenancedPlane, ToolPlacements,
    concave_facet_footnote, concave_frame, concave_tool_footnote, resolve_tiers_on_planes_in,
    strip_generated_concave_footnotes,
};
pub use frosting::{TierFrosting, TierFrostingMap, asc_frosting_sentence};
pub use girdle_band::{GirdleBand, KNIFE_EDGE_GAP, girdle_band_in};
pub use hinge::{
    FacetSide, SolidFacets, TierFacets, TierHinge, mast_through, solid_facets_in,
    tier_hinge_points, tier_hinges, tier_hinges_aligned, tier_hinges_in, tier_plane_ranges,
    tier_plane_ranges_aligned,
};
pub use labelling::{
    DesignTierCodes, TierLabelInfo, compute_tier_labels, display_name_for, is_legacy_123_abc,
    name_indicates_pavilion,
};
pub use missing_anchor::MissingAnchor;
pub use decimal::{decimal_points, has_decimal_point};
pub use relation::{
    Expr, ExprError, MAX_RELATION_CHARS, RawName, RelationError, RelationExpr, TierRelation,
    TierRelationMap, snap_noise,
};
pub use render_effects::{RenderValues, StoneRenderEffects};
pub use solve_error::{DesignSolveError, SolveMismatch};
pub use surface::{SurfaceFinish, SurfaceGrade, TierSurface, TierSurfaceMap};
pub use targets::{TargetResolveError, TierTarget};
pub use tier::{ConstraintTier, ScheduleMeta, is_girdle_angle, is_horizontal_angle};
pub use tier_id::TierId;

use crate::{material::MaterialSelection, native::UnknownFileKeys, preform::PreformSpec};
use std::{collections::BTreeMap, sync::Arc};
use targets::TierTargetMap;

/// A preform plus the cutting instructions being edited against it.
///
/// `tiers` is authored constraint state (see the module docs); `meta` is every
/// other `.asc` schedule field. There is no single `AscSchedule` field --
/// [`Design::to_asc_schedule`] builds one on demand (solving every tier's mast
/// first), for [`Design::planes`] and for a caller that wants to write a real
/// `.asc` file via `pleochroma_formats::asc::to_asc_string`. [`Design::from_asc_schedule`] is
/// the reverse direction, for loading one.
#[derive(Debug, Clone)]
pub struct Design {
    /// Rough (preform) the design is cut from: a block, a cylinder, or the Rough
    /// Planner's planned piece of rough as a plane set
    /// ([`crate::preform::PreformShape::Planes`]).
    pub preform: PreformSpec,
    /// Schedule metadata carried through `.asc` import and export.
    pub meta: ScheduleMeta,
    /// Authored constraint tiers, in cutting order.
    pub tiers: Vec<ConstraintTier>,
    /// The design's real-world girdle width, in millimetres: the one dimension a
    /// cutter measures with calipers, and the only link from the dimensionless "mast
    /// unit" scale of the plane offsets (see `crate::preform`) to a physical size.
    /// `None` leaves every mm-scale figure (mm volume, carat weight) unavailable;
    /// [`crate::yield_metrics::volumetric_yield`] needs no mm scale and stays available.
    ///
    /// `crate::yield_metrics::mm_per_unit` is this value divided by the solved
    /// `width_axis` (`pleochroma::geometry::stone_metrics::SolidMetrics::width_axis`).
    /// That width is the preform's when the preform's side walls survive the cut, so
    /// the mm scale and carat weight are then understated (see
    /// [`crate::yield_metrics::YieldReport::mm_per_unit`]).
    ///
    /// # This does NOT round-trip through `.asc`
    ///
    /// `pleochroma_formats::asc::AscSchedule` has no field for a real-world dimension --
    /// every number in a `.asc` file is a dimensionless mast. Exporting to `.asc` drops
    /// this value, and importing never populates it. The native format (`crate::native`)
    /// carries it to disk.
    pub girdle_diameter_mm: Option<f64>,
    /// How far the preform's vertical span is shifted from centred, in the same
    /// mast-unit convention as the other plane offsets. See
    /// [`crate::preform::PreformSpec::planes_offset`], which every
    /// [`Self::planes`]/[`Self::planes_from_solved`] call feeds. `0.0` is the
    /// always-centred span of [`PreformSpec::planes`]. A rough is rarely centred on the
    /// girdle, so the offset is kept on the design rather than on the preform.
    ///
    /// # Round-tripping through the native format
    ///
    /// Carried as `pleochroma_formats::native::PreformTable::y_offset`, a
    /// `#[serde(default)]` field: a file without it loads as `0.0`. Like
    /// `girdle_diameter_mm`, it has no `.asc` counterpart and is dropped on export.
    pub preform_y_offset: f64,
    /// A per-tier "cheater"/azimuth offset (degrees), keyed by the tier's CURRENT
    /// position in [`Self::tiers`], like the tier edits in [`crate::edit`]. Used for
    /// an off-tooth index or to compensate a machine's error; `GemCutStudio` calls the
    /// same concept a "cheater" angle.
    ///
    /// # Why this is a `Design`-level map, not a [`ConstraintTier`] field
    ///
    /// Keeping it here leaves the struct-literal construction sites of [`ConstraintTier`]
    /// unchanged. [`Design::apply_edit`]'s `AddTier`/`RemoveTier`/`MoveTier` arms renumber
    /// the keys with the tier list, so the offset stays with the same tier.
    ///
    /// **Rotates the facet's plane azimuth**: [`Design::planes`]/
    /// [`Design::planes_from_solved`] apply this offset (via
    /// `design::export::planes::apply_cheater_offsets`) when building the plane
    /// arrangement every production consumer -- the solid preview, the facet map,
    /// the manufacturability checks -- reads from, so changing this changes the
    /// measured solid, not just display/export text. It is NOT folded into the
    /// exported `.asc` schedule as a real rotation, since `.asc` has no field for
    /// one; instead [`Design::to_asc_schedule_from_solved_with_cheater_offsets`]
    /// (the one [`crate::native::catalogue_asc`] actually writes to disk) bakes an
    /// authored offset into that tier's own exported index-wheel positions
    /// instead (`offset_deg / 360 * gear_teeth`, added to every index and rounded
    /// to 3 decimals), so a real `GemCAD` file that has never heard of this field
    /// still shows the same rotated facet.
    ///
    /// # Round-tripping through the native format
    ///
    /// Carried as `pleochroma_formats::native::TierTable::cheater_offset_deg`, per
    /// tier, inside the tier's own record -- see `crate::native::design_to_file` and
    /// [`crate::native::design_from_file`]. Unlike [`Self::tier_notes`], an offset DOES
    /// change geometry (see above). The file always carries the tier's own true,
    /// UNSHIFTED `indices` (not just this offset), so the shift baked into a
    /// previously exported `.asc` is never re-applied on top of itself.
    pub cheater_offsets_deg: BTreeMap<usize, f64>,
    /// A per-tier cutter-authored free-text note (e.g. "check meet here", "grind
    /// slowly"), keyed by the tier's CURRENT position in [`Self::tiers`] -- the
    /// same positional addressing [`Self::cheater_offsets_deg`] already uses (the
    /// history-trail counterpart lives separately as
    /// [`crate::native::DesignExtras::history_entries`]).
    ///
    /// # Why this is a `Design`-level map, not a [`ConstraintTier`] field
    ///
    /// The same reason as [`Self::cheater_offsets_deg`]: [`ConstraintTier`] keeps its
    /// struct-literal construction sites, and [`Design::apply_edit`]'s
    /// `AddTier`/`RemoveTier`/`MoveTier` arms renumber this map's keys with the tier list.
    ///
    /// # Round-tripping through the native format
    ///
    /// Carried as `pleochroma_formats::native::TierTable::note`, per tier, inside the
    /// tier's own record -- see `crate::native::design_to_file` and
    /// [`crate::native::design_from_file`]. Unlike `cheater_offsets_deg`, a note
    /// changes no geometry at all.
    pub tier_notes: BTreeMap<usize, String>,
    /// Which material's specific gravity to estimate this design's carat weight
    /// from, plus any per-design override -- see
    /// [`crate::material::MaterialSelection`]'s own doc comment. A design input,
    /// exactly like `preform` above: mutated only through `crate::edit::History`,
    /// and (like `girdle_diameter_mm`) not preserved across an `.asc` round trip for
    /// the same reason.
    pub material: MaterialSelection,
    /// A stable identifier for the tier CURRENTLY at each position, parallel to
    /// [`Self::tiers`] (same length, same order) -- see [`TierId`]'s own doc
    /// comment for why this is a parallel `Vec` rather than a field on
    /// [`ConstraintTier`] itself, and for the "never reused" guarantee every
    /// [`crate::edit::Edit`] arm that touches `tiers` upholds by moving this `Vec`
    /// in lockstep. `#[must_use]` accessors [`Self::tier_id_at`]/
    /// [`Self::index_of_tier_id`] are the intended read path; this field stays
    /// `pub` only so `crate::edit`/`crate::native` (a sibling module, not a
    /// different crate) can maintain it directly on `AddTier`/`RemoveTier`/
    /// `MoveTier`.
    pub tier_ids: Vec<TierId>,
    /// The next value [`Self::allocate_tier_id`] will hand out -- monotonic,
    /// never rewound even when a tier (and its id) is removed, so an id is never
    /// reused within one `Design`'s lifetime (including across undo/redo, since
    /// undo never decrements this counter either -- see [`TierId`]'s own doc
    /// comment for why that matters).
    pub next_tier_id: u64,
    /// Per-tier authoring-level targets ("cut to 3.20 mm", "girdle 2% of width",
    /// "table 4.10 mm wide"), keyed by [`TierId`] rather than position -- see
    /// [`TierTarget`]'s own module doc comment for why this lives here rather
    /// than on [`ConstraintTier`], and [`Self::resolved_meet_tier_inputs`] for
    /// where a target actually becomes a mast.
    pub tier_targets: TierTargetMap,
    /// Concave (fantasy-cut) tiers, kept apart from [`Self::tiers`] because they
    /// have no mast, meet constraint or target -- see [`concave`]. Empty for
    /// every design that has none, which keeps such a design's behavior (and
    /// output bytes) unchanged. Real authored content, so it participates in
    /// `PartialEq`.
    pub concave_tiers: Vec<ConcaveTier>,
    /// The frame the concave tools are placed in: [`ConcaveFrame::V1`] for a new design,
    /// [`ConcaveFrame::V0`] for one opened from a file that says `v0`, which keeps its tools
    /// where they were. Part of `PartialEq`, because it moves the tools.
    pub concave_frame: ConcaveFrame,
    /// A stable [`TierId`] per concave tier, parallel to [`Self::concave_tiers`]
    /// and drawn from the same [`Self::next_tier_id`] counter as [`Self::tier_ids`]
    /// so notes, selection and diffs can address either kind. Bookkeeping, so
    /// excluded from `PartialEq` like `tier_ids`.
    pub concave_tier_ids: Vec<TierId>,
    /// Parametric relations, keyed by the DRIVEN tier's [`TierId`]: tier `P2`'s angle
    /// "is" `P1 - 2`, recomputed whenever `P1` changes -- see [`TierRelation`] and
    /// [`Self::evaluate_relations`]. Keyed by id (like [`Self::tier_targets`]) so a
    /// relation survives add, remove, move and undo, and a rename never breaks one.
    /// Empty for every design that has none, which keeps such a design's behavior (and
    /// its file's bytes) unchanged. Real authored content, so it participates in
    /// `PartialEq`, by tier position.
    ///
    /// Only [`crate::edit::Edit::SetTierRelation`] changes it (plus `RemoveTier`,
    /// which drops the removed tier's own relation). The angles themselves stay
    /// stored on the tiers; a session keeps them equal to what the relations give
    /// (see `pleochroma_editor::session`).
    pub tier_relations: TierRelationMap,
    /// The frosted tiers and facets, keyed by the tier's [`TierId`] (like
    /// [`Self::tier_targets`]): a tier absent from the map is polished -- see
    /// [`TierFrosting`]. Empty for every design that has none, which keeps such a design's
    /// behavior (and its file's and its scenes' bytes) unchanged. Real authored content, so
    /// it participates in `PartialEq`, by tier position.
    ///
    /// Only [`crate::edit::Edit::SetTierFrosting`] changes it (plus `RemoveTier`, which drops
    /// the removed tier's own entry, and a gear remap, which moves the facet positions). It
    /// changes no geometry. Carried by the native design file's tier records (`frosted`,
    /// `frosted_facets`); `.asc` has no field for it.
    pub tier_frosting: TierFrostingMap,
    /// The surface finish of the tiers and facets (a polish grade, a ground grade or Custom),
    /// keyed by the tier's [`TierId`] like [`Self::tier_frosting`]: a tier absent from the map
    /// is ideal (a perfect polish) -- see [`TierSurface`]. Empty for every design that has none,
    /// which keeps such a design's behavior (and its file's and its scenes' bytes) unchanged.
    /// Real authored content, so it participates in `PartialEq`, by tier position.
    ///
    /// Only [`crate::edit::Edit::SetTierSurface`] changes it (plus `RemoveTier`, which drops
    /// the removed tier's own entry, and a gear remap, which moves the facet positions). It
    /// changes no geometry. Carried by the native design file's tier records (`surface`,
    /// `surface_facets` and their keys); `.asc` has no field for it. The faceting machine is a
    /// per-user preference and is not part of a design.
    pub tier_surfaces: TierSurfaceMap,
    /// The corner each tier is cut to, keyed by the picking tier's [`TierId`] (like
    /// [`Self::tier_targets`]): a tier absent from the map meets by its constraint alone -- see
    /// [`TierMeetPick`]. A pick names three facet planes, so it follows its corner when angles
    /// or sizes change, and it survives add, remove, move, rename and undo. Empty for every
    /// design that has none, which keeps such a design's behavior (and its file's bytes and
    /// version) unchanged. Real authored content, so it participates in `PartialEq`, by tier
    /// position.
    ///
    /// Only [`crate::edit::Edit::SetTierMeetPick`] changes it (plus `RemoveTier`, which drops
    /// the removed tier's own entry, and a gear remap, which moves the facet positions). The
    /// solver receives a pick only while the tier's constraint is `MeetNamed` and names the
    /// picked tiers (`Design::meet_pick_states` says how each one stands). Carried by the native
    /// design file's tier records (`meet_pick`); `.asc` has no field for it.
    pub tier_meet_picks: TierMeetPickMap,
    /// The per-design stone render effects (inclusion haze, crystal-axis orientation,
    /// frosted girdle, edge rounding) -- see [`StoneRenderEffects`]. Authored content,
    /// so it participates in `PartialEq`; changed only through
    /// [`crate::edit::Edit::SetRenderEffects`]. Carried by the native design file's
    /// optional `[render_effects]` table; `.asc` has no field for it.
    pub render_effects: StoneRenderEffects,
    /// The orientation rule the stone was planned under and the Reason of an override, kept by
    /// the Rough Planner's hand-off for the cutting sheet -- see
    /// [`crate::crystal_axis::CrystalAxisPlan`]. `None` for every design that was not handed
    /// over, which keeps such a design's file bytes unchanged. Authored content, so it
    /// participates in `PartialEq`; changed only through
    /// [`crate::edit::Edit::SetCrystalAxisPlan`]. Carried by the native design file's optional
    /// `[crystal_axis_plan]` table; `.asc` has no field for it.
    pub crystal_axis_plan: Option<crate::crystal_axis::CrystalAxisPlan>,
    /// Who states the refractive-index range the cutting sheet prints (the RI range field of
    /// the Design Settings sheet), see [`crate::native::RiRangeChoice`]. `Off` for every design
    /// that states none, which keeps such a design's file bytes unchanged.
    ///
    /// Authored content, so it participates in `PartialEq`; changed only through
    /// [`crate::edit::Edit::SetRiRangeChoice`], which makes it undoable. The design file stores
    /// the choice in its `[meta]` table (`ri_min`, `ri_max`, `ri_range_source`):
    /// [`crate::native::design_to_file`] writes a choice that is not `Off` into the table it
    /// is given, and the loader sets the field from that table, so the choice survives
    /// `Design -> file -> Design` in every app. An `Off` choice leaves the given `[meta]` as
    /// it is; the desktop editor copies an `Off` over a stored range itself. It moves no mast
    /// and no plane.
    pub ri_range_choice: crate::native::RiRangeChoice,
    /// Keys of a design file this build does not claim (written by a newer build),
    /// kept so an Open followed by a Save does not drop them. `None` for a design
    /// that did not come from a file or whose file had none. Opaque bookkeeping:
    /// excluded from `PartialEq`, and cheap to clone.
    pub file_extras: Option<Arc<UnknownFileKeys>>,
}

impl Design {
    /// The cheater/azimuth offset (degrees) authored for the tier CURRENTLY at
    /// `index`, if any -- see [`Self::cheater_offsets_deg`]'s own doc comment.
    #[must_use]
    pub fn cheater_offset_deg(&self, index: usize) -> Option<f64> {
        self.cheater_offsets_deg.get(&index).copied()
    }

    /// The cutter-authored note attached to the tier CURRENTLY at `index`, if
    /// any -- see [`Self::tier_notes`]'s own doc comment.
    #[must_use]
    pub fn tier_note(&self, index: usize) -> Option<&str> {
        self.tier_notes.get(&index).map(String::as_str)
    }

    /// [`Self::tier_note`] as it is printed: trimmed, and `None` when it is blank.
    #[must_use]
    pub fn typed_note(&self, index: usize) -> Option<&str> {
        self.tier_note(index)
            .map(str::trim)
            .filter(|note| !note.is_empty())
    }

    /// The stable [`TierId`] of the tier CURRENTLY at `index`, if `index` is in
    /// range -- see [`Self::tier_ids`]'s own doc comment.
    #[must_use]
    pub fn tier_id_at(&self, index: usize) -> Option<TierId> {
        self.tier_ids.get(index).copied()
    }

    /// Whether `self` and `other` give every tier slot the same [`TierId`].
    ///
    /// `PartialEq` deliberately leaves the ids out (they are bookkeeping, not
    /// authored content), so a round trip that reproduced every tier but
    /// replaced their identities still compares equal; this is the check that
    /// catches it. True when both designs have the same tier count and
    /// [`Self::tier_id_at`] agrees at every index.
    #[must_use]
    pub fn tier_ids_eq(&self, other: &Self) -> bool {
        self.positions_eq(other, false, Self::tier_id_at)
    }

    /// The one position-wise comparison behind [`Self::tier_ids_eq`] and the per-tier map checks
    /// of `PartialEq`: both designs have the same tier count and `get` agrees at every index.
    /// `both_empty` is true when both designs hold no entry of the map at all, which makes them
    /// equal without reading a tier.
    pub(super) fn positions_eq<'a, T: PartialEq>(
        &'a self,
        other: &'a Self,
        both_empty: bool,
        get: impl Fn(&'a Self, usize) -> T,
    ) -> bool {
        both_empty
            || (self.tiers.len() == other.tiers.len()
                && (0..self.tiers.len()).all(|index| get(self, index) == get(other, index)))
    }

    /// Whether `self` and `other` agree on the five per-tier maps that `PartialEq` compares by
    /// tier position: the targets, relations, frosting, surfaces and meet picks.
    #[must_use]
    pub(crate) fn tier_maps_eq(&self, other: &Self) -> bool {
        self.tier_targets_by_position() == other.tier_targets_by_position()
            && self.tier_relations_eq(other)
            && self.tier_frosting_eq(other)
            && self.tier_surface_eq(other)
            && self.tier_meet_picks_eq(other)
    }

    /// [`Self::tier_id_at`], falling back to a synthetic `TierId(index as u64)`
    /// when `self.tier_ids` is out of sync with `self.tiers` (a caller that
    /// mutated `self.tiers` directly, bypassing `Edit`, without yet applying an
    /// `Edit` that would self-heal it -- see [`crate::edit::Design::apply_edit`]'s
    /// own doc comment). Used by [`crate::manufacturability`]'s checks, which
    /// take `&Design` (no way to self-heal by mutating) and must never panic
    /// over a tier id the same way indexing [`Self::tier_ids`] directly would.
    #[must_use]
    pub(crate) fn tier_id_at_or_synthetic(&self, index: usize) -> TierId {
        self.tier_id_at(index).unwrap_or(TierId(index as u64))
    }

    /// The CURRENT position of the tier known by `id`, if it still exists --
    /// the reverse of [`Self::tier_id_at`]. Linear in tier count; fine for an
    /// editor-scale design (hundreds of tiers, not millions).
    #[must_use]
    pub fn index_of_tier_id(&self, id: TierId) -> Option<usize> {
        self.tier_ids.iter().position(|&existing| existing == id)
    }

    /// Hands out a fresh, never-before-used [`TierId`] and advances
    /// [`Self::next_tier_id`] -- the only way a [`TierId`] is ever created.
    pub(crate) const fn allocate_tier_id(&mut self) -> TierId {
        let id = TierId(self.next_tier_id);
        self.next_tier_id += 1;
        id
    }

    /// [`Self::tier_targets`], reindexed by CURRENT position rather than
    /// [`TierId`] -- [`Self::eq`]'s own building block, and generally useful
    /// for a caller comparing two designs' authored targets without caring
    /// about the arbitrary underlying id numbers.
    fn tier_targets_by_position(&self) -> Vec<Option<TierTarget>> {
        (0..self.tiers.len()).map(|i| self.tier_target(i)).collect()
    }
}

/// Manual, not derived: [`Self::tier_ids`]/[`Self::next_tier_id`] are pure
/// bookkeeping (a stable IDENTITY for a tier slot, never authored content),
/// deliberately excluded here so two designs that carry the exact same
/// authored/geometric content still compare equal regardless of what the
/// underlying id numbers happen to be -- in particular so `History::undo`
/// still restores a byte-for-byte-equal `Design` even from a starting design
/// whose `tier_ids` was never healed (e.g. built by pushing directly onto
/// `tiers`, bypassing `Edit` entirely, the pattern this crate's OWN test
/// fixtures use throughout) and gets healed by [`Self::apply_edit`]'s
/// self-sync on its first real edit -- see that method's own doc comment.
/// [`Self::tier_targets`] IS real authored content, so it still participates,
/// but through [`Self::tier_targets_by_position`] rather than raw map
/// equality, for the same id-numbering-should-not-matter reason. The same goes for
/// [`Self::tier_relations`], whose leaves are compared as the positions of the tiers they
/// read. A tier's angle compares with its sign (see [`ConstraintTier`]'s `PartialEq`), so a
/// culet (`-0.0`) is never equal to a table (`0.0`).
impl PartialEq for Design {
    fn eq(&self, other: &Self) -> bool {
        self.preform == other.preform
            && self.meta == other.meta
            && self.tiers == other.tiers
            && self.concave_tiers == other.concave_tiers
            && self.concave_frame == other.concave_frame
            && self.girdle_diameter_mm == other.girdle_diameter_mm
            && self.render_effects == other.render_effects
            && self.crystal_axis_plan == other.crystal_axis_plan
            && self.ri_range_choice == other.ri_range_choice
            && self.preform_y_offset == other.preform_y_offset
            && self.cheater_offsets_deg == other.cheater_offsets_deg
            && self.tier_notes == other.tier_notes
            && self.material == other.material
            && self.tier_maps_eq(other)
    }
}
