//! The words of the RI chart: the lead sentence, the labels on the plot, the summary under it,
//! the "Works in" heading, the "Outside" line and the status line. Slint-free.

use super::layout::{BuiltIn, RI_MAX, RI_MIN, join_names, ri_text};
use pleochroma_editor::{
    material_lookup::MaterialSource,
    ri_range::{
        GRID_STEPS, RiGridRow, RiRange, SMALL_TILT_DEG, WINDOWING_LIMIT_PCT, bound_text,
    },
};

/// How many names the "Outside" line spells out before it says "and N more".
const OUTSIDE_NAME_CAP: usize = 6;

/// The sentence over the chart.
pub(super) fn intro() -> String {
    format!(
        "This design at its own angles, in a flat, colorless material of each RI: table up, and \
         tilted by {SMALL_TILT_DEG:.0}\u{b0} on four axes. Pleochroma estimate."
    )
}

/// The label of the low end of the range.
pub(super) fn low_label(low: f64) -> String {
    format!("Works from {}", bound_text(low))
}

/// The label of the high end: "to 2.31", and "(uncalibrated)" while the high end is not
/// calibrated.
pub(super) fn high_label(high: f64, calibrated: bool) -> String {
    let high = bound_text(high);
    if calibrated {
        format!("to {high}")
    } else {
        format!("to {high} (uncalibrated)")
    }
}

/// What the design's own line is called.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum OwnMaterial {
    /// The design names this material.
    Named(String),
    /// The design names none; this is the built-in material nearest to its index.
    Guessed(String),
    /// The design holds only a typed index.
    Typed(f64),
    /// Nothing is known about the material.
    Unknown,
}

impl OwnMaterial {
    /// What the traced stone's `source` says about the design's material.
    pub(super) fn of(source: Option<&MaterialSource>) -> Self {
        match source {
            Some(MaterialSource::Named(name)) => Self::Named(name.clone()),
            Some(MaterialSource::Guessed { name, .. }) => Self::Guessed(name.clone()),
            Some(MaterialSource::Typed(index)) => Self::Typed(*index),
            None => Self::Unknown,
        }
    }
}

/// The label on the design's own index: "Current: Sapphire", "Current: Quartz?" for a guess,
/// "Current: RI 1.54" for a typed index, or "Current".
pub(super) fn current_label(own: &OwnMaterial) -> String {
    match own {
        OwnMaterial::Named(name) => format!("Current: {name}"),
        OwnMaterial::Guessed(name) => format!("Current: {name}?"),
        OwnMaterial::Typed(index) => format!("Current: RI {}", bound_text(*index)),
        OwnMaterial::Unknown => "Current".to_owned(),
    }
}

/// The label of the windowing limit line.
pub(super) fn limit_label() -> String {
    format!("Windowing limit {WINDOWING_LIMIT_PCT:.0} %")
}

/// What holds at the lowest index that works, read off the grid row nearest to it.
///
/// `low` is the lowest index that works, `row` the traced row nearest to it: when the two read
/// differently the figures are labeled with the sampled RI, so they do not pass for exact values
/// at `low`.
pub(super) fn summary(low: f64, row: &RiGridRow) -> String {
    let low = bound_text(low);
    let traced = bound_text(row.n);
    let sampled = if traced == low {
        String::new()
    } else {
        format!(" (figures at the sampled RI {traced})")
    };
    format!(
        "RI {low}, the lowest that works{sampled}: windowing {:.0} % tilted by {SMALL_TILT_DEG:.0}\u{b0} \
         (limit {WINDOWING_LIMIT_PCT:.0} %), {:.0} % table up; brilliance {:.0} %, extinction {:.0} \
         % tilted by {SMALL_TILT_DEG:.0}\u{b0}.",
        row.windowing_tilt, row.windowing_table_up, row.brilliance_tilt, row.extinction_tilt,
    )
}

/// The heading over the chips: "Works in (Pleochroma estimate, RI 1.63 and up):".
pub(super) fn works_heading(statement_text: &str) -> String {
    format!("Works in (Pleochroma estimate, RI {statement_text}):")
}

/// One chip: "Sapphire 1.768".
pub(super) fn chip(material: &BuiltIn) -> String {
    format!("{} {}", material.name, ri_text(material.n))
}

/// The line for a list of materials that all work, shown when none does.
pub(super) fn none_work() -> String {
    "No built-in material works at this design's angles.".to_owned()
}

/// The hover of "and N more": the chips that did not fit.
pub(super) fn more_hint(rest: &[String]) -> String {
    format!("Also works in: {}.", rest.join(", "))
}

/// The "Outside" line: the materials below the low end (they window) and, when the high end is
/// calibrated, those above it (they lose brilliance).
pub(super) fn outside(
    below: &[String],
    above: &[String],
    range: &RiRange,
    calibrated: bool,
) -> String {
    let mut clauses = Vec::new();
    if let (false, Some(low)) = (below.is_empty(), range.n_low) {
        let verb = if below.len() == 1 {
            "windows"
        } else {
            "window"
        };
        clauses.push(format!(
            "{} {verb} below {}",
            join_names(below, OUTSIDE_NAME_CAP),
            bound_text(low)
        ));
    }
    if let (true, false, Some(high)) = (calibrated, above.is_empty(), range.n_high) {
        let verb = if above.len() == 1 { "loses" } else { "lose" };
        clauses.push(format!(
            "{} {verb} brilliance above {}",
            join_names(above, OUTSIDE_NAME_CAP),
            bound_text(high)
        ));
    }
    if clauses.is_empty() {
        "Outside: none of the built-in materials.".to_owned()
    } else {
        format!("Outside: {}.", clauses.join("; "))
    }
}

/// The footer line: the grid that was traced and the ends that were searched.
pub(super) fn status(has_high_end: bool, calibrated: bool) -> String {
    let ends = if has_high_end {
        "both ends"
    } else {
        "low end"
    };
    let mut text = format!(
        "Traced at {GRID_STEPS} indices from {RI_MIN:.2} to {RI_MAX:.2}, {ends} to 0.01"
    );
    if has_high_end && !calibrated {
        text.push_str(" \u{b7} high end not calibrated");
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma_editor::ri_range::test_ranges;

    #[test]
    fn one_material_outside_has_a_singular_verb() {
        let range = test_ranges::range(1.768, Some(1.5), Some(2.6));
        let rows: [(&[&str], &[&str], &str); 4] = [
            (
                &["Opal"],
                &["Rutile"],
                "Outside: Opal windows below 1.50; Rutile loses brilliance above 2.60.",
            ),
            (
                &["Opal", "Quartz"],
                &["Rutile"],
                "Outside: Opal and Quartz window below 1.50; Rutile loses brilliance above 2.60.",
            ),
            (
                &["Opal"],
                &["Diamond", "Rutile"],
                "Outside: Opal windows below 1.50; Diamond and Rutile lose brilliance above 2.60.",
            ),
            (
                &["A", "B", "C", "D", "E", "F", "G"],
                &[],
                "Outside: A, B, C, D, E and 2 more window below 1.50.",
            ),
        ];
        for (below, above, text) in rows {
            assert_eq!(outside(&names(below), &names(above), &range, true), text);
        }
    }

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|&name| name.to_owned()).collect()
    }

    #[test]
    fn the_small_tilt_is_ten_degrees() {
        // The legend in `ri_chart_plot.slint` spells the tilt out.
        assert!((SMALL_TILT_DEG - 10.0).abs() < f32::EPSILON);
        assert!(intro().contains("tilted by 10\u{b0}"));
        assert!(intro().ends_with("Pleochroma estimate."));
        assert!((WINDOWING_LIMIT_PCT - 16.0).abs() < f32::EPSILON);
    }

    #[test]
    fn the_labels_on_the_plot() {
        assert_eq!(low_label(1.63), "Works from 1.63");
        assert_eq!(high_label(2.31, true), "to 2.31");
        assert_eq!(high_label(2.31, false), "to 2.31 (uncalibrated)");
        assert_eq!(low_label(1.5442), "Works from 1.5442");
        assert_eq!(high_label(1.768, true), "to 1.768");
        assert_eq!(high_label(1.768, false), "to 1.768 (uncalibrated)");
        assert_eq!(limit_label(), "Windowing limit 16 %");
    }

    #[test]
    fn the_own_line_says_where_its_material_comes_from() {
        let named = MaterialSource::Named("Sapphire".to_owned());
        let guessed = MaterialSource::Guessed {
            name: "Quartz".to_owned(),
            index: 1.544,
        };
        let rows = [
            (
                Some(named),
                OwnMaterial::Named("Sapphire".to_owned()),
                "Current: Sapphire",
            ),
            (
                Some(guessed),
                OwnMaterial::Guessed("Quartz".to_owned()),
                "Current: Quartz?",
            ),
            (
                Some(MaterialSource::Typed(1.54)),
                OwnMaterial::Typed(1.54),
                "Current: RI 1.54",
            ),
            (
                Some(MaterialSource::Typed(1.5442)),
                OwnMaterial::Typed(1.5442),
                "Current: RI 1.5442",
            ),
            (None, OwnMaterial::Unknown, "Current"),
        ];
        for (source, own, label) in rows {
            assert_eq!(OwnMaterial::of(source.as_ref()), own);
            assert_eq!(current_label(&own), label);
        }
    }

    #[test]
    fn the_summary_reads_the_figures_at_the_low_end() {
        let row = RiGridRow {
            n: 1.63,
            windowing_table_up: 6.0,
            windowing_tilt: 15.0,
            brilliance_tilt: 47.0,
            extinction_tilt: 15.0,
        };
        assert_eq!(
            summary(1.63, &row),
            "RI 1.63, the lowest that works: windowing 15 % tilted by 10\u{b0} (limit 16 %), \
             6 % table up; brilliance 47 %, extinction 15 % tilted by 10\u{b0}."
        );
    }

    /// The figures come from the nearest traced row, and the text says so when that row is not
    /// the bound it names.
    #[test]
    fn the_summary_labels_a_sampled_index_that_differs_from_the_crossing() {
        let row = RiGridRow {
            n: 1.65,
            windowing_table_up: 6.0,
            windowing_tilt: 14.0,
            brilliance_tilt: 47.0,
            extinction_tilt: 15.0,
        };
        let text = summary(1.634, &row);
        assert!(
            text.starts_with("RI 1.634, the lowest that works (figures at the sampled RI 1.65): ")
        );
        let exact = summary(1.65, &row);
        assert!(
            !exact.contains("sampled"),
            "a sample at the crossing needs no label"
        );
        let near = summary(1.768, &RiGridRow { n: 1.77, ..row });
        assert!(near.contains("(figures at the sampled RI 1.77)"), "{near}");
    }

    #[test]
    fn the_heading_and_chips() {
        assert_eq!(
            works_heading("1.63 and up"),
            "Works in (Pleochroma estimate, RI 1.63 and up):"
        );
        let sapphire = BuiltIn {
            name: "Sapphire".to_owned(),
            n: 1.768,
        };
        assert_eq!(chip(&sapphire), "Sapphire 1.768");
        assert_eq!(
            more_hint(&names(&["Zircon 1.925", "Diamond 2.417"])),
            "Also works in: Zircon 1.925, Diamond 2.417."
        );
    }

    #[test]
    fn outside_judges_by_the_low_end_while_the_high_end_is_not_calibrated() {
        let below = names(&["Quartz", "Aquamarine", "Tourmaline"]);
        let above = names(&["Diamond", "Rutile"]);
        let range = test_ranges::range(1.768, Some(1.63), Some(2.31));
        assert_eq!(
            outside(&below, &above, &range, false),
            "Outside: Quartz, Aquamarine and Tourmaline window below 1.63."
        );
        assert_eq!(
            outside(&below, &above, &range, true),
            "Outside: Quartz, Aquamarine and Tourmaline window below 1.63; Diamond and Rutile \
             lose brilliance above 2.31."
        );
        assert_eq!(
            outside(&[], &[], &range, true),
            "Outside: none of the built-in materials."
        );
    }

    #[test]
    fn the_status_names_the_grid_and_the_ends_that_exist() {
        assert_eq!(GRID_STEPS, 27);
        let head = format!("Traced at {GRID_STEPS} indices from 1.40 to 2.70");
        let rows = [
            (true, true, ", both ends to 0.01"),
            (true, false, ", both ends to 0.01 \u{b7} high end not calibrated"),
            (false, true, ", low end to 0.01"),
            (false, false, ", low end to 0.01"),
        ];
        for (has_high_end, calibrated, tail) in rows {
            assert_eq!(status(has_high_end, calibrated), format!("{head}{tail}"));
        }
    }
}
