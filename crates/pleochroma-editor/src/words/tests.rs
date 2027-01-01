//! The first-letter case helpers (only the first character changes) and the short numbers.

use super::{lower_first, short_number, upper_first};

#[test]
fn a_short_number_has_no_signed_zero_and_no_loose_zeros() {
    for (value, max_decimals, text) in [
        (-0.0, 4, "0"),
        (-0.00001, 4, "0"),
        (-0.0001, 4, "-0.0001"),
        (0.0, 2, "0"),
        (11.25, 4, "11.25"),
        (-11.25, 4, "-11.25"),
        (90.0, 4, "90"),
        (100.0, 0, "100"),
        (-0.4, 0, "0"),
        (0.126, 2, "0.13"),
        (-10.0, 2, "-10"),
    ] {
        assert_eq!(
            short_number(value, max_decimals),
            text,
            "{value} at {max_decimals}"
        );
    }
}

#[test]
fn the_first_letter_changes_case_and_nothing_else() {
    assert_eq!(lower_first("Brilliance drops"), "brilliance drops");
    assert_eq!(upper_first("\u{e9}clat"), "\u{c9}clat");
    assert_eq!(lower_first(""), "");
    assert_eq!(upper_first(""), "");
}
