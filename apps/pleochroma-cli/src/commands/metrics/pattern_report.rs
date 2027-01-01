//! `metrics --pattern`: the pattern figures of the stone, by region, for the calibration sessions.
//!
//! The figures are those of `pleochroma::color::metrics::pattern_figures` on one stack of the rock
//! request (grid 64, 13 poses). The report adds the dark pocket, the windowing at small tilts
//! (5, 10, 15 and 20 degrees), the lightness of the regions and the model version of the
//! pattern. All of it is measured under the standard (the grading tray) whatever `--lighting`
//! says.
//!
//! The region figures are printed for two grids: the rock grid and the same grid shifted by half
//! a cell (`PatternRequest::second_grid`), so the sampling noise of each figure can be read off
//! the difference. The second grid's columns carry the prefix `pattern_grid2_` and are the
//! constants [`GRID2_CENTER_KEYS`], [`GRID2_MID_KEYS`], [`GRID2_RIM_KEYS`] and [`GRID2_FACE_KEYS`].
//!
//! The second grid prints no dark pocket and no lightness. `--precision` pairs both
//! ([`PatternReport::others`]): the dark pocket on the rock grid and on the screening grid a
//! search reads it from, the lightness on its own grid, each against the same grid shifted by
//! half a cell.

use super::{
    Figure,
    precision::{ABSENT, NOT_MEASURED, Pair, pattern_pair},
    stone::ScoredStone,
};
use crate::outcome::CliError;
use pleochroma::color::metrics::{
    PATTERN_MODEL_VERSION, PatternRequest, PatternStack, REGION_LIGHTNESS_GRID, RegionFigures,
    canonical_environment, dark_pocket_pct, evaluate_pattern_stack_finished,
    evaluate_region_lightness_finished, evaluate_region_lightness_shifted_finished,
    evaluate_tilt_window_finished_threaded, pattern_figures, small_tilt_windowing,
};
use pleochroma_cut_core::explore::{DARK_POCKET_MIN_POSES, dark_pocket_min_poses_for};
use std::sync::atomic::AtomicBool;

/// The heading of the figures that belong to the whole face and not to one region.
const GROUP_FACE_WIDE: &str = "Pattern, face-wide";

/// The heading of the windowing at small tilts and the model version.
const GROUP_SMALL_TILT: &str = "Pattern, small tilts and model version";

/// The heading of the lightness of the regions.
const GROUP_LIGHTNESS: &str = "Region lightness (L*)";

/// The keys of the lightness of the center, the mid ring and the rim, in that order.
const LIGHTNESS_KEYS: [&str; 3] = [
    "pattern_center_lightness",
    "pattern_mid_lightness",
    "pattern_rim_lightness",
];

/// The heading of the center region.
const GROUP_CENTER: &str = "Pattern, center";

/// The heading of the mid ring.
const GROUP_MID: &str = "Pattern, mid ring";

/// The heading of the rim ring.
const GROUP_RIM: &str = "Pattern, rim";

/// The heading of the whole face.
const GROUP_FACE: &str = "Pattern, whole face";

/// The heading of the second grid's center region.
///
/// The four `GROUP_GRID2_*` headings and the four `GRID2_*_KEYS` tables are the second grid's
/// columns: delete them, `second_grid_rows` and the grid-2 tests to drop the second grid.
const GROUP_GRID2_CENTER: &str = "Second grid, shifted by half a cell (calibration): center";

/// The heading of the second grid's mid ring.
const GROUP_GRID2_MID: &str = "Second grid, shifted by half a cell (calibration): mid ring";

/// The heading of the second grid's rim ring.
const GROUP_GRID2_RIM: &str = "Second grid, shifted by half a cell (calibration): rim";

/// The heading of the second grid's whole face.
const GROUP_GRID2_FACE: &str = "Second grid, shifted by half a cell (calibration): whole face";

/// The widest tilt traced for the small-tilt windowing: the windowing is read at 5, 10, 15 and 20
/// degrees, so a window of 20 degrees holds all four.
const SMALL_TILT_TRACE_DEG: u16 = 20;

/// The number of figures printed for one region.
const REGION_ROWS: usize = 14;

/// The keys of one region's figures, in print order: the region's name goes into each key.
macro_rules! region_keys {
    ($prefix:literal, $region:literal) => {
        [
            concat!($prefix, $region, "_lit_pct"),
            concat!($prefix, $region, "_observer_pct"),
            concat!($prefix, $region, "_dark_pct"),
            concat!($prefix, $region, "_zone_high_pct"),
            concat!($prefix, $region, "_zone_low_pct"),
            concat!($prefix, $region, "_zone_overhead_pct"),
            concat!($prefix, $region, "_light_mix"),
            concat!($prefix, $region, "_static_pct"),
            concat!($prefix, $region, "_flip_pct"),
            concat!($prefix, $region, "_grain_pct"),
            concat!($prefix, $region, "_edge_pct"),
            concat!($prefix, $region, "_direction_spread_deg"),
            concat!($prefix, $region, "_virtual_facets"),
            concat!($prefix, $region, "_overhead_contrast"),
        ]
    };
}

/// The keys of the center region.
const CENTER_KEYS: [&str; REGION_ROWS] = region_keys!("pattern_", "center");

/// The keys of the mid ring.
const MID_KEYS: [&str; REGION_ROWS] = region_keys!("pattern_", "mid");

/// The keys of the rim ring.
const RIM_KEYS: [&str; REGION_ROWS] = region_keys!("pattern_", "rim");

/// The keys of the whole face.
const FACE_KEYS: [&str; REGION_ROWS] = region_keys!("pattern_", "face");

/// The keys of the second grid's center region.
const GRID2_CENTER_KEYS: [&str; REGION_ROWS] = region_keys!("pattern_grid2_", "center");

/// The keys of the second grid's mid ring.
const GRID2_MID_KEYS: [&str; REGION_ROWS] = region_keys!("pattern_grid2_", "mid");

/// The keys of the second grid's rim ring.
const GRID2_RIM_KEYS: [&str; REGION_ROWS] = region_keys!("pattern_grid2_", "rim");

/// The keys of the second grid's whole face.
const GRID2_FACE_KEYS: [&str; REGION_ROWS] = region_keys!("pattern_grid2_", "face");

/// The figures of one region, labelled as the app's Paths texts label them.
fn region_rows(
    group: &'static str,
    keys: &[&'static str; REGION_ROWS],
    region: &RegionFigures,
) -> [Figure; REGION_ROWS] {
    let facets = usize::try_from(region.virtual_facets).unwrap_or(usize::MAX);
    [
        Figure::percent(group, keys[0], "Bright", Some(f64::from(region.lit_pct))),
        Figure::percent(
            group,
            keys[1],
            "Viewer's reflection",
            Some(f64::from(region.observer_pct)),
        ),
        Figure::percent(group, keys[2], "Dark", Some(f64::from(region.dark_pct))),
        Figure::percent(
            group,
            keys[3],
            "High light",
            Some(f64::from(region.zone_pct[0])),
        ),
        Figure::percent(
            group,
            keys[4],
            "Low light",
            Some(f64::from(region.zone_pct[1])),
        ),
        Figure::percent(
            group,
            keys[5],
            "Overhead",
            Some(f64::from(region.zone_pct[2])),
        ),
        Figure::plain(
            group,
            keys[6],
            "Light mix (0 to 100)",
            Some(f64::from(region.zone_evenness * 100.0)),
        ),
        Figure::percent(
            group,
            keys[7],
            "Static area",
            Some(f64::from(region.static_pct)),
        ),
        Figure::percent(
            group,
            keys[8],
            "Flashes when rocked",
            Some(f64::from(region.flip_pct)),
        ),
        Figure::percent(
            group,
            keys[9],
            "Pattern size",
            Some(f64::from(region.grain_pct)),
        ),
        Figure::percent(group, keys[10], "Sparkle", Some(f64::from(region.edge_pct))),
        Figure::plain(
            group,
            keys[11],
            "Direction spread, deg",
            Some(f64::from(region.direction_spread_deg)),
        ),
        Figure::count(group, keys[12], "Virtual facets", facets),
        Figure::plain(
            group,
            keys[13],
            "Overhead contrast",
            Some(f64::from(region.overhead_contrast)),
        ),
    ]
}

/// The lightness (L*) of the center, the mid ring and the rim, each `None` when it was not traced
/// (a material that does not absorb light has no tone to read).
fn lightness_figures(readings: Option<[f32; 3]>) -> [Figure; 3] {
    let at = |index: usize| readings.map(|values| f64::from(values[index]));
    [
        Figure::plain(GROUP_LIGHTNESS, LIGHTNESS_KEYS[0], "Center", at(0)),
        Figure::plain(GROUP_LIGHTNESS, LIGHTNESS_KEYS[1], "Mid ring", at(1)),
        Figure::plain(GROUP_LIGHTNESS, LIGHTNESS_KEYS[2], "Rim", at(2)),
    ]
}

/// The windowing at 5, 10, 15 and 20 degrees of tilt, each `None` when it was not traced.
fn small_tilt_figures(readings: Option<[f32; 4]>) -> [Figure; 4] {
    let at = |index: usize| readings.map(|values| f64::from(values[index]));
    [
        Figure::percent(
            GROUP_SMALL_TILT,
            "pattern_window_tilt_5_pct",
            "Windowing at 5 deg of tilt",
            at(0),
        ),
        Figure::percent(
            GROUP_SMALL_TILT,
            "pattern_window_tilt_10_pct",
            "Windowing at 10 deg of tilt",
            at(1),
        ),
        Figure::percent(
            GROUP_SMALL_TILT,
            "pattern_window_tilt_15_pct",
            "Windowing at 15 deg of tilt",
            at(2),
        ),
        Figure::percent(
            GROUP_SMALL_TILT,
            "pattern_window_tilt_20_pct",
            "Windowing at 20 deg of tilt",
            at(3),
        ),
    ]
}

/// What `--pattern` measures.
pub(super) struct PatternReport {
    /// The columns of the report, in print order.
    pub(super) figures: Vec<Figure>,
    /// The comparisons of the two grids the columns have no pair for; empty unless asked.
    pub(super) others: Vec<Pair>,
}

/// The stack of `request` on `stone`.
fn stack_of(stone: &ScoredStone, request: &PatternRequest) -> Result<PatternStack, CliError> {
    evaluate_pattern_stack_finished(stone.finished(), &stone.gem, request, None, &|| false)
        .ok_or_else(|| CliError::design("the pattern of the stone could not be traced"))
}

/// Measures the pattern figures of `stone` under the standard; with `paired` also the
/// comparisons of [`PatternReport::others`].
///
/// # Errors
///
/// [`CliError`] when the pattern cannot be traced (the trace only stops when it is cancelled,
/// which the command never does, so this is a safety net).
pub(super) fn of_stone(stone: &ScoredStone, paired: bool) -> Result<PatternReport, CliError> {
    let gem = &stone.gem;
    let environment = canonical_environment();
    let never = || false;
    let stack = stack_of(stone, &PatternRequest::rock())?;
    let figures = pattern_figures(&stack);
    let second = stack_of(stone, &PatternRequest::second_grid())?;
    let finished = stone.finished();
    let window = evaluate_tilt_window_finished_threaded(
        finished,
        gem,
        None,
        SMALL_TILT_TRACE_DEG,
        &AtomicBool::new(false),
    );
    let small_tilt = window.and_then(|traced| small_tilt_windowing(&traced));
    let lightness = if gem.absorbs() {
        evaluate_region_lightness_finished(finished, gem, environment, None, &never)
    } else {
        None
    };

    let mut all = Vec::from(region_rows(GROUP_CENTER, &CENTER_KEYS, &figures.center));
    all.extend(region_rows(GROUP_MID, &MID_KEYS, &figures.mid));
    all.extend(region_rows(GROUP_RIM, &RIM_KEYS, &figures.rim));
    all.extend(region_rows(GROUP_FACE, &FACE_KEYS, &figures.face));
    all.push(Figure::percent(
        GROUP_FACE_WIDE,
        "pattern_dark_pocket_pct",
        "Dark pocket",
        Some(f64::from(dark_pocket_pct(&stack, DARK_POCKET_MIN_POSES))),
    ));
    all.extend(lightness_figures(lightness));
    all.extend(small_tilt_figures(small_tilt));
    all.push(Figure::count(
        GROUP_SMALL_TILT,
        "pattern_model_version",
        "Pattern model version",
        usize::try_from(PATTERN_MODEL_VERSION).unwrap_or(usize::MAX),
    ));
    all.extend(second_grid_rows(&second));
    let others = if paired {
        other_pairs(stone, [&stack, &second], lightness)?
    } else {
        Vec::new()
    };
    Ok(PatternReport {
        figures: all,
        others,
    })
}

/// The dark pocket of two stacks of one request, the second on the shifted grid, each with the
/// pose count its request asks for.
fn pocket_pair([plain, shifted]: [&PatternStack; 2]) -> Pair {
    let pocket = |stack: &PatternStack| {
        let min_poses = dark_pocket_min_poses_for(stack.poses.len());
        Some(f64::from(dark_pocket_pct(stack, min_poses)))
    };
    pattern_pair(
        "pattern_dark_pocket_pct",
        "percent",
        plain.grid,
        [pocket(plain), pocket(shifted)],
        NOT_MEASURED,
    )
}

/// The pairs of the dark pocket and of the region lightness.
///
/// The dark pocket is read on the rock grid and on the screening grid, the lightness on its own
/// grid, each against the shifted grid. `rock` are the two stacks of the report and `lightness`
/// its readings.
fn other_pairs(
    stone: &ScoredStone,
    rock: [&PatternStack; 2],
    lightness: Option<[f32; 3]>,
) -> Result<Vec<Pair>, CliError> {
    let screening = PatternRequest::screening();
    let shifted_screening = PatternRequest {
        half_cell_shift: true,
        ..screening
    };
    let screened = [
        stack_of(stone, &screening)?,
        stack_of(stone, &shifted_screening)?,
    ];
    let mut pairs = vec![pocket_pair(rock), pocket_pair([&screened[0], &screened[1]])];
    // A material that absorbs no light has no tone to read.
    let colored = stone.gem.absorbs();
    let shifted = colored
        .then(|| {
            evaluate_region_lightness_shifted_finished(
                stone.finished(),
                &stone.gem,
                canonical_environment(),
                None,
                &|| false,
            )
        })
        .flatten();
    let missing = if colored { NOT_MEASURED } else { ABSENT };
    for (region, key) in LIGHTNESS_KEYS.iter().enumerate() {
        let values =
            [lightness, shifted].map(|readings| readings.map(|values| f64::from(values[region])));
        pairs.push(pattern_pair(
            key,
            "L*",
            REGION_LIGHTNESS_GRID,
            values,
            missing,
        ));
    }
    Ok(pairs)
}

/// The region figures of the second grid, under the `pattern_grid2_` keys.
fn second_grid_rows(stack: &PatternStack) -> Vec<Figure> {
    let figures = pattern_figures(stack);
    let mut rows = Vec::with_capacity(4 * REGION_ROWS);
    rows.extend(region_rows(
        GROUP_GRID2_CENTER,
        &GRID2_CENTER_KEYS,
        &figures.center,
    ));
    rows.extend(region_rows(GROUP_GRID2_MID, &GRID2_MID_KEYS, &figures.mid));
    rows.extend(region_rows(GROUP_GRID2_RIM, &GRID2_RIM_KEYS, &figures.rim));
    rows.extend(region_rows(
        GROUP_GRID2_FACE,
        &GRID2_FACE_KEYS,
        &figures.face,
    ));
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma::color::metrics::{CellState, PatternCell, PatternPose};
    use std::collections::BTreeSet;

    /// A 2 x 2 face of `poses` poses; the first cell is unlit in the first `dark` of them.
    fn stack(poses: usize, dark: usize) -> PatternStack {
        let cell = |state| PatternCell {
            state,
            zone: [0.0; 3],
            exit: None,
            path: None,
        };
        let poses = (0..poses)
            .map(|pose| {
                let first = if pose < dark {
                    CellState::Unlit
                } else {
                    CellState::Lit
                };
                PatternPose {
                    cells: [first, CellState::Lit, CellState::Lit, CellState::Lit]
                        .map(cell)
                        .to_vec(),
                }
            })
            .collect();
        PatternStack {
            grid: 2,
            region: vec![1; 4],
            poses,
        }
    }

    /// The dark pocket is read on each stack with the pose count of its request: 10 of 13
    /// and, for the 5 poses of a screening, ceil(10 x 5 / 13) = 4. One cell of four is 25 %.
    /// Fails when the screening stacks take the minimum of the rock stack or one grid is read
    /// twice.
    #[test]
    fn the_dark_pocket_pair_reads_both_grids_with_their_pose_count() {
        for (poses, dark, value) in [(13, 10, 25.0_f64), (13, 9, 0.0), (5, 4, 25.0), (5, 3, 0.0)] {
            let pair = pocket_pair([&stack(poses, dark), &stack(poses, 0)]);
            assert_eq!(
                (pair.value, pair.shifted, pair.abs_difference),
                (Some(value), Some(0.0), Some(value)),
                "{dark} of {poses}"
            );
        }
    }

    #[test]
    fn every_key_of_the_four_regions_is_distinct_and_starts_with_pattern() {
        let mut seen = BTreeSet::new();
        for keys in [
            CENTER_KEYS,
            MID_KEYS,
            RIM_KEYS,
            FACE_KEYS,
            GRID2_CENTER_KEYS,
            GRID2_MID_KEYS,
            GRID2_RIM_KEYS,
            GRID2_FACE_KEYS,
        ] {
            for key in keys {
                assert!(key.starts_with("pattern_"), "{key}");
                assert!(seen.insert(key), "{key} twice");
            }
        }
        assert_eq!(seen.len(), 8 * REGION_ROWS);
    }

    #[test]
    fn the_lightness_has_three_keys_and_is_empty_when_not_traced() {
        assert_eq!(
            LIGHTNESS_KEYS,
            [
                "pattern_center_lightness",
                "pattern_mid_lightness",
                "pattern_rim_lightness"
            ]
        );
        let none = lightness_figures(None);
        assert!(none.iter().all(|figure| figure.csv().is_empty()));
        assert!(none.iter().all(|figure| figure.json().is_null()));
        let traced = lightness_figures(Some([30.0, 40.0, 50.0]));
        assert_eq!(traced[2].key, "pattern_rim_lightness");
        assert_eq!(traced[2].value_text(), "50.00");
    }

    #[test]
    fn the_second_grid_keys_mirror_the_first_grids_in_count_and_order() {
        let pairs = [
            (CENTER_KEYS, GRID2_CENTER_KEYS),
            (MID_KEYS, GRID2_MID_KEYS),
            (RIM_KEYS, GRID2_RIM_KEYS),
            (FACE_KEYS, GRID2_FACE_KEYS),
        ];
        for (first, second) in pairs {
            for (one, two) in first.iter().zip(second) {
                assert!(two.starts_with("pattern_grid2_"), "{two}");
                assert_eq!(one.replacen("pattern_", "pattern_grid2_", 1), two);
            }
        }
        assert_eq!(GRID2_FACE_KEYS[0], "pattern_grid2_face_lit_pct");
    }

    #[test]
    fn a_region_prints_one_figure_per_key_in_its_own_group() {
        let region = RegionFigures {
            lit_pct: 40.0,
            zone_pct: [10.0, 20.0, 30.0],
            zone_evenness: 0.5,
            virtual_facets: 7,
            ..RegionFigures::default()
        };
        let rows = region_rows(GROUP_RIM, &RIM_KEYS, &region);
        assert_eq!(rows.len(), REGION_ROWS);
        for (row, key) in rows.iter().zip(RIM_KEYS) {
            assert_eq!(row.key, key);
            assert_eq!(row.group, GROUP_RIM);
        }
        assert_eq!(rows[0].value_text(), "40.00");
        assert_eq!(rows[5].value_text(), "30.00");
        assert_eq!(rows[6].value_text(), "50.00", "the light mix is 0 to 100");
        assert_eq!(rows[12].value_text(), "7");
    }

    #[test]
    fn the_small_tilt_figures_are_empty_when_they_were_not_traced() {
        let none = small_tilt_figures(None);
        assert!(none.iter().all(|figure| figure.csv().is_empty()));
        let traced = small_tilt_figures(Some([90.0, 80.0, 70.0, 60.0]));
        assert_eq!(traced[1].key, "pattern_window_tilt_10_pct");
        assert_eq!(traced[1].value_text(), "80.00");
    }
}
