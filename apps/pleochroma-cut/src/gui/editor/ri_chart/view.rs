//! What the RI chart shows, built from a traced range: the lines, the range marks, the material
//! ticks and chips and every sentence. Slint-free; `present.rs` copies the result into
//! `RiChartModel`.
//!
//! Both forms of the high end are built here. While the high end is not calibrated
//! (`calibrated == false`, the state of `HIGH_BOUND_CALIBRATED` at the start) the range is shaded
//! to the right edge, the high end is a dashed line marked "uncalibrated", and the material
//! lists judge by the low bound alone. Calibrated, the range ends in a solid edge and the lists
//! judge by both bounds.

mod room;

pub(super) use room::{Fit, Room, fit};

use super::{
    layout::{
        BuiltIn, RI_MAX, RI_MIN, built_in_materials, line_commands, nearest_row, x_percent,
        y_percent,
    },
    text::{self, OwnMaterial},
};
use pleochroma_editor::ri_range::{RiRange, WINDOWING_LIMIT_PCT, range_text};

/// How many chips the "Works in" line shows before "and N more".
const CHIP_CAP: usize = 12;

/// The series number of the tilted windowing line in `RiChartModel`.
const SERIES_WINDOWING_TILT: i32 = 0;

/// The series number of the table-up windowing line (dashed).
const SERIES_WINDOWING_TABLE_UP: i32 = 1;

/// The series number of the tilted brilliance line.
const SERIES_BRILLIANCE_TILT: i32 = 2;

/// The series number of the tilted extinction line.
const SERIES_EXTINCTION_TILT: i32 = 3;

/// The series number of the uncalibrated high end of the range (dashed).
const SERIES_HIGH_END: i32 = 4;

/// What a tick is: outside the range, inside it, or the design's own material.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum TickState {
    /// The range excludes this material.
    Outside,
    /// The range includes it.
    Inside,
    /// It is the material the design names. A guessed or typed index is no own material.
    Current,
}

impl TickState {
    /// The number `RiChartModel` knows it by.
    pub(super) const fn number(self) -> i32 {
        match self {
            Self::Outside => 0,
            Self::Inside => 1,
            Self::Current => 2,
        }
    }
}

/// One built-in material on the index axis.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Tick {
    /// Position on the axis in percent.
    pub(super) x: f32,
    /// The material's name.
    pub(super) label: String,
    /// Whether the material is outside, inside or the design's own.
    pub(super) state: TickState,
}

/// One "Works in" chip.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Chip {
    /// "Sapphire 1.768".
    pub(super) text: String,
    /// The design's own material.
    pub(super) current: bool,
}

/// A position on the plot: percent across (or down), and its label.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Mark {
    /// Percent of the plot.
    pub(super) at: f32,
    /// The words beside it.
    pub(super) text: String,
}

/// One line: its series number, its path, and whether it is cut into dashes.
#[derive(Debug, Clone, PartialEq, Eq)]
struct ChartLine {
    series: i32,
    commands: String,
    dashed: bool,
}

/// Everything of the chart that does not depend on its size.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Chart {
    /// The lead sentence.
    pub(super) intro: String,
    /// Every line that has points, uncut.
    lines: Vec<ChartLine>,
    /// Where the shading starts and stops, in percent of the width.
    pub(super) band: (f32, f32),
    /// The low end of the range, labelled.
    pub(super) low: Mark,
    /// The high end of the range, when there is one.
    pub(super) high: Option<Mark>,
    /// The design's own index, when it is on the axis.
    pub(super) current: Option<Mark>,
    /// The windowing limit: its height in percent from the top.
    pub(super) limit: Mark,
    /// The left end of the axis.
    pub(super) axis_low: String,
    /// The right end of the axis.
    pub(super) axis_high: String,
    /// The built-in materials, by rising index.
    pub(super) ticks: Vec<Tick>,
    /// The figures at the lowest index that works.
    pub(super) summary: String,
    /// The heading over the chips.
    pub(super) works_heading: String,
    /// The chips that are shown, in order.
    pub(super) chips: Vec<Chip>,
    /// "and 3 more", or the line that says no material works.
    pub(super) more_text: String,
    /// The hover of `more_text`.
    pub(super) more_hint: String,
    /// The "Outside" line.
    pub(super) outside: String,
    /// The footer line.
    pub(super) status: String,
}

/// What a chart is built from.
#[derive(Debug, Clone, Copy)]
pub(super) struct Inputs<'a> {
    /// The traced range.
    pub(super) range: &'a RiRange,
    /// What the design's own material is known to be. Only a named one gets a tick and a chip.
    pub(super) own: &'a OwnMaterial,
    /// Whether the high bound is calibrated (`HIGH_BOUND_CALIBRATED`).
    pub(super) calibrated: bool,
}

/// A percentage as the model's `float`.
fn pct(value: f64) -> f32 {
    pleochroma::cast::f64_to_f32(value)
}

/// The four lines (and the high end while it is not calibrated).
fn lines_of(input: &Inputs<'_>) -> Vec<ChartLine> {
    let rows = &input.range.rows;
    let line = |series, commands, dashed| ChartLine {
        series,
        commands,
        dashed,
    };
    let mut lines = vec![
        line(
            SERIES_WINDOWING_TILT,
            line_commands(rows, |row| row.windowing_tilt),
            false,
        ),
        line(
            SERIES_WINDOWING_TABLE_UP,
            line_commands(rows, |row| row.windowing_table_up),
            true,
        ),
        line(
            SERIES_BRILLIANCE_TILT,
            line_commands(rows, |row| row.brilliance_tilt),
            false,
        ),
        line(
            SERIES_EXTINCTION_TILT,
            line_commands(rows, |row| row.extinction_tilt),
            false,
        ),
    ];
    if let (false, Some(high)) = (input.calibrated, input.range.n_high) {
        let x = x_percent(high);
        lines.push(line(
            SERIES_HIGH_END,
            format!("M {x:.2} 0 L {x:.2} 100"),
            true,
        ));
    }
    lines.retain(|line| !line.commands.is_empty());
    lines
}

/// The built-in materials as ticks, with their state.
fn ticks_of(input: &Inputs<'_>, materials: &[BuiltIn], current: Option<&str>) -> Vec<Tick> {
    materials
        .iter()
        .map(|material| {
            let state = if current == Some(material.name.as_str()) {
                TickState::Current
            } else if input.range.contains_as(material.n, input.calibrated) {
                TickState::Inside
            } else {
                TickState::Outside
            };
            Tick {
                x: pct(x_percent(material.n)),
                label: material.name.clone(),
                state,
            }
        })
        .collect()
}

/// The "Works in" chips, their overflow and the "Outside" line.
struct Lists {
    chips: Vec<Chip>,
    more_text: String,
    more_hint: String,
    outside: String,
}

/// Sorts the built-in materials into those that work (chips) and those that do not (outside).
fn lists_of(input: &Inputs<'_>, materials: &[BuiltIn], current: Option<&str>) -> Lists {
    let range = input.range;
    let (works, outside): (Vec<&BuiltIn>, Vec<&BuiltIn>) = materials
        .iter()
        .partition(|material| range.contains_as(material.n, input.calibrated));
    let name_of = |material: &&BuiltIn| material.name.clone();
    // Outside the range means below its low bound or above its high one, whatever the design's
    // own index is: split at n0, a material between n0 and the low bound would land in the
    // "above" list, which the uncalibrated text does not print.
    let (below, above): (Vec<&BuiltIn>, Vec<&BuiltIn>) = outside
        .into_iter()
        .partition(|material| range.n_low.is_some_and(|low| material.n < low));
    let below: Vec<String> = below.iter().map(name_of).collect();
    let above: Vec<String> = above.iter().map(name_of).collect();
    let chips: Vec<Chip> = works
        .iter()
        .map(|material| Chip {
            text: text::chip(material),
            current: current == Some(material.name.as_str()),
        })
        .collect();
    // The design's own material beyond the cap takes the last shown place.
    let beyond_cap = chips
        .iter()
        .skip(CHIP_CAP)
        .position(|chip| chip.current)
        .map(|offset| offset + CHIP_CAP);
    let mut shown: Vec<Chip> = Vec::new();
    let mut rest: Vec<String> = Vec::new();
    for (index, chip) in chips.into_iter().enumerate() {
        if index < CHIP_CAP - 1
            || beyond_cap == Some(index)
            || (beyond_cap.is_none() && index < CHIP_CAP)
        {
            shown.push(chip);
        } else {
            rest.push(chip.text);
        }
    }
    let (more_text, more_hint) = if shown.is_empty() {
        (text::none_work(), String::new())
    } else if rest.is_empty() {
        (String::new(), String::new())
    } else {
        (format!("and {} more", rest.len()), text::more_hint(&rest))
    };
    Lists {
        chips: shown,
        more_text,
        more_hint,
        outside: text::outside(&below, &above, range, input.calibrated),
    }
}

/// The range's marks: the shaded band, the low label and the high label.
fn range_marks(input: &Inputs<'_>, low: f64) -> ((f32, f32), Mark, Option<Mark>) {
    let range = input.range;
    let band_end = match (input.calibrated, range.n_high) {
        (true, Some(high)) => x_percent(high),
        _ => 100.0,
    };
    let low_mark = Mark {
        at: pct(x_percent(low)),
        text: text::low_label(low),
    };
    let high_mark = range.n_high.map(|high| Mark {
        at: pct(x_percent(high)),
        text: text::high_label(high, input.calibrated),
    });
    ((low_mark.at, pct(band_end)), low_mark, high_mark)
}

/// Builds everything the chart shows, or `None` when the range has no low bound (a stone with
/// no geometry).
pub(super) fn build(input: &Inputs<'_>) -> Option<Chart> {
    let range = input.range;
    let low = range.n_low?;
    let statement = range.statement_as(input.calibrated)?;
    let materials = built_in_materials();
    let current = if let OwnMaterial::Named(name) = input.own {
        materials
            .iter()
            .find(|material| material.name.eq_ignore_ascii_case(name))
            .map(|material| material.name.as_str())
    } else {
        None
    };
    let (band, low_mark, high_mark) = range_marks(input, low);
    let lists = lists_of(input, materials, current);
    let summary = text::summary(low, nearest_row(range, low));
    Some(Chart {
        intro: text::intro(),
        lines: lines_of(input),
        band,
        low: low_mark,
        high: high_mark,
        current: (RI_MIN..=RI_MAX).contains(&range.n0).then(|| Mark {
            at: pct(x_percent(range.n0)),
            text: text::current_label(input.own),
        }),
        limit: Mark {
            at: pct(y_percent(f64::from(WINDOWING_LIMIT_PCT))),
            text: text::limit_label(),
        },
        axis_low: format!("{RI_MIN:.2}"),
        axis_high: format!("{RI_MAX:.2}"),
        ticks: ticks_of(input, materials, current),
        summary,
        works_heading: text::works_heading(&range_text(&statement)),
        chips: lists.chips,
        more_text: lists.more_text,
        more_hint: lists.more_hint,
        outside: lists.outside,
        status: text::status(range.n_high.is_some(), input.calibrated),
    })
}

#[cfg(test)]
pub(in crate::gui::editor::ri_chart) mod tests {
    use super::*;
    use pleochroma_editor::ri_range::{RiGridRow, THRESHOLD_VERSION};

    /// A made-up trace: windowing falls and extinction rises with the index. The numbers are
    /// invented for the layout, not a result.
    pub(in crate::gui::editor::ri_chart) fn range(
        n_low: Option<f64>,
        n_high: Option<f64>,
    ) -> RiRange {
        let rows: Vec<RiGridRow> = (0..=26_u8)
            .map(|step| {
                let n = 0.05_f64.mul_add(f64::from(step), 1.40);
                let t = f32::from(step) * 0.05;
                RiGridRow {
                    n,
                    windowing_table_up: 30.0_f32.mul_add(-t, 40.0),
                    windowing_tilt: 45.0_f32.mul_add(-t, 60.0),
                    brilliance_tilt: 20.0_f32.mul_add(t, 30.0),
                    extinction_tilt: 25.0_f32.mul_add(t, 10.0),
                }
            })
            .collect();
        RiRange {
            n0: 1.768,
            own: rows[7],
            rows,
            n_low,
            n_high,
            threshold_version: THRESHOLD_VERSION,
        }
    }

    fn inputs<'a>(range: &'a RiRange, own: &'a OwnMaterial, calibrated: bool) -> Inputs<'a> {
        Inputs {
            range,
            own,
            calibrated,
        }
    }

    /// The chart of `input` and its fit into a plot of `plot_px` with four label rows.
    pub(super) fn built(input: &Inputs<'_>, plot_px: (f64, f64)) -> (Chart, Fit) {
        let chart = build(input).expect("a chart");
        let room = Room {
            plot_px,
            label_rows: 4,
            label_widths: Vec::new(),
        };
        let fitted = fit(&chart, &room);
        (chart, fitted)
    }

    /// A material the design names, or none for "".
    fn named(name: &str) -> OwnMaterial {
        if name.is_empty() {
            OwnMaterial::Unknown
        } else {
            OwnMaterial::Named(name.to_owned())
        }
    }

    #[test]
    fn a_guessed_material_is_no_tick_of_the_design() {
        let range = range(Some(1.40), None);
        for (own, label) in [
            (OwnMaterial::Guessed("Quartz".to_owned()), "Current: Quartz?"),
            (OwnMaterial::Typed(1.544), "Current: RI 1.544"),
            (OwnMaterial::Unknown, "Current"),
        ] {
            let (view, _) = built(&inputs(&range, &own, false), (900.0, 170.0));
            assert!(
                view.ticks
                    .iter()
                    .all(|tick| tick.state != TickState::Current),
                "{own:?}"
            );
            assert!(
                view.chips.iter().all(|chip| !chip.current),
                "{own:?}"
            );
            assert_eq!(view.current.as_ref().expect("current").text, label);
        }
        let view = build(&inputs(&range, &named("quartz"), false)).expect("a view");
        let marked: Vec<&str> = view
            .ticks
            .iter()
            .filter(|tick| tick.state == TickState::Current)
            .map(|tick| tick.label.as_str())
            .collect();
        assert_eq!(marked, ["Quartz"]);
    }

    fn tick<'a>(view: &'a Chart, name: &str) -> &'a Tick {
        view.ticks
            .iter()
            .find(|tick| tick.label == name)
            .expect("the tick")
    }

    #[test]
    fn a_bound_that_is_the_designs_own_index_reads_the_same_everywhere() {
        let mut range = range(Some(1.768), Some(2.3165));
        range.own.n = 1.768;
        let view = build(&inputs(&range, &named("Sapphire"), true)).expect("a view");
        assert_eq!(view.low.text, "Works from 1.768");
        assert_eq!(view.high.as_ref().expect("a high mark").text, "to 2.3165");
        assert!(
            view.works_heading.ends_with("RI 1.768 to 2.3165):"),
            "{}",
            view.works_heading
        );
        assert!(
            view.summary
                .starts_with("RI 1.768, the lowest that works: "),
            "{}",
            view.summary
        );
        assert!(view.outside.contains("below 1.768"), "{}", view.outside);
        assert!(view.outside.contains("above 2.3165"), "{}", view.outside);
    }

    #[test]
    fn the_summary_reads_the_own_row_for_a_bound_at_the_own_index() {
        let mut range = range(Some(1.768), Some(2.3165));
        range.own.n = 1.768;
        range.own.windowing_tilt = 9.0;
        let neighbor = RiGridRow {
            n: 1.76,
            windowing_tilt: 40.0,
            ..range.rows[7]
        };
        range.rows.push(neighbor);
        let view = build(&inputs(&range, &named("Sapphire"), true)).expect("a view");
        assert!(
            view.summary.contains("windowing 9 % tilted"),
            "{}",
            view.summary
        );
        assert!(!view.summary.contains("sampled"), "{}", view.summary);
    }

    #[test]
    fn the_chart_shows_no_version_number() {
        let range = range(Some(1.63), Some(2.31));
        for calibrated in [false, true] {
            let view = build(&inputs(&range, &named("Sapphire"), calibrated)).expect("a view");
            let mut texts = vec![
                view.intro.as_str(),
                view.low.text.as_str(),
                view.limit.text.as_str(),
                view.axis_low.as_str(),
                view.axis_high.as_str(),
                view.summary.as_str(),
                view.works_heading.as_str(),
                view.more_text.as_str(),
                view.more_hint.as_str(),
                view.outside.as_str(),
                view.status.as_str(),
            ];
            texts.extend(view.high.iter().map(|mark| mark.text.as_str()));
            texts.extend(view.current.iter().map(|mark| mark.text.as_str()));
            texts.extend(view.chips.iter().map(|chip| chip.text.as_str()));
            let all = texts.join("\n");
            assert!(!all.contains("threshold"), "{all}");
            assert!(!all.contains(&format!(" v{THRESHOLD_VERSION}")), "{all}");
        }
    }

    #[test]
    fn the_probes_of_the_ends_are_not_counted_as_grid() {
        let mut range = range(Some(1.63), None);
        for n in [1.61, 1.62, 1.63, 1.64] {
            let probe = RiGridRow { n, ..range.rows[4] };
            range.rows.push(probe);
        }
        let view = build(&inputs(&range, &named("Sapphire"), false)).expect("a view");
        assert_eq!(
            view.status,
            "Traced at 27 indices from 1.40 to 2.70, low end to 0.01"
        );
    }

    #[test]
    fn a_range_without_a_low_bound_has_no_view() {
        let range = range(None, None);
        assert!(build(&inputs(&range, &named("Sapphire"), false)).is_none());
    }

    #[test]
    fn uncalibrated_the_range_is_shaded_to_the_edge_and_the_high_end_is_dashed() {
        let range = range(Some(1.63), Some(2.31));
        let (view, fitted) = built(&inputs(&range, &named("Sapphire"), false), (900.0, 170.0));
        assert!((view.band.0 - 17.69).abs() < 0.01 && (view.band.1 - 100.0).abs() < 1e-3);
        let high = view.high.as_ref().expect("a high mark");
        assert_eq!(high.text, "to 2.31 (uncalibrated)");
        let dashed_end = fitted
            .lines
            .iter()
            .find(|(series, _)| *series == SERIES_HIGH_END)
            .expect("the dashed high end");
        assert!(
            dashed_end.1.starts_with("M 70.00 0.00 L 70.00"),
            "{}",
            dashed_end.1
        );
        assert!(
            view.works_heading.ends_with("RI 1.63 and up):"),
            "{}",
            view.works_heading
        );
        assert!(view.status.ends_with("high end not calibrated"));
    }

    /// DT10-2: the chart's dashed lines are the editor's `dash_path` with its 6 px dashes and
    /// 4 px gaps, cut by the plot's pixel size. Fails when the lengths or the measure differ.
    #[test]
    fn the_high_end_is_cut_into_dashes_of_the_plot_height() {
        let range = range(Some(1.63), Some(2.31));
        // 170 px tall: a dash starts every 10 px, 17 in all.
        let (_, fitted) = built(&inputs(&range, &named("Sapphire"), false), (900.0, 170.0));
        let (_, end) = fitted
            .lines
            .iter()
            .find(|(series, _)| *series == SERIES_HIGH_END)
            .expect("the dashed high end");
        assert_eq!(end.split_whitespace().filter(|t| *t == "M").count(), 17);
        assert!(
            end.starts_with("M 70.00 0.00 L 70.00 3.53 M 70.00 5.88"),
            "{end}"
        );
        assert!(end.ends_with("M 70.00 94.12 L 70.00 97.65"), "{end}");
    }

    #[test]
    fn calibrated_the_range_ends_in_a_solid_edge() {
        let range = range(Some(1.63), Some(2.31));
        let (view, fitted) = built(&inputs(&range, &named("Sapphire"), true), (900.0, 170.0));
        assert!((view.band.1 - pct(x_percent(2.31))).abs() < 1e-3);
        assert_eq!(view.high.as_ref().expect("a high mark").text, "to 2.31");
        assert!(
            fitted
                .lines
                .iter()
                .all(|(series, _)| *series != SERIES_HIGH_END)
        );
        assert!(
            view.works_heading.ends_with("RI 1.63 to 2.31):"),
            "{}",
            view.works_heading
        );
    }

    #[test]
    fn the_lists_follow_the_calibration() {
        let range = range(Some(1.63), Some(2.31));
        let low_only = build(&inputs(&range, &named("Sapphire"), false)).expect("a view");
        let both = build(&inputs(&range, &named("Sapphire"), true)).expect("a view");
        // Diamond (2.417) works while only the low bound judges, and does not with both.
        assert_eq!(tick(&low_only, "Diamond").state, TickState::Inside);
        assert_eq!(tick(&both, "Diamond").state, TickState::Outside);
        // Quartz (1.544) is below the low bound either way.
        assert_eq!(tick(&low_only, "Quartz").state, TickState::Outside);
        assert!(low_only.outside.contains("window below 1.63"));
        assert!(!low_only.outside.contains("lose brilliance"));
        assert!(both.outside.contains("lose brilliance above 2.31"));
    }

    /// A design whose own index is below the low bound still lists the materials between that
    /// index and the bound as windowing (below), calibrated or not; the name never vanishes.
    #[test]
    fn a_material_between_the_design_index_and_the_low_bound_is_listed_below() {
        let mut range = range(Some(1.63), Some(2.31));
        range.n0 = 1.30;
        for calibrated in [false, true] {
            let view = build(&inputs(&range, &named("My Glass"), calibrated)).expect("a view");
            // The catalogue has several materials below Quartz, and the
            // sentence names only the first few ("... and 10 more"), so Quartz is judged by its
            // tick and the sentence by its closing clause.
            assert_eq!(
                tick(&view, "Quartz").state,
                TickState::Outside,
                "calibrated {calibrated}"
            );
            assert!(
                view.outside.contains("window below 1.63"),
                "calibrated {calibrated}: {}",
                view.outside
            );
        }
    }

    #[test]
    fn the_design_own_material_is_marked_and_a_custom_one_has_no_tick() {
        let range = range(Some(1.63), None);
        let view = build(&inputs(&range, &named("sapphire"), false)).expect("a view");
        assert_eq!(tick(&view, "Sapphire").state, TickState::Current);
        assert_eq!(
            view.current.as_ref().expect("current").text,
            "Current: sapphire"
        );
        assert!(
            view.chips
                .iter()
                .any(|chip| chip.current && chip.text.starts_with("Sapphire "))
        );
        // A custom material is on the chart as the current line, but not among the ticks.
        let custom = build(&inputs(&range, &named("My Glass"), false)).expect("a view");
        assert!(custom.ticks.iter().all(|tick| tick.label != "My Glass"));
        assert!(
            custom
                .ticks
                .iter()
                .all(|tick| tick.state != TickState::Current)
        );
        assert_eq!(
            custom.current.as_ref().expect("current").text,
            "Current: My Glass"
        );
    }

    #[test]
    fn an_open_ended_range_shades_to_the_edge_in_both_forms() {
        let range = range(Some(1.63), None);
        for calibrated in [false, true] {
            let view = build(&inputs(&range, &named(""), calibrated)).expect("a view");
            assert!((view.band.1 - 100.0).abs() < 1e-3);
            assert!(view.high.is_none());
            assert_eq!(view.current.as_ref().expect("current").text, "Current");
        }
    }

    #[test]
    fn the_chips_are_capped_and_the_rest_is_in_the_hover() {
        let range = range(Some(1.40), None);
        let view = build(&inputs(&range, &named(""), false)).expect("a view");
        assert_eq!(view.chips.len(), CHIP_CAP);
        assert!(view.more_text.starts_with("and "), "{}", view.more_text);
        assert!(view.more_hint.starts_with("Also works in: "));
        assert!(view.outside.contains("none of the built-in materials"));
    }

    #[test]
    fn a_current_material_beyond_the_cap_takes_the_last_shown_place() {
        let range = range(Some(1.40), None);
        let materials = built_in_materials();
        let last = materials.last().expect("a built-in material");
        let displaced = &materials[CHIP_CAP - 1];
        let view = build(&inputs(&range, &named(&last.name), false)).expect("a view");
        let shown: Vec<&Chip> = view.chips.iter().collect();
        assert_eq!(shown.len(), CHIP_CAP);
        let marked: Vec<&&Chip> = shown.iter().filter(|chip| chip.current).collect();
        assert_eq!(marked.len(), 1);
        assert!(marked[0].text.starts_with(&format!("{} ", last.name)));
        assert!(
            shown
                .last()
                .is_some_and(|chip| chip.text.starts_with(&format!("{} ", last.name)))
        );
        assert!(
            shown
                .iter()
                .all(|chip| !chip.text.starts_with(&format!("{} ", displaced.name)))
        );
        assert_eq!(
            view.more_text,
            format!("and {} more", materials.len() - CHIP_CAP)
        );
        assert!(
            view.more_hint.contains(&displaced.name),
            "{}",
            view.more_hint
        );
        assert!(!view.more_hint.contains(&format!("{} ", last.name)));
    }

    #[test]
    fn the_four_lines_share_one_percent_scale_and_the_limit_is_at_84() {
        let range = range(Some(1.63), None);
        let (view, fitted) = built(&inputs(&range, &named(""), false), (900.0, 170.0));
        let series: Vec<i32> = fitted.lines.iter().map(|(series, _)| *series).collect();
        assert_eq!(series, vec![0, 1, 2, 3]);
        assert!((view.limit.at - 84.0).abs() < 1e-3);
        assert_eq!(view.limit.text, "Windowing limit 16 %");
        // Brilliance at 1.40 is 30 %: 70 from the top.
        let brilliance = &fitted.lines[2].1;
        assert!(brilliance.starts_with("M 0.00 70.00"), "{brilliance}");
        assert_eq!(
            (view.axis_low.as_str(), view.axis_high.as_str()),
            ("1.40", "2.70")
        );
    }

    #[test]
    fn the_ticks_are_ordered_and_crowded_names_are_folded() {
        let range = range(Some(1.63), None);
        let (view, fitted) = built(&inputs(&range, &named(""), false), (900.0, 170.0));
        assert!(view.ticks.windows(2).all(|pair| pair[0].x <= pair[1].x));
        assert!(
            fitted.tick_rows.iter().any(Option::is_none),
            "some names fold"
        );
        assert!(fitted.tick_rows.contains(&Some(0)));
        assert!(
            fitted
                .tick_rows
                .iter()
                .all(|row| row.is_none_or(|row| row < 4))
        );
    }
}
