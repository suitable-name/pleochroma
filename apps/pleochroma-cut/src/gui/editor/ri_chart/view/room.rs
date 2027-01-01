//! What of the chart depends on the room the plot has: the dashes, the row of each material name
//! and the chip rows. It gets no range, so a resize cannot build the chart again.

use super::Chart;
use super::super::layout::{chip_width_px, estimated_label_px, label_rows, wrap_rows};
use pleochroma_editor::sweep::{DASH_PX, GAP_PX, dash_path};

/// The room the plot has.
#[derive(Debug, Clone)]
pub(in crate::gui::editor::ri_chart) struct Room {
    /// The plot's size in pixels (dash length, label room, chip rows).
    pub(in crate::gui::editor::ri_chart) plot_px: (f64, f64),
    /// The label rows the plot reserves under the ticks.
    pub(in crate::gui::editor::ri_chart) label_rows: usize,
    /// The drawn width of the name of each tick, by its position; `None` or a missing entry
    /// while it is not known.
    pub(in crate::gui::editor::ri_chart) label_widths: Vec<Option<f64>>,
}

/// What depends on the room.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::gui::editor::ri_chart) struct Fit {
    /// `(series, path data)` of every line, the dashed ones cut.
    pub(in crate::gui::editor::ri_chart) lines: Vec<(i32, String)>,
    /// The label row of each tick, or `None` when the name is folded into the chips.
    pub(in crate::gui::editor::ri_chart) tick_rows: Vec<Option<usize>>,
    /// The positions in `Chart::chips` of the chips of each row.
    pub(in crate::gui::editor::ri_chart) chip_rows: Vec<Vec<usize>>,
}

/// Fits `chart` into `room`.
pub(in crate::gui::editor::ri_chart) fn fit(chart: &Chart, room: &Room) -> Fit {
    let lines = chart
        .lines
        .iter()
        .map(|line| {
            let commands = if line.dashed {
                dash_path(&line.commands, room.plot_px, DASH_PX, GAP_PX)
            } else {
                line.commands.clone()
            };
            (line.series, commands)
        })
        .filter(|(_, commands)| !commands.is_empty())
        .collect();
    let names: Vec<(f64, f64)> = chart
        .ticks
        .iter()
        .enumerate()
        .map(|(index, tick)| {
            let width = room
                .label_widths
                .get(index)
                .copied()
                .flatten()
                .unwrap_or_else(|| estimated_label_px(&tick.label));
            (f64::from(tick.x) / 100.0 * room.plot_px.0, width)
        })
        .collect();
    let chips: Vec<f64> = chart
        .chips
        .iter()
        .map(|chip| chip_width_px(&chip.text))
        .collect();
    Fit {
        lines,
        tick_rows: label_rows(&names, room.plot_px.0, room.label_rows),
        chip_rows: wrap_rows(&chips, room.plot_px.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::{
        Inputs, Tick, TickState, build,
        tests::{built, range},
    };
    use super::super::super::text::OwnMaterial;

    fn sapphire() -> OwnMaterial {
        OwnMaterial::Named("Sapphire".to_owned())
    }

    fn line(fit: &Fit, series: i32) -> &str {
        fit.lines
            .iter()
            .find(|(found, _)| *found == series)
            .map(|(_, commands)| commands.as_str())
            .expect("the line")
    }

    #[test]
    fn a_resize_changes_only_the_fit() {
        let range = range(Some(1.63), Some(2.31));
        let own = sapphire();
        let chart = build(&Inputs {
            range: &range,
            own: &own,
            calibrated: false,
        })
        .expect("a chart");
        let at = |plot_px| {
            fit(
                &chart,
                &Room {
                    plot_px,
                    label_rows: 4,
                    label_widths: Vec::new(),
                },
            )
        };
        let wide = at((900.0, 170.0));
        let again = at((900.0, 170.0));
        let narrow = at((400.0, 170.0));
        let tall = at((900.0, 230.0));

        assert_eq!(wide, again);
        for series in [0, 2, 3] {
            assert_eq!(line(&wide, series), line(&narrow, series), "{series}");
            assert_eq!(line(&wide, series), line(&tall, series), "{series}");
        }
        assert_ne!(line(&wide, 1), line(&narrow, 1));
        assert_eq!(line(&wide, 4), line(&narrow, 4));
        assert_ne!(line(&wide, 4), line(&tall, 4));
        assert!(narrow.chip_rows.len() > wide.chip_rows.len());
        let folded = |fit: &Fit| fit.tick_rows.iter().filter(|row| row.is_none()).count();
        assert!(folded(&narrow) >= folded(&wide));
        for found in [&wide, &narrow, &tall] {
            let order: Vec<usize> = found.chip_rows.iter().flatten().copied().collect();
            assert_eq!(order, (0..chart.chips.len()).collect::<Vec<_>>());
        }
    }

    #[test]
    fn a_line_without_points_is_dropped() {
        let mut range = range(Some(1.63), Some(2.31));
        range.rows.truncate(1);
        let own = sapphire();
        let (_, fitted) = built(
            &Inputs {
                range: &range,
                own: &own,
                calibrated: false,
            },
            (900.0, 170.0),
        );
        let series: Vec<i32> = fitted.lines.iter().map(|(series, _)| *series).collect();
        assert_eq!(series, [4]);
    }

    #[test]
    fn measured_widths_replace_the_estimate() {
        let range = range(Some(1.63), None);
        let own = sapphire();
        let (mut chart, _) = built(
            &Inputs {
                range: &range,
                own: &own,
                calibrated: false,
            },
            (900.0, 170.0),
        );
        chart.ticks = [(0.0, "Jet"), (10.0, "Ice")]
            .map(|(x, label)| Tick {
                x,
                label: label.to_owned(),
                state: TickState::Outside,
            })
            .to_vec();
        for (label_widths, expected) in [
            (vec![], [Some(0), Some(0)]),
            (vec![Some(40.0), Some(15.0)], [Some(0), Some(1)]),
            (vec![None, Some(15.0)], [Some(0), Some(0)]),
        ] {
            let room = Room {
                plot_px: (300.0, 170.0),
                label_rows: 4,
                label_widths,
            };
            assert_eq!(fit(&chart, &room).tick_rows, expected, "{room:?}");
        }
    }
}
