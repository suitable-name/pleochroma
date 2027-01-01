//! The shaped uniform pass under an orientation rule.

use super::{ctx::ShapedCtx, uniform::shaped_uniform_layouts};
use crate::{
    crystal_axis::{CrystalOrientation, OrientationRule, OrientationRuleKind, RuleStrength},
    rough_plan::{CandidateDesign, orientation::ResolvedRule, tests::settings_with},
};
use pleochroma::optics::materials::GemMaterial;

/// A cell without a stone takes an assignment the rule allows, so no stone of a
/// uniform layout lies in one a Required rule forbids.
#[test]
fn shaped_uniform_stones_keep_a_required_rule() {
    let material = GemMaterial::by_name("Sapphire").expect("a built-in material");
    let rule = ResolvedRule::from_rule(
        &OrientationRule {
            kind: OrientationRuleKind::TableAcross,
            tolerance_deg: 15.0,
            strength: RuleStrength::Required,
        },
        CrystalOrientation::from_angles(0.0, 0.0, None),
        &material,
    )
    .expect("a rule that applies");
    let factors = rule.assignment_factors();
    assert!(
        factors[0].abs() < 1e-15 && factors.iter().any(|&f| f > 0.0),
        "the rule must forbid assignment 0 and allow another: {factors:?}"
    );

    let flat = CandidateDesign {
        entry_id: 1,
        width: 1.0,
        length: 1.0,
        height: 0.5,
        volume: 0.4,
        orientation: Some(rule),
    };
    // The corner cut leaves `x + y + z <= 48` of the 20 mm block (each setback puts the plane
    // 8 mm from the box corner). In the 2 x 2 x 2 grid of 10 mm cells the corner cell
    // `[10, 20]^3` keeps only that part, and a stone box of sides `a, b, c` at its lowest corner
    // reaches `30 + a + b + c`. At a minimum width of 8 mm the 1 x 1 x 0.5 design is at least
    // 8 x 8 x 4 in any orientation, and `30 + 20 = 50 > 48`: that open cell holds no stone,
    // while a full 10 mm cell still holds one.
    let settings = settings_with(1, 0.2, 0.1, 8.0);
    let model = super::tests::corner_cut_model();
    let ctx = ShapedCtx::new(&model, &settings).expect("ctx");
    let layouts =
        shaped_uniform_layouts(&ctx, &[flat], &settings, 1, &mut |_| true).expect("not cancelled");
    assert!(!layouts.is_empty(), "the rough yields layouts");
    let mut stones = 0;
    for layout in &layouts {
        for stone in &layout.stones {
            assert!(
                rule.factor_for_axes(&stone.pose.axes) > 0.0,
                "a stone lies in an assignment the Required rule forbids: {stone:?}"
            );
            stones += 1;
        }
    }
    assert!(
        stones > 0,
        "the layouts hold no stone, so nothing was checked"
    );
}
