//! The Optimize tab's "Angle ranges": which tiers a run may move, the default range of
//! each, and reading a range a cutter typed.
//!
//! A range is a signed pair of angles in degrees, `(min, max)` with `min <= max`, the
//! form `OptimizeOptions::angle_bounds` takes. A pavilion tier has a negative angle, so
//! its range is negative too (`(-46.0, -36.0)` for a tier at `-41.0` and a spread of 5).

use crate::{
    depth_rule::{DepthSource, depth_source},
    loading::eval_number,
    words::short_number,
};
use pleochroma_cut_core::{
    Design, OptimizeOptions, free_tier_indices_with,
    optimize::{MAX_SAFE_CANDIDATE_ANGLE_DEG, angle_is_variable},
};
use std::collections::{BTreeMap, BTreeSet};

/// How far either side of its current angle a tier may move unless the cutter says
/// otherwise, in degrees.
pub const DEFAULT_RANGE_DEG: f64 = crate::angle_range::DEFAULT_HALF_SPAN_DEG;

/// The smallest angle magnitude a range may reach: half a degree off horizontal.
///
/// It is the same half-degree margin the optimizer keeps from vertical
/// ([`MAX_SAFE_CANDIDATE_ANGLE_DEG`]). A range never crosses zero or the girdle.
pub const MIN_RANGE_ANGLE_DEG: f64 = 0.5;

/// One tier of the "Angle ranges" table.
#[derive(Debug, Clone, PartialEq)]
pub struct RangeRow {
    /// The tier's position in the design.
    pub tier: usize,
    /// What the tier table calls the tier: its own name, or its standard code when the name is
    /// empty or old-style ([`crate::retarget::plan::tier_display_names`]).
    pub name: String,
    /// The tier's current angle, signed (shown as a magnitude).
    pub angle_deg: f64,
    /// Whether the angle follows a relation and is read-only here.
    pub driven: bool,
    /// The tier turns by angle only and its target sets the depth again.
    pub keeps_target: bool,
    /// The default range's lower end, signed.
    pub min_deg: f64,
    /// The default range's upper end, signed.
    pub max_deg: f64,
}

impl RangeRow {
    /// Whether this row offers its own editable angle range.
    #[must_use]
    pub const fn movable(&self) -> bool {
        !self.driven
    }

    /// The tier as a label for a message: `#5 (P2)`, or `#5` for an unnamed tier.
    #[must_use]
    pub fn label(&self) -> String {
        tier_label(self.tier, &self.name)
    }
}

/// The label of the tier at `index` called `name`.
fn tier_label(index: usize, name: &str) -> String {
    if name.is_empty() {
        format!("#{}", index + 1)
    } else {
        format!("#{} ({name})", index + 1)
    }
}

/// What the cutter typed into one row of the table.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RangeInput {
    /// The tier's position in the design.
    pub tier: usize,
    /// The minimum field, as typed.
    pub min_text: String,
    /// The maximum field, as typed.
    pub max_text: String,
}

/// Puts a pair of angle magnitudes on the side of the girdle `angle_deg` is on.
fn signed_range(angle_deg: f64, low: f64, high: f64) -> (f64, f64) {
    if angle_deg.is_sign_negative() {
        (-high, -low)
    } else {
        (low, high)
    }
}

/// The range a tier at `angle_deg` gets unless the cutter edits it.
///
/// [`crate::angle_range::default_angle_span`] gives the magnitudes (five degrees either
/// side, kept between half a degree and 89.5 degrees from flat, always holding the current
/// angle); `signed_range` puts them on the tier's side of the girdle. The range never
/// crosses zero or the girdle.
#[must_use]
pub fn default_range(angle_deg: f64) -> (f64, f64) {
    let (low, high) = crate::angle_range::default_angle_span(angle_deg);
    signed_range(angle_deg, low, high)
}

/// Upper bound before a solve.
///
/// A pinned mast needs a real hinge, so preparation may reduce the count.
/// A depth target needs only the anchored switch.
/// A selection containing a missing tier has an estimate of zero.
#[must_use]
pub fn estimated_movable_tiers(
    design: &Design,
    vary_anchored: bool,
    only: Option<&BTreeSet<usize>>,
) -> usize {
    if super::plan::validate_selection(design, only).is_err() {
        return 0;
    }
    (0..design.tiers.len())
        .filter(|&index| could_move(design, vary_anchored, only, index))
        .count()
}

/// Whether the tier at `index` could move before any hinge is measured: it is in `only`, its
/// angle can vary, it follows no relation, and its depth leaves it free for these settings.
fn could_move(
    design: &Design,
    vary_anchored: bool,
    only: Option<&BTreeSet<usize>>,
    index: usize,
) -> bool {
    design.tiers.get(index).is_some_and(|tier| {
        only.is_none_or(|selected| selected.contains(&index))
            && angle_is_variable(tier.angle_deg)
            && !design.is_tier_driven(index)
            && match depth_source(design, index) {
                Some(DepthSource::Meet) => true,
                Some(DepthSource::Depth(_) | DepthSource::Target(_)) => vary_anchored,
                None => false,
            }
    })
}

/// Reads the typed ranges of every tier that [`could_move`], before any solve. An input for
/// a tier outside the selection or for a driven tier is ignored.
///
/// # Errors
///
/// The sentence [`range_bounds`] gives for the first unreadable range.
pub(super) fn check_ranges(
    design: &Design,
    vary_anchored: bool,
    only: Option<&BTreeSet<usize>>,
    inputs: &[RangeInput],
) -> Result<(), String> {
    let names = crate::retarget::plan::tier_display_names(design);
    for (index, tier) in design.tiers.iter().enumerate() {
        if !could_move(design, vary_anchored, only, index) {
            continue;
        }
        if let Some(input) = inputs.iter().find(|input| input.tier == index) {
            let name = names.get(index).map_or("", String::as_str);
            read_input(&tier_label(index, name), tier.angle_deg, input)?;
        }
    }
    Ok(())
}

/// Reads `input` for the tier at `angle_deg`; an unreadable text is refused with the tier's
/// label.
fn read_input(label: &str, angle_deg: f64, input: &RangeInput) -> Result<(f64, f64), String> {
    parse_range(angle_deg, &input.min_text, &input.max_text)
        .map_err(|reason| format!("Angle range of tier {label}: {reason}"))
}

/// The editable tiers for these exact search options, plus relation-driven tiers shown
/// read-only.
///
/// Rows come in design order. Prepare hinges for explicit pins.
/// With anchored variation enabled, target tiers can turn by angle alone.
///
/// # Errors
///
/// A selected tier is missing from the current design.
pub fn range_rows(design: &Design, options: &OptimizeOptions) -> Result<Vec<RangeRow>, String> {
    super::plan::validate_selection(design, options.only_tiers.as_ref())?;
    let free: BTreeSet<_> = free_tier_indices_with(design, options)
        .into_iter()
        .collect();
    // What the tier table calls each tier: its own name, or its standard code when the name
    // is empty or old-style. The messages about a range name the tier this way.
    let names = crate::retarget::plan::tier_display_names(design);
    Ok(design
        .tiers
        .iter()
        .enumerate()
        .filter_map(|(index, tier)| {
            let driven = design.is_tier_driven(index);
            if !(free.contains(&index) || driven && angle_is_variable(tier.angle_deg)) {
                return None;
            }
            let (min_deg, max_deg) = default_range(tier.angle_deg);
            Some(RangeRow {
                tier: index,
                name: names.get(index).cloned().unwrap_or_default(),
                angle_deg: tier.angle_deg,
                driven,
                keeps_target: matches!(depth_source(design, index), Some(DepthSource::Target(_))),
                min_deg,
                max_deg,
            })
        })
        .collect())
}

/// A number for an angle field: two decimals at most, no trailing zeros (`41.5`, `-36`).
///
/// Zero is always `0`, never `-0`: that covers a negative zero and any small negative value
/// that rounds to zero at two decimals (`-0.004`). A range end ignores its sign anyway.
#[must_use]
pub fn format_range_value(value: f64) -> String {
    short_number(value, 2)
}

/// Reads one end of a range. The sign is ignored: a range lies on the side of the girdle
/// the tier is on, so `40` and `-40` mean the same for a pavilion tier.
fn read_angle_magnitude(label: &str, text: &str) -> Result<f64, String> {
    let value = eval_number(text, None).map_err(|error| error.message(label, text))?;
    if value.is_finite() {
        Ok(value.abs())
    } else {
        Err(format!("{label} '{}' is not a number.", text.trim()))
    }
}

/// Reads the range a cutter typed for a tier at `angle_deg`.
///
/// Each field may hold arithmetic (`41.5 + 0.5`). The ends are put in order, kept between
/// [`MIN_RANGE_ANGLE_DEG`] and the optimizer's 89.5 degree limit, put on the tier's side of
/// the girdle, and widened to hold the current angle: a range that left the tier outside
/// itself would not describe the stone being optimized.
///
/// # Errors
///
/// A message naming the field that is not a number.
pub fn parse_range(angle_deg: f64, min_text: &str, max_text: &str) -> Result<(f64, f64), String> {
    let first = read_angle_magnitude("Minimum angle", min_text)?;
    let second = read_angle_magnitude("Maximum angle", max_text)?;
    let magnitude = angle_deg.abs();
    let low = first
        .min(second)
        .clamp(MIN_RANGE_ANGLE_DEG, MAX_SAFE_CANDIDATE_ANGLE_DEG)
        .min(magnitude);
    let high = first
        .max(second)
        .clamp(MIN_RANGE_ANGLE_DEG, MAX_SAFE_CANDIDATE_ANGLE_DEG)
        .max(magnitude);
    Ok(signed_range(angle_deg, low, high))
}

/// The signed bounds for the editable rows of [`range_rows`]. Only their inputs are
/// read. A tier without an input gets the default range.
///
/// # Errors
///
/// A missing selected tier or a message naming the first unreadable range.
pub fn range_bounds(
    design: &Design,
    options: &OptimizeOptions,
    inputs: &[RangeInput],
) -> Result<BTreeMap<usize, (f64, f64)>, String> {
    let mut bounds = BTreeMap::new();
    for row in range_rows(design, options)?
        .into_iter()
        .filter(RangeRow::movable)
    {
        let range = match inputs.iter().find(|input| input.tier == row.tier) {
            Some(input) => read_input(&row.label(), row.angle_deg, input)?,
            None => (row.min_deg, row.max_deg),
        };
        bounds.insert(row.tier, range);
    }
    Ok(bounds)
}

/// One sentence above the table: how many tiers a run could move and how many follow a
/// relation.
#[must_use]
pub fn range_summary(rows: &[RangeRow]) -> String {
    let movable = rows.iter().filter(|row| row.movable()).count();
    let driven = rows.len() - movable;
    let targets = rows
        .iter()
        .filter(|row| row.movable() && row.keeps_target)
        .count();
    let change = if movable == 1 {
        "1 tier can change".to_string()
    } else {
        format!("{movable} tiers can change")
    };
    let change = match targets {
        0 => change,
        1 => format!("{change}; 1 of them keeps its depth target and turns by angle only"),
        n => format!("{change}; {n} of them keep their depth targets and turn by angle only"),
    };
    let follow = if driven == 1 {
        "1 tier follows a relation and is read-only here".to_string()
    } else {
        format!("{driven} tiers follow a relation and are read-only here")
    };
    match (movable, driven) {
        (0, 0) => "No tier can change with these settings.".to_string(),
        (_, 0) => format!("{change}."),
        (0, _) => format!("{follow}."),
        _ => format!("{change}; {follow}."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{EditorSession, optimize_view::test_support::tier};
    use pleochroma::geometry::meet_solver::MeetConstraint;

    /// A pinned crown tier `A`, then a free pavilion tier `P` at -41, a pinned girdle tier
    /// at -90 and a pinned table.
    fn design() -> Design {
        let mut design = EditorSession::fresh().design;
        design
            .tiers
            .push(tier("A", 40.0, MeetConstraint::ScaleReference(0.6)));
        design
            .tiers
            .push(tier("P", -41.0, MeetConstraint::MeetExisting));
        design
            .tiers
            .push(tier("G", -90.0, MeetConstraint::ScaleReference(0.9)));
        design
            .tiers
            .push(tier("T", 0.0, MeetConstraint::ScaleReference(0.4)));
        design
    }

    // --- the default range ---

    #[test]
    fn the_default_range_is_five_degrees_either_side() {
        assert_eq!(default_range(40.0), (35.0, 45.0));
        assert_eq!(default_range(-41.0), (-46.0, -36.0));
    }

    #[test]
    fn the_default_range_never_crosses_zero_or_the_girdle() {
        assert_eq!(default_range(3.0), (0.5, 8.0));
        assert_eq!(default_range(87.0), (82.0, 89.5));
        assert_eq!(default_range(-2.0), (-7.0, -0.5));
        assert_eq!(default_range(-88.0), (-89.5, -83.0));
    }

    #[test]
    fn the_default_range_always_holds_the_current_angle() {
        for angle in [0.2, 0.5, 1.0, 44.3, 89.0, -0.3, -45.0, -89.4] {
            let (low, high) = default_range(angle);
            assert!(
                low <= angle && angle <= high,
                "{angle} outside ({low}, {high})"
            );
        }
    }

    // --- which tiers are listed ---

    #[test]
    fn a_target_tier_is_an_anchored_tier_that_turns_by_angle_only() {
        let mut design = design();
        design.ensure_tier_ids();
        design.tiers[0].constraint = MeetConstraint::ScaleReference(0.0);
        design.tier_targets.insert(
            design.tier_ids[0],
            pleochroma_cut_core::TierTarget::DepthMm(3.2),
        );
        let mut options = OptimizeOptions::default();
        let off = range_rows(&design, &options).expect("current tiers");
        assert_eq!(off.iter().map(|row| row.tier).collect::<Vec<_>>(), [1]);
        assert_eq!(estimated_movable_tiers(&design, false, None), 1);
        options.vary_anchored = true;
        let on = range_rows(&design, &options).expect("current tiers");
        assert_eq!(on.iter().map(|row| row.tier).collect::<Vec<_>>(), [0, 1]);
        assert!(on[0].movable() && on[0].keeps_target);
        assert!(on[1].movable() && !on[1].keeps_target);
        assert_eq!(estimated_movable_tiers(&design, true, None), 2);
        assert_eq!(
            range_bounds(&design, &options, &[]).expect("both defaults"),
            BTreeMap::from([(0, (35.0, 45.0)), (1, (-46.0, -36.0))])
        );
        assert_eq!(
            range_summary(&on),
            "2 tiers can change; 1 of them keeps its depth target and turns by angle only."
        );
        design.tier_targets.insert(
            design.tier_ids[1],
            pleochroma_cut_core::TierTarget::DepthMm(2.2),
        );
        let both = range_rows(&design, &options).expect("two depth targets");
        assert_eq!(
            range_summary(&both),
            "2 tiers can change; 2 of them keep their depth targets and turn by angle only."
        );
    }

    #[test]
    fn with_the_switch_off_only_the_free_tier_is_listed() {
        let design = design();
        let rows = range_rows(&design, &OptimizeOptions::default()).expect("current tiers");
        assert_eq!(rows.iter().map(|r| r.tier).collect::<Vec<_>>(), vec![1]);
        // The tier is named `P` (an old-style single letter), so the row carries the standard
        // code the tier table shows.
        let codes = pleochroma_cut_core::compute_tier_labels(&design.tiers);
        assert_eq!(rows[0].name, codes[1].code);
        assert_ne!(rows[0].name, "P");
        assert_eq!((rows[0].min_deg, rows[0].max_deg), (-46.0, -36.0));
        assert!(!rows[0].driven);
    }

    #[test]
    fn the_pre_solve_estimate_includes_pins_but_the_table_waits_for_a_hinge() {
        let design = design();
        let options = OptimizeOptions {
            vary_anchored: true,
            ..OptimizeOptions::default()
        };
        assert_eq!(estimated_movable_tiers(&design, true, None), 2);
        let rows = range_rows(&design, &options).expect("current tiers");
        assert_eq!(rows.iter().map(|r| r.tier).collect::<Vec<_>>(), vec![1]);
    }

    #[test]
    fn a_tier_that_follows_a_relation_is_listed_but_gets_no_bound() {
        let mut design = design();
        design
            .tiers
            .push(tier("B", 38.0, MeetConstraint::MeetExisting));
        design.ensure_tier_ids();
        let relation = design.parse_relation("A - 2").expect("the relation reads");
        let id = design.tier_ids[4];
        design.tier_relations.insert(id, relation);

        let rows = range_rows(&design, &OptimizeOptions::default()).expect("current tiers");
        let follower = rows.iter().find(|row| row.tier == 4).expect("listed");
        assert!(follower.driven);
        assert_eq!(rows.iter().filter(|row| row.driven).count(), 1);

        let bounds =
            range_bounds(&design, &OptimizeOptions::default(), &[]).expect("defaults read");
        assert!(bounds.contains_key(&1));
        assert!(!bounds.contains_key(&4), "a driven tier is never bounded");
    }

    #[test]
    fn a_pinned_tier_that_follows_a_relation_is_still_listed_as_driven() {
        let mut design = design();
        design.ensure_tier_ids();
        let relation = design.parse_relation("P - 1").expect("the relation reads");
        let id = design.tier_ids[0];
        design.tier_relations.insert(id, relation);
        let rows = range_rows(&design, &OptimizeOptions::default()).expect("current tiers");
        assert!(rows.iter().any(|row| row.tier == 0 && row.driven));
    }

    // --- reading what was typed ---

    #[test]
    fn a_typed_range_may_hold_arithmetic() {
        assert_eq!(
            parse_range(40.0, "38 + 0.5", "(80 + 10) / 2"),
            Ok((38.5, 45.0))
        );
    }

    #[test]
    fn a_typed_range_is_put_in_order() {
        assert_eq!(parse_range(40.0, "45", "35"), Ok((35.0, 45.0)));
    }

    #[test]
    fn a_pavilion_range_may_be_typed_with_or_without_the_sign() {
        assert_eq!(parse_range(-41.0, "36", "46"), Ok((-46.0, -36.0)));
        assert_eq!(parse_range(-41.0, "-46", "-36"), Ok((-46.0, -36.0)));
    }

    #[test]
    fn a_typed_range_is_clamped_so_nothing_crosses_zero_or_the_girdle() {
        assert_eq!(parse_range(10.0, "0", "95"), Ok((0.5, 89.5)));
        assert_eq!(parse_range(-10.0, "0", "120"), Ok((-89.5, -0.5)));
    }

    #[test]
    fn a_typed_range_is_widened_to_hold_the_current_angle() {
        assert_eq!(parse_range(40.0, "42", "44"), Ok((40.0, 44.0)));
        assert_eq!(parse_range(40.0, "30", "35"), Ok((30.0, 40.0)));
    }

    #[test]
    fn a_range_that_is_not_a_number_names_the_field() {
        let error = parse_range(40.0, "abc", "45").unwrap_err();
        assert!(error.starts_with("Minimum angle"), "{error}");
        assert!(error.contains("is not a number"), "{error}");
        let error = parse_range(40.0, "35", "").unwrap_err();
        assert!(error.starts_with("Maximum angle"), "{error}");
        assert!(parse_range(40.0, "inf", "45").is_err());
        assert!(parse_range(40.0, "NaN", "45").is_err());
    }

    #[test]
    fn the_bounds_use_what_was_typed_and_the_defaults_for_the_rest() {
        let mut design = design();
        design.tiers[0].constraint = MeetConstraint::MeetExisting;
        let inputs = [RangeInput {
            tier: 1,
            min_text: "38".to_string(),
            max_text: "-40".to_string(),
        }];
        let bounds = range_bounds(&design, &OptimizeOptions::default(), &inputs).expect("reads");
        assert_eq!(bounds.get(&1), Some(&(-41.0, -38.0)));
        assert_eq!(bounds.get(&0), Some(&(35.0, 45.0)));
        assert_eq!(bounds.len(), 2);
    }

    #[test]
    fn a_bad_range_names_the_tier() {
        let design = design();
        let inputs = [RangeInput {
            tier: 1,
            min_text: "x".to_string(),
            max_text: "40".to_string(),
        }];
        let error = range_bounds(&design, &OptimizeOptions::default(), &inputs).unwrap_err();
        // The tier is named `P` (old-style), so the message shows its standard code `P1`.
        assert!(error.contains("#2 (P1)"), "{error}");
    }

    // --- text ---

    #[test]
    fn range_values_are_shown_without_trailing_zeros() {
        assert_eq!(format_range_value(41.5), "41.5");
        assert_eq!(format_range_value(-36.0), "-36");
        assert_eq!(format_range_value(35.0), "35");
        assert_eq!(format_range_value(0.126), "0.13");
        assert_eq!(format_range_value(-0.001), "0");
    }

    #[test]
    fn zero_is_never_shown_with_a_minus_sign() {
        // A negative zero and negative values that round to zero at two decimals.
        for value in [0.0, -0.0, 0.004, -0.0004, -0.004, -1e-12] {
            assert_eq!(format_range_value(value), "0", "{value:e}");
        }
        // A real negative value keeps its sign, and a trailing zero before the point stays.
        assert_eq!(format_range_value(-0.01), "-0.01");
        assert_eq!(format_range_value(-10.0), "-10");
        assert_eq!(format_range_value(100.0), "100");
    }

    #[test]
    fn the_summary_counts_movable_and_following_tiers() {
        let row = |driven| RangeRow {
            tier: 0,
            name: String::new(),
            angle_deg: 40.0,
            driven,
            keeps_target: false,
            min_deg: 35.0,
            max_deg: 45.0,
        };
        assert_eq!(
            range_summary(&[]),
            "No tier can change with these settings."
        );
        assert_eq!(range_summary(&[row(false)]), "1 tier can change.");
        assert_eq!(
            range_summary(&[row(false), row(false), row(true)]),
            "2 tiers can change; 1 tier follows a relation and is read-only here."
        );
        assert_eq!(
            range_summary(&[row(true), row(true)]),
            "2 tiers follow a relation and are read-only here."
        );
    }

    #[test]
    fn a_row_label_names_the_tier() {
        let mut row = RangeRow {
            tier: 4,
            name: "P2".to_string(),
            angle_deg: -40.0,
            driven: false,
            keeps_target: false,
            min_deg: -45.0,
            max_deg: -35.0,
        };
        assert_eq!(row.label(), "#5 (P2)");
        row.name.clear();
        assert_eq!(row.label(), "#5");
    }
}
