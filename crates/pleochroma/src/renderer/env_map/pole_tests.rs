//! One rule for the texels next to a pole. The sampler, the pdf lookup and the direction to
//! `(u, v)` map must give a lit texel the same ownership: a draw lands in the texel it was drawn
//! from, the pdf of the drawn direction equals the draw's own pdf, and nothing a lit texel owns
//! reads as zero except the points of a pole itself, which have no solid angle in both techniques.

use super::{EnvRotation, EnvironmentMap};

const HEIGHT: usize = 8_192;

/// A `width x HEIGHT` map in which only the texels of row `row` (and column `column` if given)
/// are lit.
fn lit_map(width: usize, row: usize, column: Option<usize>) -> EnvironmentMap {
    let pixels = (0..HEIGHT * width)
        .map(|i| {
            let lit = i / width == row && column.is_none_or(|c| i % width == c);
            if lit { [1.0, 1.0, 1.0] } else { [0.0; 3] }
        })
        .collect();
    EnvironmentMap::from_rgb(width, HEIGHT, pixels).expect("a self-consistent map")
}

/// The row that owns `v`: the rule every consumer applies (`Distribution2D::pdf`, the bilinear
/// cell), where `v == 1.0` (a direction at the south pole rounds there) belongs to the last row.
fn row_of(v: f32) -> usize {
    crate::cast::f32_to_usize(v * HEIGHT as f32).min(HEIGHT - 1)
}

/// The sample at `(u0, u1)` and the pdf the lookup gives its direction, which must agree.
fn sample_and_lookup(map: &EnvironmentMap, u0: f32, u1: f32) -> (glam::Vec3, f32, f32) {
    let (dir, rgb, pdf_sampled) = map.sample(u0, u1);
    assert!(rgb[0] > 0.0, "the draw reads a lit texel (u1 = {u1})");
    (dir, pdf_sampled, map.pdf(dir))
}

fn assert_reciprocal(pdf_sampled: f32, pdf_lookup: f32, what: &str) {
    assert!(
        pdf_sampled > 0.0 && pdf_lookup > 0.0,
        "{what}: {pdf_sampled} / {pdf_lookup}"
    );
    assert!(
        (pdf_lookup - pdf_sampled).abs() / pdf_lookup < 1e-4,
        "{what}: sampled pdf {pdf_sampled} vs looked-up pdf {pdf_lookup}"
    );
}

/// A 1 x 8192 map with only row 1 lit and a draw at theta about 0.000399 rad (`u1 = 0.0405`):
/// the direction is priced (`pdf > 0`), the looked-up pdf is the draw's pdf, and the direction
/// maps back into row 1. The lookup that mistook this direction for row 0 (an `acos` of a
/// rounded cosine) gave pdf 0 here and lost the lit texel.
#[test]
fn a_lit_texel_beside_the_north_pole_is_priced_and_found_by_the_one_lookup_rule() {
    let map = lit_map(1, 1, None);
    let (dir, sampled, lookup) = sample_and_lookup(&map, 0.5, 0.0405);
    let theta = dir.x.hypot(dir.z).atan2(dir.y);
    assert!(
        (theta - 0.000_399).abs() < 2e-6,
        "the counterexample's polar angle: {theta}"
    );
    assert_reciprocal(sampled, lookup, "row 1 beside the north pole");
    let (_, v) = EnvironmentMap::direction_to_uv(dir);
    assert_eq!(
        row_of(v),
        1,
        "direction_to_uv finds the texel the draw came from: v = {v}"
    );
    assert!(
        map.radiance_rgb_nearest(dir)[0] > 0.0,
        "the nearest-texel read is the lit texel"
    );
}

/// Both poles, and a map turned about the vertical: every draw of the first and of the last row
/// is priced by the same lookup (the pdf is turn invariant, the rotated lookup finds it), and
/// lands in its own row.
#[test]
fn the_texels_of_both_poles_give_the_same_pdf_when_sampled_and_when_looked_up() {
    let turn = EnvRotation::from_yaw(0.7);
    for row in [0, HEIGHT - 1] {
        let map = lit_map(4, row, None);
        for u1 in [0.1_f32, 0.3, 0.6, 0.9] {
            let (dir, sampled, lookup) = sample_and_lookup(&map, 0.4, u1);
            assert_reciprocal(sampled, lookup, &format!("row {row}, u1 {u1}"));
            let (_, v) = EnvironmentMap::direction_to_uv(dir);
            assert_eq!(row_of(v), row, "row {row}, u1 {u1}: v = {v}");

            let (world, _, sampled_turned) = map.sample_rotated(0.4, u1, turn);
            assert_reciprocal(
                sampled_turned,
                map.pdf_rotated(world, turn),
                "the turned map",
            );
        }
    }
}

/// The exact endpoints: the first draw of the north row and the last draw of the south row sit on
/// a pole, which has no solid angle. The sampler and the pdf lookup both give it the density 0
/// (the one rule), the direction maps back into its own row, and the draw next to it is priced.
#[test]
fn the_exact_pole_has_density_zero_in_the_sampler_and_in_the_lookup() {
    let north = lit_map(4, 0, None);
    let (dir, _, sampled) = north.sample(0.5, 0.0);
    assert_eq!(dir.y, 1.0, "u1 = 0 draws the north pole");
    assert_eq!(sampled, 0.0);
    assert_eq!(north.pdf(dir), 0.0);
    assert_eq!(row_of(EnvironmentMap::direction_to_uv(dir).1), 0);

    let south = lit_map(4, HEIGHT - 1, None);
    let (dir, _, sampled) = south.sample(0.5, 0.999_999_94);
    assert_eq!(
        sampled, 0.0,
        "the last draw of the south row is within 1e-6 of the pole"
    );
    assert_eq!(south.pdf(dir), 0.0);
    assert_eq!(row_of(EnvironmentMap::direction_to_uv(dir).1), HEIGHT - 1);
}

/// The seam in `u`: with only the last column of row 1 lit, draws near `u0 = 0` and `u0 = 1` of
/// that column are priced by the lookup and map back into the column (`u` in `[0.75, 1)`).
#[test]
fn a_lit_column_at_the_seam_is_found_by_the_lookup_that_priced_it() {
    let map = lit_map(4, 1, Some(3));
    for u0 in [0.001_f32, 0.5, 0.999] {
        let (dir, sampled, lookup) = sample_and_lookup(&map, u0, 0.5);
        assert_reciprocal(sampled, lookup, &format!("seam column, u0 {u0}"));
        let (u, v) = EnvironmentMap::direction_to_uv(dir);
        assert!((0.75..1.0).contains(&u), "u0 {u0}: u = {u}");
        assert_eq!(row_of(v), 1);
    }
}
