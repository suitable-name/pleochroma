//! The three figures a view shows for comparison reach no score and no rank.

use super::{ObjectiveComponents, ObjectiveWeights, pose_components};
use crate::explore::TableUpFigures;
use pleochroma::{color::metrics::GemOpticalMetrics, observation::ObservationStatus};

/// The values of Fire not judged, Mean color spread and Rock difference of one variant.
type Diagnostics = (Option<f32>, Option<f32>, Option<f32>);

/// A measured pose with these windowing, extinction and brilliance figures.
const fn pose(
    [windowing_pct, extinction_pct, brilliance_pct]: [f32; 3],
    (fire_unpaired_pct, fire_spread_deg, rock_difference): Diagnostics,
) -> GemOpticalMetrics {
    GemOpticalMetrics {
        brilliance_pct,
        fire_index: 3.0,
        scintillation_pct: 40.0,
        windowing_pct,
        extinction_pct,
        doubling_arcmin: 0.0,
        aset: None,
        measured: true,
        fire_and_scintillation_measured: true,
        fire_measured: true,
        fire_unpaired_pct,
        fire_spread_deg,
        rock_difference,
        status: Some(ObservationStatus::Measured),
        active_energy: None,
        budget: None,
        appearance: None,
        ladder: None,
    }
}

/// Four candidates. The second and the third share every scored figure, so they tie.
const FIGURES: [[f32; 3]; 4] = [
    [20.0, 30.0, 50.0],
    [10.0, 20.0, 60.0],
    [10.0, 20.0, 60.0],
    [5.0, 10.0, 80.0],
];

/// What one set of candidates scores as: every component and loss, bit for bit, and the order
/// of the candidates from the lowest loss, ties in the order given.
fn rated(candidates: &[GemOpticalMetrics; 4]) -> (Vec<[u32; 6]>, Vec<usize>) {
    let weights = ObjectiveWeights {
        yield_weight: 0.5,
        tone_weight: 0.5,
        ..ObjectiveWeights::default()
    };
    let losses = |components: &ObjectiveComponents| {
        [
            components.windowing_pct,
            components.extinction_pct,
            components.tilt_brilliance_pct,
            weights.score(components),
            weights.score_with_yield(components, 40.0),
            weights.score_with_tone(components, 40.0, 30.0),
        ]
    };
    let scores = candidates
        .each_ref()
        .map(|metrics| losses(&pose_components(metrics)));
    let mut order: Vec<usize> = (0..scores.len()).collect();
    order.sort_by(|&left, &right| scores[left][3].total_cmp(&scores[right][3]));
    (scores.map(|row| row.map(f32::to_bits)).to_vec(), order)
}

/// Fails when the optimizer's components, a loss, the order or a tie follows Fire not
/// judged, Mean color spread or Rock difference, or when Design Paths keeps one of them in the
/// figures it rates a path by.
///
/// By hand, the losses fall with the index of [`FIGURES`]: windowing and extinction drop and
/// brilliance rises from the first to the second and from the third to the fourth, so the
/// order is 3, 1, 2, 0, with 1 and 2 an exact tie in their given order.
#[test]
fn diagnostics_never_rank_candidates() {
    let none: Diagnostics = (None, None, None);
    let zero: Diagnostics = (Some(0.0), Some(0.0), Some(0.0));
    let high: Diagnostics = (Some(100.0), Some(90.0), Some(100.0));
    let low: Diagnostics = (Some(1.0), Some(0.01), Some(1.0));
    let build = |diagnostics: [Diagnostics; 4]| {
        std::array::from_fn(|at| pose(FIGURES[at], diagnostics[at]))
    };
    let plain: [GemOpticalMetrics; 4] = build([none; 4]);
    let expected = rated(&plain);
    assert_eq!(expected.1, [3, 1, 2, 0]);
    assert_eq!(expected.0[1], expected.0[2], "the tie");

    // Values that would reorder the candidates and break the tie if any score read them.
    for diagnostics in [
        [zero; 4],
        [high, low, high, low],
        [low, high, low, high],
        [none, zero, high, low],
    ] {
        let varied = build(diagnostics);
        assert_eq!(rated(&varied), expected, "{diagnostics:?}");
        for (before, after) in plain.into_iter().zip(varied) {
            assert_eq!(
                TableUpFigures::from(after),
                TableUpFigures::from(before),
                "{diagnostics:?}"
            );
        }
    }

    // The control: a figure that is scored moves the loss, the order and the path's figures.
    let mut moved = plain;
    moved[2].extinction_pct = 0.0;
    moved[2].windowing_pct = 0.0;
    moved[2].brilliance_pct = 100.0;
    assert_eq!(rated(&moved).1, [2, 3, 1, 0]);
    assert_ne!(
        TableUpFigures::from(moved[2]),
        TableUpFigures::from(plain[2])
    );
}
