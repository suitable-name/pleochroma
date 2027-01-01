//! A text typed for one tier and not applied yet: the angle of the Tune view, and the other
//! texts a field holds for a tier.
//!
//! A text belongs to a tier and not to a row, and the numbers of the tiers begin anew in every
//! design, so it also holds the document it was typed in.

use pleochroma_cut_core::{Design, TierId};

use crate::typed_draft::TypedDraft;

/// What a text is typed for: the document, the tier, and what the field showed of the design at that moment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TierText {
    /// The document: `WebApp::design_epoch`.
    pub epoch: u64,
    /// The tier.
    pub tier: TierId,
    /// What the field showed of the design.
    pub saved: String,
}

/// The field reads `text` now. The design's own text again is no entry.
pub fn hold_text(draft: &mut TypedDraft<TierText>, owner: TierText, text: &str) {
    if text.trim() == owner.saved.trim() {
        draft.discard();
        return;
    }
    let saved = owner.saved.clone();
    draft.typed(owner, text, &saved);
}

/// The same for an angle: a blank box is no entry either.
pub fn hold_angle(draft: &mut TypedDraft<TierText>, owner: TierText, text: &str) {
    if text.trim().is_empty() {
        draft.discard();
        return;
    }
    hold_text(draft, owner, text);
}

/// What the field shows for `now`. A text typed for another tier or another value of the design ends here.
pub fn shown_text(draft: &mut TypedDraft<TierText>, now: &TierText) -> String {
    if let Some(text) = draft.text_for(now) {
        return text.to_owned();
    }
    draft.discard();
    now.saved.clone()
}

/// Where a held text goes in the open design.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    /// It was typed in another document.
    OtherDesign,
    /// Its tier was removed.
    TierGone,
    /// The position of its tier now.
    Tier(usize),
}

/// Where the text of `owner` goes in `design`, the document `epoch`.
#[must_use]
pub fn target_of(owner: &TierText, epoch: u64, design: &Design) -> Target {
    if owner.epoch != epoch {
        return Target::OtherDesign;
    }
    design
        .index_of_tier_id(owner.tier)
        .map_or(Target::TierGone, Target::Tier)
}

/// Said when the tier is gone before its typed angle was applied.
pub const ANGLE_DROPPED: &str = "The tier was removed, so the angle typed for it was dropped.";

#[cfg(test)]
mod tests {
    use pleochroma::geometry::meet_solver::MeetConstraint;
    use pleochroma_cut_core::{Design, PreformSpec, TierId, design::ConstraintTier};

    use super::{Target, TierText, hold_angle, hold_text, shown_text, target_of};
    use crate::typed_draft::TypedDraft;

    fn design_with(tiers: &[(&str, f64)]) -> Design {
        let mut design = Design::fresh(PreformSpec::block(1.0, 1.0, 2.0), 96, 4, 1.62);
        design.tiers = tiers
            .iter()
            .map(|&(name, angle_deg)| ConstraintTier {
                angle_deg,
                name: name.to_owned(),
                indices: vec![0.0],
                constraint: MeetConstraint::MeetExisting,
                imported_meet: None,
                original_notes: None,
                detached: Vec::new(),
            })
            .collect();
        design.ensure_tier_ids();
        design
    }

    fn own(tier: TierId, saved: &str) -> TierText {
        TierText {
            epoch: 1,
            tier,
            saved: saved.to_owned(),
        }
    }

    /// The held text of `draft`.
    fn held(draft: &TypedDraft<TierText>) -> Option<(TierText, String)> {
        draft
            .held()
            .map(|(owner, text)| (owner.clone(), text.to_owned()))
    }

    #[test]
    fn a_typed_angle_stays_until_the_design_or_the_tier_changes() {
        let mut design = design_with(&[("P1", 41.0), ("C1", 34.5)]);
        let p = design.tier_id_at(0).expect("a tier");
        let c = design.tier_id_at(1).expect("a tier");
        let mut draft = TypedDraft::default();
        let type_angle = |draft: &mut TypedDraft<TierText>, text: &str| {
            hold_angle(draft, own(p, "41.00"), text);
        };
        let show = |draft: &mut TypedDraft<TierText>, tier: TierId, saved: &str| {
            shown_text(draft, &own(tier, saved))
        };

        assert_eq!(show(&mut draft, p, "41.00"), "41.00");
        assert_eq!(held(&draft), None);
        type_angle(&mut draft, "43.1");
        assert_eq!(held(&draft), Some((own(p, "41.00"), "43.1".to_owned())));
        assert_eq!(show(&mut draft, p, "41.00"), "43.1");
        type_angle(&mut draft, " 41.00 ");
        assert_eq!(held(&draft), None);
        type_angle(&mut draft, "43.1");
        type_angle(&mut draft, "  ");
        assert_eq!(held(&draft), None);
        assert_eq!(show(&mut draft, p, "41.00"), "41.00");
        // An Undo or the tier table gave another angle.
        type_angle(&mut draft, "43.1");
        assert_eq!(show(&mut draft, p, "40.90"), "40.90");
        assert_eq!(held(&draft), None);
        // Another tier.
        type_angle(&mut draft, "43.1");
        assert_eq!(show(&mut draft, c, "41.00"), "41.00");
        assert_eq!(held(&draft), None);
        // A refused text stays, a taken one ends.
        type_angle(&mut draft, "999");
        assert_eq!(
            draft.settle(|_, _| Err("no".to_owned())),
            Err("no".to_owned())
        );
        assert_eq!(show(&mut draft, p, "41.00"), "999");
        assert_eq!(draft.settle(|_, _| Ok(())), Ok(()));
        assert_eq!(show(&mut draft, p, "41.00"), "41.00");
        // The tier with this number in another design.
        type_angle(&mut draft, "43.1");
        let elsewhere = TierText {
            epoch: 2,
            ..own(p, "41.00")
        };
        assert_eq!(shown_text(&mut draft, &elsewhere), "41.00");
        assert_eq!(held(&draft), None);
        // The blank stays in the field.
        type_angle(&mut draft, "43 ");
        assert_eq!(show(&mut draft, p, "41.00"), "43 ");
        // A note or an offset is cleared with a blank text.
        hold_text(&mut draft, own(p, "+1.50"), "");
        assert_eq!(held(&draft), Some((own(p, "+1.50"), String::new())));

        assert_eq!(target_of(&own(c, ""), 1, &design), Target::Tier(1));
        assert_eq!(target_of(&own(c, ""), 2, &design), Target::OtherDesign);
        design.tiers.remove(0);
        design.tier_ids.remove(0);
        assert_eq!(target_of(&own(c, ""), 1, &design), Target::Tier(0));
        assert_eq!(target_of(&own(p, ""), 1, &design), Target::TierGone);
    }
}
