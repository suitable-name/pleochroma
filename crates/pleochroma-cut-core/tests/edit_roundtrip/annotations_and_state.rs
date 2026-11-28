//! Round trips of the design's finish settings, the per-tier finish annotations, the whole
//! schedule replacement and the edits that insert a tier under its own id.

use super::*;
use pleochroma_cut_core::{
    CrystalAxisPlan, PickedFacet, PlanRuleOrigin, ScheduleState, StoneRenderEffects, SurfaceFinish,
    SurfaceGrade, TierFrosting, TierId, TierMeetPick, TierSurface,
};

/// [`Edit::SetRenderEffects`] round trip, from the default effects to a frosted girdle.
#[test]
fn set_render_effects_round_trips() {
    for &seed in &SEEDS {
        let mut rng = Lcg::new(seed);
        let effects = StoneRenderEffects {
            inclusion_sigma_s: rng.range_f64(0.1, 1.0),
            girdle_frosted: true,
            ..StoneRenderEffects::default()
        };
        assert_round_trips(
            round_brilliant_fixture(),
            &Edit::SetRenderEffects { effects },
            "SetRenderEffects",
        );
    }
}

/// [`Edit::SetCrystalAxisPlan`] round trip, from no plan to a record with a Reason.
#[test]
fn set_crystal_axis_plan_round_trips() {
    for &seed in &SEEDS {
        let mut rng = Lcg::new(seed);
        let plan = CrystalAxisPlan {
            rule: None,
            origin: PlanRuleOrigin::Design,
            reason: format!("reason {}", rng.index(99)),
        };
        assert_round_trips(
            round_brilliant_fixture(),
            &Edit::SetCrystalAxisPlan { plan: Some(plan) },
            "SetCrystalAxisPlan",
        );
    }
}

/// [`Edit::SetTierFrosting`] round trip: a whole frosted tier, one frosted facet, and a clear.
#[test]
fn set_tier_frosting_round_trips() {
    for &seed in &SEEDS {
        let mut rng = Lcg::new(seed);
        let design = round_brilliant_fixture();
        let index = rng.index(design.tiers.len());
        let facet = design.tiers[index].indices[0];
        for frosting in [TierFrosting::Tier, TierFrosting::Facets(vec![facet])] {
            assert_round_trips(
                design.clone(),
                &Edit::SetTierFrosting {
                    index,
                    frosting: Some(frosting),
                },
                "SetTierFrosting",
            );
        }
        let mut frosted = design;
        frosted
            .apply_edit(Edit::SetTierFrosting {
                index,
                frosting: Some(TierFrosting::Tier),
            })
            .expect("the tier exists");
        assert_round_trips(
            frosted,
            &Edit::SetTierFrosting {
                index,
                frosting: None,
            },
            "SetTierFrosting (clear)",
        );
    }
}

/// [`Edit::SetTierSurface`] round trip.
#[test]
fn set_tier_surface_round_trips() {
    for &seed in &SEEDS {
        let mut rng = Lcg::new(seed);
        let design = round_brilliant_fixture();
        let index = rng.index(design.tiers.len());
        let surface = TierSurface::of_tier(SurfaceFinish::of_grade(SurfaceGrade::Commercial));
        assert_round_trips(
            design,
            &Edit::SetTierSurface {
                index,
                surface: Some(surface),
            },
            "SetTierSurface",
        );
    }
}

/// [`Edit::SetTierMeetPick`] round trip: a corner picked on three facets of two tiers.
#[test]
fn set_tier_meet_pick_round_trips() {
    for &seed in &SEEDS {
        let mut rng = Lcg::new(seed);
        let design = round_brilliant_fixture();
        let count = design.tiers.len();
        let index = rng.index(count);
        let facet = |position: usize| PickedFacet {
            tier: design.tier_id_at(position).expect("every tier has an id"),
            index: design.tiers[position].indices[0],
        };
        let other = (index + 1) % count;
        let pick = TierMeetPick {
            facets: [facet(other), facet(other), facet(index)],
        };
        assert_round_trips(
            design.clone(),
            &Edit::SetTierMeetPick {
                index,
                pick: Some(pick),
            },
            "SetTierMeetPick",
        );
    }
}

/// [`Edit::ReplaceSchedule`] round trip: the design's own state with one tier turned, a note
/// and new headers.
#[test]
fn replace_schedule_round_trips() {
    for &seed in &SEEDS {
        let mut rng = Lcg::new(seed);
        let design = round_brilliant_fixture();
        let index = rng.index(design.tiers.len());
        let mut state = ScheduleState::of(&design);
        state.tiers[index].angle_deg += rng.range_f64(1.0, 5.0);
        state.tier_notes.insert(index, "replaced".to_owned());
        state.meta.headers = vec!["Replaced".to_owned()];
        assert_round_trips(
            design,
            &Edit::ReplaceSchedule(Box::new(state)),
            "ReplaceSchedule",
        );
    }
}

/// The edits that put a tier in under its own id are invisible to the design's equality, which
/// leaves the ids out: they are checked through the ids. Inserting then removing leaves the ids
/// as they were, and restoring an id then restoring the old one does too.
#[test]
fn insert_tier_and_restore_tier_id_keep_the_ids_through_a_round_trip() {
    for &seed in &SEEDS {
        let mut rng = Lcg::new(seed);
        let design = round_brilliant_fixture();
        let fresh = TierId(design.next_tier_id + 10);

        let index = rng.index(design.tiers.len() + 1);
        let insert = Edit::InsertTier {
            index,
            tier: generated_tier(&mut rng),
            id: fresh,
        };
        assert_round_trips(design.clone(), &insert, "InsertTier");
        let mut inserted = design.clone();
        inserted.apply_edit(insert).expect("the tier goes in");
        assert_eq!(
            inserted.tier_id_at(index),
            Some(fresh),
            "seed {seed}: the tier holds the id it was given"
        );

        let at = rng.index(design.tiers.len());
        let mut restored = design.clone();
        let inverse = restored
            .apply_edit(Edit::RestoreTierId {
                index: at,
                id: fresh,
            })
            .expect("the tier exists");
        assert_eq!(restored.tier_id_at(at), Some(fresh));
        restored.apply_edit(inverse).expect("the old id goes back");
        assert!(
            restored.tier_ids_eq(&design),
            "seed {seed}: the old id is back in its slot"
        );
    }
}
