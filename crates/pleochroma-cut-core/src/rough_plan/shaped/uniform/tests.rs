//! Tests of the shaped uniform pass that reach into its private pieces.

use super::*;
use crate::{
    crystal_axis::{CrystalOrientation, OrientationRule, OrientationRuleKind, RuleStrength},
    rough_plan::{
        RoughBase, RoughCut, RoughModel, orientation::ResolvedRule, shaped::tree::StoneFitter,
        tests::settings_with,
    },
};
use pleochroma::optics::materials::GemMaterial;

/// A cell that holds no stone in any assignment the Required rule allows is fitted in an
/// allowed assignment, not in assignment 0, which the rule forbids.
///
/// The rule is an In Table Plane rule with the axis along Z, which forbids
/// exactly the table-toward-Z assignments.
///
/// The rough is an 8 x 8 mm block cut by one plane (normal `(0.1, 0.1, 1)`) that leaves a
/// grid of two cells stacked along Z: the lower cell is whole, the upper one is clipped to a
/// wedge of the box. A flat design (`l = 1`, `h = 0.5`) with the minimum width 3 mm fits that
/// wedge only with its table toward Z (the stone is `s x s x 0.5 s`, `s` up to 4.4 mm), the
/// assignments the rule forbids; every allowed assignment stands the `s x s` face upright and
/// gets `s` at most 2.7 mm, below the minimum. Where the old pass gave such a cell assignment 0
/// the fitter cut a forbidden stone there, so the layout held two stones, one of them forbidden.
#[test]
fn an_empty_cell_never_takes_an_assignment_the_required_rule_forbids() {
    let material = GemMaterial::by_name("Sapphire").expect("a built-in material");
    let rule = ResolvedRule::from_rule(
        &OrientationRule {
            kind: OrientationRuleKind::InTablePlane,
            tolerance_deg: 15.0,
            strength: RuleStrength::Required,
        },
        // The Crystal Axis along rough Z (tilt 90, azimuth 90), kept in the table
        // plane: only the assignments with the table toward Z are forbidden. (`TableAcross` with
        // an axis along Y allows only the two assignments with the table toward Y.)
        CrystalOrientation::from_angles(90.0, 90.0, None),
        &material,
    )
    .expect("a rule that applies");
    let factors = rule.assignment_factors();
    assert!(
        factors[..2].iter().all(|&f| f.abs() < 1e-15) && factors[2..].iter().all(|&f| f > 0.0),
        "the rule must forbid the two assignments with the table toward Z and allow the rest: \
         {factors:?}"
    );
    let flat = CandidateDesign {
        entry_id: 1,
        width: 1.0,
        length: 1.0,
        height: 0.5,
        volume: 0.4,
        orientation: Some(rule),
    };
    let designs = [flat];

    let settings = settings_with(1, 0.2, 1.0, 3.0);
    let model = RoughModel::new(
        RoughBase::Block {
            x_mm: 8.0,
            y_mm: 8.0,
            z_mm: 12.0,
        },
        vec![RoughCut::Face {
            normal: [0.1, 0.1, 1.0],
            depth_mm: 2.7724,
        }],
    );
    let ctx = ShapedCtx::new(&model, &settings).expect("ctx");
    let block = RoughBlock {
        x_mm: ctx.bbox_extents[0],
        y_mm: ctx.bbox_extents[1],
        z_mm: ctx.bbox_extents[2],
    };
    let usable_box = usable_rough(&block, settings.skin_mm);
    let geom = grid_geometry(&ctx, &settings, &usable_box, [1, 1, 2]).expect("the grid has cells");
    assert_eq!(
        geom.cells[0].class, CLASS_INTERIOR,
        "the lower cell is whole"
    );
    assert!(
        geom.cells[1].class != CLASS_INTERIOR && geom.cells[1].class != CLASS_EXTERIOR,
        "the upper cell is clipped"
    );

    // The premise, by the production fitter: in the upper cell assignment 0 fits a stone and no
    // allowed assignment does, so the old fallback would have cut a forbidden stone there.
    let upper = &geom.cells[1];
    let allowance = settings.allowance_mm;
    let origin = upper.b_min.map(|b| b - allowance);
    let size = [0, 1, 2].map(|i| 2.0_f64.mul_add(allowance, upper.b_max[i] - upper.b_min[i]));
    let mut fitter = StoneFitter::new(&settings, &designs, &ctx.non_box).with_mesh(ctx.fit_mesh());
    let mut fit_in_upper = |orient: usize| {
        let leaf = Leaf {
            len: size[2],
            design: 0,
            orient,
        };
        fitter.fit(origin, size, &leaf)
    };
    assert!(
        fit_in_upper(0).is_some(),
        "assignment 0 fits a stone into the clipped cell"
    );
    for orient in 2..ASSIGNMENTS.len() {
        assert!(
            fit_in_upper(orient).is_none(),
            "allowed assignment {orient} holds no stone in the clipped cell"
        );
    }

    // The production path of one design over this grid.
    let geoms = [geom];
    let pass = UniformPass {
        ctx: &ctx,
        settings: &settings,
        geoms: &geoms,
        pool: &designs,
    };
    let mut report = |_: PlanProgress| true;
    let layouts = pass.layouts_of(0..1, &mut report).expect("not cancelled");
    assert_eq!(layouts.len(), 1, "the grid gives its layout");
    let stones = &layouts[0].stones;
    assert_eq!(
        stones.len(),
        1,
        "the clipped cell holds no stone of its own: it is merged into the lower piece"
    );
    for stone in stones {
        assert!(
            rule.factor_for_axes(&stone.pose.axes) > 0.0,
            "a stone lies in an assignment the Required rule forbids: {stone:?}"
        );
    }
}
