//! The exact fit inside the cone of a tight Required rule, for a design and a rough that are not
//! symmetric along the rule's axis.

use super::tests_search::{plain_input, rule_of};
use crate::{
    crystal_axis::{CrystalOrientation, OrientationRuleKind, RuleStrength},
    rough_plan::{
        RoughBase, RoughModel,
        fit::{DesignHull, fit_single_stones_ruled},
        shape::{BoxFace, RoughCut},
        tests::settings_with,
    },
};

/// A pyramid design: a unit square base at the bottom (`y = -0.5`) and its apex on top
/// (`y = 0.5`), so its table normal runs from the base to the apex.
fn pyramid_hull(entry_id: i64) -> DesignHull {
    let mut vertices = vec![[0.0, 0.5, 0.0]];
    for sx in [-0.5, 0.5] {
        for sz in [-0.5, 0.5] {
            vertices.push([sx, -0.5, sz]);
        }
    }
    DesignHull {
        entry_id,
        vertices,
        volume: 1.0 / 3.0,
        width: 1.0,
    }
}

/// A 10 mm block whose four edges on `face` (the top or the bottom) are chamfered 4 mm, so the
/// block narrows toward that face from 4 mm short of it: to a 2 mm square at the face itself.
fn chamfered_block(face: BoxFace) -> RoughModel {
    let cuts = [BoxFace::Left, BoxFace::Right, BoxFace::Front, BoxFace::Back]
        .map(|side| RoughCut::Edge {
            faces: [face, side],
            setbacks_mm: [4.0, 4.0],
        })
        .to_vec();
    RoughModel::new(
        RoughBase::Block {
            x_mm: 10.0,
            y_mm: 10.0,
            z_mm: 10.0,
        },
        cuts,
    )
}

#[test]
fn a_tight_cone_fits_an_asymmetric_design_with_its_table_on_either_side_of_the_axis() {
    // The rule's axis is the rough's y and the cone is 2 degrees wide. The pyramid fills a block
    // 10 mm on a side (1000 / 3 mm^3, the full pyramid at scale 10) with its apex up where the
    // chamfers are at the top, and with its apex down where they are at the bottom: the table
    // normal (base to apex) points along the axis in the first block and against it in the
    // second. The other way round the pyramid's base meets a chamfer and the stone is far
    // smaller (about 7.3 mm on a side, about 130 mm^3).
    let up = CrystalOrientation::from_angles(0.0, 0.0, None);
    let rule = rule_of(
        OrientationRuleKind::TableAcross,
        2.0,
        RuleStrength::Required,
        up,
    );
    let hulls = [pyramid_hull(1)];
    let settings = settings_with(1, 0.0, 0.0, 0.5);
    for (face, apex_up) in [(BoxFace::Top, true), (BoxFace::Bottom, false)] {
        let model = chamfered_block(face);
        let region = model.usable_halfspaces(0.0).expect("region");
        let coarse = model.coarse_usable_halfspaces(0.0).expect("coarse region");
        let input = plain_input(&region, &coarse, &hulls, &settings, 1);
        let fits =
            fit_single_stones_ruled(&input, Some(&rule), &mut |_| true).expect("not cancelled");
        let fit = fits.first().expect("the pyramid fits");
        assert!(
            fit.volume_mm3 > 0.9 * 1000.0 / 3.0,
            "chamfers on {face:?}: only {} mm^3",
            fit.volume_mm3
        );
        let along_axis = fit.pose.axes[1][1];
        assert!(
            if apex_up {
                along_axis > 0.99
            } else {
                along_axis < -0.99
            },
            "chamfers on {face:?}: the table normal has y = {along_axis}"
        );
    }
}
