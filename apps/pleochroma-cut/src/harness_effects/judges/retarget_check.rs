//! What the Retarget dialog must show after a check to count, over plain values.

/// Which check of the scenario a verdict belongs to.
#[derive(Clone, Copy, Debug)]
pub enum CheckStep {
    /// The check of a target known to be valid, before any fault.
    Control,
    /// The check whose validation was made to fail.
    AfterFault,
    /// The check after the failed one.
    Next,
}

/// The dialog after a check.
#[derive(Clone, Copy, Debug)]
pub struct CheckSeen<'a> {
    /// `RetargetModel.validity_state`.
    pub state: i32,
    /// `RetargetModel.validity_text`.
    pub text: &'a str,
    /// Whether the armed fault was reached.
    pub fault_reached: bool,
}

/// What is wrong with the verdict of `step`; `None` when it is the wanted one.
#[must_use]
pub fn check_problem(step: CheckStep, seen: &CheckSeen<'_>) -> Option<String> {
    let CheckSeen {
        state,
        text,
        fault_reached,
    } = *seen;
    match step {
        CheckStep::Control => (state != 2)
            .then(|| format!("the control check ended in state {state} ({text:?}), not 2")),
        CheckStep::AfterFault => {
            if !fault_reached {
                Some(format!(
                    "the check never reached the injected fault (state {state}, {text:?})"
                ))
            } else if state != 4 {
                Some(format!(
                    "the failed validation ended in state {state} ({text:?}), not 4"
                ))
            } else {
                (!text.contains("injected"))
                    .then(|| format!("the dialog does not name the failed validation: {text:?}"))
            }
        }
        CheckStep::Next => (state != 2).then(|| {
            format!("the check after the failed one ended in state {state} ({text:?}), not 2")
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::{CheckSeen, CheckStep, check_problem};

    #[test]
    fn only_the_wanted_verdict_passes_each_check() {
        use CheckStep::{AfterFault, Control, Next};
        let injected = "Could not check this change. (injected)";
        for (step, state, text, fault_reached, expected) in [
            (Control, 2, "Valid", false, None),
            (
                Control,
                3,
                "Not valid: x",
                false,
                Some(r#"the control check ended in state 3 ("Not valid: x"), not 2"#),
            ),
            (AfterFault, 4, injected, true, None),
            (
                AfterFault,
                3,
                "Not valid: x",
                false,
                Some(r#"the check never reached the injected fault (state 3, "Not valid: x")"#),
            ),
            (
                AfterFault,
                2,
                "Valid",
                true,
                Some(r#"the failed validation ended in state 2 ("Valid"), not 4"#),
            ),
            (
                AfterFault,
                0,
                "",
                true,
                Some(r#"the failed validation ended in state 0 (""), not 4"#),
            ),
            (
                AfterFault,
                4,
                "Could not check this change.",
                true,
                Some(
                    r#"the dialog does not name the failed validation: "Could not check this change.""#,
                ),
            ),
            (Next, 2, "Valid", true, None),
            (
                Next,
                0,
                "",
                true,
                Some(r#"the check after the failed one ended in state 0 (""), not 2"#),
            ),
            (
                Next,
                1,
                "Checking...",
                true,
                Some(r#"the check after the failed one ended in state 1 ("Checking..."), not 2"#),
            ),
        ] {
            let seen = CheckSeen {
                state,
                text,
                fault_reached,
            };
            assert_eq!(
                check_problem(step, &seen),
                expected.map(str::to_owned),
                "{step:?} {seen:?}"
            );
        }
    }
}
