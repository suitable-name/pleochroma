//! Hostile `.asc` texts, by name. The reader's tests say what it does with each one; tests of
//! other crates write them as files.

/// The name and the text of each hostile input.
pub const HOSTILE_ASC: &[(&str, &str)] = &[
    (
        "bom_crlf",
        "\u{feff}GemCad 5.0\r\ng 96 0.0\r\ny 8 y\r\nI 1.54\r\na 41 0.5 0 12\r\n",
    ),
    ("nan_inf", "GemCad 5.0\ng 96 0.0\ny 8 y\nI 1.54\na NaN inf 0 12\n"),
    (
        "garbage_index",
        "GemCad 5.0\ng 96 0.0\ny 8 y\nI 1.54\na 41 0.5 1 2 x3 4\n",
    ),
    (
        "comma_index",
        "GemCad 5.0\ng 96 0.0\ny 8 y\nI 1.54\na 41 0.5 1 2,5 4\n",
    ),
    (
        "trailing_text",
        "GemCad 5.0\ng 96 0.0\ny 8 y\nI 1.54\na 41 0.5 0 12\nDesigned 1999 by X\n",
    ),
    ("symmetry_zero", "GemCad 5.0\ng 96 0.0\ny 0 n\nI 1.54\na 41 0.5 0\n"),
    ("ri_negative", "GemCad 5.0\ng 96 0.0\ny 8 n\nI -1\na 41 0.5 0\n"),
    (
        "index_out_of_range",
        "GemCad 5.0\ng 96 0.0\ny 8 y\nI 1.54\na 41 0.5 96 200 -5\n",
    ),
    (
        "comma_decimal_angle",
        "GemCad 5.0\ng 96 0.0\ny 8 y\nI 1.54\na 41,5 0,5 0\n",
    ),
    ("lone_cr", "GemCad 5.0\rg 96 0.0\ry 8 y\rI 1.54\ra 41 0.5 0\r"),
    ("trailing_n", "GemCad 5.0\ng 96 0.0\ny 8 y\nI 1.54\na 41 0.5 0 n\n"),
    ("empty_notes", "GemCad 5.0\ng 96 0.0\ny 8 y\nI 1.54\na 41 0.5 G\n"),
    ("empty_tier", "GemCad 5.0\ng 96 0.0\ny 8 y\nI 1.54\na\n"),
    ("gear_nan", "GemCad 5.0\ng NaN 0\ny 8 y\nI 1.5\na 1 1\n"),
    ("gear_angle_nan", "GemCad 5.0\ng 96 NaN\ny 8 y\nI 1.5\na 1 1\n"),
    ("ri_nan", "GemCad 5.0\ng 96 0\ny 8 y\nI NaN\na 1 1\n"),
    (
        "duplicate_gear",
        "GemCad 5.0\ng 96 0\ng 64 0\ny 8 y\nI 1.5\na 1 1 0\n",
    ),
];

/// The text of the hostile input called `name`.
///
/// # Panics
///
/// Panics when no input has that name.
#[must_use]
pub fn hostile(name: &str) -> &'static str {
    HOSTILE_ASC
        .iter()
        .find(|(known, _)| *known == name)
        .map_or_else(
            || panic!("no hostile input is called {name}"),
            |&(_, text)| text,
        )
}

#[cfg(test)]
mod tests {
    use super::{HOSTILE_ASC, hostile};
    use std::collections::HashSet;

    #[test]
    fn the_hostile_inputs_are_those_of_the_reader_tests() {
        let reader_tests = include_str!("tests/adversarial.rs");
        for (name, _) in HOSTILE_ASC {
            let used = format!("hostile(\"{name}\")");
            assert!(reader_tests.contains(&used), "{used}");
        }
        let names: HashSet<&str> = HOSTILE_ASC.iter().map(|&(name, _)| name).collect();
        assert_eq!(names.len(), HOSTILE_ASC.len(), "a name occurs twice");
        assert_eq!(HOSTILE_ASC.len(), 17);
    }

    #[test]
    #[should_panic(expected = "no hostile input is called nobody")]
    fn an_unknown_name_is_refused() {
        let _ = hostile("nobody");
    }
}
