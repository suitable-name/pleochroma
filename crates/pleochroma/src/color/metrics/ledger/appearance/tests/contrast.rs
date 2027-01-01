//! Lightness and Contrast: on grids whose pairs are counted by hand.

use super::super::contrast::{contrast, lightness, neighbor_pairs};

/// The grid of `n` x `n` cells with the lightness `value(column, row)`.
fn grid_of(n: u16, value: impl Fn(u16, u16) -> Option<f32>) -> Vec<Option<f32>> {
    let value = &value;
    (0..n)
        .flat_map(|j| (0..n).map(move |i| value(i, j)))
        .collect()
}

/// 1 and 0 alternating as `parity` is even or odd.
fn checker(parity: u16) -> f32 {
    f32::from(1 - parity % 2)
}

fn near(value: f32, expected: f64, tolerance: f64) {
    assert!(
        (f64::from(value) - expected).abs() <= tolerance,
        "{value} against {expected}"
    );
}

/// Fails when a pair across a miss or across the end of a row counts, a cell that is not
/// finite counts, a pair counts twice, or the scale or the cap is missing.
///
/// Four cells across, `.` off the stone:
///
/// ```text
/// 0.1  0.5  .     0.9
/// 0.2  .    0.4   .
/// 0.7  0.3  0.45  ..
/// .    .     0.6
/// ```
///
/// The pairs: 0.1-0.5, 0.1-0.2, 0.2-0.7, 0.4-0.45, 0.7-0.3 and 0.3-0.45, with the steps 0.4,
/// 0.1, 0.5, 0.05, 0.4 and 0.15, together 1.6 over 6 pairs. The 0.9 and the 0.6 have no
/// neighbor. So the figure is `100 x (4 / 48) x 1.6 / 6`; a row that wraps would add the step
/// from 0.9 to 0.2.
#[test]
fn contrast_uses_only_valid_neighbors() {
    let rows = [
        [Some(0.1), Some(0.5), None, Some(0.9)],
        [Some(0.2), None, Some(0.4), None],
        [Some(0.7), Some(0.3), Some(0.45), None],
        [None, None, None, Some(0.6)],
    ];
    let mut cells: Vec<Option<f32>> = rows.into_iter().flatten().collect();
    let expected = 100.0 * (4.0 / 48.0) * 1.6 / 6.0;
    assert_eq!(neighbor_pairs(4, &cells).count(), 6);
    near(contrast(4, &cells), expected, 1.0e-5);
    // A cell that is not finite is like a miss.
    cells[2] = Some(f32::NAN);
    assert_eq!(neighbor_pairs(4, &cells).count(), 6);
    near(contrast(4, &cells), expected, 1.0e-5);

    let empty = grid_of(4, |_, _| None);
    let single = grid_of(4, |i, j| (i == 2 && j == 1).then_some(0.5));
    near(contrast(4, &empty), 0.0, 0.0);
    near(contrast(4, &single), 0.0, 0.0);
    near(contrast(0, &[]), 0.0, 0.0);
    // Twice the grid of the scale: a checkerboard would read 200.
    let fine = grid_of(96, |i, j| Some(checker(i + j)));
    near(contrast(96, &fine), 100.0, 0.0);
}

/// Fails when the mean is taken over another number of pairs or a uniform face has a
/// Contrast.
///
/// At 48 across a checkerboard of 0 and 1 has the step 1 in every pair. A face whose left half
/// is 0 and right half 1 has one unlike pair in each of the 48 rows, among `2 x 48 x 47` pairs.
#[test]
fn contrast_of_known_patterns() {
    near(contrast(48, &grid_of(48, |_, _| Some(0.5))), 0.0, 0.0);
    let board = grid_of(48, |i, j| Some(checker(i + j)));
    near(contrast(48, &board), 100.0, 0.0);
    let halves = grid_of(48, |i, _| Some(if i < 24 { 0.0 } else { 1.0 }));
    near(
        contrast(48, &halves),
        100.0 * 48.0 / (2.0 * 48.0 * 47.0),
        1.0e-6,
    );
}

/// Fails when the figure of one face depends on the grid as the mean step does.
///
/// A checkerboard of 6 x 6 patches: 5 boundaries of `n` pairs across and 5 down, `10 n` unlike
/// pairs among `2 n (n - 1)`, a mean step of `5 / (n - 1)`. Scaled by `n / 48` it is 10.870 at
/// 24 and 10.638 at 48; unscaled it would be 21.74 and 10.64.
#[test]
fn contrast_keeps_its_scale_across_grids() {
    let figure = |n: u16| {
        let cells = grid_of(n, |i, j| Some(checker(i * 6 / n + j * 6 / n)));
        let side = usize::from(n);
        assert_eq!(neighbor_pairs(n, &cells).count(), 2 * side * (side - 1));
        contrast(n, &cells)
    };
    let (coarse, fine) = (figure(24), figure(48));
    near(coarse, 100.0 * 0.5 * 5.0 / 23.0, 1.0e-5);
    near(fine, 100.0 * 5.0 / 47.0, 1.0e-5);
    assert!((coarse - fine).abs() < 0.5, "{coarse} against {fine}");
}

/// Fails when the lightness is not the CIE function over 100, above or below its break at
/// 0.008856, or brightness above white is not white.
///
/// `116 x 0.18^(1/3) - 16 = 49.4961`; below the break `903.3 x 0.008 = 7.2264`, above it
/// `116 x 0.01^(1/3) - 16 = 8.9914`.
#[test]
fn lightness_of_eighteen_percent_is_about_fifty() {
    near(lightness(0.18), 0.494_961, 1.0e-6);
    near(lightness(0.008), 0.072_264, 1.0e-6);
    near(lightness(0.01), 0.089_914, 1.0e-6);
    near(lightness(0.0), 0.0, 1.0e-6);
    near(lightness(1.0), 1.0, 1.0e-6);
    near(lightness(2.5), 1.0, 1.0e-6);
    assert!(lightness(f32::NAN).is_nan());
}
