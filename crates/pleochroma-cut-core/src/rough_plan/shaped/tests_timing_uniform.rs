//! Timing tool of the dual screen of the uniform pass (`screened_out` in `uniform.rs`).
//!
//! The screen solves one extra LP per unpruned assignment of a clipped cell to skip tableau
//! solves. The tool times the whole uniform pass (`shaped_uniform_layouts`, one lane, so the
//! test-only counters and the switch of the screen live on the calling thread) with the screen
//! on and with it off, on a plain cube, a cube with a corner cut, a cylinder and a mesh rough,
//! each with two and with five designs, and compares every layout of the two passes bit for
//! bit.
//!
//! Run it on a release build:
//!
//! ```text
//! cargo test -p pleochroma-cut-core --lib --release -- --ignored uniform_dual_screen_timings --nocapture
//! ```
//!
//! Every result line starts with `MEASURE uniform`. Its columns:
//!
//! - `rough`, `designs`, `grids` (the grids of at most 99 cells), `layouts` (what one pass
//!   returns).
//! - `screen_on_ms`, `screen_off_ms`: the mean milliseconds of one pass with the screen on and
//!   off; `saved_ms` is their difference and `speedup` the off time over the on time.
//! - `dual_lps`: the dual solves of one pass with the screen on; `ruled_out`: the assignments
//!   those solves ruled out; `tableau_on`, `tableau_off`: the tableau solves of one pass with
//!   the screen on and off; `tableau_skipped` is `1 - tableau_on / tableau_off`.
//! - `identical_bits`: whether the two passes return every layout with the same bits.
//! - `runs_on`, `runs_off`: how many passes each mean is taken over.
//!
//! A rough with a mesh is never screened and a plain cube has no clipped cell, so their two
//! times only differ by noise; the rows are there to show that.
//!
//! The run is a few dozen passes of a few hundred milliseconds to a few seconds each, so it
//! takes about one to two minutes in a release build.

use std::{
    hint::black_box,
    time::{Duration, Instant},
};

use super::{
    ctx::ShapedCtx,
    tests::corner_cut_model,
    uniform::{SCREEN_COUNTS, SCREEN_OFF, shaped_uniform_layouts},
};
use crate::rough_plan::{
    Axis, CandidateDesign, PlacedStone, RoughBase, RoughLayout, RoughModel,
    shape::mesh_fixture::{C_SHAPE_OBJ, import_obj},
    tests::{Lcg, random_designs, settings_with},
    uniform::{UNIFORM_MAX_STONES, enumerate_grids},
};

/// A timing repeats until at least this long has passed.
const MIN_TIME: Duration = Duration::from_millis(200);
/// A timing repeats at most this often.
const MAX_RUNS: u32 = 2000;

/// The mean milliseconds of one run of `work` and the number of runs it is taken over: one
/// warm-up run, then runs until [`MIN_TIME`] has passed (at most [`MAX_RUNS`]).
fn mean_ms(mut work: impl FnMut()) -> (f64, u32) {
    work();
    let start = Instant::now();
    let mut runs = 0_u32;
    while runs < MAX_RUNS && (runs == 0 || start.elapsed() < MIN_TIME) {
        work();
        runs += 1;
    }
    (start.elapsed().as_secs_f64() * 1e3 / f64::from(runs), runs)
}

/// The rough models of the tool: a plain 20 mm cube, the same cube with a corner cut away, a
/// 20 mm cylinder and the C-shaped mesh.
fn roughs() -> Vec<(&'static str, RoughModel)> {
    vec![
        (
            "cube",
            RoughModel::new(
                RoughBase::Block {
                    x_mm: 20.0,
                    y_mm: 20.0,
                    z_mm: 20.0,
                },
                Vec::new(),
            ),
        ),
        ("cube_corner_cut", corner_cut_model()),
        (
            "cylinder",
            RoughModel::new(
                RoughBase::Cylinder {
                    diameter_mm: 20.0,
                    length_mm: 20.0,
                    axis: Axis::Z,
                },
                Vec::new(),
            ),
        ),
        (
            "mesh_c_shape",
            RoughModel::new(import_obj(C_SHAPE_OBJ), Vec::new()),
        ),
    ]
}

/// Appends the bits of every number of `stone` to `bits`.
fn push_stone(bits: &mut Vec<u64>, stone: &PlacedStone) {
    bits.push(stone.entry_id.cast_unsigned());
    bits.push(stone.table_axis.index() as u64);
    for triple in [
        stone.piece_origin_mm,
        stone.piece_size_mm,
        stone.stone_size_mm,
        stone.pose.center_mm,
    ] {
        bits.extend(triple.map(f64::to_bits));
    }
    for axis in stone.pose.axes {
        bits.extend(axis.map(f64::to_bits));
    }
    bits.extend([stone.carat, stone.volume_mm3, stone.pose.mm_per_unit].map(f64::to_bits));
}

/// Every number of `layouts`, as bits, in a fixed order: two layout lists are the same bit for
/// bit exactly when their fingerprints are equal.
pub(super) fn fingerprint(layouts: &[RoughLayout]) -> Vec<u64> {
    let mut bits = Vec::new();
    for layout in layouts {
        bits.push(layout.cut_order.index() as u64);
        bits.push(u64::from(layout.exact_fit));
        bits.extend(
            [
                layout.total_carat,
                layout.total_volume_mm3,
                layout.yield_fraction,
            ]
            .map(f64::to_bits),
        );
        for slab in &layout.cut_plan.slabs {
            bits.push(slab.thickness_mm.to_bits());
            for bar in &slab.bars {
                bits.push(bar.width_mm.to_bits());
                bits.extend(bar.pieces_mm.iter().map(|piece| piece.to_bits()));
            }
        }
        for stone in &layout.stones {
            push_stone(&mut bits, stone);
        }
    }
    bits
}

/// Times the uniform pass of `model` with `designs`, screen on and off, and prints one line.
fn measure_case(name: &str, model: &RoughModel, designs: &[CandidateDesign]) {
    let settings = settings_with(3, 0.3, 0.2, 1.0);
    let ctx = ShapedCtx::new(model, &settings).expect("the rough has a context");
    let pass = || {
        shaped_uniform_layouts(&ctx, designs, &settings, 1, &mut |_| true).expect("not cancelled")
    };

    SCREEN_OFF.set(false);
    SCREEN_COUNTS.set([0; 3]);
    let with_screen = pass();
    let [duals, ruled_out, tableau_on] = SCREEN_COUNTS.get();
    SCREEN_OFF.set(true);
    SCREEN_COUNTS.set([0; 3]);
    let without_screen = pass();
    let [_, _, tableau_off] = SCREEN_COUNTS.get();
    let identical = fingerprint(&with_screen) == fingerprint(&without_screen);

    let (off_ms, runs_off) = mean_ms(|| {
        black_box(pass());
    });
    SCREEN_OFF.set(false);
    let (on_ms, runs_on) = mean_ms(|| {
        black_box(pass());
    });

    let skipped = if tableau_off == 0 {
        0.0
    } else {
        1.0 - tableau_on as f64 / tableau_off as f64
    };
    println!(
        "MEASURE uniform rough={name} designs={} grids={} layouts={} screen_on_ms={on_ms:.3} \
         screen_off_ms={off_ms:.3} saved_ms={:.3} speedup={:.3} dual_lps={duals} \
         ruled_out={ruled_out} tableau_on={tableau_on} tableau_off={tableau_off} \
         tableau_skipped={skipped:.3} identical_bits={identical} runs_on={runs_on} \
         runs_off={runs_off}",
        designs.len(),
        enumerate_grids(UNIFORM_MAX_STONES).len(),
        with_screen.len(),
        off_ms - on_ms,
        off_ms / on_ms.max(f64::MIN_POSITIVE),
    );
    assert!(
        identical,
        "{name}, {} designs: the pass with the screen and the pass without it differ",
        designs.len()
    );
}

/// The dual screen only prunes. On a corner-cut block every layout of the pass with the
/// screen equals, bit for bit, the layout of the pass without it, the screen ran, and it never
/// costs more tableau solves than the pass without it.
#[test]
fn the_dual_screen_prunes_without_changing_a_layout() {
    let settings = settings_with(3, 0.3, 0.2, 1.0);
    let model = corner_cut_model();
    let ctx = ShapedCtx::new(&model, &settings).expect("the rough has a context");
    let designs = random_designs(&mut Lcg(5), 2);
    let pass = |screen_off: bool| {
        SCREEN_OFF.set(screen_off);
        SCREEN_COUNTS.set([0; 3]);
        let layouts = shaped_uniform_layouts(&ctx, &designs, &settings, 1, &mut |_| true)
            .expect("not cancelled");
        (layouts, SCREEN_COUNTS.get())
    };
    let (with_screen, [duals, _, tableau_on]) = pass(false);
    let (without_screen, [no_duals, _, tableau_off]) = pass(true);
    SCREEN_OFF.set(false);
    assert!(!with_screen.is_empty(), "the rough yields layouts");
    assert_eq!(fingerprint(&with_screen), fingerprint(&without_screen));
    assert!(duals > 0, "the screen never ran");
    assert_eq!(no_duals, 0, "the screen ran while it was switched off");
    assert!(
        tableau_on <= tableau_off,
        "{tableau_on} against {tableau_off}"
    );
}

/// The dual screen's extra LP per unpruned assignment is bounded and counted.
/// `screened_out` costs one extra LP per unpruned assignment; that cost is
/// pinned as a count (dual solves against ruled-out and tableau solves), never as a time.
/// `screened_out` costs at most one dual LP per unpruned assignment, and
/// each of those assignments is then either ruled out (no tableau solve) or solved by the
/// tableau once: the dual solves never exceed ruled-out plus tableau solves, and every assignment
/// the screen rules out is a tableau solve the pass without the screen makes. The cost per
/// assignment is a count here, not a time (the timing tool above measures the time).
#[test]
fn the_dual_screen_costs_one_dual_lp_per_unpruned_assignment() {
    let settings = settings_with(3, 0.3, 0.2, 1.0);
    let model = corner_cut_model();
    let ctx = ShapedCtx::new(&model, &settings).expect("the rough has a context");
    let designs = random_designs(&mut Lcg(5), 2);
    let pass = |screen_off: bool| {
        SCREEN_OFF.set(screen_off);
        SCREEN_COUNTS.set([0; 3]);
        shaped_uniform_layouts(&ctx, &designs, &settings, 1, &mut |_| true).expect("not cancelled");
        SCREEN_COUNTS.get()
    };
    let [duals, ruled_out, tableau_on] = pass(false);
    let [no_duals, no_ruled_out, tableau_off] = pass(true);
    SCREEN_OFF.set(false);
    assert!(duals > 0, "the screen never ran, so nothing is pinned");
    assert!(
        duals <= ruled_out + tableau_on,
        "{duals} dual solves for {ruled_out} ruled out and {tableau_on} tableau solves"
    );
    assert_eq!(
        (no_duals, no_ruled_out),
        (0, 0),
        "the switched-off pass screens"
    );
    assert!(
        ruled_out + tableau_on <= tableau_off,
        "{ruled_out} ruled out and {tableau_on} solved are more than the {tableau_off} the \
         unscreened pass solves"
    );
}

/// Times the uniform pass of every rough with the first two and the first five of five random
/// designs, with the dual screen on and off.
#[test]
#[ignore = "timing tool: measures the uniform pass with and without the dual screen; run with --release -- --ignored --nocapture"]
fn uniform_dual_screen_timings() {
    println!(
        "MEASURE uniform columns: rough designs grids layouts, mean ms of one uniform pass with the \
         screen on and off (one lane), the dual solves, the assignments they ruled out, the \
         tableau solves with the screen on and off, the share of tableau solves skipped, and \
         whether both passes return the same bits"
    );
    let designs = random_designs(&mut Lcg(5), 5);
    for (name, model) in roughs() {
        for count in [2, 5] {
            measure_case(name, &model, &designs[..count]);
        }
    }
}
