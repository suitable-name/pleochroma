//! Fixtures the pattern tests share.

use super::ColorPattern;

/// Two energy rows, the rows most pattern tests give an unsolved color.
pub(super) const ROWS: [[f32; 3]; 2] = [[480.0, 2100.0, 0.22], [560.0, 1500.0, 0.11]];

/// Seven-band style rows: two energy bands (width above 500) and one wavelength band. The
/// rows of the model tests (`tests.rs`), which read them as `ROWS`.
pub(super) const MIXED_ROWS: [[f32; 3]; 3] = [
    [480.0, 2100.0, 0.22],
    [560.0, 1500.0, 0.11],
    [620.0, 38.0, 0.05],
];

/// Rows that differ from [`ROWS`] in every band.
pub(super) const OTHER_ROWS: [[f32; 3]; 2] = [[430.0, 2600.0, 0.4], [520.0, 1800.0, 0.07]];

/// Gives every unsolved color of `pattern` the rows `rows`.
pub(super) fn filled_with(mut pattern: ColorPattern, rows: &[[f32; 3]]) -> ColorPattern {
    for at in pattern.unsolved_colors() {
        assert!(pattern.set_color_bands(at, rows.to_vec()));
    }
    assert!(
        pattern.unsolved_colors().is_empty(),
        "every color holds rows now"
    );
    pattern
}

/// Gives every unsolved color of `pattern` the rows [`MIXED_ROWS`].
pub(super) fn filled_mixed(pattern: ColorPattern) -> ColorPattern {
    filled_with(pattern, &MIXED_ROWS)
}

/// Gives every unsolved color of `pattern` the rows [`ROWS`].
pub(super) fn filled(pattern: ColorPattern) -> ColorPattern {
    filled_with(pattern, &ROWS)
}
