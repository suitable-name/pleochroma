//! Source pins for the Angle Sweep dialog in a short window: the body scrolls between a fixed
//! header and footer, and a tap on the chart selects the angle under the finger. The width of
//! the table is measured on the real layout, by the unit and harness tests.

const DIALOG: &str = include_str!("../../../../ui/components/sweep_dialog.slint");
const CHART: &str = include_str!("../../../../ui/components/sweep_dialog/sweep_chart.slint");
const TWO_TIER: &str = include_str!("../../../../ui/components/sweep_dialog/sweep_two_tier.slint");

fn position(source: &str, needle: &str) -> usize {
    source
        .find(needle)
        .unwrap_or_else(|| panic!("{needle:?} is not in the source"))
}

/// The form, the chart and the table sit inside one `ScrollView`; the footer buttons (Use This
/// Angle, Copy CSV, Save CSV, Close) come after it.
#[test]
fn the_sweep_body_scrolls_between_a_fixed_header_and_footer() {
    let scroll = position(DIALOG, "ScrollView {");
    let form = position(DIALOG, "SweepForm {}");
    let table = position(DIALOG, "SweepTable {");
    let footer = position(DIALOG, "use_button");
    assert!(scroll < form && form < table && table < footer);
    assert!(
        DIALOG.contains("min-height: 460px;"),
        "the results keep room for the chart, four lines of legend and a few rows, and the \
         body scrolls below that"
    );
}

/// The Two Tiers mode has the same frame: the form and the map scroll, the status line and
/// the buttons stay below them.
#[test]
fn the_two_tier_body_scrolls_between_the_header_and_the_footer() {
    let scroll = position(TWO_TIER, "ScrollView {");
    let map = position(TWO_TIER, "SweepHeatmap {");
    let status = position(TWO_TIER, "SweepModel.status_text");
    let footer = position(TWO_TIER, "text: \"Use These Angles\"");
    assert!(scroll < map && map < status && status < footer);
}

/// A tap reads the angle from its own position: the press feeds the hover and the click asks
/// again before it selects.
#[test]
fn a_tap_on_the_chart_selects_the_angle_under_the_finger() {
    assert!(CHART.contains("event.kind == PointerEventKind.down"));
    // Line endings and indentation of the source do not matter: the click handler is the one
    // whose first statement focuses the plot.
    let chart = CHART.replace("\r\n", "\n");
    let after = chart
        .match_indices("clicked => {")
        .map(|(at, found)| &chart[at + found.len()..])
        .find(|rest| rest.trim_start().starts_with("plot_focus.focus();"))
        .expect("the click handler that focuses the plot is in the chart");
    let hover = position(after, "SweepModel.chart_hover(self.mouse-x / self.width);");
    let select = position(after, "SweepModel.select_row(SweepModel.hover_row);");
    assert!(
        hover < select,
        "the click reads the position before it selects"
    );
}
