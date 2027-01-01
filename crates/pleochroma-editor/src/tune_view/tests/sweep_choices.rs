//! Best, plateau and Jump to Best from a Tune mini sweep.

use super::{figures, mini_sweep, row, sample_rows};

#[test]
fn the_best_row_is_the_highest_brilliance_and_the_lowest_windowing() {
    let rows = sample_rows();
    assert_eq!(mini_sweep::best_row(&rows, 0), Some(3));
    assert_eq!(
        mini_sweep::best_row(&rows, 1),
        Some(3),
        "windowing: lower is better"
    );
    assert_eq!(mini_sweep::best_row(&rows, 9), None, "no such figure");
    let mut gaps = sample_rows();
    gaps[3].metrics = None;
    assert_eq!(mini_sweep::best_row(&gaps, 0), Some(2));
    assert_eq!(mini_sweep::best_row(&[], 0), None);
}

#[test]
fn the_plateau_is_every_row_within_the_noise_of_the_best() {
    assert_eq!(mini_sweep::plateau_rows(&sample_rows(), 0), vec![1, 2, 3]);
    // Six points from either the Brilliance maximum (78) or the Windowing minimum (7).
    let rows = [
        row(-40.0, false, Some(figures(72.0_f32.next_down(), 13.0_f32.next_up()))),
        row(-40.5, false, Some(figures(72.0, 13.0))),
        row(-41.0, true, Some(figures(72.0_f32.next_up(), 13.0_f32.next_down()))),
        row(-41.5, false, Some(figures(78.0, 7.0))),
        row(-42.0, false, None),
    ];
    assert_eq!(mini_sweep::plateau_rows(&rows, 0), vec![1, 2, 3]);
    assert_eq!(mini_sweep::plateau_rows(&rows, 1), vec![1, 2, 3]);
    assert_eq!(mini_sweep::plateau_rows(&[], 0), [] as [usize; 0]);
}

#[test]
fn jump_to_best_names_an_angle_unless_the_tier_is_there() {
    let rows = sample_rows();
    assert_eq!(mini_sweep::jump_target(&rows, 0, -41.0), Some(-41.5));
    assert_eq!(mini_sweep::jump_target(&rows, 0, -41.5), None);
    // After a nudge the tier's angle is not the one the sweep marked as current.
    assert_eq!(mini_sweep::jump_target(&rows, 0, -41.4), Some(-41.5));
}
