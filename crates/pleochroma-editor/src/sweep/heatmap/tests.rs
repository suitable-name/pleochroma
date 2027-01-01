//! Tests for the two-tier sweep's heat map: the color scale, the blocks, the hatching, the
//! plateau outline, the pointer and the legend.

use super::*;

fn values(figures: &[f64]) -> Vec<CellFigure> {
    figures.iter().map(|&v| CellFigure::Value(v)).collect()
}

fn pixel(pixels: &Pixels, x: usize, y: usize) -> [u8; 3] {
    let at = (y * pixels.width + x) * 4;
    [pixels.rgba[at], pixels.rgba[at + 1], pixels.rgba[at + 2]]
}

#[test]
fn the_scale_runs_from_dark_purple_to_yellow() {
    assert_eq!(scale_color(0.0), [68, 1, 84]);
    assert_eq!(scale_color(1.0), [253, 231, 37]);
    assert_eq!(scale_color(0.5), [38, 130, 142]);
    assert_eq!(scale_color(-3.0), scale_color(0.0));
    assert_eq!(scale_color(f64::NAN), scale_color(0.0));
}

#[test]
fn a_lower_is_better_figure_has_its_good_end_flipped() {
    assert!((normalized(10.0, 10.0, 20.0, true) - 0.0).abs() < 1e-12);
    assert!((normalized(10.0, 10.0, 20.0, false) - 1.0).abs() < 1e-12);
    assert!((normalized(20.0, 10.0, 20.0, false) - 0.0).abs() < 1e-12);
    assert!((normalized(5.0, 5.0, 5.0, true) - 0.5).abs() < 1e-12);
}

#[test]
fn the_range_skips_pairs_without_a_value() {
    let cells = [
        CellFigure::Invalid,
        CellFigure::Value(4.0),
        CellFigure::Pending,
        CellFigure::Value(9.0),
    ];
    assert_eq!(value_range(&cells), Some((4.0, 9.0)));
    assert_eq!(value_range(&[CellFigure::Invalid]), None);
}

#[test]
fn a_pointer_finds_its_pair_and_none_outside_the_image() {
    assert_eq!(cell_at(4, 2, 0.0, 0.0), Some((0, 0)));
    assert_eq!(cell_at(4, 2, 0.26, 0.6), Some((1, 1)));
    assert_eq!(cell_at(4, 2, 0.999, 0.999), Some((3, 1)));
    assert_eq!(cell_at(4, 2, 1.0, 0.5), None);
    assert_eq!(cell_at(4, 2, -1.0, -1.0), None);
    assert_eq!(cell_at(4, 2, f32::NAN, 0.5), None);
    assert_eq!(cell_at(0, 2, 0.5, 0.5), None);
}

#[test]
fn the_picture_has_a_block_per_pair() {
    let cells = values(&[1.0, 2.0, 3.0, 4.0, 5.0, 6.0]);
    let pixels = render((3, 2), &cells, true, &[false; 6]);
    let size = cell_size(3, 2);
    assert_eq!((pixels.width, pixels.height), (3 * size, 2 * size));
    assert_eq!(pixels.rgba.len(), pixels.width * pixels.height * 4);
    // The lowest value is the dark end and the highest the bright end; a block is flat.
    assert_eq!(pixel(&pixels, 0, 0), scale_color(0.0));
    assert_eq!(pixel(&pixels, size - 1, size - 1), scale_color(0.0));
    assert_eq!(pixel(&pixels, 3 * size - 1, 2 * size - 1), scale_color(1.0));
    // Flipped for a figure where lower is better.
    let flipped = render((3, 2), &cells, false, &[false; 6]);
    assert_eq!(pixel(&flipped, 0, 0), scale_color(1.0));
}

#[test]
fn an_invalid_pair_is_hatched_and_a_pending_one_is_flat() {
    let cells = [
        CellFigure::Value(1.0),
        CellFigure::Invalid,
        CellFigure::Pending,
        CellFigure::Value(2.0),
    ];
    let pixels = render((2, 2), &cells, true, &[false; 4]);
    let size = cell_size(2, 2);
    let colors: std::collections::HashSet<[u8; 3]> = (0..size)
        .flat_map(|y| (0..size).map(move |x| (size + x, y)))
        .map(|(x, y)| pixel(&pixels, x, y))
        .collect();
    assert_eq!(colors.len(), 2, "stripes and ground");
    assert!(colors.contains(&HATCH_STRIPE) && colors.contains(&HATCH_BACK));
    assert_eq!(pixel(&pixels, 0, size), PENDING);
}

#[test]
fn the_plateau_is_outlined_inside_and_not_at_the_map_edge() {
    let cells = values(&[1.0; 4]);
    // Only the first pair is on the plateau.
    let pixels = render((2, 2), &cells, true, &[true, false, false, false]);
    let size = cell_size(2, 2);
    // Its right and bottom edges face pairs off the plateau; its left and top edges are
    // the map's edge and stay plain.
    assert_eq!(pixel(&pixels, size - 1, size / 2), OUTLINE);
    assert_eq!(pixel(&pixels, size / 2, size - 1), OUTLINE);
    assert_ne!(pixel(&pixels, 0, size / 2), OUTLINE);
    assert_ne!(pixel(&pixels, size / 2, 0), OUTLINE);
    // The pairs off the plateau carry no line.
    assert_ne!(pixel(&pixels, size, size / 2), OUTLINE);
}

#[test]
fn the_best_pair_is_the_first_extreme() {
    let cells = [
        CellFigure::Invalid,
        CellFigure::Value(3.0),
        CellFigure::Value(7.0),
        CellFigure::Value(7.0),
        CellFigure::Value(1.0),
    ];
    assert_eq!(best_index(&cells, true), Some(2));
    assert_eq!(best_index(&cells, false), Some(4));
    assert_eq!(best_index(&[CellFigure::Pending], true), None);
}

#[test]
fn the_plateau_follows_the_figures_noise_threshold() {
    // Brilliance peaks at 80, Windowing bottoms at 5. Each has a six-point band.
    let cells = [
        CellFigure::Value(80.0),
        CellFigure::Value(f64::from(74.0_f32.next_up())),
        CellFigure::Value(74.0),
        CellFigure::Value(f64::from(74.0_f32.next_down())),
        CellFigure::Invalid,
        CellFigure::Pending,
    ];
    assert_eq!(
        plateau(SweepMetric::Brilliance, &cells),
        vec![true, true, true, false, false, false]
    );
    let windowing = values(&[
        5.0,
        f64::from(11.0_f32.next_down()),
        11.0,
        f64::from(11.0_f32.next_up()),
    ]);
    assert_eq!(
        plateau(SweepMetric::Windowing, &windowing),
        vec![true, true, true, false]
    );
    // The Fire band at the best value of 50 is 23 points, above the 3.3 floor.
    let fire = values(&[50.0, 27.0, f64::from(27.0_f32.next_down())]);
    assert_eq!(plateau(SweepMetric::Fire, &fire), vec![true, true, false]);
    // The yield has its own rule: 0.1 points.
    let yields = values(&[40.0, 39.95, 39.0]);
    assert_eq!(
        plateau(SweepMetric::Yield, &yields),
        vec![true, true, false]
    );
    assert_eq!(plateau(SweepMetric::Fire, &[]), Vec::<bool>::new());
}

#[test]
fn the_legend_goes_from_the_worst_to_the_best_end() {
    let legend = legend_pixels();
    assert_eq!(legend.rgba.len(), legend.width * legend.height * 4);
    assert_eq!(pixel(&legend, 0, 0), scale_color(0.0));
    assert_eq!(pixel(&legend, legend.width - 1, 0), scale_color(1.0));
}

#[test]
fn an_empty_grid_draws_nothing() {
    let pixels = render((0, 3), &[], true, &[]);
    assert_eq!((pixels.width, pixels.height), (0, 0));
    assert_eq!(pixels.rgba.len(), 0);
}
