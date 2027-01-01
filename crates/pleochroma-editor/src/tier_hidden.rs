//! Which values of a tier the Simple interface does not show, so the note "Some advanced
//! settings are in use" says so when one is set.

use pleochroma_cut_core::Design;

use crate::adoption;

/// A value of a flat tier that the Simple interface does not show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HiddenTierValue {
    /// The tier has a cheater offset.
    CheaterOffset,
    /// Some of its facets are detached from the tier's orbit.
    Detached,
    /// Its file stated a meet that it can still adopt.
    ImportedMeet,
    /// It has a surface finish of its own, or a facet of it has one.
    SurfaceFinish,
}

/// The hidden values in use on one flat tier, in the order of [`HiddenTierValue`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HiddenTierValues(Vec<HiddenTierValue>);

impl HiddenTierValues {
    /// The hidden values of the flat tier at `index`; none when there is no such tier.
    #[must_use]
    pub fn of(design: &Design, index: usize) -> Self {
        let Some(tier) = design.tiers.get(index) else {
            return Self::default();
        };
        let held = [
            (
                HiddenTierValue::CheaterOffset,
                design.cheater_offset_deg(index).is_some(),
            ),
            (HiddenTierValue::Detached, !tier.detached.is_empty()),
            (
                HiddenTierValue::ImportedMeet,
                adoption::adoptable(design).get(index) == Some(&true),
            ),
            (
                HiddenTierValue::SurfaceFinish,
                !design.tier_surface_text(index).is_empty(),
            ),
        ];
        Self(
            held.into_iter()
                .filter_map(|(value, in_use)| in_use.then_some(value))
                .collect(),
        )
    }

    /// The values in use.
    #[must_use]
    pub fn values(&self) -> &[HiddenTierValue] {
        &self.0
    }

    /// Whether any of them is in use.
    #[must_use]
    pub const fn in_use(&self) -> bool {
        !self.0.is_empty()
    }

    /// Whether one the browser's Simple interface hides is in use.
    #[must_use]
    pub fn in_use_in_browser(&self) -> bool {
        self.0.iter().any(|value| {
            matches!(
                value,
                HiddenTierValue::CheaterOffset | HiddenTierValue::SurfaceFinish
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use pleochroma::geometry::meet_solver::{MeetConstraint, classify_blocks};
    use pleochroma_cut_core::{Edit, SurfaceFinish, SurfaceGrade, TierFrosting, TierSurface};

    use super::*;
    use crate::{
        EditorSession,
        test_support::{PAVILION_MAIN, brilliant_session},
    };

    /// One change to the pavilion mains of the brilliant.
    type Change = fn(&mut EditorSession);

    fn apply(session: &mut EditorSession, edit: Edit) {
        session.apply(edit).expect("a valid edit");
    }

    fn detach(session: &mut EditorSession) {
        let tier = &mut session.design.tiers[PAVILION_MAIN];
        tier.detached = vec![tier.indices[0]];
    }

    fn import(session: &mut EditorSession) {
        session.design.tiers[PAVILION_MAIN].imported_meet = Some(MeetConstraint::MeetExisting);
    }

    /// The imported meet of the last pinned tier of its block, which cannot adopt it.
    fn import_on_the_last_pin(session: &mut EditorSession) {
        import(session);
        let blocks = classify_blocks(&session.design.meet_tier_inputs());
        for (index, tier) in session.design.tiers.iter_mut().enumerate() {
            if index != PAVILION_MAIN && blocks[index] == blocks[PAVILION_MAIN] {
                tier.constraint = MeetConstraint::MeetExisting;
            }
        }
    }

    fn surface(session: &mut EditorSession, surface: TierSurface) {
        apply(
            session,
            Edit::SetTierSurface {
                index: PAVILION_MAIN,
                surface: Some(surface),
            },
        );
    }

    #[test]
    fn each_hidden_value_of_a_tier_counts() {
        use HiddenTierValue::{CheaterOffset, Detached, ImportedMeet, SurfaceFinish as Finish};

        let none: &[HiddenTierValue] = &[];
        let cheater: &[HiddenTierValue] = &[CheaterOffset];
        let finish: &[HiddenTierValue] = &[Finish];
        let cases: [(&str, Change, &[HiddenTierValue]); 8] = [
            ("nothing", |_| {}, none),
            (
                "cheater offset",
                |session| {
                    apply(
                        session,
                        Edit::SetCheaterOffset {
                            index: PAVILION_MAIN,
                            offset_deg: Some(0.5),
                        },
                    );
                },
                cheater,
            ),
            ("detached", detach, &[Detached]),
            ("imported meet", import, &[ImportedMeet]),
            ("last pin", import_on_the_last_pin, none),
            (
                "commercial",
                |session| {
                    let grade = SurfaceFinish::of_grade(SurfaceGrade::Commercial);
                    surface(session, TierSurface::of_tier(grade));
                },
                finish,
            ),
            (
                "one mirror facet",
                |session| {
                    let position = session.design.tiers[PAVILION_MAIN].indices[0];
                    let mirror = SurfaceFinish::of_grade(SurfaceGrade::Mirror);
                    let gear = f64::from(session.design.meta.gear_teeth_abs().max(1));
                    let one = TierSurface::of_tier(SurfaceFinish::IDEAL).with_facet(
                        position,
                        Some(mirror),
                        gear,
                    );
                    surface(session, one.expect("a surface"));
                },
                finish,
            ),
            (
                "frosted",
                |session| {
                    apply(
                        session,
                        Edit::SetTierFrosting {
                            index: PAVILION_MAIN,
                            frosting: Some(TierFrosting::Tier),
                        },
                    );
                },
                none,
            ),
        ];
        for (name, change, values) in cases {
            let mut session = brilliant_session();
            change(&mut session);
            let held = HiddenTierValues::of(&session.design, PAVILION_MAIN);
            assert_eq!(held.values(), values, "{name}");
            assert_eq!(held.in_use(), !values.is_empty(), "{name}");
            assert_eq!(
                held.in_use_in_browser(),
                values.contains(&CheaterOffset) || values.contains(&Finish),
                "{name}"
            );
        }

        let session = brilliant_session();
        let past = session.design.tiers.len();
        assert_eq!(
            HiddenTierValues::of(&session.design, past),
            HiddenTierValues::default()
        );
    }
}
