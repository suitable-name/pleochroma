//! The words of the question that stands before the app closes.

use super::risk::{self, Risk};
use crate::CloseQuestion;

/// What the message says about a dirty design.
const DIRTY_DESIGN_MESSAGE: &str =
    "Closing the window will discard the current design's unsaved changes.";

/// What the message says when nothing is left to name.
const NOTHING_LEFT_MESSAGE: &str = "Review the current design before closing.";

/// What Save would do; "" without a Save button.
fn save_hint(save_label: &str, risks: &[Risk]) -> &'static str {
    if save_label.is_empty() {
        ""
    } else if risks.iter().any(|risk| matches!(risk, Risk::Unsaved(_))) {
        "Save the design. The other unsaved work listed above is asked about afterwards."
    } else {
        "Save the design first, then close the window."
    }
}

/// What the button that closes would do.
fn close_hint(dirty: bool, risks: &[Risk], settings_failed: bool) -> &'static str {
    let unsaved = dirty || risks.iter().any(|risk| matches!(risk, Risk::Unsaved(_)));
    let running = risks.iter().any(|risk| matches!(risk, Risk::Running(_)));
    match (unsaved, settings_failed) {
        (true, false) => "Close without saving. What is listed above as unsaved is lost.",
        (true, true) => {
            "Close without saving. What is listed above as unsaved is lost, and the changes \
             to the settings too."
        }
        (false, true) => {
            "Close although the settings could not be saved. The changes to them are lost."
        }
        (false, false) if running => "Close now. The work listed above stops.",
        (false, false) => "Close the window now.",
    }
}

/// The whole question: its heading, its message, and the labels and hints of its two answers.
///
/// `settings_risk` is the finished sentence about settings that cannot be saved.
pub(super) fn question(dirty: bool, risks: &[Risk], settings_risk: Option<&str>) -> CloseQuestion {
    let unsaved = dirty || risks.iter().any(|risk| matches!(risk, Risk::Unsaved(_)));
    let heading = match (settings_risk, unsaved) {
        (_, true) => "Unsaved Changes",
        (Some(_), false) => "Settings Not Saved",
        (None, false) => "Close Pleochroma Cut?",
    };
    let close_label = if settings_risk.is_none() && unsaved {
        "Discard"
    } else {
        "Close Anyway"
    };
    let mut sentences: Vec<&str> = dirty.then_some(DIRTY_DESIGN_MESSAGE).into_iter().collect();
    sentences.extend(risks.iter().map(Risk::sentence));
    sentences.extend(settings_risk);
    let message = if sentences.is_empty() {
        NOTHING_LEFT_MESSAGE.to_owned()
    } else {
        sentences.join(" ")
    };
    let save_label = risk::save_label(dirty, risks);
    CloseQuestion {
        heading: heading.into(),
        message: message.into(),
        save_label: save_label.into(),
        save_hint: save_hint(save_label, risks).into(),
        close_label: close_label.into(),
        close_hint: close_hint(dirty, risks, settings_risk.is_some()).into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One case: what there is, and the heading, message and labels it gives.
    struct Row {
        dirty: bool,
        risks: Vec<Risk>,
        settings: Option<&'static str>,
        said: [String; 4],
    }

    fn row(
        dirty: bool,
        risks: &[Risk],
        settings: Option<&'static str>,
        said: [&str; 4],
    ) -> Row {
        Row {
            dirty,
            risks: risks.to_vec(),
            settings,
            said: said.map(str::to_owned),
        }
    }

    #[test]
    fn the_question_says_what_would_happen() {
        const E: &str = "Settings could not be saved. read-only Closing anyway may lose recent \
                         settings changes.";
        const HELD: &str = "Bench. Closing anyway loses what is not saved.";
        const D: &str = "Closing the window will discard the current design's unsaved changes.";
        const UNSAVED: &str = "Unsaved Changes";
        const CLOSE: &str = "Close Pleochroma Cut?";
        const SETTINGS: &str = "Settings Not Saved";
        const ANYWAY: &str = "Close Anyway";
        let u = Risk::Unsaved("U.".to_owned());
        let r = Risk::Running("R.".to_owned());
        let with_r = format!("{D} R.");
        let with_both = format!("{D} U. R.");
        let with_e = format!("{D} {E}");
        let rows = [
            row(true, &[], None, [UNSAVED, D, "Save", "Discard"]),
            row(true, std::slice::from_ref(&r), None, [UNSAVED, &with_r, "Save", "Discard"]),
            row(
                true,
                &[u.clone(), r.clone()],
                None,
                [UNSAVED, &with_both, "Save Design", "Discard"],
            ),
            row(false, std::slice::from_ref(&u), None, [UNSAVED, "U.", "", "Discard"]),
            row(false, std::slice::from_ref(&r), None, [CLOSE, "R.", "", ANYWAY]),
            row(
                false,
                &[],
                None,
                [CLOSE, "Review the current design before closing.", "", ANYWAY],
            ),
            row(false, &[], Some(E), [SETTINGS, E, "", ANYWAY]),
            row(
                false,
                std::slice::from_ref(&r),
                Some(E),
                [SETTINGS, &format!("R. {E}"), "", ANYWAY],
            ),
            row(true, &[], Some(E), [UNSAVED, &with_e, "Save", ANYWAY]),
            row(
                false,
                std::slice::from_ref(&u),
                Some(E),
                [UNSAVED, &format!("U. {E}"), "", ANYWAY],
            ),
            row(false, &[], Some(HELD), [SETTINGS, HELD, "", ANYWAY]),
        ];
        for (index, case) in rows.into_iter().enumerate() {
            let [heading, message, save_label, close_label] = case.said;
            let asked = question(case.dirty, &case.risks, case.settings);
            assert_eq!(
                [
                    asked.heading,
                    asked.message,
                    asked.save_label,
                    asked.close_label,
                ],
                [heading, message, save_label, close_label],
                "row {index}"
            );
        }
    }

    #[test]
    fn each_answer_of_the_question_says_what_it_does() {
        const SAVE: &str = "Save the design first, then close the window.";
        const SAVE_DESIGN: &str =
            "Save the design. The other unsaved work listed above is asked about afterwards.";
        const LOST: &str = "Close without saving. What is listed above as unsaved is lost.";
        const LOST_BOTH: &str = "Close without saving. What is listed above as unsaved is lost, \
                                 and the changes to the settings too.";
        const SETTINGS: &str =
            "Close although the settings could not be saved. The changes to them are lost.";
        const STOPS: &str = "Close now. The work listed above stops.";
        const NOW: &str = "Close the window now.";
        const FULL: Option<&str> = Some("disk full");
        type Case = (
            bool,
            Vec<Risk>,
            Option<&'static str>,
            &'static str,
            &'static str,
        );
        let u = Risk::Unsaved("U.".to_owned());
        let r = Risk::Running("R.".to_owned());
        let cases: [Case; 12] = [
            (true, vec![], None, SAVE, LOST),
            (true, vec![r.clone()], None, SAVE, LOST),
            (true, vec![u.clone(), r.clone()], None, SAVE_DESIGN, LOST),
            (true, vec![u.clone()], None, SAVE_DESIGN, LOST),
            (false, vec![u.clone()], None, "", LOST),
            (false, vec![r.clone()], None, "", STOPS),
            (false, vec![], None, "", NOW),
            (false, vec![], FULL, "", SETTINGS),
            (false, vec![r], FULL, "", SETTINGS),
            (true, vec![], FULL, SAVE, LOST_BOTH),
            (false, vec![u.clone()], FULL, "", LOST_BOTH),
            (true, vec![u], FULL, SAVE_DESIGN, LOST_BOTH),
        ];
        for (dirty, risks, settings, save, close) in cases {
            let asked = question(dirty, &risks, settings);
            assert_eq!(asked.save_hint.as_str(), save, "{dirty} {risks:?} {settings:?}");
            assert_eq!(asked.close_hint.as_str(), close, "{dirty} {risks:?} {settings:?}");
            assert_eq!(asked.save_hint.is_empty(), asked.save_label.is_empty());
            assert!(!asked.save_hint.contains("is lost"));
        }
    }
}
