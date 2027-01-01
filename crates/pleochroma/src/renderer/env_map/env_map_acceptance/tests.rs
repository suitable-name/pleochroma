//! The blurred copy against totals in solid angle worked out from the texels, and against the
//! symmetries of the sphere.

use std::f64::consts::PI;

use super::*;

/// A grey map of `width` x `height` with the radiance `value(column, row)`.
fn map(width: usize, height: usize, value: impl Fn(usize, usize) -> f32) -> EnvironmentMap {
    let pixels = (0..height)
        .flat_map(|y| (0..width).map(move |x| (x, y)))
        .map(|(x, y)| [value(x, y); 3])
        .collect();
    EnvironmentMap::from_rgb(width, height, pixels).expect("a full buffer")
}

/// The solid angle of one texel of row `y` of an equirectangular grid.
fn solid(width: usize, height: usize, y: usize) -> f64 {
    let edge = |row: usize| (PI * row as f64 / height as f64).cos();
    2.0 * PI / width as f64 * (edge(y) - edge(y + 1))
}

/// The radiance times solid angle of the first `rows` rows of a grid of `values`.
fn total(values: &[f32], width: usize, height: usize, rows: usize) -> f64 {
    values
        .chunks_exact(width)
        .take(rows)
        .enumerate()
        .map(|(y, row)| {
            let sum: f64 = row.iter().map(|&value| f64::from(value)).sum();
            sum * solid(width, height, y)
        })
        .sum()
}

fn near(value: f64, expected: f64, relative: f64, what: &str) {
    assert!(
        (value - expected).abs() <= relative * expected.abs(),
        "{what}: {value} against {expected}"
    );
}

/// Fails when a texel of the copy is not the mean over its cone (a uniform map reads
/// another value somewhere, the poles included) or the paper is not the cosine-weighted mean.
///
/// The luminance of (0.5, 0.25, 1.0) is `0.1063 + 0.1788 + 0.0722 = 0.3573`. The height of 9
/// puts a row across the horizon.
#[test]
fn a_uniform_map_stays_uniform() {
    let uniform = EnvironmentMap::uniform(16, 9, [0.5, 0.25, 1.0]);
    let copy = uniform.acceptance_luminance();
    assert_eq!(copy.texels().len(), 360 * 180);
    for &texel in copy.texels() {
        near(f64::from(texel), 0.3573, 1.0e-3, "texel");
    }
    near(f64::from(copy.paper()), 0.3573, 1.0e-3, "paper");

    let black = EnvironmentMap::uniform(8, 4, [0.0; 3]);
    let copy = black.acceptance_luminance();
    assert!(copy.texels().iter().all(|&texel| texel == 0.0));
    assert_eq!(copy.paper().to_bits(), 0.0_f32.to_bits());
}

/// Fails when the cone keeps the total but does not leave a uniform map uniform (the rows next
/// to the poles differ first), or balancing the rows loses light at a pole or at the seam.
#[test]
fn the_balanced_cone_keeps_both_a_uniform_map_and_the_total() {
    let rgb = [0.5, 0.25, 1.0];
    let luminance = f64::from(texel_luminance(rgb));
    let uniform = EnvironmentMap::uniform(16, 9, rgb);
    for &texel in uniform.acceptance_luminance().texels() {
        near(f64::from(texel), luminance, 1.0e-6, "uniform texel");
    }

    let bright = f64::from(texel_luminance([100.0; 3]));
    for (name, column, row) in [("north pole", 5, 0), ("south pole", 7, 31), ("seam", 0, 16)] {
        let map = map(
            64,
            32,
            |x, y| {
                if (x, y) == (column, row) { 100.0 } else { 0.0 }
            },
        );
        let expected = bright * solid(64, 32, row);
        let found = total(map.acceptance_luminance().texels(), 360, 180, 180);
        near(found, expected, 1.0e-6, name);
    }
}

/// Fails when the resampling or the cone adds or removes light, at the north and the
/// south pole, on both sides of the seam, on the horizon row of an odd height and on an uneven
/// map.
///
/// The total of a map is the sum of radiance times the solid angle of its texel.
#[test]
fn the_copy_keeps_the_total_of_the_map() {
    let lit = |column: usize, row: usize| {
        move |x: usize, y: usize| if (x, y) == (column, row) { 100.0 } else { 0.0 }
    };
    let cases = [
        ("north pole", map(64, 32, lit(5, 0)), 64, 32),
        ("south pole", map(64, 32, lit(7, 31)), 64, 32),
        ("east of the seam", map(64, 32, lit(0, 16)), 64, 32),
        ("west of the seam", map(64, 32, lit(63, 16)), 64, 32),
        ("horizon of an odd height", map(64, 33, lit(10, 16)), 64, 33),
        (
            "uneven",
            map(32, 17, |x, y| ((x * 5 + y * 3) % 7) as f32),
            32,
            17,
        ),
    ];
    for (name, map, width, height) in cases {
        let source: Vec<f32> = map.texels().iter().map(|texel| texel[0]).collect();
        let expected = total(&source, width, height, height);
        assert!(expected > 0.0, "{name}");
        let copy = map.acceptance_luminance();
        let found = total(copy.texels(), 360, 180, 180);
        near(found, expected, 0.005, name);
    }
}

/// Fails when the cone stops at the seam of the map or at a pole.
///
/// A texel 32 columns of 64 further on is the same source half a turn away, so the copy just
/// west of the seam reads what the copy reads 180 columns further on. A texel at the north pole
/// is seen from across the pole, and 10 degrees from the pole on the other side it is not.
#[test]
fn the_cone_reaches_across_the_seam_and_the_pole() {
    let lit = |column: usize, row: usize| {
        map(
            64,
            32,
            move |x, y| {
                if (x, y) == (column, row) { 100.0 } else { 0.0 }
            },
        )
    };
    let (seam, middle) = (lit(0, 16), lit(32, 16));
    let (seam, middle) = (seam.acceptance_luminance(), middle.acceptance_luminance());
    // Row 92 lies at 92.5 degrees from the zenith, inside the rows of the texel.
    let west = seam.texels()[92 * 360 + 359];
    let same = middle.texels()[92 * 360 + 179];
    assert!(west > 1.0, "{west}");
    near(f64::from(west), f64::from(same), 1.0e-4, "across the seam");

    // Only the part of the texel near the pole reaches across it, so it is brighter.
    let pole = map(64, 32, |x, y| if (x, y) == (0, 0) { 1000.0 } else { 0.0 });
    let pole = pole.acceptance_luminance();
    assert!(pole.texels()[180] > 1.0, "{}", pole.texels()[180]);
    assert_eq!(pole.texels()[10 * 360 + 180].to_bits(), 0.0_f32.to_bits());
}

/// Fails when the row across the horizon of an odd height counts wholly for one half.
///
/// Only that row is lit, so the sphere is mirrored at the horizon: the two rows of the copy at
/// the horizon are equal and the upper half holds half of the light.
#[test]
fn the_horizon_row_of_an_odd_height_is_split_in_two() {
    let band = map(8, 33, |_, y| if y == 16 { 10.0 } else { 0.0 });
    let copy = band.acceptance_luminance();
    let (above, below) = (copy.texels()[89 * 360], copy.texels()[90 * 360]);
    assert!(above > 1.0, "{above}");
    near(f64::from(above), f64::from(below), 1.0e-4, "mirrored rows");
    let all = total(copy.texels(), 360, 180, 180);
    let upper = total(copy.texels(), 360, 180, 90);
    near(upper, 0.5 * all, 1.0e-4, "upper half");
    assert!(copy.paper() > 0.0);
}

/// Fails when the copy is rebuilt at every call, or a clone of the map builds its own
/// copy after the first one.
#[test]
fn the_copy_is_built_once_and_shared_with_clones() {
    let map = EnvironmentMap::uniform(8, 4, [1.0; 3]);
    let first = std::sync::Arc::clone(map.acceptance_luminance());
    assert!(std::sync::Arc::ptr_eq(&first, map.acceptance_luminance()));
    let clone = map.clone();
    assert!(std::sync::Arc::ptr_eq(
        map.acceptance_luminance(),
        clone.acceptance_luminance()
    ));
}
