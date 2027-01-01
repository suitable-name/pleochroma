//! Two things a cutter meets at the wheel that the finished stone alone does not show: a tier
//! with no point to cut to when it is cut ([`pleochroma_cut_core::Design::cut_meets`], "no meet
//! point"), and a girdle that tiers cut into ([`pleochroma_cut_core::Design::girdle_level`]).
//! A tier whose picked corner is cut away before it is cut, or no longer exists, is told in the
//! same meet-point reason with the Meet Point row's sentence, since it too is a tier that does
//! not meet the point its cutter chose.
//!
//! [`meet_facts`] and [`girdle_fact`] read the facts off the design for [`super::gather()`];
//! [`meet_point_reason`] and [`girdle_level_reason`] turn them into reasons for
//! [`super::evaluate`]. Lengths are written in millimetres when the design's girdle width
//! gives a scale ([`VerdictInputs::mm_per_unit`]), otherwise as percentages: a miss of the
//! stone's size, a girdle thickness of its width. A miss below the last digit a figure is
//! written to reads as under that figure (`under 0.01 mm`), never as zero.

use super::{FixAction, Level, Reason, ReasonKind, VerdictInputs, reason};
use crate::view_model::meet_pick_row::pick_trouble_note;
use pleochroma_cut_core::{
    CutMeets, DEFAULT_SNAP_MAX_MOVE_FRACTION, Design, GirdleLevel, MeetPickState, StoneWalk,
};

/// A tier the cutter has no point to cut to ([`ReasonKind::NoMeetPoint`]).
#[derive(Debug, Clone, PartialEq)]
pub struct FloatingTier {
    /// The tier's position in `design.tiers`.
    pub tier: usize,
    /// The tier's name (may be empty).
    pub name: String,
    /// How far its plane misses the nearest point already on the stone when it is cut, in design
    /// (mast) units.
    pub miss: f64,
    /// Whether [`FixAction::SnapToMeets`] can move it: an explicit-depth
    /// ([`pleochroma::geometry::meet_solver::MeetConstraint::ScaleReference`]) tier, with no
    /// authored target, whose miss is at most
    /// [`DEFAULT_SNAP_MAX_MOVE_FRACTION`] of the stone's size.
    pub snappable: bool,
}

/// A tier whose picked corner does not hold when its turn comes.
///
/// The picked corner is cut away before the tier is cut
/// ([`pleochroma_cut_core::MeetPickState::OffStone`]) or can no longer be formed
/// ([`pleochroma_cut_core::MeetPickState::Lost`]); `sentence` is the Meet Point row's sentence
/// for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PickTrouble {
    /// The tier's position in `design.tiers`.
    pub tier: usize,
    /// What the Meet Point row says under the picked corner, word for word.
    pub sentence: String,
}

/// What the cut-so-far meets say about the design's tiers.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct MeetFacts {
    /// The tiers with no point to cut to, in cutting order. Empty when every tier has one.
    pub floating: Vec<FloatingTier>,
    /// The tiers whose picked corner is cut away before they are cut or no longer exists, in
    /// tier order, each with the Meet Point row's sentence. Empty when every stored pick holds.
    pub pick_troubles: Vec<PickTrouble>,
    /// The finished stone's size (its largest extent), in design units: what a miss is a
    /// percentage of when there are no millimetres.
    pub size: f64,
}

/// A girdle that is not level ([`ReasonKind::GirdleNotLevel`]).
#[derive(Debug, Clone, PartialEq)]
pub struct GirdleLevelFact {
    /// The range the girdle band's thickness lies in at its line corners (where girdle faces
    /// meet, and the ends of level edges), thinnest and thickest, in design units
    /// ([`GirdleLevel::thickness`]).
    pub thickness: (f64, f64),
    /// The stone's width, in design units: what the thickness is a percentage of when there are
    /// no millimetres.
    pub width: f64,
    /// The tiers that cut into the girdle, in cutting order: each tier's position in
    /// `design.tiers` and its name. Never empty.
    pub cut_in: Vec<(usize, String)>,
}

/// The name of tier `tier` of `design` (empty for a position the design lacks).
fn name_of(design: &Design, tier: usize) -> String {
    design
        .tiers
        .get(tier)
        .map_or_else(String::new, |found| found.name.clone())
}

/// Whether tier `tier` of `design` is placed by an explicit depth of its own, the only kind
/// [`FixAction::SnapToMeets`] moves: a
/// [`pleochroma::geometry::meet_solver::MeetConstraint::ScaleReference`] tier without an
/// authored target (a target, not the mast, sets such a tier's depth, so the snap leaves it).
fn has_explicit_depth(design: &Design, tier: usize) -> bool {
    matches!(
        crate::depth_rule::depth_source(design, tier),
        Some(crate::depth_rule::DepthSource::Depth(_))
    )
}

/// The facts [`meet_point_reason`] reads, from `design`'s cut-so-far `meets`.
///
/// `walk` is the walk over the stone `meets` was built from (no walk, no pick states), and
/// `display` the tiers' display names, as the Meet Point row reads them. A stored pick that is
/// cut away before its tier is cut or can no longer be formed keeps the row's own sentence.
pub(super) fn meet_facts(
    design: &Design,
    meets: &CutMeets,
    walk: Option<&StoneWalk<'_>>,
    display: &[String],
) -> MeetFacts {
    let limit = DEFAULT_SNAP_MAX_MOVE_FRACTION * meets.size;
    let states = walk.map_or_default(StoneWalk::meet_pick_states);
    MeetFacts {
        pick_troubles: states
            .iter()
            .filter(|(_, state)| matches!(state, MeetPickState::Lost(_) | MeetPickState::OffStone))
            .filter_map(|&(tier, _)| {
                pick_trouble_note(design, display, &states, tier)
                    .map(|sentence| PickTrouble { tier, sentence })
            })
            .collect(),
        floating: meets
            .floating(design)
            .into_iter()
            .map(|(tier, miss)| FloatingTier {
                tier,
                name: name_of(design, tier),
                miss,
                snappable: has_explicit_depth(design, tier) && miss <= limit,
            })
            .collect(),
        size: meets.size,
    }
}

/// The fact [`girdle_level_reason`] reads, from `design`'s girdle `level`. `None` for a level
/// girdle.
pub(super) fn girdle_fact(design: &Design, level: &GirdleLevel) -> Option<GirdleLevelFact> {
    (!level.is_level()).then(|| GirdleLevelFact {
        thickness: level.thickness,
        width: level.width,
        cut_in: level
            .cut_in
            .iter()
            .map(|&tier| (tier, name_of(design, tier)))
            .collect(),
    })
}

/// `items` as a list in a sentence: `A`, `A and B`, `A, B and C`.
pub(super) fn listed(items: &[String]) -> String {
    match items {
        [] => String::new(),
        [only] => only.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// A miss as the reason writes it: `0.12 mm` with a scale, `1.2 % of the stone's size` without.
///
/// A miss below the last digit shown reads as that floor instead of zero: `under 0.01 mm`,
/// `under 0.1 % of the stone's size`, or `under 0.0001 in mast units` without a size.
fn miss_text(miss: f64, size: f64, mm_per_unit: Option<f64>) -> String {
    match mm_per_unit {
        Some(scale) => {
            let value = miss * scale;
            if value < 0.005 {
                "under 0.01 mm".to_string()
            } else {
                format!("{value:.2} mm")
            }
        }
        None if size > 0.0 => {
            let value = 100.0 * miss / size;
            if value < 0.05 {
                "under 0.1 % of the stone's size".to_string()
            } else {
                format!("{value:.1} % of the stone's size")
            }
        }
        None if miss < 0.00005 => "under 0.0001 in mast units".to_string(),
        None => format!("{miss:.4} in mast units"),
    }
}

/// The reason for the tiers with no point to cut to.
///
/// One line names every floating tier with its miss, followed by the Meet Point row's sentence
/// for every tier whose picked corner is cut away before it is cut or no longer exists.
///
/// It offers [`FixAction::SnapToMeets`] when at least one of the floating tiers can move
/// ([`FloatingTier::snappable`]); the question the fix asks before it changes the design comes
/// with its plan ([`super::FixPlan::confirm`], [`FixAction::asks_after_planning`]), so the
/// reason carries none of its own. A reason that only has a pick trouble to tell offers no fix.
pub(super) fn meet_point_reason(inputs: &VerdictInputs) -> Option<Reason> {
    let facts = inputs.meets.as_ref()?;
    let first = facts
        .floating
        .first()
        .map(|floating| floating.tier)
        .or_else(|| facts.pick_troubles.first().map(|trouble| trouble.tier))?;
    let mut sentences: Vec<String> = Vec::new();
    if !facts.floating.is_empty() {
        let tiers: Vec<String> = facts
            .floating
            .iter()
            .map(|floating| {
                format!(
                    "{} ({} off)",
                    inputs.label(&floating.name, floating.tier),
                    miss_text(floating.miss, facts.size, inputs.mm_per_unit)
                )
            })
            .collect();
        sentences.push(if tiers.len() == 1 {
            format!(
                "1 tier has no meet point: {}. A cutter has to set its depth by measurement.",
                listed(&tiers)
            )
        } else {
            format!(
                "{} tiers have no meet point: {}. A cutter has to set their depth by measurement.",
                tiers.len(),
                listed(&tiers)
            )
        });
    }
    sentences.extend(
        facts
            .pick_troubles
            .iter()
            .map(|trouble| trouble.sentence.clone()),
    );
    let mut found = reason(ReasonKind::NoMeetPoint, Level::Check, sentences.join(" "));
    found.tier = Some(first);
    if facts.floating.iter().any(|floating| floating.snappable) {
        found.fix = Some(FixAction::SnapToMeets);
    }
    Some(found)
}

/// The reason for a girdle that is not level: how thick it runs and which tiers cut into it.
/// There is no fix.
pub(super) fn girdle_level_reason(inputs: &VerdictInputs) -> Option<Reason> {
    let fact = inputs.girdle_level.as_ref()?;
    let &(first, _) = fact.cut_in.first()?;
    // The two ends come from different places round the girdle, so the thinner one can come out
    // below zero on a girdle that tilts; a band is never thinner than nothing.
    let thinnest = fact.thickness.0.max(0.0);
    let thickest = fact.thickness.1.max(0.0);
    // Two ends that print the same are one figure: the line is uneven, the band is not.
    let span = |low: String, high: String| {
        if low == high {
            low
        } else {
            format!("{low} to {high}")
        }
    };
    let range = match inputs.mm_per_unit {
        Some(scale) => format!(
            "{} mm",
            span(
                format!("{:.2}", thinnest * scale),
                format!("{:.2}", thickest * scale)
            )
        ),
        None if fact.width > 0.0 => format!(
            "{} % of the stone's width",
            span(
                format!("{:.1}", 100.0 * thinnest / fact.width),
                format!("{:.1}", 100.0 * thickest / fact.width)
            )
        ),
        None => format!(
            "{} in mast units",
            span(format!("{thinnest:.4}"), format!("{thickest:.4}"))
        ),
    };
    let names: Vec<String> = fact
        .cut_in
        .iter()
        .map(|(tier, name)| inputs.label(name, *tier))
        .collect();
    let verb = if names.len() == 1 { "cuts" } else { "cut" };
    let mut found = reason(
        ReasonKind::GirdleNotLevel,
        Level::Check,
        format!(
            "The girdle is not level: it is {range} thick. {} {verb} into it.",
            listed(&names)
        ),
    );
    found.tier = Some(first);
    Some(found)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{PAVILION_MAIN, brilliant_session, with_target};
    use pleochroma::geometry::meet_solver::MeetConstraint;

    #[test]
    fn a_snap_requires_an_explicit_mast_even_at_zero() {
        let mut session = brilliant_session();
        session.design.tiers[PAVILION_MAIN].constraint = MeetConstraint::ScaleReference(0.0);
        assert!(has_explicit_depth(&session.design, PAVILION_MAIN));
        with_target(
            &mut session,
            PAVILION_MAIN,
            pleochroma_cut_core::TierTarget::DepthMm(1.0),
        );
        assert!(!has_explicit_depth(&session.design, PAVILION_MAIN));
        session.design.tiers[PAVILION_MAIN].constraint = MeetConstraint::ScaleReference(0.7);
        assert!(!has_explicit_depth(&session.design, PAVILION_MAIN));
        assert!(!has_explicit_depth(&session.design, usize::MAX));
    }
}
