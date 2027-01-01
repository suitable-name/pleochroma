//! Seeded samples and screening accounting: the Halton points against hand-derived values,
//! the mapping into the boxes, and which draws a screening scores, rejects or never starts.

use super::*;
use std::sync::Mutex;

/// The seed whose Halton state starts at zero, so its draws are the published `SplitMix64`
/// outputs for the seed `0`.
const ZERO_STATE_SEED: u64 = 0xA5A5_A5A5_A5A5_A5A5;

/// The first five outputs of the published `SplitMix64` sequence seeded with `0`.
const PUBLISHED: [u64; 5] = [
    0xE220_A839_7B1D_CDAF,
    0x6E78_9E6A_A1B9_65F4,
    0x06C4_5D18_8009_454F,
    0xF88B_B8A8_724C_81EC,
    0x1B39_896A_51A8_749B,
];

/// Radical inverses of 1 to 8 in base 2.
const BASE_TWO: [f64; 8] = [0.5, 0.25, 0.75, 0.125, 0.625, 0.375, 0.875, 0.0625];

/// Radical inverses of 1 to 8 in base 3 (the digits unpermuted).
const BASE_THREE: [f64; 8] = [
    1.0 / 3.0,
    2.0 / 3.0,
    1.0 / 9.0,
    4.0 / 9.0,
    7.0 / 9.0,
    2.0 / 9.0,
    5.0 / 9.0,
    8.0 / 9.0,
];

const BOXES: [(f64, f64); 2] = [(-9.0, 9.0), (40.0, 60.0)];
const INCUMBENT: [f64; 2] = [6.0, 50.0];

/// `SplitMix64` as published (Steele, Lea and Flood).
const fn reference_splitmix(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

fn unit(bits: u64) -> f64 {
    (bits >> 11) as f64 / (1_u64 << 53) as f64
}

fn frac(value: f64) -> f64 {
    value - value.floor()
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

/// The hand-derived unit points of [`ZERO_STATE_SEED`] in two dimensions: base 2 has no
/// permutation to draw, and the third published output is odd, which leaves base 3 as it is.
fn hand_point(draw: usize) -> [f64; 2] {
    [
        frac(BASE_TWO[draw] + unit(PUBLISHED[0])),
        frac(BASE_THREE[draw] + unit(PUBLISHED[1])),
    ]
}

/// The angles draw `draw` must have: every third draw (0, 3, 6) spans 30 % of each side's
/// reach from the incumbent, the others the whole box.
fn hand_angles(draw: usize) -> Vec<f64> {
    let local = matches!(draw, 0 | 3 | 6);
    hand_point(draw)
        .iter()
        .zip(INCUMBENT)
        .zip(BOXES)
        .map(|((&u, current), (low, high))| {
            let (lo, hi) = if local {
                (
                    0.3_f64.mul_add(low - current, current),
                    0.3_f64.mul_add(high - current, current),
                )
            } else {
                (low, high)
            };
            u.mul_add(hi - lo, lo)
        })
        .collect()
}

/// Fails when a Halton base, the digit order, the shift draws or the point index
/// (from one) changes.
#[test]
fn the_first_two_dimensional_draws_match_the_hand_derived_radical_inverses() {
    let mut state = 0_u64;
    for expected in PUBLISHED {
        assert_eq!(reference_splitmix(&mut state), expected);
    }
    let points = halton_points(ZERO_STATE_SEED, 2, 8);
    assert_eq!(points.len(), 8);
    for (draw, point) in points.iter().enumerate() {
        let expected = hand_point(draw);
        assert_eq!(point.len(), 2);
        assert!(
            close(point[0], expected[0]) && close(point[1], expected[1]),
            "draw {draw}: {point:?} against {expected:?}"
        );
    }
    assert_ne!(points, halton_points(ZERO_STATE_SEED + 1, 2, 8));
    assert_eq!(points, halton_points(ZERO_STATE_SEED, 2, 8), "replay");
}

/// Fails when base 3 is no longer permuted by the seed, or when a permutation moves the
/// digit zero: the step from draw 0 to draw 1 is then neither one third nor two thirds.
#[test]
fn a_seed_permutes_the_digits_of_base_three_one_of_two_ways() {
    let mut seen = [0_usize; 2];
    for seed in 0..32 {
        let points = halton_points(seed, 2, 2);
        assert!(close(frac(points[1][0] - points[0][0]), 0.75), "base 2");
        let step = frac(points[1][1] - points[0][1]);
        if close(step, 1.0 / 3.0) {
            seen[0] += 1;
        } else {
            assert!(close(step, 2.0 / 3.0), "seed {seed}: step {step}");
            seen[1] += 1;
        }
    }
    assert_eq!(seen[0] + seen[1], 32);
    assert!(seen[0] > 0 && seen[1] > 0, "both permutations: {seen:?}");
}

/// Fails when the fallback starts below or above 101 dimensions, or draws its uniforms
/// in another order.
#[test]
fn the_fallback_uniforms_start_past_a_hundred_dimensions() {
    let fallback = halton_points(ZERO_STATE_SEED, 101, 2);
    for (coordinate, bits) in fallback[0].iter().zip(PUBLISHED) {
        assert_eq!(coordinate.to_bits(), unit(bits).to_bits());
    }
    let mut state = 0_u64;
    let stream: Vec<f64> = (0..202)
        .map(|_| unit(reference_splitmix(&mut state)))
        .collect();
    assert_eq!(fallback[0], stream[..101]);
    assert_eq!(fallback[1], stream[101..]);

    // At exactly a hundred dimensions the points are still Halton points: the first is half a
    // turn past its shift, and the last dimension steps in units of 1/541, the 100th prime.
    let halton = halton_points(ZERO_STATE_SEED, 100, 8);
    assert!(close(halton[0][0], frac(0.5 + unit(PUBLISHED[0]))));
    let mut state = 0_u64;
    let last_shift = (0..100)
        .map(|_| unit(reference_splitmix(&mut state)))
        .last()
        .expect("a hundred shifts");
    let mut numerators: Vec<u64> = halton
        .iter()
        .map(|point| {
            let scaled = frac(point[99] - last_shift) * 541.0;
            assert!((scaled - scaled.round()).abs() < 1e-6, "{scaled}");
            assert!(scaled.round() > 0.5 && scaled.round() < 540.5, "{scaled}");
            scaled.round().to_bits()
        })
        .collect();
    numerators.sort_unstable();
    numerators.dedup();
    assert_eq!(numerators.len(), 8, "eight different digits");
}

/// Fails when the local box is not 30 % of the reach, is not clamped to the tier's box,
/// or a signed or degenerate box is mapped wrongly.
#[test]
fn units_map_into_global_local_and_degenerate_signed_boxes() {
    let boxes = [(-45.0, -35.0), (-9.0, 9.0), (-40.0, -40.0), (-45.0, -35.0)];
    let incumbent = [-40.0, 6.0, -40.0, -30.0];
    let point = [0.25, 0.5, 0.75, 0.5];
    let global = map_point(&point, &incumbent, &boxes, false);
    let local = map_point(&point, &incumbent, &boxes, true);
    // The last incumbent lies outside its box: both local ends clamp to -35.
    for (got, expected) in global.iter().zip([-42.5, 0.0, -40.0, -40.0]) {
        assert!(close(*got, expected), "global {global:?}");
    }
    for (got, expected) in local.iter().zip([-40.75, 4.2, -40.0, -35.0]) {
        assert!(close(*got, expected), "local {local:?}");
    }
}

/// Answers the screening from a table keyed by the hand-derived angles and records which
/// entry each call asked for.
struct Keyed<'a> {
    table: Vec<(Vec<f64>, Option<f32>)>,
    asked: Mutex<Vec<usize>>,
    cancel_at_call: Option<(usize, &'a AtomicBool)>,
}

impl<'a> Keyed<'a> {
    fn new(scores: [Option<f32>; 8], cancel_at_call: Option<(usize, &'a AtomicBool)>) -> Self {
        Self {
            table: (0..8).map(hand_angles).zip(scores).collect(),
            asked: Mutex::new(Vec::new()),
            cancel_at_call,
        }
    }
}

impl StartEngine for Keyed<'_> {
    fn score(&self, angles: &[f64]) -> Option<f32> {
        let draw = self
            .table
            .iter()
            .position(|(expected, _)| expected.iter().zip(angles).all(|(a, b)| close(*a, *b)))
            .unwrap_or_else(|| panic!("no hand-derived draw has the angles {angles:?}"));
        let calls = {
            let mut asked = self.asked.lock().expect("not poisoned");
            asked.push(draw);
            asked.len()
        };
        if let Some((at, flag)) = self.cancel_at_call
            && calls == at
        {
            flag.store(true, Ordering::Relaxed);
        }
        self.table[draw].1
    }

    fn descend(&self, _: &DescentRun<'_>, _: &dyn Fn(usize, SearchStage)) -> StartState {
        unreachable!("screening starts no descent")
    }

    fn polish(&self, _: &StartState, _: &dyn Fn(usize, SearchStage)) -> StartState {
        unreachable!("screening polishes nothing")
    }

    fn new_pool(&self) -> CandidatePool {
        CandidatePool::new(3, 0.5)
    }
}

/// What one screening of three starts (eight draws) came to.
struct Screening {
    ranked: Vec<usize>,
    evaluations: usize,
    cancelled: bool,
    reports: Vec<(usize, SearchStage)>,
}

/// Screens with `engine`, the run's count already standing at `spent`.
fn screen(
    engine: &Keyed<'_>,
    cancel: Option<&AtomicBool>,
    max_lanes: usize,
    spent: usize,
) -> Screening {
    let spec = MultiSpec {
        starts: 3,
        max_lanes,
        budget: 400,
        polish_keep: 1,
        seed: ZERO_STATE_SEED,
        separation_deg: 0.5,
        cancel,
    };
    let reports = std::cell::RefCell::new(Vec::new());
    let report = |evaluations: usize, stage: SearchStage| {
        reports.borrow_mut().push((evaluations, stage));
    };
    let hooks = DriverHooks {
        report: Some(&report),
        on_start: None,
    };
    let incumbent = StartPoint {
        angles: INCUMBENT.to_vec(),
        score: 100.0,
    };
    let driver = Driver {
        engine,
        spec: &spec,
        hooks: &hooks,
        boxes: &BOXES,
        incumbent: &incumbent,
    };
    let mut evaluations = spent;
    let (screened, cancelled) = driver.screen(&mut evaluations);
    Screening {
        ranked: screened.iter().map(|sample| sample.draw).collect(),
        evaluations,
        cancelled,
        reports: reports.into_inner(),
    }
}

/// Fails when the local cadence changes (a draw then has angles no table row holds),
/// when equal scores are not ranked by draw number, or the lanes change the ranking.
#[test]
fn every_third_draw_is_local_and_equal_scores_keep_the_draw_order() {
    let scores = [2.0, 1.0, 2.0, 1.0, 3.0, 1.0, 2.0, 0.0].map(Some);
    let serial = Keyed::new(scores, None);
    let one = screen(&serial, None, 1, 0);
    assert_eq!(
        *serial.asked.lock().expect("not poisoned"),
        [0, 1, 2, 3, 4, 5, 6, 7],
        "one lane scores the draws in order"
    );
    assert_eq!(one.ranked, [7, 1, 3, 5, 0, 2, 6, 4]);
    assert_eq!(one.evaluations, 8);
    assert!(!one.cancelled);
    let expected: Vec<_> = (1..=8).map(|n| (n, SearchStage::Screening)).collect();
    assert_eq!(one.reports, expected);

    let lanes = Keyed::new(scores, None);
    let four = screen(&lanes, None, 4, 0);
    assert_eq!(four.ranked, one.ranked);
    assert_eq!(four.evaluations, 8);
}

/// Fails when a rejected draw is not counted, a skipped draw is counted, or a skipped
/// draw reports progress.
#[test]
fn rejected_draws_cost_an_evaluation_and_skipped_draws_do_not() {
    let scores = [
        Some(3.0),
        None,
        Some(1.0),
        Some(0.0),
        Some(0.0),
        Some(0.0),
        Some(0.0),
        Some(0.0),
    ];
    let cancel = AtomicBool::new(false);
    let engine = Keyed::new(scores, Some((3, &cancel)));
    let run = screen(&engine, Some(&cancel), 1, 5);
    assert_eq!(*engine.asked.lock().expect("not poisoned"), [0, 1, 2]);
    assert_eq!(run.ranked, [2, 0], "draw 1 was rejected");
    assert_eq!(
        run.evaluations, 8,
        "5 spent before, two scored, one rejected"
    );
    assert!(run.cancelled);
    assert_eq!(
        run.reports,
        [6, 7, 8].map(|n| (n, SearchStage::Screening)),
        "one report for every draw that ran, none for a skipped one"
    );
}
