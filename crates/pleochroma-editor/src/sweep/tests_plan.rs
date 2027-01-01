//! What the sweep plan asks of the design: listing the sweepable tiers computes no tier
//! names, and a refusal names only the tier it refuses.

use super::{
    test_support::{CROWN_MAIN, LOWER_GIRDLE, PAVILION_MAIN, TABLE, UPPER_GIRDLE, range, rbc},
    *,
};

#[test]
fn listing_the_sweepable_tiers_names_none() {
    let design = rbc();
    let (tiers, computations) =
        crate::tier_label::probe::count_computations(|| sweepable_tiers(&design));
    assert_eq!(
        tiers,
        vec![1, CROWN_MAIN, UPPER_GIRDLE, PAVILION_MAIN, LOWER_GIRDLE]
    );
    assert_eq!(computations, 0, "listing the sweepable tiers names none");
    let (plan, computations) = crate::tier_label::probe::count_computations(|| {
        plan_sweep(&design, PAVILION_MAIN, range(43.0, 39.0, 1.0)).expect("a valid plan")
    });
    assert_eq!(plan.tier_name, "Pavilion Main");
    assert_eq!(computations, 1, "a plan computes the tier names once");
    let refusal = plan_sweep(&design, TABLE, range(39.0, 43.0, 1.0)).unwrap_err();
    assert_eq!(
        refusal,
        SweepError::Flat {
            tier: "Table".to_owned()
        }
    );
}
