//! What a scenario must see of the figures cards.

/// Why "X is absent" proves nothing here: the card is not on screen, or it is folded.
#[must_use]
pub fn open_card_problem(state: &str, has_card: bool, has_fold: bool) -> Option<String> {
    match (has_card, has_fold) {
        (true, true) => None,
        (false, _) => Some(format!("{state}: the figures card is not on screen")),
        (true, false) => Some(format!("{state}: the figures card is folded")),
    }
}

/// Why a figures card is not folded, or not open, as `folded` wants it.
///
/// The card offers the button of the opposite state: "Show Figures" when it is folded and
/// "Fold Figures" when it is open.
#[must_use]
pub fn fold_problem(labels: &[String], folded: bool) -> Option<String> {
    let has = |wanted: &str| labels.iter().any(|label| label == wanted);
    if has("Show Figures") && has("Fold Figures") {
        return Some("both fold buttons are on screen".to_owned());
    }
    let wanted = if folded {
        "Show Figures"
    } else {
        "Fold Figures"
    };
    (!has(wanted)).then(|| format!("the figures card has no {wanted:?} button"))
}

/// The first-run screen: the flag, the number of Welcome dialogs, the button of the tour.
#[must_use]
pub fn welcome_problem(pending: bool, dialogs: usize, has_tour_button: bool) -> Option<String> {
    match (pending, dialogs, has_tour_button) {
        (false, ..) => Some("no settings file, but the first-run tour is not pending".to_owned()),
        (true, 0, _) => Some("the Welcome dialog is not on screen".to_owned()),
        (true, 1, true) => None,
        (true, 1, false) => Some("the Welcome dialog has no \"Take the 2-Minute Tour\"".to_owned()),
        (true, ..) => Some(format!("{dialogs} Welcome dialogs are on screen")),
    }
}

/// The label of the row `name` ("Brilliance 62.1 %") among the labels of the view.
///
/// The name is followed by one space and a digit, so "Fire" does not take "Fire Index 0.4" and
/// a row that was not measured is no row. The change since a Baseline, which a row's label
/// carries behind the value, is left off: a card copies the name and the value only.
#[must_use]
pub fn figure_row<'a>(labels: &'a [String], name: &str) -> Option<&'a str> {
    labels.iter().find_map(|label| {
        let value = label.strip_prefix(name)?.strip_prefix(' ')?;
        if !value.starts_with(|first: char| first.is_ascii_digit()) {
            return None;
        }
        label.split(", change ").next()
    })
}

/// Why `copied` is not what the card shows: heading, rows in order, light line.
#[must_use]
pub fn copied_card_problem(
    copied: &str,
    scored: &str,
    rows: &[&str],
    light_start: &str,
) -> Option<String> {
    let lines: Vec<&str> = copied.lines().collect();
    let shown = rows.len() + 2;
    if lines.len() != shown {
        return Some(format!(
            "{} lines were copied, {shown} are shown",
            lines.len()
        ));
    }
    let wanted = std::iter::once(&scored).chain(rows);
    for (at, (&got, &wanted)) in lines.iter().zip(wanted).enumerate() {
        if got != wanted {
            return Some(format!(
                "line {} reads {got:?}, the card shows {wanted:?}",
                at + 1
            ));
        }
    }
    let light = lines.last()?;
    (!light.starts_with(light_start))
        .then(|| format!("the light line reads {light:?}, not {light_start:?}"))
}

/// Whether the card holds a real measurement of the current stone.
#[must_use]
pub fn metrics_unready(
    held: &str,
    shown: &str,
    measured: bool,
    no_light: bool,
    failure: &str,
) -> Option<&'static str> {
    if held.is_empty() || shown != held {
        return Some("the figures belong to a different stone or have no stone identity");
    }
    if !failure.is_empty() || no_light || !measured {
        return Some("the current stone has no successful, lit figures to copy");
    }
    None
}

/// The live card's numeric fields, read before invoking the copy callback.
#[derive(Clone, Copy, Debug)]
pub struct CopyMetricsValues {
    /// Brilliance, in percent.
    pub brilliance: f32,
    /// Fire, in percent when measured.
    pub fire: Option<f32>,
    /// Scintillation, in percent when measured.
    pub scintillation: Option<f32>,
    /// Windowing, in percent.
    pub windowing: f32,
    /// Extinction, in percent.
    pub extinction: f32,
    /// Contrast, when measured.
    pub contrast: Option<f32>,
}

impl CopyMetricsValues {
    /// The visible live card shows the three main percentages rounded to whole numbers.
    #[must_use]
    pub fn displayed_problem(self, labels: &[String]) -> Option<String> {
        [
            ("Brilliance", self.brilliance),
            ("Windowing", self.windowing),
            ("Extinction", self.extinction),
        ]
        .into_iter()
        .find_map(|(name, value)| {
            let expected = format!("{name} {:.0} %", value.round());
            (!value.is_finite() || figure_row(labels, name) != Some(expected.as_str()))
                .then(|| format!("the visible live card does not show {expected}"))
        })
    }

    /// The copy must have one receipt, no opener, and the score and numbers of this result.
    #[must_use]
    pub fn receipt_problem(
        self,
        scored: &str,
        copies: &[String],
        opens: &[String],
    ) -> Option<String> {
        if !opens.is_empty() {
            return Some("copying the figures opened a target".to_owned());
        }
        let [payload] = copies else {
            return Some(format!("expected one metrics copy, got {}", copies.len()));
        };
        if payload.trim().is_empty() {
            return Some("the metrics copy is empty".to_owned());
        }
        let mut lines = payload.lines();
        if scored.trim().is_empty()
            || lines.next() != Some("Optical Metrics:")
            || lines.next().and_then(|line| line.strip_prefix("• ")) != Some(scored)
        {
            return Some("the metrics copy does not identify the shown score".to_owned());
        }
        let fields = [
            ("Brilliance", Some(self.brilliance), "%"),
            ("Fire", self.fire, "%"),
            ("Scintillation", self.scintillation, "%"),
            ("Windowing", Some(self.windowing), "%"),
            ("Extinction", Some(self.extinction), "%"),
            ("Contrast", self.contrast, ""),
        ];
        for (name, value, unit) in fields {
            if let Some(value) = value {
                let expected = format!("• {name}: {value:.1}{unit}");
                if !value.is_finite() || lines.next() != Some(expected.as_str()) {
                    return Some(format!("the copied {name} differs from the shown figure"));
                }
            }
        }
        let extra = lines.any(|line| {
            line.strip_prefix("• ")
                .and_then(|line| line.split_once(':'))
                .is_some_and(|(name, _)| fields.iter().any(|field| field.0 == name))
        });
        extra.then(|| "the copy contains an extra metric row".to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::{
        CopyMetricsValues, copied_card_problem, figure_row, fold_problem, metrics_unready,
        open_card_problem, welcome_problem,
    };

    const LIVE_VALUES: CopyMetricsValues = CopyMetricsValues {
        brilliance: 62.125,
        fire: Some(5.22),
        scintillation: None,
        windowing: 12.22,
        extinction: 25.625,
        contrast: Some(44.125),
    };

    #[test]
    fn metrics_copy_requires_the_held_stones_successful_measurement() {
        assert_eq!(metrics_unready("held", "held", true, false, ""), None);
        for (held, shown, measured, no_light, failure) in [
            ("held", "other", true, false, ""),
            ("", "", true, false, ""),
            ("held", "", true, false, ""),
            ("held", "held", false, false, ""),
            ("held", "held", true, true, ""),
            ("held", "held", true, false, "evaluation failed"),
        ] {
            assert!(metrics_unready(held, shown, measured, no_light, failure).is_some());
        }
    }

    #[test]
    fn the_live_metrics_receipt_matches_the_visible_card_and_is_the_only_effect() {
        let labels = ["Brilliance 62 %", "Windowing 12 %", "Extinction 26 %"].map(str::to_owned);
        assert!(LIVE_VALUES.displayed_problem(&labels).is_none());
        assert!(LIVE_VALUES.displayed_problem(&labels[..2]).is_some());

        let scored = "Scored under the grading tray";
        let valid = "Optical Metrics:\n• Scored under the grading tray\n• Brilliance: 62.1%\n\
                     • Fire: 5.2%\n• Windowing: 12.2%\n• Extinction: 25.6%\n• Contrast: 44.1"
            .to_owned();
        let problem = |copies: &[String], opens: &[String]| {
            LIVE_VALUES.receipt_problem(scored, copies, opens)
        };
        assert_eq!(problem(std::slice::from_ref(&valid), &[]), None);
        assert!(problem(&[], &[]).is_some());
        assert!(problem(&[" ".into()], &[]).is_some());
        assert!(problem(&[valid.clone(), valid.clone()], &[]).is_some());
        assert!(problem(std::slice::from_ref(&valid), &["unexpected".into()]).is_some());
        for wrong in [
            valid.replace("62.1%", "62.9%"),
            valid.replace("the grading tray", "a different light"),
            valid.replace("Fire: 5.2%", "Scintillation: 5.2%"),
            format!("{valid}\n• Scintillation: 0.0%"),
        ] {
            assert!(problem(&[wrong], &[]).is_some());
        }
    }

    #[test]
    fn a_fold_press_that_changed_nothing_is_named() {
        const NO_SHOW: &str = "the figures card has no \"Show Figures\" button";
        const NO_FOLD: &str = "the figures card has no \"Fold Figures\" button";
        let cases: [(&[&str], bool, Option<&str>); 7] = [
            (&["Show Figures"], true, None),
            (&["Fold Figures"], false, None),
            (&["Fold Figures"], true, Some(NO_SHOW)),
            (&["Show Figures"], false, Some(NO_FOLD)),
            (&["Hide Figures"], true, Some(NO_SHOW)),
            (&[], false, Some(NO_FOLD)),
            (
                &["Show Figures", "Fold Figures"],
                true,
                Some("both fold buttons are on screen"),
            ),
        ];
        for (labels, folded, wanted) in cases {
            let labels: Vec<String> = labels.iter().map(|&label| label.to_owned()).collect();
            assert_eq!(
                fold_problem(&labels, folded).as_deref(),
                wanted,
                "{labels:?} {folded}"
            );
        }
    }

    #[test]
    fn an_absence_counts_only_on_an_open_card() {
        let cases = [
            (true, true, None),
            (
                false,
                false,
                Some("unmeasured: the figures card is not on screen"),
            ),
            (
                false,
                true,
                Some("unmeasured: the figures card is not on screen"),
            ),
            (true, false, Some("unmeasured: the figures card is folded")),
        ];
        for (has_card, has_fold, wanted) in cases {
            assert_eq!(
                open_card_problem("unmeasured", has_card, has_fold).as_deref(),
                wanted,
                "{has_card} {has_fold}"
            );
        }
    }

    #[test]
    fn the_first_run_shows_one_welcome_dialog_with_its_tour() {
        const NOT_PENDING: &str = "no settings file, but the first-run tour is not pending";
        let cases = [
            (true, 1, true, None),
            (false, 1, true, Some(NOT_PENDING)),
            (false, 0, false, Some(NOT_PENDING)),
            (true, 0, false, Some("the Welcome dialog is not on screen")),
            (true, 2, true, Some("2 Welcome dialogs are on screen")),
            (
                true,
                1,
                false,
                Some("the Welcome dialog has no \"Take the 2-Minute Tour\""),
            ),
        ];
        for (pending, dialogs, button, wanted) in cases {
            assert_eq!(
                welcome_problem(pending, dialogs, button).as_deref(),
                wanted,
                "{pending} {dialogs} {button}"
            );
        }
    }

    #[test]
    fn the_row_of_a_figure_is_found_by_its_whole_name() {
        let labels = [
            "Fire Index 0.4",
            "Firelight 3",
            "Fire",
            "Fire 12.3 %",
            "Contrast, not measured",
            "Brilliance 62.1 %",
        ]
        .map(str::to_owned);
        assert_eq!(figure_row(&labels, "Brilliance"), Some("Brilliance 62.1 %"));
        assert_eq!(figure_row(&labels, "Fire"), Some("Fire 12.3 %"));
        assert_eq!(figure_row(&labels, "Contrast"), None);
        assert_eq!(figure_row(&labels, "Windowing"), None);
        assert_eq!(figure_row(&[], "Fire"), None);
    }

    #[test]
    fn the_change_since_a_baseline_is_no_part_of_the_row() {
        let labels = ["Fire 12.3 %, change +0.0".to_owned()];
        assert_eq!(figure_row(&labels, "Fire"), Some("Fire 12.3 %"));
    }

    #[test]
    fn the_copied_text_is_what_the_card_shows() {
        const SCORED: &str = "Scored under the grading tray, head shadow 16\u{b0}";
        const ROWS: [&str; 2] = ["Brilliance 62.1 %", "Fire 12.3 %"];
        const LIGHT: &str = "Light: Brilliance 40.0 % \u{b7} Glare 5.0 %";
        const FULL: &str = "Light: Brilliance 40.0 % \u{b7} Glare 5.0 % \u{b7} Leak 7.0 %";

        let cases: [(&[&str], Option<&str>); 7] = [
            (&[SCORED, ROWS[0], ROWS[1], FULL], None),
            (
                &[SCORED, ROWS[0], FULL],
                Some("3 lines were copied, 4 are shown"),
            ),
            (&[], Some("0 lines were copied, 4 are shown")),
            (
                &[SCORED, ROWS[0], "Fire 21.3 %", FULL],
                Some("line 3 reads \"Fire 21.3 %\", the card shows \"Fire 12.3 %\""),
            ),
            (
                &[SCORED, ROWS[1], ROWS[0], FULL],
                Some("line 2 reads \"Fire 12.3 %\", the card shows \"Brilliance 62.1 %\""),
            ),
            (
                &["Optical Metrics:", ROWS[0], ROWS[1], FULL],
                Some(
                    "line 1 reads \"Optical Metrics:\", the card shows \
                     \"Scored under the grading tray, head shadow 16\u{b0}\"",
                ),
            ),
            (
                &[SCORED, ROWS[0], ROWS[1], "Light: Brilliance 41.0 %"],
                Some(
                    "the light line reads \"Light: Brilliance 41.0 %\", not \
                     \"Light: Brilliance 40.0 % \u{b7} Glare 5.0 %\"",
                ),
            ),
        ];
        for (lines, wanted) in cases {
            let copied = lines.join("\n");
            assert_eq!(
                copied_card_problem(&copied, SCORED, &ROWS, LIGHT).as_deref(),
                wanted,
                "{copied:?}"
            );
        }
    }
}
