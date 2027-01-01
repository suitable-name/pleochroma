//! A target lives beside the tier and overrides its stored constraint. Only an
//! explicit scale gives the editor a numeric mast without a solve.

use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_cut_core::{ConstraintTier, Design, Edit, TierTarget};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DepthSource {
    Target(TierTarget),
    Depth(f64),
    Meet,
}

pub fn depth_source(design: &Design, index: usize) -> Option<DepthSource> {
    let tier = design.tiers.get(index)?;
    let fallback = if let MeetConstraint::ScaleReference(mast) = tier.constraint {
        DepthSource::Depth(mast)
    } else {
        DepthSource::Meet
    };
    Some(
        design
            .tier_target(index)
            .map_or(fallback, DepthSource::Target),
    )
}

pub fn fixes_depth(design: &Design, index: usize) -> bool {
    matches!(
        depth_source(design, index),
        Some(DepthSource::Depth(_) | DepthSource::Target(_))
    )
}

/// Add a fresh tier. Only the target follows the source across tier IDs.
pub fn copy_tier(design: &Design, source: usize, index: usize, tier: ConstraintTier) -> Edit {
    let add = Edit::AddTier { index, tier };
    match depth_source(design, source) {
        Some(DepthSource::Target(target)) => Edit::Batch(vec![
            add,
            Edit::SetTierTarget {
                index,
                target: Some(target),
            },
        ]),
        _ => add,
    }
}

/// A rule displaced by an explicit pin. A target takes precedence over a picked
/// corner, and a picked corner over the meet names the pick supplied.
#[derive(Debug, Clone, PartialEq)]
pub enum DepthRule {
    /// An authored depth or proportion.
    Target(TierTarget),
    /// A corner chosen with Pick Meet Point.
    Pick,
    /// The named or unspecified meet.
    Meet(MeetConstraint),
}

fn displaced_rule(design: &Design, index: usize) -> Option<DepthRule> {
    match depth_source(design, index)? {
        DepthSource::Target(target) => Some(DepthRule::Target(target)),
        _ if design.tier_meet_pick(index).is_some() => Some(DepthRule::Pick),
        DepthSource::Meet => Some(DepthRule::Meet(design.tiers[index].constraint.clone())),
        DepthSource::Depth(_) => None,
    }
}

/// Prepare a single mast change for either a committed or provisional tier.
pub fn pin_edit(design: &Design, index: usize, mast: f64) -> Option<(Edit, Option<DepthRule>)> {
    let tier = design.tiers.get(index)?;
    if !mast.is_finite() {
        return None;
    }
    let replaced = displaced_rule(design, index);
    if replaced.is_none()
        && matches!(tier.constraint, MeetConstraint::ScaleReference(m) if m.to_bits() == mast.to_bits())
    {
        return None;
    }
    let edit = replace_rule(design, index, MeetConstraint::ScaleReference(mast));
    Some((edit, replaced))
}

/// Explicit Pin and Adopt replace the entire rule. A raw text edit can instead
/// leave a stored pick dormant. Even with an equal constraint, removing metadata
/// is a real change.
pub fn replace_rule(design: &Design, index: usize, constraint: MeetConstraint) -> Edit {
    let mut parts = Vec::new();
    if design.tier_target(index).is_some() {
        parts.push(Edit::SetTierTarget {
            index,
            target: None,
        });
    }
    if design.tier_meet_pick(index).is_some() {
        parts.push(Edit::SetTierMeetPick { index, pick: None });
    }
    let set = Edit::SetConstraint { index, constraint };
    if parts.is_empty() {
        set
    } else {
        parts.push(set);
        Edit::Batch(parts)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{brilliant_session, girdle_main_corner, named, with_target};

    #[test]
    fn only_a_real_scale_supplies_a_mast_and_a_target_overrides_every_raw_rule() {
        let mut session = brilliant_session();
        for (raw, expected) in [
            (MeetConstraint::ScaleReference(0.0), DepthSource::Depth(0.0)),
            (MeetConstraint::ScaleReference(0.8), DepthSource::Depth(0.8)),
            (named(&["Girdle"]), DepthSource::Meet),
            (MeetConstraint::MeetExisting, DepthSource::Meet),
        ] {
            with_target(&mut session, 6, TierTarget::DepthMm(1.0));
            session.design.tiers[6].constraint = raw;
            assert_eq!(
                depth_source(&session.design, 6),
                Some(DepthSource::Target(TierTarget::DepthMm(1.0)))
            );
            assert!(fixes_depth(&session.design, 6));
            session.design.tier_targets.clear();
            assert_eq!(depth_source(&session.design, 6), Some(expected));
            assert_eq!(
                fixes_depth(&session.design, 6),
                expected != DepthSource::Meet
            );
        }
        assert_eq!(depth_source(&session.design, 8), None);
        assert!(!fixes_depth(&session.design, 8));
    }

    #[test]
    fn a_plain_copy_and_a_simple_pin_use_single_edits() {
        let session = brilliant_session();
        let design = &session.design;
        assert!(matches!(
            copy_tier(design, 6, 7, design.tiers[6].clone()),
            Edit::AddTier { index: 7, .. }
        ));
        assert!(matches!(
            replace_rule(design, 6, MeetConstraint::ScaleReference(0.8)),
            Edit::SetConstraint { index: 6, .. }
        ));
    }

    #[test]
    fn a_target_precedes_a_pick_and_a_pick_precedes_a_meet() {
        let mut session = brilliant_session();
        let corner = girdle_main_corner(&session);
        assert!(session.pick_meet_corner(6, &corner).unwrap().is_some());
        assert_eq!(displaced_rule(&session.design, 6), Some(DepthRule::Pick));
        let id = session.design.tier_id_at(6).unwrap();
        session
            .design
            .tier_targets
            .insert(id, TierTarget::DepthMm(1.0));
        let result = session.pin_tier(6, 0.8).unwrap().unwrap();
        assert_eq!(
            result.replaced,
            Some(DepthRule::Target(TierTarget::DepthMm(1.0)))
        );
        assert_eq!(session.design.tier_target(6), None);
        assert_eq!(session.design.tier_meet_pick(6), None);
        session.undo().unwrap();
        assert_eq!(
            session.design.tier_target(6),
            Some(TierTarget::DepthMm(1.0))
        );
        assert_eq!(session.design.tier_meet_pick(6), Some(&corner.pick));
    }
}
