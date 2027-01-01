//! [`Design`]'s constructors.
//!
//! See the parent module's doc comment for the constraints-not-masts model they build against,
//! and [`Design::from_asc_schedule`]'s doc comment for the "pin every tier" import policy.

use super::{ConcaveFrame, ConstraintTier, Design, ScheduleMeta};
use crate::{material::MaterialSelection, native::RiRangeChoice, preform::PreformSpec};
use pleochroma::geometry::meet_solver::{
    Block, MeetConstraint, MeetTierInput, classify_blocks, meet_tier_inputs_from_asc,
};
use pleochroma_formats::asc::{AscSchedule, AscTier};
use std::collections::BTreeMap;

/// Gives each of crown, pavilion and girdle that has no [`MeetConstraint::ScaleReference`] tier
/// one: the recorded mast of the block's first tier.
///
/// `inputs[i]` was read from `original[i]` and is of block `blocks[i]`, so the mast written is
/// the one of the tier the input itself was read from, wherever that tier lies in the lists. The
/// three lists are parallel: lists of different lengths are a programming error (caught by a
/// `debug_assert_eq!`; in a release build the walk stops at the shortest list).
pub(super) fn anchor_blocks(inputs: &mut [MeetTierInput], blocks: &[Block], original: &[AscTier]) {
    debug_assert_eq!(inputs.len(), blocks.len(), "one block per input");
    debug_assert_eq!(inputs.len(), original.len(), "one schedule tier per input");
    for block in [Block::Crown, Block::Pavilion, Block::Girdle] {
        let anchored = inputs
            .iter()
            .zip(blocks)
            .any(|(t, &b)| b == block && matches!(t.constraint, MeetConstraint::ScaleReference(_)));
        if anchored {
            continue;
        }
        let first = inputs
            .iter_mut()
            .zip(blocks)
            .zip(original)
            .find(|((_, b), _)| **b == block);
        if let Some(((input, _), tier)) = first {
            input.constraint = MeetConstraint::ScaleReference(tier.mast);
        }
    }
}

/// Everything [`Design::try_fresh_from_spec`] needs to build a brand-new design.
///
/// That is the index-gear, symmetry and mirror settings a real `.asc` file would open with, the
/// starting material selection, and the preform to cut it from. The editor's "New" dialog fills one
/// of these directly. [`Design::try_fresh`] takes positional parameters and cannot set a material.
#[derive(Debug, Clone, PartialEq)]
pub struct FreshDesignSpec {
    /// Number of teeth on the index gear.
    pub gear_teeth: i32,
    /// Rotational symmetry order of the schedule.
    pub symmetry_order: u32,
    /// Whether the schedule carries mirror symmetry.
    pub mirror: bool,
    /// Gem material the design is cut from.
    pub material: MaterialSelection,
    /// Rough (preform) the design is cut from.
    pub preform: PreformSpec,
}

/// Why [`Design::try_fresh_from_spec`] or [`Design::try_fresh`] refused its arguments: the
/// values `Edit::SetSchedule` and the design file reader refuse too.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FreshDesignError {
    /// The index gear has no teeth.
    NoGearTeeth,
    /// The symmetry order is zero.
    NoSymmetryOrder,
    /// The refractive index is not a number above zero.
    BadRefractiveIndex,
    /// A size of the rough is not a number above zero.
    BadPreform,
}

impl std::fmt::Display for FreshDesignError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::NoGearTeeth => "The index gear needs at least one tooth.",
            Self::NoSymmetryOrder => "The symmetry order must be at least 1.",
            Self::BadRefractiveIndex => "The refractive index must be a number above zero.",
            Self::BadPreform => "Every size of the rough must be a number above zero.",
        })
    }
}

impl std::error::Error for FreshDesignError {}

impl Design {
    /// The placeholder [`ScheduleMeta::refractive_index`] of a fresh design: `1.54`. Read by
    /// [`Design::effective_refractive_index`] only once a design has neither an RI override nor
    /// a material name that resolves.
    ///
    /// Public so a material pick can tell this placeholder (no recorded figure) from an `I`
    /// line a design really carries.
    pub const LEGACY_DEFAULT_REFRACTIVE_INDEX: f64 = 1.54;

    /// Pairs an existing preform, schedule metadata and constraint-tier list, with no
    /// scale anchor or material selection yet. A caller that wants those set from the
    /// start uses a struct-update literal or applies
    /// `Edit::SetGirdleDiameterMm`/`Edit::SetMaterial` afterward through `History`.
    #[must_use]
    pub fn new(preform: PreformSpec, meta: ScheduleMeta, tiers: Vec<ConstraintTier>) -> Self {
        let tier_ids: Vec<super::TierId> = (0..tiers.len() as u64).map(super::TierId).collect();
        let next_tier_id = tier_ids.len() as u64;
        Self {
            preform,
            meta,
            tiers,
            girdle_diameter_mm: None,
            preform_y_offset: 0.0,
            cheater_offsets_deg: BTreeMap::new(),
            tier_notes: BTreeMap::new(),
            material: MaterialSelection::none(),
            tier_ids,
            next_tier_id,
            tier_targets: BTreeMap::new(),
            concave_tiers: Vec::new(),
            concave_frame: ConcaveFrame::V1,
            concave_tier_ids: Vec::new(),
            tier_relations: BTreeMap::new(),
            tier_frosting: BTreeMap::new(),
            tier_surfaces: BTreeMap::new(),
            tier_meet_picks: BTreeMap::new(),
            render_effects: super::render_effects::StoneRenderEffects::default(),
            crystal_axis_plan: None,
            ri_range_choice: RiRangeChoice::Off,
            file_extras: None,
        }
    }

    /// A brand-new design from a full [`FreshDesignSpec`]: gear, symmetry, mirror and starting
    /// material are all set up front. There are no tiers yet. The schedule's
    /// [`ScheduleMeta::refractive_index`] starts at [`Self::LEGACY_DEFAULT_REFRACTIVE_INDEX`],
    /// which [`Design::effective_refractive_index`] reads only as a fallback, since a resolved
    /// material's `n_D` takes precedence.
    ///
    /// The values are taken as given. A gear of 0 teeth, a symmetry order of 0 or a size that
    /// is not above zero builds a design that cannot be solved or saved, so this constructor
    /// exists for tests only (this crate's tests and the `test-fixtures` feature);
    /// [`Self::try_fresh_from_spec`] refuses such a spec and is what the editors call.
    #[cfg(any(test, feature = "test-fixtures"))]
    #[must_use]
    pub fn fresh_from_spec(spec: FreshDesignSpec) -> Self {
        Self::build_from_spec(spec)
    }

    /// The design of a spec that was checked ([`Self::try_fresh_from_spec`]) or is known to be
    /// usable (a test fixture).
    fn build_from_spec(spec: FreshDesignSpec) -> Self {
        Self {
            preform: spec.preform,
            meta: ScheduleMeta {
                gemcad_version: "5.0".to_string(),
                gear_teeth: spec.gear_teeth,
                symmetry_order: spec.symmetry_order,
                mirror: spec.mirror,
                refractive_index: Self::LEGACY_DEFAULT_REFRACTIVE_INDEX,
                ..ScheduleMeta::default()
            },
            tiers: Vec::new(),
            girdle_diameter_mm: None,
            preform_y_offset: 0.0,
            cheater_offsets_deg: BTreeMap::new(),
            tier_notes: BTreeMap::new(),
            material: spec.material,
            tier_ids: Vec::new(),
            next_tier_id: 0,
            tier_targets: BTreeMap::new(),
            concave_tiers: Vec::new(),
            concave_frame: ConcaveFrame::V1,
            concave_tier_ids: Vec::new(),
            tier_relations: BTreeMap::new(),
            tier_frosting: BTreeMap::new(),
            tier_surfaces: BTreeMap::new(),
            tier_meet_picks: BTreeMap::new(),
            render_effects: super::render_effects::StoneRenderEffects::default(),
            crystal_axis_plan: None,
            ri_range_choice: RiRangeChoice::Off,
            file_extras: None,
        }
    }

    /// A brand-new design from `spec`, after checking `spec` the way `Edit::SetSchedule` and the design
    /// file reader check theirs.
    ///
    /// # Errors
    ///
    /// [`FreshDesignError::NoGearTeeth`] for a gear of 0 teeth,
    /// [`FreshDesignError::NoSymmetryOrder`] for an order of 0 and
    /// [`FreshDesignError::BadPreform`] for a rough with a size that is not a finite number
    /// above zero.
    pub fn try_fresh_from_spec(spec: FreshDesignSpec) -> Result<Self, FreshDesignError> {
        if spec.gear_teeth == 0 {
            return Err(FreshDesignError::NoGearTeeth);
        }
        if spec.symmetry_order == 0 {
            return Err(FreshDesignError::NoSymmetryOrder);
        }
        if !spec.preform.sizes_usable() {
            return Err(FreshDesignError::BadPreform);
        }
        Ok(Self::build_from_spec(spec))
    }

    /// A brand-new design with the checks of [`Self::try_fresh_from_spec`] and a check that
    /// `refractive_index` is a finite number above zero.
    ///
    /// # Errors
    ///
    /// As [`Self::try_fresh_from_spec`], and [`FreshDesignError::BadRefractiveIndex`].
    pub fn try_fresh(
        preform: PreformSpec,
        gear_teeth: i32,
        symmetry_order: u32,
        refractive_index: f64,
    ) -> Result<Self, FreshDesignError> {
        if !(refractive_index.is_finite() && refractive_index > 0.0) {
            return Err(FreshDesignError::BadRefractiveIndex);
        }
        let mut design = Self::try_fresh_from_spec(FreshDesignSpec {
            gear_teeth,
            symmetry_order,
            mirror: true,
            material: MaterialSelection::none(),
            preform,
        })?;
        design.meta.refractive_index = refractive_index;
        Ok(design)
    }

    /// A brand-new design: `preform`, and an empty schedule carrying only the
    /// index-gear/symmetry/refractive-index settings a real `.asc` file would open
    /// with. No tiers yet -- see [`Design::planes`] and `fresh_design_alone_is_closed`
    /// for why that's still a fully renderable solid, not an empty viewport.
    ///
    /// A thin wrapper over `Design::fresh_from_spec` (`mirror` always `true`, no
    /// material selection). The values are taken as given, so this constructor exists for
    /// tests only (this crate's tests and the `test-fixtures` feature);
    /// [`Self::try_fresh`] refuses the ones a design cannot be built on.
    #[cfg(any(test, feature = "test-fixtures"))]
    #[must_use]
    pub fn fresh(
        preform: PreformSpec,
        gear_teeth: i32,
        symmetry_order: u32,
        refractive_index: f64,
    ) -> Self {
        let mut design = Self::fresh_from_spec(FreshDesignSpec {
            gear_teeth,
            symmetry_order,
            mirror: true,
            material: MaterialSelection::none(),
            preform,
        });
        design.meta.refractive_index = refractive_index;
        design
    }

    /// Builds a [`Design`] from a real, parsed `.asc` schedule by **pinning every
    /// tier's mast exactly**: each tier's [`MeetConstraint`] becomes
    /// [`MeetConstraint::ScaleReference`] at that tier's own real recorded
    /// `mast`, full stop -- regardless of what the file's `G` field said there.
    /// Re-solving a design built this way (`design.solve()`) therefore
    /// reproduces every original mast **exactly** (to float rounding, not a
    /// tolerance): opening a catalogue design in the editor must show the same
    /// stone the file records, not a solver's reconstruction of it.
    ///
    /// # Why every tier is pinned
    ///
    /// Re-deriving every mast from its meet constraints does not reliably reproduce the recorded
    /// geometry: about 11 % of the catalogue lands more than 10 % off its recorded masts (see
    /// `discard_and_resolve_gate_on_real_fixtures`). So adopting a meet is a deliberate,
    /// per-tier, undoable act. [`ConstraintTier::imported_meet`] keeps the file's own meet
    /// instruction beside the pinned constraint, and the editor switches a tier over to it with
    /// one edit (`Edit::SetConstraint`). A tier with an explicit scale-reference instruction has
    /// nothing to adopt, so `imported_meet` is `None` there.
    ///
    /// [`ConstraintTier::original_notes`] separately preserves the file's raw `G`
    /// text verbatim (whatever it said, not just the three instructions this crate
    /// classifies), so exporting an untouched design writes back the same notes a
    /// human reads while cutting rather than a synthesized stand-in.
    #[must_use]
    pub fn from_asc_schedule(preform: PreformSpec, schedule: &AscSchedule) -> Self {
        let inputs = meet_tier_inputs_from_asc(schedule);

        let tiers = inputs
            .into_iter()
            .zip(&schedule.tiers)
            .map(|(input, original)| {
                // Anything that isn't already a stated scale reference is worth
                // keeping around for one-click adoption; a stated `ScaleReference`
                // has nothing to adopt.
                let imported_meet = match input.constraint {
                    MeetConstraint::ScaleReference(_) => None,
                    other => Some(other),
                };
                ConstraintTier {
                    angle_deg: input.angle_deg,
                    name: original.name().to_owned(),
                    indices: input.indices,
                    constraint: MeetConstraint::ScaleReference(original.mast),
                    imported_meet,
                    // Kept verbatim, even when empty: export needs it to undo the flattening
                    // that pinning every tier to `ScaleReference` applies to `G` text (see
                    // `ConstraintTier::original_notes`).
                    original_notes: Some(original.notes.clone()),
                    detached: Vec::new(),
                }
            })
            .collect::<Vec<ConstraintTier>>();
        let tier_ids: Vec<super::TierId> = (0..tiers.len() as u64).map(super::TierId).collect();
        let next_tier_id = tier_ids.len() as u64;

        Self {
            preform,
            meta: ScheduleMeta {
                gemcad_version: schedule.gemcad_version.clone(),
                gear_teeth: schedule.gear_teeth,
                gear_index_offset: schedule.gear_index_offset,
                symmetry_order: schedule.symmetry_order,
                mirror: schedule.mirror,
                refractive_index: schedule.refractive_index,
                headers: schedule.headers.clone(),
                footnotes: schedule.footnotes.clone(),
            },
            tiers,
            // `.asc` has no field for either; see `Self::girdle_diameter_mm`.
            girdle_diameter_mm: None,
            preform_y_offset: 0.0,
            cheater_offsets_deg: BTreeMap::new(),
            tier_notes: BTreeMap::new(),
            material: MaterialSelection::none(),
            // A fresh id per imported tier: the `.asc` format has no stable tier identity
            // (see `TierId`).
            tier_ids,
            next_tier_id,
            tier_targets: BTreeMap::new(),
            concave_tiers: Vec::new(),
            concave_frame: ConcaveFrame::V1,
            concave_tier_ids: Vec::new(),
            tier_relations: BTreeMap::new(),
            // `.asc` has no notation for frosting: an imported schedule is all polished.
            // (A `.gcs` import applies its frosting afterwards, see
            // `Design::apply_imported_frosting`.)
            tier_frosting: BTreeMap::new(),
            tier_surfaces: BTreeMap::new(),
            tier_meet_picks: BTreeMap::new(),
            render_effects: super::render_effects::StoneRenderEffects::default(),
            crystal_axis_plan: None,
            ri_range_choice: RiRangeChoice::Off,
            file_extras: None,
        }
    }

    /// Builds a [`Design`] from a parsed `.asc` schedule with the schedule's own meet
    /// classification ([`MeetConstraint::MeetNamed`], [`MeetConstraint::MeetExisting`] and
    /// [`MeetConstraint::ScaleReference`], as `meet_tier_inputs_from_asc` reads them), not the
    /// pinned import of [`Self::from_asc_schedule`].
    ///
    /// Each crown, pavilion and girdle block without a scale anchor gets one: a
    /// [`MeetConstraint::ScaleReference`] at the recorded mast of the block's first tier. A tier
    /// carries no [`ConstraintTier::imported_meet`], no [`ConstraintTier::original_notes`] and no
    /// detached facets. The schedule metadata is copied.
    ///
    /// Nothing is solved here. A test or a probe that reads the structure of a real schedule
    /// (the cut order, the meet names) uses it.
    #[must_use]
    pub fn from_asc_schedule_with_meets(preform: PreformSpec, schedule: &AscSchedule) -> Self {
        let mut inputs = meet_tier_inputs_from_asc(schedule);
        let blocks = classify_blocks(&inputs);
        anchor_blocks(&mut inputs, &blocks, &schedule.tiers);
        let tiers = inputs
            .into_iter()
            .zip(&schedule.tiers)
            .map(|(input, original)| ConstraintTier {
                angle_deg: input.angle_deg,
                name: original.name().to_owned(),
                indices: input.indices,
                constraint: input.constraint,
                imported_meet: None,
                original_notes: None,
                detached: Vec::new(),
            })
            .collect();
        Self::new(
            preform,
            ScheduleMeta {
                gemcad_version: schedule.gemcad_version.clone(),
                gear_teeth: schedule.gear_teeth,
                gear_index_offset: schedule.gear_index_offset,
                symmetry_order: schedule.symmetry_order,
                mirror: schedule.mirror,
                refractive_index: schedule.refractive_index,
                headers: schedule.headers.clone(),
                footnotes: schedule.footnotes.clone(),
            },
            tiers,
        )
    }
}
