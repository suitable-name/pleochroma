//! What closing the app would lose or stop, as data: the words of the question and the answers
//! to it follow from this list.

/// Something that closing the app would lose or stop, as a full sentence for the cutter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Risk {
    /// Something that was not saved and would be lost.
    Unsaved(String),
    /// Work that is running and would be stopped.
    Running(String),
}

impl Risk {
    /// The sentence for the cutter.
    #[must_use]
    pub const fn sentence(&self) -> &str {
        match self {
            Self::Unsaved(sentence) | Self::Running(sentence) => sentence.as_str(),
        }
    }
}

/// The risks with the unsaved ones first; the order within each kind stays.
#[must_use]
pub fn unsaved_first(mut risks: Vec<Risk>) -> Vec<Risk> {
    risks.sort_by_key(|risk| matches!(risk, Risk::Running(_)));
    risks
}

/// The label of the button that saves, "" when there is nothing to save.
///
/// It says "Save Design" when other edits are not saved either, so that nobody expects more
/// from it.
#[must_use]
pub fn save_label(dirty: bool, risks: &[Risk]) -> &'static str {
    if !dirty {
        ""
    } else if risks.iter().any(|risk| matches!(risk, Risk::Unsaved(_))) {
        "Save Design"
    } else {
        "Save"
    }
}

/// What pressing Save accepts of the risks on screen: the running work, and nothing else.
#[must_use]
pub fn accepted_by_save(mut risks: Vec<Risk>) -> Vec<Risk> {
    risks.retain(|risk| matches!(risk, Risk::Running(_)));
    risks
}

/// Whether `now` holds a risk that was not accepted.
#[must_use]
pub fn adds_to(now: &[Risk], accepted: &[Risk]) -> bool {
    now.iter().any(|risk| !accepted.contains(risk))
}

/// Whether the question comes again after a save: the save was refused, the design moved on or
/// is still dirty, or something turned up that was not accepted.
#[must_use]
pub fn asks_again(
    accepted: bool,
    same_revision: bool,
    dirty: bool,
    now: &[Risk],
    known: &[Risk],
) -> bool {
    !accepted || !same_revision || dirty || adds_to(now, known)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unsaved(sentence: &str) -> Risk {
        Risk::Unsaved(sentence.to_owned())
    }

    fn running(sentence: &str) -> Risk {
        Risk::Running(sentence.to_owned())
    }

    #[test]
    fn a_risk_is_unsaved_or_running_and_the_unsaved_ones_come_first() {
        let risks = vec![running("a"), unsaved("b"), running("c"), unsaved("d")];
        let sentences: Vec<&str> = risks.iter().map(Risk::sentence).collect();
        assert_eq!(sentences, ["a", "b", "c", "d"]);
        assert_eq!(
            unsaved_first(risks),
            [unsaved("b"), unsaved("d"), running("a"), running("c")]
        );
        assert_eq!(unsaved_first(Vec::new()), [] as [Risk; 0]);
    }

    #[test]
    fn save_says_that_it_saves_the_design() {
        for (dirty, risks, label) in [
            (true, Vec::new(), "Save"),
            (true, vec![running("r")], "Save"),
            (true, vec![unsaved("u")], "Save Design"),
            (false, vec![unsaved("u")], ""),
            (false, Vec::new(), ""),
        ] {
            assert_eq!(save_label(dirty, &risks), label, "{dirty} {risks:?}");
        }
    }

    #[test]
    fn an_accepted_risk_is_not_asked_again() {
        let layouts = "3 unsaved results";
        let known = vec![unsaved(layouts), running("job")];
        for (now, adds) in [
            (known.clone(), false),
            (vec![running("job")], false),
            (Vec::new(), false),
            (vec![running("new")], true),
            (vec![unsaved("4 unsaved results")], true),
            (vec![unsaved("job")], true),
        ] {
            assert_eq!(adds_to(&now, &known), adds, "{now:?}");
        }
        assert!(!adds_to(&[], &[]));
        assert_eq!(accepted_by_save(known), [running("job")]);
    }

    #[test]
    fn a_save_receipt_closes_or_asks() {
        let r = running("r");
        let u = unsaved("u");
        let rows = [
            (true, true, false, vec![r.clone()], false),
            (true, true, false, Vec::new(), false),
            (false, true, false, vec![r.clone()], true),
            (true, false, false, vec![r.clone()], true),
            (true, true, true, vec![r.clone()], true),
            (true, true, false, vec![u, r.clone()], true),
        ];
        let known = [r];
        for (row, (accepted, same_revision, dirty, now, asks)) in rows.into_iter().enumerate() {
            assert_eq!(
                asks_again(accepted, same_revision, dirty, &now, &known),
                asks,
                "row {row}"
            );
        }
    }
}
