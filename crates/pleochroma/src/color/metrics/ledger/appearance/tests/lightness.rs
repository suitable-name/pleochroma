//! The lightness grid: on hand-built ledgers whose cells are closed (the weights of the leaves
//! and the unresolved share add up to 1), and on grids written by hand.
//!
//! The values: `L*(0.18) / 100 = 0.494961` and `L*(0.5) / 100 = (116 x 0.5^(1/3) - 16) / 100 =
//! 0.760693`.

use super::{
    super::{
        super::test_stones::table_up_ledger,
        contrast::contrast,
        lightness::{LightnessGrid, LightnessGridError, LightnessReading, LightnessSink},
    },
    *,
};

/// The leaves and the unresolved share of a cell on the stone.
type OnStone = (Leaf, f32);

/// A cell as written; `None` is a miss.
type Written = Option<OnStone>;

/// All light toward the eye: lightness 1.
fn white() -> OnStone {
    (up(1.0), 0.0)
}

/// 18 % toward the eye, the rest not followed.
fn middle_gray() -> OnStone {
    (up(0.18), 0.82)
}

/// All light out of the back: a dark cell on the stone.
fn black() -> OnStone {
    (out_of_the_back(1.0), 0.0)
}

/// Half of the light off the surface toward the eye.
fn glaring() -> OnStone {
    (glare(0.5), 0.5)
}

/// What the sink reads of the written `grid` x `grid` pose, under the standard without a head,
/// by way of a kept ledger.
fn read(grid: u16, cells: &[Written]) -> LightnessReading {
    assert_eq!(cells.len(), usize::from(grid) * usize::from(grid));
    let mut ledger = table_up_ledger(grid, 1.0, 1.0);
    let positions = (0..grid).flat_map(|j| (0..grid).map(move |i| (i, j)));
    for ((i, j), cell) in positions.zip(cells) {
        match cell {
            Some((leaf, unresolved)) => ledger.cell(i, j, &[*leaf], &[], &[], *unresolved),
            None => ledger.miss(i, j),
        }
    }
    let mut sink = LightnessSink::new(grid, ledger.eye, Sky::standard(), Head::none());
    ledger.replay(&mut sink);
    sink.finish()
}

fn near(value: Option<f32>, expected: f64, what: &str) {
    let value = value.unwrap_or_else(|| panic!("{what}: no value"));
    assert!(
        (f64::from(value) - expected).abs() <= 1.0e-4,
        "{what}: {value} against {expected}"
    );
}

/// Fails when a value is at another place than `j * grid + i`, a miss has a value or a
/// dark cell on the stone has none.
#[test]
fn the_lightness_grid_holds_one_value_per_on_stone_cell() {
    let reading = read(
        2,
        &[Some(white()), Some(middle_gray()), Some(black()), None],
    );
    assert_eq!((reading.on_stone, reading.samples), (3, 3));
    let grid = reading.grid.expect("samples");
    assert_eq!((grid.grid(), grid.lightness().len()), (2, 4));
    near(grid.lightness()[0], 1.0, "white");
    near(grid.lightness()[1], 0.494_961, "middle gray");
    near(grid.lightness()[2], 0.0, "black");
    assert_eq!(grid.lightness()[3], None);
}

/// Fails when the grid reads `b` without the glare.
#[test]
fn the_lightness_counts_glare() {
    let grid = read(1, &[Some(glaring())]).grid.expect("a sample");
    near(grid.lightness()[0], 0.760_693, "glare");
}

/// Fails when a cell that is not finite counts as a sample or has a value, is not counted
/// on the stone, or a pose without a sample has a grid.
#[test]
fn a_cell_without_a_finite_budget_has_no_value() {
    let broken = Some((up(f32::NAN), 0.0));
    let reading = read(2, &[broken, Some(white()), None, None]);
    assert_eq!((reading.on_stone, reading.samples), (2, 1));
    let grid = reading.grid.expect("one sample");
    assert_eq!(grid.lightness()[0], None);
    near(grid.lightness()[1], 1.0, "white");

    // A leaf out of the back reads no light, so only its direction shows that it is broken.
    let lost = leaf(LeafKind::Refracted, Vec3::NAN, 1.0, true);
    for cell in [broken, Some((lost, 0.0))] {
        let reading = read(2, &[cell, None, None, None]);
        assert_eq!((reading.on_stone, reading.samples), (1, 0));
        assert!(reading.grid.is_none());
    }
}

/// Fails when a pair crosses a miss or the end of a row, or the mean is taken over another
/// number of pairs.
#[test]
fn the_pairs_are_the_on_stone_neighbors() {
    let grid = |cells: [Option<f32>; 4]| LightnessGrid::new(2, cells.to_vec()).expect("2 x 2");
    let (on, off) = (Some(0.5), None);
    assert_eq!(grid([on, on, on, off]).pairs(), 2);
    let single = grid([on, off, off, off]);
    assert_eq!(single.pairs(), 0);
    same(single.contrast(), 0.0, "a single cell");
    // The end of the first row and the start of the second are no neighbors.
    assert_eq!(grid([off, on, on, off]).pairs(), 0);
}

/// Fails when the grid and the figure of B6 are two reductions.
///
/// At 48 across a checkerboard of white and black cells has the step 1 in every pair.
#[test]
fn the_grid_of_a_checkerboard_has_contrast_one_hundred() {
    let odd = |index: u16| (index % 48 + index / 48) % 2 == 1;
    let cells: Vec<Written> = (0..2304_u16)
        .map(|index| Some(if odd(index) { black() } else { white() }))
        .collect();
    let grid = read(48, &cells).grid.expect("samples");
    assert_eq!(grid.pairs(), 2 * 48 * 47);
    same(grid.contrast(), 100.0, "checkerboard");
    let written: Vec<Option<f32>> = (0..2304_u16)
        .map(|index| Some(if odd(index) { 0.0 } else { 1.0 }))
        .collect();
    same(
        grid.contrast(),
        contrast(48, &written),
        "the reduction of B6",
    );
}

/// Fails when the mask and the values part, a hole or the isolated cell enters a pair, or a
/// changed cell does not change the figure as its two pairs say.
///
/// Three cells across, `.` off the stone:
///
/// ```text
/// 1      0.4950  .
/// 0      0.7607  ..
/// .       1
/// ```
///
/// Four pairs with the steps 0.505039, 1, 0.265732 and 0.760693, together 2.531464; the lower
/// right cell has no neighbor. The figure is `100 x (3 / 48) x 2.531464 / 4 = 3.955413`. With
/// the black cell white the steps are 0.505039, 0, 0.265732 and 0.239307, together 1.010078:
/// 1.578247.
#[test]
fn masked_grid_has_an_independent_contrast() {
    let mut cells = [
        Some(white()),
        Some(middle_gray()),
        None,
        Some(black()),
        Some(glaring()),
        None,
        None,
        None,
        Some(white()),
    ];
    let reading = read(3, &cells);
    assert_eq!((reading.on_stone, reading.samples), (5, 5));
    let grid = reading.grid.expect("samples");
    assert_eq!(grid.pairs(), 4);
    near(Some(grid.contrast()), 3.955_413, "contrast");

    cells[3] = Some(white());
    let grid = read(3, &cells).grid.expect("samples");
    assert_eq!(grid.pairs(), 4);
    near(Some(grid.contrast()), 1.578_247, "with the cell white");
}

/// Fails when a buffer that is not `grid * grid` long, or a value that is no lightness,
/// makes a grid.
#[test]
fn a_grid_refuses_the_wrong_size_and_values_that_are_no_lightness() {
    for cells in [0_usize, 8, 10] {
        assert_eq!(
            LightnessGrid::new(3, vec![None; cells]),
            Err(LightnessGridError::Length { grid: 3, cells })
        );
    }
    let kept = LightnessGrid::new(3, vec![Some(1.0); 9]).expect("nine values");
    assert_eq!((kept.grid(), kept.lightness()), (3, &[Some(1.0); 9][..]));
    assert_eq!(LightnessGrid::new(0, Vec::new()).expect("empty").pairs(), 0);
    for wrong in [f32::NAN, f32::INFINITY, -0.1, above(1.0)] {
        let refused = LightnessGrid::new(2, vec![Some(0.0), None, Some(wrong), Some(1.0)]);
        assert!(
            matches!(
                refused,
                Err(LightnessGridError::Value { index: 2, value })
                    if value.to_bits() == wrong.to_bits()
            ),
            "{wrong}: {refused:?}"
        );
    }
}
