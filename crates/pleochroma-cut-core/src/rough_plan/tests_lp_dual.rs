//! Tests of the dual solver's scratch reuse and of its known optima. The fixtures are those of
//! `tests_lp.rs`.

use super::{
    lp::{LpScratch, ScaleRow, max_scale, max_scale_dual_with_scratch, max_scale_with_scratch},
    tests_lp::{box_rows, corner_cut_rows, many_row_problem, max_scale_dual, random_problem},
};

#[test]
fn test_lp_dual_scratch_reuse_and_mixing_keep_the_bits() {
    let small = box_rows([1.0; 3], [0.5; 3], 0.0).to_vec();
    let large = corner_cut_rows();
    let many = many_row_problem();
    let mut state: u64 = 0x0F0F_1234_ABCD_5678;
    let pebble = random_problem(&mut state, 120, true);
    let problems = [&small, &many, &large, &small, &pebble, &large, &many];

    let result_bits = |result: Option<(f64, [f64; 3])>| {
        result.map(|(k, t)| [k.to_bits(), t[0].to_bits(), t[1].to_bits(), t[2].to_bits()])
    };

    // A reused scratch gives a fresh scratch's bits.
    let mut reused = LpScratch::new();
    for (idx, rows) in problems.iter().enumerate() {
        let mut fresh = LpScratch::new();
        let on_reused = result_bits(max_scale_dual_with_scratch(rows, &mut reused));
        let on_fresh = result_bits(max_scale_dual_with_scratch(rows, &mut fresh));
        assert!(on_fresh.is_some(), "problem {idx} must be feasible");
        assert_eq!(on_reused, on_fresh, "problem {idx}: reused scratch");
    }

    // Tableau and dual solves on one scratch, in either order, do not disturb each other.
    let mut shared = LpScratch::new();
    for (idx, rows) in problems.iter().enumerate() {
        let want_tableau = result_bits(max_scale(rows));
        let want_dual = result_bits(max_scale_dual(rows));
        if idx % 2 == 0 {
            let tableau = result_bits(max_scale_with_scratch(rows, &mut shared));
            let dual = result_bits(max_scale_dual_with_scratch(rows, &mut shared));
            assert_eq!(tableau, want_tableau, "problem {idx}: tableau then dual");
            assert_eq!(dual, want_dual, "problem {idx}: dual after tableau");
        } else {
            let dual = result_bits(max_scale_dual_with_scratch(rows, &mut shared));
            let tableau = result_bits(max_scale_with_scratch(rows, &mut shared));
            assert_eq!(dual, want_dual, "problem {idx}: dual then tableau");
            assert_eq!(tableau, want_tableau, "problem {idx}: tableau after dual");
        }
    }
}

/// The dual solver reaches the known optima, among them the coplanar case where an
/// artificial stays basic.
#[test]
fn test_lp_dual_matches_the_known_optima() {
    let (k, _) = max_scale_dual(&box_rows([1.0; 3], [0.5; 3], 0.0)).expect("unit cube");
    assert!((k - 1.0).abs() < 1e-12, "expected k = 1.0, got {k}");
    let (k, _) = max_scale_dual(&corner_cut_rows()).expect("corner cut");
    assert!((k - 5.8).abs() < 1e-9, "expected k = 5.8, got {k}");
    let (k, _) = max_scale_dual(&many_row_problem()).expect("150 rows");
    assert!((k - 9.6).abs() < 1e-9, "expected k = 9.6, got {k}");

    // Coplanar normals (both along x): x <= 1 - 0.5 k and x >= 0.5 + 0.5 k leave the single
    // centre x = 0.75 at k = 0.5. The dual keeps an artificial in its basis here.
    let coplanar = [
        ScaleRow {
            normal: [1.0, 0.0, 0.0],
            support: 0.5,
            offset: 1.0,
        },
        ScaleRow {
            normal: [-1.0, 0.0, 0.0],
            support: 0.5,
            offset: -0.5,
        },
    ];
    let (k, t) = max_scale_dual(&coplanar).expect("coplanar rows");
    assert!((k - 0.5).abs() < 1e-9, "expected k = 0.5, got {k}");
    assert!(
        (t[0] - 0.75).abs() < 1e-9,
        "expected x = 0.75, got {}",
        t[0]
    );
}
