//! [`ConstraintTier`] (one authored facet tier) and [`ScheduleMeta`] (every
//! non-tier `.asc` schedule field) -- the two plain data types
//! [`super::Design`] is built from. See the parent module's doc comment for
//! why a tier's constraint, not a stored mast, is the field this crate treats
//! as authoritative.

use pleochroma::geometry::meet_solver::{MeetConstraint, MeetNameResolver};

/// How far from 90 degrees a tier's angle magnitude may stand and still be a girdle tier:
/// the angle at which `|cos t|` is `1e-6`, the threshold of `classify_blocks`, in degrees.
const GIRDLE_ANGLE_TOLERANCE_DEG: f64 = 5.729_577_951_308_232e-5;

/// Below this angle magnitude, in degrees, a tier is horizontal (a table or a culet).
const HORIZONTAL_ANGLE_TOLERANCE_DEG: f64 = 1e-9;

/// Whether a tier at `angle_deg` is a girdle tier.
///
/// Its angle magnitude is within [`GIRDLE_ANGLE_TOLERANCE_DEG`] (`5.7e-5` degrees, which is
/// `|cos t| <= 1e-6`) of 90 degrees. The solver's own rule (`pleochroma::geometry::meet_solver::classify_blocks`),
/// so a tier is a girdle tier to the solver, the cutting order, the labels, the hinge and the
/// girdle band alike. `false` for an angle that is not a number.
#[must_use]
pub const fn is_girdle_angle(angle_deg: f64) -> bool {
    (angle_deg.abs() - 90.0).abs() <= GIRDLE_ANGLE_TOLERANCE_DEG
}

/// Whether a tier at `angle_deg` is horizontal, a table or a culet.
///
/// Its angle is within `1e-9` degrees of zero on either side. Whether it is the table or the culet is the sign
/// of the angle (a sign-negative zero is the culet), not this function's business.
/// `false` for an angle that is not a number.
#[must_use]
pub const fn is_horizontal_angle(angle_deg: f64) -> bool {
    angle_deg > -HORIZONTAL_ANGLE_TOLERANCE_DEG && angle_deg < HORIZONTAL_ANGLE_TOLERANCE_DEG
}

/// One authored facet tier: geometry that fixes a plane's *direction*, not its
/// depth.
///
/// Carries the same angle/index-wheel-position/name fields
/// [`pleochroma_formats::asc::AscTier`] carries besides `mast` and `notes`, plus the
/// [`MeetConstraint`] that determines where its plane sits. There is
/// deliberately no `mast` field here at all -- see the module docs.
///
/// Two tiers are equal when every field is, and the sign of a zero angle is part of the
/// angle: the culet (`-0.0`) is not the table (`0.0`).
#[derive(Debug, Clone)]
pub struct ConstraintTier {
    /// Signed angle from the girdle plane, in degrees -- the same `GemCAD`
    /// convention [`pleochroma_formats::asc::AscTier::angle_deg`] documents (negative is
    /// pavilion, positive is crown; a zero angle is the table unless it is a
    /// sign-negative `-0.0`, the culet -- file order never decides the side).
    pub angle_deg: f64,
    /// Facet name(s), joined with `/` when a tier folds more than one -- exactly
    /// [`pleochroma_formats::asc::AscTier::name`]'s own convention; see
    /// [`Self::names`].
    pub name: String,
    /// Index-wheel positions this tier's facet occurs at. Empty means a single
    /// facet whose normal leans toward +Z (azimuth 90 degrees), whatever the gear's
    /// index offset ([`ScheduleMeta::gear_index_offset`]) is: the plane builder applies that
    /// offset to index positions only.
    pub indices: Vec<f64>,
    /// What determines this tier's mast: meet an unspecified vertex, meet named
    /// facets, or an authored scale dimension. See the module docs.
    pub constraint: MeetConstraint,
    /// The meet that a real `.asc` file's `G` field stated for this tier at import.
    ///
    /// Classified by `meet_tier_inputs_from_asc`: [`MeetConstraint::MeetExisting`] or
    /// [`MeetConstraint::MeetNamed`] only. Import pins `constraint` to a
    /// [`MeetConstraint::ScaleReference`] whatever the file said.
    ///
    /// Display and adoption data only: [`super::Design::solve`] and
    /// [`super::Design::to_asc_schedule`] read `constraint` alone. The editor offers it for
    /// one-click adoption (`Edit::SetConstraint`). `None` when the file gave an explicit
    /// scale instruction (nothing to adopt), and for any tier not built by
    /// [`super::Design::from_asc_schedule`].
    pub imported_meet: Option<MeetConstraint>,
    /// The `G`-field text of [`pleochroma_formats::asc::AscTier::notes`] as the file gave it
    /// at import, verbatim (an empty string when the tier had none).
    ///
    /// Synthesizing `G` text from [`Self::constraint`] would lose phrasings such as
    /// `"Cut to TCP"` or `"GMP"` once import pins the constraint. `super::export` writes this
    /// text back while `constraint` is still the pinned value. Once the cutter adopts another
    /// constraint (`Edit::SetConstraint`), export synthesizes fresh text instead.
    ///
    /// `None` for a tier not built by [`super::Design::from_asc_schedule`], like
    /// [`Self::imported_meet`].
    pub original_notes: Option<String>,
    /// Index-wheel positions in `indices` that are exempted from
    /// [`crate::orbit`]'s orbit-wide propagation -- see that module's docs
    /// for what that means concretely. Always a subset of `indices` (not
    /// enforced by the type; [`super::Design::detach_orbit_member`] and
    /// [`super::Design::reattach_orbit_member`] are the only supported way to grow
    /// or shrink it, both ordinary `History`-mediated edits). Empty for
    /// every tier [`super::Design::from_asc_schedule`] produces and for a
    /// brand-new tier the user adds -- detaching is a deliberate act, never
    /// something import or tier-creation infers.
    pub detached: Vec<f64>,
}

impl PartialEq for ConstraintTier {
    fn eq(&self, other: &Self) -> bool {
        self.angle_deg == other.angle_deg
            && self.angle_deg.is_sign_negative() == other.angle_deg.is_sign_negative()
            && self.name == other.name
            && self.indices == other.indices
            && self.constraint == other.constraint
            && self.imported_meet == other.imported_meet
            && self.original_notes == other.original_notes
            && self.detached == other.detached
    }
}

impl ConstraintTier {
    /// Every distinct name this tier is known by -- see
    /// [`pleochroma_formats::asc::AscTier::names`], which this mirrors exactly (same `/`
    /// join convention, same empty-when-unnamed rule).
    #[must_use]
    pub fn names(&self) -> Vec<&str> {
        if self.name.is_empty() {
            Vec::new()
        } else {
            self.name.split('/').collect()
        }
    }

    /// The indices into `tiers` of the tiers this tier's [`MeetConstraint::MeetNamed`] names.
    ///
    /// For a cut sheet or inspector to show. Empty for any other constraint: `MeetExisting`
    /// has no name to resolve, and `ScaleReference` is not a meet.
    ///
    /// Names are resolved by `pleochroma::geometry::meet_solver::MeetNameResolver`, the
    /// resolver the solver, the cutting order and the sheet use, so a name means the same
    /// tier everywhere: exact and case-insensitive names, the girdle, culet and table
    /// synonyms, the `P1`/`1` and `A`/`C1` forms, plurals and compound `"1-2-G1"` specs. The
    /// indices are distinct and ascending. An unresolved name is skipped, since this is a
    /// display helper and not a validator.
    #[must_use]
    pub fn meet_target_indices(&self, tiers: &[Self]) -> Vec<usize> {
        let MeetConstraint::MeetNamed(names) = &self.constraint else {
            return Vec::new();
        };
        let inputs = super::cutting_order::meet_inputs(tiers);
        MeetNameResolver::new(&inputs).resolve_names(names).refs
    }

    /// The most tiers one [`Self::step_series`] call builds; a larger `count` is
    /// cut down to this, so no caller can ask for millions of tiers by accident.
    pub const MAX_STEP_SERIES: usize = 64;

    /// Builds a step-cut ladder of up to `count` tiers (at most [`Self::MAX_STEP_SERIES`]).
    ///
    /// Angles step by `angle_step_deg` from `start_angle_deg`, all share `indices`, and tiers
    /// are named `"<name_prefix><n>"` from 1.
    ///
    /// The first tier takes `first_constraint`, typically an anchor or a
    /// [`MeetConstraint::MeetNamed`] into the rest of the design, since a ladder's first rung
    /// has nothing above it. Each later tier meets the one above via
    /// [`MeetConstraint::MeetExisting`].
    ///
    /// Names are unique only among the new tiers, since this sees no design. A caller
    /// appending them to one must rename any clash.
    ///
    /// Returns bare [`ConstraintTier`]s, not [`crate::edit::Edit`]s. An editor wraps them in
    /// `crate::edit::Edit::AddTier` and applies them through `crate::edit::History`, like the
    /// other constructors here (e.g. [`Self::standard_round_brilliant`]).
    #[must_use]
    pub fn step_series(
        name_prefix: &str,
        start_angle_deg: f64,
        angle_step_deg: f64,
        count: usize,
        indices: &[f64],
        first_constraint: &MeetConstraint,
    ) -> Vec<Self> {
        (0..count.min(Self::MAX_STEP_SERIES))
            .map(|n| {
                let angle_deg = angle_step_deg.mul_add(n as f64, start_angle_deg);
                let constraint = if n == 0 {
                    first_constraint.clone()
                } else {
                    MeetConstraint::MeetExisting
                };
                Self {
                    angle_deg,
                    name: format!("{name_prefix}{}", n + 1),
                    indices: indices.to_vec(),
                    constraint,
                    imported_meet: None,
                    original_notes: None,
                    detached: Vec::new(),
                }
            })
            .collect()
    }

    /// A girdle-band facet tier, pinned to `half_width` (the plane's distance from the
    /// vertical axis) via [`MeetConstraint::ScaleReference`].
    ///
    /// The angle is fixed at exactly `90.0` degrees. `classify_blocks` in
    /// `pleochroma::geometry::meet_solver::blocks` assigns
    /// [`pleochroma::geometry::meet_solver::Block::Girdle`] only at 90 degrees, within `1e-6`.
    /// A 0-degree girdle would classify as a crown and produce no girdle band.
    #[must_use]
    pub fn girdle(name: &str, half_width: f64, indices: &[f64]) -> Self {
        Self {
            angle_deg: 90.0,
            name: name.to_string(),
            indices: indices.to_vec(),
            constraint: MeetConstraint::ScaleReference(half_width),
            imported_meet: None,
            original_notes: None,
            detached: Vec::new(),
        }
    }

    /// Mirrors this tier to the opposite block (crown &lt;-&gt; pavilion): same
    /// indices and constraint, angle negated (see [`Self::angle_deg`]'s sign
    /// convention), name suffixed with `name_suffix` (e.g. `"'"` for a paired
    /// "Pavilion Main'" facing "Crown Main") -- the paired-tier half of "Mirror
    /// to other block", a routine emerald/step-cut operation.
    #[must_use]
    pub fn mirrored_to_other_block(&self, name_suffix: &str) -> Self {
        Self {
            angle_deg: -self.angle_deg,
            name: format!("{}{name_suffix}", self.name),
            indices: self.indices.clone(),
            constraint: self.constraint.clone(),
            imported_meet: None,
            original_notes: None,
            detached: self.detached.clone(),
        }
    }

    /// The standard round-brilliant tier table: table, star, crown main,
    /// upper girdle, girdle, pavilion main, lower girdle, culet -- eight
    /// tiers with real angle/index/mast figures for a well-formed RBC, each
    /// pinned via [`MeetConstraint::ScaleReference`] so a design built from
    /// this table [`super::Design::solve`]s immediately without needing any
    /// other anchor. Pair with [`ScheduleMeta::standard_round_brilliant`] for
    /// the schedule metadata (96-tooth gear, 8-fold mirrored symmetry) this
    /// table's `indices` assume; re-deriving `indices` for a different gear
    /// tooth count is `crate::orbit`'s job, not this constructor's.
    ///
    /// Uses the same angles, indices and masts as the `standard_round_brilliant_design` test
    /// fixture of the solid preview, so both describe the same stone.
    #[must_use]
    pub fn standard_round_brilliant() -> Vec<Self> {
        vec![
            scale_tier("Table", 0.0, &[], 0.32),
            scale_tier("Star", 15.0, &STAR_INDICES, 0.45),
            scale_tier("Crown Main", 34.5, &MAIN_INDICES, 0.59),
            scale_tier("Upper Girdle", 41.0, &BREAK_INDICES, 0.67),
            scale_tier("Girdle", 90.0, &GIRDLE_INDICES, 1.0),
            scale_tier("Pavilion Main", -41.0, &MAIN_INDICES, 0.67),
            scale_tier("Lower Girdle", -42.5, &BREAK_INDICES, 0.68),
            scale_tier("Culet", -0.0, &[], 0.88),
        ]
    }
}

/// The girdle facets of a 96-tooth round brilliant: every sixth position.
pub const GIRDLE_INDICES: [f64; 16] = [
    0.0, 6.0, 12.0, 18.0, 24.0, 30.0, 36.0, 42.0, 48.0, 54.0, 60.0, 66.0, 72.0, 78.0, 84.0, 90.0,
];

/// The break facets (upper and lower girdle) of a 96-tooth round brilliant.
pub const BREAK_INDICES: [f64; 16] = [
    95.0, 1.0, 11.0, 13.0, 23.0, 25.0, 35.0, 37.0, 47.0, 49.0, 59.0, 61.0, 71.0, 73.0, 83.0, 85.0,
];

/// The main facets (crown and pavilion) of a 96-tooth round brilliant.
pub const MAIN_INDICES: [f64; 8] = [0.0, 12.0, 24.0, 36.0, 48.0, 60.0, 72.0, 84.0];

/// The star facets of a 96-tooth round brilliant.
pub const STAR_INDICES: [f64; 8] = [6.0, 18.0, 30.0, 42.0, 54.0, 66.0, 78.0, 90.0];

/// A tier at `angle_deg` and `indices`, pinned to `mast` by a
/// [`MeetConstraint::ScaleReference`], with no imported meet, notes or detached positions.
pub fn scale_tier(name: &str, angle_deg: f64, indices: &[f64], mast: f64) -> ConstraintTier {
    ConstraintTier {
        angle_deg,
        name: name.to_string(),
        indices: indices.to_vec(),
        constraint: MeetConstraint::ScaleReference(mast),
        imported_meet: None,
        original_notes: None,
        detached: Vec::new(),
    }
}

/// Every non-tier field of a `.asc` schedule ([`pleochroma_formats::asc::AscSchedule`]
/// minus `tiers`): index gear, symmetry, refractive index, and free-text header and
/// footnote lines.
///
/// Split out because a [`super::Design`]'s tiers are [`ConstraintTier`]s (authored
/// constraints), not [`pleochroma_formats::asc::AscTier`]s (recorded masts). See the
/// module docs.
///
/// [`Default`] is a usable schedule: the 96-tooth gear, symmetry order 8 and refractive index
/// [`super::Design::LEGACY_DEFAULT_REFRACTIVE_INDEX`] of [`Self::standard_round_brilliant`],
/// without mirror symmetry and with empty text fields. A caller that needs another value sets
/// it (struct-update syntax: `..ScheduleMeta::default()`), and a caller that needs a value
/// `Edit::SetSchedule` and the design file reader refuse (gear 0, order 0) sets that one
/// explicitly.
#[derive(Debug, Clone, PartialEq)]
pub struct ScheduleMeta {
    /// `GemCad` version string from the schedule header.
    pub gemcad_version: String,
    /// Number of teeth on the index gear.
    pub gear_teeth: i32,
    /// Offset of the index wheel, in teeth (not an angle, neither degrees nor radians): a
    /// facet's azimuth is `phi = 2 pi (index + offset) / teeth`, with `teeth` the absolute
    /// tooth count [`Self::gear_teeth_abs`]. An offset of 3 on a 96 gear turns every facet by
    /// 11.25 degrees. A file stores it under the key `gear_reference_angle`.
    pub gear_index_offset: f64,
    /// Rotational symmetry order of the schedule.
    pub symmetry_order: u32,
    /// Whether the schedule carries mirror symmetry.
    pub mirror: bool,
    /// The legacy `.asc` `I` line's refractive index.
    ///
    /// [`super::Design::effective_refractive_index`] is what the crate uses for scoring,
    /// export and critical angles: the override, then a recognized material, then this field
    /// as the last fallback.
    ///
    /// Known limitation: `.asc` export writes the effective index to the `I` line, and import
    /// reads that line back into this field. So saving and reopening a design with a
    /// recognized material replaces this value with the material's own index, and the
    /// original cannot be recovered. This rarely matters, since the material or override
    /// already took precedence over this field.
    pub refractive_index: f64,
    /// Free-text header lines of the schedule.
    pub headers: Vec<String>,
    /// Free-text footnote lines of the schedule.
    pub footnotes: Vec<String>,
}

impl Default for ScheduleMeta {
    fn default() -> Self {
        Self {
            gemcad_version: String::new(),
            gear_teeth: 96,
            gear_index_offset: 0.0,
            symmetry_order: 8,
            mirror: false,
            refractive_index: super::Design::LEGACY_DEFAULT_REFRACTIVE_INDEX,
            headers: Vec::new(),
            footnotes: Vec::new(),
        }
    }
}

impl ScheduleMeta {
    /// The index wheel's tooth count as an unsigned magnitude -- see
    /// [`pleochroma_formats::asc::AscSchedule::gear_teeth_abs`], which this mirrors exactly.
    #[must_use]
    pub const fn gear_teeth_abs(&self) -> u32 {
        self.gear_teeth.unsigned_abs()
    }

    /// A round-brilliant-appropriate schedule header: 96-tooth index gear,
    /// 8-fold mirrored symmetry, `GemCad`'s legacy diamond refractive index --
    /// the metadata [`ConstraintTier::standard_round_brilliant`]'s tier table
    /// assumes for its `indices`.
    #[must_use]
    pub fn standard_round_brilliant() -> Self {
        Self {
            // Version number only: `to_asc_string` writes the `GemCad ` prefix itself.
            gemcad_version: "5.0".to_string(),
            gear_teeth: 96,
            gear_index_offset: 0.0,
            symmetry_order: 8,
            mirror: true,
            refractive_index: 1.54,
            headers: Vec::new(),
            footnotes: Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{design::Design, preform::PreformSpec};

    fn named_tier(name: &str, constraint: MeetConstraint) -> ConstraintTier {
        ConstraintTier {
            angle_deg: 0.0,
            name: name.to_string(),
            indices: Vec::new(),
            constraint,
            imported_meet: None,
            original_notes: None,
            detached: Vec::new(),
        }
    }

    /// `meet_target_indices` must resolve an exact name, an
    /// ASCII-case-insensitive name, skip an unresolved token, and return
    /// nothing for `MeetExisting`/`ScaleReference`.
    #[test]
    fn meet_target_indices_resolves_exact_and_case_insensitive_names() {
        let tiers = vec![
            named_tier("P1", MeetConstraint::MeetExisting),
            named_tier("P2", MeetConstraint::MeetExisting),
            named_tier(
                "Star",
                MeetConstraint::MeetNamed(vec![
                    "p1".to_string(),
                    "P2".to_string(),
                    "Nonexistent".to_string(),
                ]),
            ),
        ];
        assert_eq!(tiers[2].meet_target_indices(&tiers), vec![0, 1]);
        assert_eq!(tiers[0].meet_target_indices(&tiers), Vec::<usize>::new());
    }

    /// A compound spec such as `1-2-G1` of an adopted imported meet names three tiers, as
    /// the solver reads it: `meet_target_indices` uses the solver's own name resolver.
    #[test]
    fn meet_target_indices_resolves_a_compound_spec_like_the_solver() {
        let tier = |name: &str, angle_deg: f64, constraint: MeetConstraint| ConstraintTier {
            angle_deg,
            ..named_tier(name, constraint)
        };
        let tiers = vec![
            tier("1", -40.0, MeetConstraint::MeetExisting),
            tier("2", -42.0, MeetConstraint::MeetExisting),
            tier("G1", 90.0, MeetConstraint::MeetExisting),
            tier(
                "Meet 1-2-G1",
                -45.0,
                MeetConstraint::MeetNamed(vec!["1-2-G1".to_string()]),
            ),
        ];
        assert_eq!(tiers[3].meet_target_indices(&tiers), vec![0, 1, 2]);
    }

    /// The sign of a zero angle is the only difference between the table and the culet, so
    /// tiers and designs that differ in it are not equal.
    #[test]
    fn a_culet_is_not_equal_to_a_table() {
        let table = named_tier("T", MeetConstraint::MeetExisting);
        let mut culet = table.clone();
        culet.angle_deg = -0.0;
        assert_eq!(table, table.clone());
        assert_ne!(table, culet);

        let design_of = |tier: &ConstraintTier| {
            Design::new(
                PreformSpec::block(2.0, 1.0, 2.0),
                ScheduleMeta::standard_round_brilliant(),
                vec![tier.clone()],
            )
        };
        assert_eq!(design_of(&table), design_of(&table));
        assert_ne!(design_of(&table), design_of(&culet));
    }

    /// One threshold decides the girdle and one the horizontal tier.
    /// The retarget validity analysis calls [`is_girdle_angle`] and keeps no `GIRDLE_COS_EPS`
    /// copy of its own, so this one rule is the only place the threshold lives.
    #[test]
    fn the_girdle_and_horizontal_thresholds_are_one_rule_each() {
        for angle in [90.0, -90.0, 89.999_97, -89.999_97, 90.000_03] {
            assert!(is_girdle_angle(angle), "{angle}");
        }
        for angle in [89.999, 90.001, 0.0, 45.0, f64::NAN, f64::INFINITY] {
            assert!(!is_girdle_angle(angle), "{angle}");
        }
        for angle in [0.0, -0.0, 1e-12, -1e-12] {
            assert!(is_horizontal_angle(angle), "{angle}");
        }
        for angle in [1e-6, -1e-6, 0.001, 90.0, f64::NAN] {
            assert!(!is_horizontal_angle(angle), "{angle}");
        }
    }

    /// The default schedule carries values `Edit::SetSchedule` accepts
    /// (gear and order are not 0, so its inverse is not refused by `validate_schedule`).
    #[test]
    fn the_default_schedule_is_usable() {
        let meta = ScheduleMeta::default();
        // The values themselves are pinned here, so that no other test has to
        // rely on them: a test that needs a gear, an order or an index states it.
        assert_eq!(meta.gear_teeth, 96, "gear");
        assert_eq!(meta.symmetry_order, 8, "order");
        assert_eq!(meta.refractive_index.to_bits(), 1.54_f64.to_bits(), "index");
        assert_eq!(
            meta.gear_index_offset.to_bits(),
            0.0_f64.to_bits(),
            "offset"
        );
        assert!(!meta.mirror, "mirror");
        assert_ne!(meta.gear_teeth, 0, "gear");
        assert!(meta.symmetry_order >= 1, "symmetry order");
        assert!(
            meta.refractive_index.is_finite() && meta.refractive_index > 0.0,
            "refractive index"
        );
    }

    /// `girdle` builds an exactly 90-degree tier pinned to `half_width`, which
    /// `classify_blocks` reads as `Block::Girdle`. The same tier at 0 degrees reads as
    /// `Block::Crown`.
    #[test]
    fn girdle_builds_a_90_degree_tier_that_classifies_as_girdle() {
        use pleochroma::geometry::meet_solver::{Block, MeetTierInput, classify_blocks};

        let indices = [0.0, 90.0, 180.0, 270.0];
        let girdle = ConstraintTier::girdle("Girdle", 1.0, &indices);
        assert_eq!(girdle.angle_deg, 90.0);
        assert_eq!(girdle.name, "Girdle");
        assert_eq!(girdle.indices, indices);
        assert_eq!(girdle.constraint, MeetConstraint::ScaleReference(1.0));

        let as_input = |tier: &ConstraintTier| MeetTierInput {
            angle_deg: tier.angle_deg,
            indices: tier.indices.clone(),
            constraint: tier.constraint.clone(),
            names: vec![tier.name.clone()],
            pick: None,
        };
        // The same tier authored at 0 degrees instead of 90.
        let zero_degree_mistake = MeetTierInput {
            angle_deg: 0.0,
            ..as_input(&girdle)
        };
        let classified = classify_blocks(&[as_input(&girdle), zero_degree_mistake]);
        assert_eq!(classified[0], Block::Girdle);
        assert_eq!(classified[1], Block::Crown);
    }

    /// `step_series` must produce `count` tiers stepping by `angle_step_deg`,
    /// sharing `indices`, the first pinned to `first_constraint` and every
    /// later one meeting the tier above it.
    #[test]
    fn step_series_builds_a_ladder_meeting_the_tier_above() {
        let indices = [0.0, 90.0];
        let tiers = ConstraintTier::step_series(
            "Step",
            -20.0,
            -5.0,
            3,
            &indices,
            &MeetConstraint::ScaleReference(0.5),
        );
        assert_eq!(tiers.len(), 3);
        assert_eq!(tiers[0].angle_deg, -20.0);
        assert_eq!(tiers[1].angle_deg, -25.0);
        assert_eq!(tiers[2].angle_deg, -30.0);
        assert_eq!(tiers[0].name, "Step1");
        assert_eq!(tiers[2].name, "Step3");
        assert_eq!(tiers[0].constraint, MeetConstraint::ScaleReference(0.5));
        assert_eq!(tiers[1].constraint, MeetConstraint::MeetExisting);
        assert_eq!(tiers[2].constraint, MeetConstraint::MeetExisting);
        for tier in &tiers {
            assert_eq!(tier.indices, indices);
        }
    }

    /// A `count` past [`ConstraintTier::MAX_STEP_SERIES`] is cut down to it
    /// rather than allocating whatever was asked for.
    #[test]
    fn step_series_never_builds_more_than_the_cap() {
        let tiers = ConstraintTier::step_series(
            "S",
            10.0,
            0.5,
            usize::MAX,
            &[0.0],
            &MeetConstraint::MeetExisting,
        );
        assert_eq!(tiers.len(), ConstraintTier::MAX_STEP_SERIES);
        assert_eq!(
            tiers.last().map(|tier| tier.name.as_str()),
            Some("S64"),
            "the ladder is the first 64 rungs, numbered from 1"
        );
    }

    /// `mirrored_to_other_block` must negate the angle and keep everything
    /// else, with the name suffix appended.
    #[test]
    fn mirrored_to_other_block_negates_angle_and_suffixes_name() {
        let tier = ConstraintTier {
            angle_deg: 34.5,
            name: "Main".to_string(),
            indices: vec![0.0, 90.0],
            constraint: MeetConstraint::ScaleReference(0.59),
            imported_meet: None,
            original_notes: None,
            detached: vec![0.0],
        };
        let mirrored = tier.mirrored_to_other_block("'");
        assert_eq!(mirrored.angle_deg, -34.5);
        assert_eq!(mirrored.name, "Main'");
        assert_eq!(mirrored.indices, tier.indices);
        assert_eq!(mirrored.constraint, tier.constraint);
        assert_eq!(mirrored.detached, tier.detached);
    }

    /// The standard round-brilliant template must actually solve and close
    /// as a real solid -- not just produce eight plausible-looking tiers.
    #[test]
    fn standard_round_brilliant_template_solves_and_closes() {
        let design = Design::new(
            PreformSpec::block(2.0, 1.0, 2.0),
            ScheduleMeta::standard_round_brilliant(),
            ConstraintTier::standard_round_brilliant(),
        );
        assert_eq!(design.tiers.len(), 8);
        let solved = design
            .solve()
            .expect("every tier is pinned via ScaleReference");
        assert_eq!(solved.len(), 8);
        assert!(design.is_closed());
    }
}
