//! Pose tests of the shaped planner: the pose of a placed stone maps the design box onto the
//! stone size for every assignment and reads back as its assignment.

use super::{ctx::ShapedCtx, tests::assert_pose_right_handed, tree::StoneFitter};
use crate::rough_plan::{
    CandidateDesign, RoughBase, RoughModel, StonePose,
    piece::ASSIGNMENTS,
    tests::settings_with,
    tree::{Leaf, assignment_axes, orient_of_pose},
};

#[test]
fn the_pose_maps_the_design_box_onto_the_stone_size_for_every_assignment() {
    let settings = settings_with(1, 0.3, 0.2, 0.5);
    let piece = [12.0, 9.0, 15.0];
    let model = RoughModel::new(
        RoughBase::Block {
            x_mm: piece[0],
            y_mm: piece[1],
            z_mm: piece[2],
        },
        Vec::new(),
    );
    let ctx = ShapedCtx::new(&model, &settings).expect("ctx");
    // A design with three different dimensions, so a swapped axis shows.
    let pool = [CandidateDesign {
        entry_id: 5,
        width: 2.0,
        length: 3.0,
        height: 1.5,
        volume: 6.0,
        orientation: None,
    }];
    // The hull frame: x is the width, y the height, z the length.
    let half = [1.0, 0.75, 1.5];
    let mut fitter = StoneFitter::new(&settings, &pool, &ctx.non_box);
    let mut sizes = Vec::new();
    for orient in 0..ASSIGNMENTS.len() {
        let leaf = Leaf {
            len: piece[2],
            design: 0,
            orient,
        };
        let stone = fitter.fit([0.0; 3], piece, &leaf).expect("the stone fits");
        assert_pose_right_handed(stone.pose.axes);

        let mut lo = [f64::INFINITY; 3];
        let mut hi = [f64::NEG_INFINITY; 3];
        for corner in 0..8 {
            let sign = |bit: usize| if corner & bit == 0 { -1.0 } else { 1.0 };
            let v = [sign(1) * half[0], sign(2) * half[1], sign(4) * half[2]];
            for k in 0..3 {
                let offset = (0..3).map(|j| v[j] * stone.pose.axes[j][k]).sum::<f64>();
                let p = stone
                    .pose
                    .mm_per_unit
                    .mul_add(offset, stone.pose.center_mm[k]);
                lo[k] = lo[k].min(p);
                hi[k] = hi[k].max(p);
            }
        }
        for k in 0..3 {
            assert!(
                (hi[k] - lo[k] - stone.stone_size_mm[k]).abs() < 1e-9,
                "assignment {orient}, axis {k}: posed box {} vs stone size {}",
                hi[k] - lo[k],
                stone.stone_size_mm[k]
            );
            assert!(
                (hi[k].midpoint(lo[k]) - stone.pose.center_mm[k]).abs() < 1e-9,
                "assignment {orient}, axis {k}: posed box is off its center"
            );
        }
        sizes.push(stone.stone_size_mm);
    }
    // The assignments really differ: no two of them give the same box.
    for (i, a) in sizes.iter().enumerate() {
        for b in &sizes[i + 1..] {
            assert!(a.iter().zip(b).any(|(x, y)| (x - y).abs() > 1e-6));
        }
    }
}

#[test]
fn the_pose_of_a_placed_stone_reads_back_as_its_assignment() {
    for (index, assignment) in ASSIGNMENTS.iter().enumerate() {
        let pose = StonePose {
            center_mm: [0.0; 3],
            axes: assignment_axes(assignment),
            mm_per_unit: 1.0,
        };
        assert_pose_right_handed(pose.axes);
        assert_eq!(orient_of_pose(&pose), Some(index));
    }
    let tilted = StonePose {
        center_mm: [0.0; 3],
        axes: [[0.6, 0.8, 0.0], [-0.8, 0.6, 0.0], [0.0, 0.0, 1.0]],
        mm_per_unit: 1.0,
    };
    assert_eq!(orient_of_pose(&tilted), None);
}
