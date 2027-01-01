//! `pleochroma-cut-core` is the editor-core library for a faceting-design editor: it owns the
//! preform, the editable cutting instructions, undo/redo, and live-solid validation --
//! everything a UI needs to answer "what does this schedule look like right now,
//! and is it a real stone" without itself touching a window, a database, or a
//! renderer.
//!
//! # Why this is a separate crate from the GUI
//!
//! Undo/redo is business logic, not view logic: it has to be correct independent of
//! whatever widget toolkit drives it, and testable without a window (see [`edit`]'s
//! module doc comment). Geometry comes from [`pleochroma`] and file formats from
//! [`pleochroma-formats`], so `apps/pleochroma-cut` can wire a UI on top of this crate
//! without it knowing about Slint, wgpu, or SQLite.
//!
//! # The pieces
//!
//! - [`preform`]: the physical rough a design's facets are cut from -- always a
//!   closed plane set, so a brand-new design already renders as a real solid.
//! - [`design`]: [`design::Design`] pairs a [`preform::PreformSpec`] with
//!   [`design::ConstraintTier`]s -- authored meet constraints, not recorded masts.
//!   `Design::solve` derives masts on demand and builds the full plane arrangement
//!   feeding `pleochroma::geometry::stone_metrics::build_solid_mesh`.
//! - [`edit`]: [`edit::Edit`], a reversible change to a [`Design`] (tiers, schedule,
//!   preform, annotations), and [`edit::History`], the undo/redo stack over them.
//! - [`resolve`]: [`resolve::resolve_after_edit`] keeps the masts of an edit that cannot move
//!   one and solves the whole design ([`Design::solve`]) after any other; there is no
//!   subgraph solve.
//! - [`orbit`]: [`orbit::orbit_units`] derives a tier's symmetry-generated facet
//!   groups from schedule metadata (never stored, always recomputed), and the
//!   `Design::*_orbit_member` helpers keep membership changes orbit-consistent by
//!   construction.
//! - [`manufacturability`]: warning-only checks over an already-solved
//!   [`design::Design`]: vanishing and undersized facets, gear quantization, meet order
//!   and names, and concave tool geometry. Nothing is silently corrected.
//! - [`material`]: [`material::MaterialSelection`], a specific-gravity lookup
//!   table and the gem reference table (hardness, cleavage, care);
//!   [`material::MaterialSelection::resolve`] and
//!   [`design::Design::effective_refractive_index`] give a design one real
//!   refractive index every consumer can derive from.
//! - [`optics_hints`]: pure critical-angle math shared by the material-retarget
//!   path and the solid preview's risk overlay.
//! - [`yield_metrics`]: the real-unit binding ([`yield_metrics::mm_per_unit`]) and
//!   the figures built on it -- exact volumetric yield, an estimated carat weight,
//!   and the design-bigger-than-its-rough check.
//! - [`native`]: converts a [`Design`] to and from the self-contained `.psdd` design
//!   file, which `.asc` cannot hold, and builds the catalogue `.asc` text a save stores
//!   next to it ([`native::catalogue_asc`]). The on-disk document (schema, TOML
//!   encode/decode, path rules) lives in `pleochroma_formats::native`; this module owns
//!   only the conversions to and from [`Design`].
//! - [`optimize`]: the objective ([`optimize::evaluate_objective`]) and
//!   [`optimize::optimize_design`], a deterministic coordinate search over a
//!   design's free facet angles that never moves a pinned tier, never proposes
//!   geometry that fails to close, and never regresses a manufacturability warning.
//! - [`explore`]: Design Paths, the structural counterpart of [`optimize`]: it senses what is weak
//!   in a design, tries structural moves, keeps only what a cutter can cut as the design is, and
//!   returns a few paths that differ from each other.
//! - [`cutting_sheet`]: [`design::Design::try_cutting_sheet`] builds a
//!   [`cutting_sheet::CuttingSheet`] from a design and its already-solved masts;
//!   [`design::Design::facet_meets`] gives the per-facet meets and
//!   [`cutting_sheet::diff_concave_tiers`] the before/after concave diff.
//! - [`crystal_axis`]: the Crystal Axis and Second Axis of a stone, and the orientation rule a
//!   stone is planned under.
//! - [`meet_preservation`]: the gate that keeps a design's meets through an optimization or a
//!   material retarget.
//! - [`proportions_windows`]: the windows a solved design's proportions are judged against, by
//!   shape and material class.
//! - [`rough_plan`]: plans how many stones of which designs fit one rough block.
//! - [`templates`]: the built-in "New Design" template gallery.
//!
//! # Determinism
//!
//! Every public operation here is a plain, total-order computation over the
//! caller-supplied schedule/preform -- no `HashMap`/`HashSet` in any decision path, no
//! wall-clock or thread-count dependence: two runs over identical input produce
//! byte-identical output. [`optimize::optimize_design`] is the one place this crate
//! takes a seed at all -- identical seed, identical result, always caller-supplied,
//! never derived from wall-clock time.

/// The Crystal Axis and Second Axis of a stone.
///
/// [`crystal_axis::CrystalAxis`] (a canonical line from tilt and azimuth) and
/// [`crystal_axis::CrystalOrientation`], with the per-design resolution
/// [`crystal_axis::stone_orientation`].
pub mod crystal_axis;
/// The cutting sheet a design prints, and its before/after diff.
///
/// [`cutting_sheet::CuttingSheet`] lists every tier in cutting order, with its angle,
/// indices, solved mast and a printable meet instruction. [`cutting_sheet::diff_concave_tiers`]
/// compares two concave tier lists.
pub mod cutting_sheet;
/// A design's preform plus editable cutting instructions.
///
/// How authored constraints become a renderable solid is described in this module's
/// own doc comment ("Constraints, not masts" and "Scale anchoring").
pub mod design;
/// Reversible edits over a [`design::Design`].
///
/// [`edit::Edit`]/[`edit::History`]: the command/inverse-pair undo/redo
/// stack built on them.
pub mod edit;
/// Design Paths: structural moves, a cuttability gate and a diverse search that return
/// different, cuttable continuations of a design.
///
/// See the module's own doc comment.
pub mod explore;
/// Warnings-only checks over an already-solved [`design::Design`].
///
/// Facet, gear, meet-order and concave-tool checks; see the module's own doc comment.
pub mod manufacturability;
/// A design's material choice and the specific-gravity lookup table.
///
/// [`material::MaterialSelection`] and the built-in refractive-index/specific-
/// gravity lookup tables a design resolves its optics against.
pub mod material;
/// Shared hard preservation gate for planar optimization and material Retarget.
///
/// See the module's own documentation for the preservation contract.
pub mod meet_preservation;
/// The `.psdd` design file's conversions, plus the catalogue `.asc` text a save stores
/// next to it.
///
/// See this module's own doc comment for the split with
/// `pleochroma_formats::native`.
pub mod native;
/// Pure critical-angle math shared by several consumers.
///
/// The material-retarget path and the solid preview's risk overlay.
pub mod optics_hints;
/// A deterministic coordinate search over a design's free facet angles.
///
/// The objective ([`optimize::evaluate_objective`]) and
/// [`optimize::optimize_design`] itself.
pub mod optimize;
/// Derives a tier's symmetry-generated facet groups from schedule metadata.
///
/// The `Design::*_orbit_member` helpers keep membership changes
/// orbit-consistent by construction.
pub mod orbit;
/// The physical rough a design's facets are cut from.
///
/// Always a closed plane set, so a brand-new design already renders as a
/// real solid.
pub mod preform;
/// Shape/material classification for the proportion-verdict windows.
///
/// The windows a solved design's measurements are judged against.
pub mod proportions_windows;
/// Re-solves a design after an edit, as cheaply as the edit allows.
///
/// [`resolve::resolve_after_edit`] keeps the masts of an edit that cannot move one and
/// otherwise solves the whole design ([`design::Design::solve`]).
pub mod resolve;
/// Plans how many stones of which designs fit one rough block.
///
/// [`rough_plan::plan_rough`]: staged guillotine cuts (six cut orders), a
/// mixed-design DP over a shared piece table, single-design layouts and a
/// continuous refinement of the cut positions, ranked by finished volume.
pub mod rough_plan;
/// The built-in "New Design" template gallery.
///
/// See this module's own doc comment for the `ScaleReference`-only
/// restriction every entry follows.
pub mod templates;
/// The fixture design and the native-text helpers the integration tests share.
///
/// Available in this crate's tests and with the `test-fixtures` feature.
#[cfg(any(test, feature = "test-fixtures"))]
pub mod test_support;
/// The real-unit binding and the figures built on it.
///
/// [`yield_metrics::mm_per_unit`] binds design units to millimetres; the figures are
/// exact volumetric yield, an estimated carat weight, and the check that a design fits its rough.
pub mod yield_metrics;

pub use crystal_axis::{
    AxisPreset, ColorPreset, ColorPresetId, CrystalAxis, CrystalAxisPlan, CrystalOrientation,
    OrientationRule, OrientationRuleKind, PlanRuleOrigin, PrincipalDirection, RuleStrength,
    color_presets, default_rule, orientation_through_table, stone_orientation, width_azimuth_deg,
};
pub use cutting_sheet::{
    ConcaveRowInfo, ConcaveTierDelta, CutSheetRow, CuttingSheet, OPTIC_AXIS_WAVELENGTH_NM,
    SHEET_NAME_WIDTH, SheetOrientation, SheetRuleCheck, biaxial_axes_text, diff_concave_tiers,
    format_sheet_index, format_sheet_index_on_gear, format_sheet_indices,
    format_sheet_indices_on_gear, optic_axis_angle_deg, optic_axis_angle_from_indices,
    same_position_set, with_typed_note,
};
pub use design::{
    AlignedMasts, ConcaveFrame, ConstraintTier, CutMeet, CutMeetAnchor, CutMeets,
    DEFAULT_SNAP_MAX_MOVE_FRACTION, Design, DesignSolveError, DesignTierCodes, EdgeAbrasionEffects,
    FreshDesignError, FreshDesignSpec, InclusionEffects, MEET_TOLERANCE_FRACTION, MeetPickBlock,
    MeetPickLoss, MeetPickState, MeetPlace, MeetTarget, MissingAnchor, PickCorner, PickedFacet,
    RenderValues, ScheduleMeta, SnapMove, SnapReport, SolveMismatch, StoneRenderEffects, StoneWalk,
    StructureEffects, SurfaceFinish, SurfaceGrade, TargetResolveError, TierFrosting, TierId,
    TierLabelInfo, TierMeetPick, TierMeetPickMap, TierSurface, TierTarget, compute_tier_labels,
    display_name_for,
    girdle_level::{GIRDLE_LEVEL_TOLERANCE_FRACTION, GirdleLevel},
    is_girdle_angle, is_horizontal_angle, is_legacy_123_abc, name_indicates_pavilion,
};
pub use edit::{
    Edit, EditError, EditRefusal, History, HistoryEntry, JumpError, RemapRounding, ScheduleState,
    remap_ratio,
};
pub use manufacturability::{
    DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2, ManufacturabilityWarning, check_manufacturability,
    check_manufacturability_flat_with_geometry, check_manufacturability_with_geometry,
    degenerate_suspects,
};
pub use material::{
    BuiltinMaterials, GemData, MaterialCatalogue, MaterialEntry, MaterialKind, MaterialLookup,
    MaterialSelection, ResolvedMaterial, SgBasis, SpecificGravity, built_in_gem_data,
    built_in_refractive_index, built_in_specific_gravity,
};
pub use native::{CatalogueAsc, SaveError, catalogue_asc, try_color_recipe_dto};
pub use optics_hints::{
    Risk, critical_angle_deg, crown_window_margin_deg, crown_windowing_risk, retarget_angle_deg,
    tier_margin_deg, windowing_risk,
};
pub use optimize::{
    AngleChange, CANONICAL_LIGHTING_PRESET, FaceUpTone, LIVELY_DESCRIPTION, LIVELY_HINT,
    LIVELY_LABEL, LIVELY_PATTERN_WEIGHT_START, LookBaseline, LookGuard, LookReport, MastChange,
    ObjectiveComponents, ObjectiveFidelity, ObjectivePreset, ObjectiveWeights, OptimizeCandidate,
    OptimizeConfig, OptimizeOptions, OptimizeOutcome, OptimizeResult, OrderSwap, PatternGoal,
    PatternTerm, RowSearch, SearchHooks, ShapeLimitHit, ShapeLimitKind, ShapeTarget, ShareChange,
    ShareView, ToneGoal, Zone, apply_optimize_candidate, apply_optimize_outcome,
    apply_optimize_result, display_score, evaluate_objective, evaluate_objective_finished,
    evaluate_objective_finished_threaded, evaluate_objective_with_observed_tone_finished_threaded,
    free_tier_indices, free_tier_indices_with, lively_pattern_term, lively_tile_term,
    lively_weights, optimize_design, optimize_design_with,
};
pub use orbit::{OrbitUnit, expected_orbit, mirror_indices, orbit_units, rotate_indices};
pub use preform::{MAX_CYLINDER_SIDES, MIN_CYLINDER_SIDES, PlaneSet, PreformShape, PreformSpec};
pub use proportions_windows::{MaterialClass, Metric as ProportionMetric, ShapeClass, Verdict};
pub use resolve::resolve_after_edit;
pub use yield_metrics::{
    PreformFit, StoneProportions, YieldReport, carat_weight, exceeds_preform, mm_per_unit,
    volume_mm3, volumetric_yield,
};
