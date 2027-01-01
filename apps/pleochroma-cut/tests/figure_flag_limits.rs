//! The figures card flags by the model's verdicts and holds no limit of its own. That the limits
//! reach the running window is checked by the UI harness scenario
//! `the_flag_limits_reach_the_card`.

use pleochroma_cut_test_support::app_source::source;
use pleochroma_rules::SourceText;

/// The lines of the folded card text that use the windowing or extinction figure other than to
/// print it: as the text of a row and as the length of its bar.
fn figures_left(folded: &str) -> Vec<String> {
    let mut left = folded.to_owned();
    let figures = ["windowing-pct", "extinction-pct"];
    for figure in figures {
        for printed in [
            format!("Math.round(ViewportModel.{figure}) +"),
            format!("ViewportModel.{figure} / 100.0,"),
        ] {
            left = left.replace(&printed, "");
        }
    }
    left.lines()
        .filter(|line| figures.iter().any(|figure| line.contains(figure)))
        .map(|line| line.trim().to_owned())
        .collect()
}

#[test]
fn a_limit_of_the_card_itself_is_found() {
    let cases = [
        ("x: 5 < ViewportModel.windowing_pct;", 1),
        ("property <float> w: ViewportModel.windowing_pct;", 1),
        ("y: ViewportModel.extinction-pct >= 3;", 1),
        ("t: Math.round(ViewportModel.windowing_pct) + \" %\";", 0),
        (
            "f: fig(\"Windowing\", \"\", ViewportModel.windowing_pct / 100.0, c, d);",
            0,
        ),
        ("f: ViewportModel.extinction_pct / 100.0 > 0.1;", 1),
    ];
    for (text, lines) in cases {
        let folded = SourceText::new("a.slint", text)
            .unwrap_or_else(|| panic!("read sample"))
            .folded();
        assert_eq!(figures_left(&folded).len(), lines, "{text}");
    }
}

/// Both forms of the card, open and folded, read the flags, and neither does more with the two
/// figures than print them.
#[test]
fn the_view_card_holds_no_flag_literal() {
    let card = source("ui/components/gem_viewport/live_figures.slint").folded();
    for flagged in [
        "ViewportModel.windowing-flagged",
        "ViewportModel.extinction-flagged",
    ] {
        assert_eq!(card.matches(flagged).count(), 2, "both forms: {flagged}");
    }
    assert_eq!(
        figures_left(&card),
        [] as [String; 0],
        "the card only prints the figures; their limits live in `ViewportModel` \
         (ui/models/viewport.slint)"
    );
}
