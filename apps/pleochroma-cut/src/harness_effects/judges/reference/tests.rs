//! Each judge of the Material Reference names a handler that did nothing.

use super::{
    HardnessRow, curves_problem, hardness_lower_end, hardness_sort_problem, preview_problem,
    scale_problem, used_variant_problem,
};

fn texts(values: &[&str]) -> Vec<String> {
    values.iter().map(|&value| value.to_owned()).collect()
}

fn said(problem: Option<String>) -> String {
    problem.unwrap_or_else(|| "nothing".to_owned())
}

#[test]
fn a_dead_spectrum_variant_preview_or_scale_is_named() {
    let a = texts(&["M0 0", "M0 9"]);
    let t = texts(&["M1 1", "M1 8"]);
    let curves = [
        (curves_problem(&a, &a, true), "curve 0 is still the absorption curve"),
        (curves_problem(&a, &t, true), "nothing"),
        (
            curves_problem(&a, &texts(&["M1 1", "M0 9"]), true),
            "curve 1 is still the absorption curve",
        ),
        (curves_problem(&a, &t, false), "curve 0 is not the absorption curve"),
        (curves_problem(&a, &a, false), "nothing"),
        (curves_problem(&a, &texts(&["M1 1"]), true), "1 curves, expected 2"),
        (curves_problem(&[], &[], true), "the spectrum has no curve"),
        (
            curves_problem(&texts(&["M0 0", ""]), &t, true),
            "the spectrum has no curve",
        ),
    ];
    let variants = [
        (
            used_variant_problem(Some("Quartz"), true, "Sapphire"),
            "the design is made of Some(\"Quartz\"), expected \"Sapphire\"",
        ),
        (
            used_variant_problem(None, false, "Sapphire"),
            "the design is made of None, expected \"Sapphire\"",
        ),
        (
            used_variant_problem(Some("Sapphire"), false, "Sapphire"),
            "the design has no color variant",
        ),
        (used_variant_problem(Some("Sapphire"), true, "Sapphire"), "nothing"),
    ];
    let previews = [
        (preview_problem(false, "Quartz|x", "Ruby"), "the view previews nothing"),
        (
            preview_problem(true, "Quartz|x", "Ruby"),
            "the picture traces \"Quartz|x\", expected Ruby",
        ),
        (
            preview_problem(true, "Ruby Red|x", "Ruby"),
            "the picture traces \"Ruby Red|x\", expected Ruby",
        ),
        (preview_problem(true, "Ruby|x", "Ruby"), "nothing"),
    ];
    let bg = texts(&["0.044"]);
    let fc = texts(&["0.025"]);
    let scales = [
        (scale_problem(&bg, &bg, true), "the dispersion figures did not change"),
        (scale_problem(&bg, &fc, true), "nothing"),
        (scale_problem(&bg, &fc, false), "the dispersion figures did not come back"),
        (scale_problem(&bg, &bg, false), "nothing"),
        (scale_problem(&[], &[], true), "the table has no rows"),
    ];
    for (problem, expected) in curves
        .into_iter()
        .chain(variants)
        .chain(previews)
        .chain(scales)
    {
        assert_eq!(said(problem), expected);
    }
}

fn row(name: &str, lo: f32, hi: f32) -> HardnessRow<'_> {
    HardnessRow { name, lo, hi }
}

#[test]
fn a_table_sorted_by_another_column_or_as_text_is_named() {
    let opal = row("Opal", 5.5, 6.5);
    let quartz = row("Quartz", 7.0, 7.0);
    let beryl = row("Beryl", 7.5, 8.0);
    let topaz = row("Topaz", 8.0, 8.0);
    let diamond = row("Diamond", 10.0, 10.0);
    let mine = row("Mine", -1.0, -1.0);
    let up = [opal, quartz, beryl, topaz, diamond, mine];
    let down = [diamond, topaz, beryl, quartz, opal, mine];
    let cases = [
        (hardness_sort_problem(7, false, &up, false), "nothing"),
        (hardness_sort_problem(7, true, &down, true), "nothing"),
        (
            hardness_sort_problem(8, false, &up, false),
            "the sort column is 8, expected 7",
        ),
        (
            hardness_sort_problem(7, false, &up, true),
            "the table is sorted ascending, expected descending",
        ),
        (
            hardness_sort_problem(7, false, &[diamond, quartz, topaz], false),
            "Diamond (10 to 10) stands before Quartz (7 to 7)",
        ),
        (
            hardness_sort_problem(7, true, &up, true),
            "Opal (5.5 to 6.5) stands before Quartz (7 to 7)",
        ),
        (
            hardness_sort_problem(7, false, &[topaz, beryl], false),
            "Topaz (8 to 8) stands before Beryl (7.5 to 8)",
        ),
        (
            hardness_sort_problem(7, true, &[mine, diamond, topaz], true),
            "Diamond has a hardness and stands behind Mine, which has none",
        ),
        (
            hardness_sort_problem(7, false, &[quartz, quartz], false),
            "all hardness values are the same",
        ),
        (
            hardness_sort_problem(7, false, &[], false),
            "all hardness values are the same",
        ),
    ];
    for (problem, expected) in cases {
        assert_eq!(said(problem), expected);
    }
}

#[test]
fn the_lower_end_is_read_from_the_printed_range() {
    for (shown, hi, lo) in [
        ("7.5\u{2013}8", 8.0, 7.5),
        ("9.25", 9.25, 9.25),
        ("\u{2014}", -1.0, -1.0),
        ("", -1.0, -1.0),
    ] {
        assert!((hardness_lower_end(shown, hi) - lo).abs() < f32::EPSILON, "{shown}");
    }
}
