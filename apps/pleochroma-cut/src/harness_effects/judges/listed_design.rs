//! What an action on the selected library row must have run on.

/// The editor's design (`editor_design_dump`) around an action on the selected library row.
#[derive(Debug)]
pub struct ListedDesign<'a> {
    /// The design that was opened before.
    pub open: &'a str,
    /// The design of the selected row.
    pub listed: &'a str,
    /// What the editor held when the action was asked for.
    pub before: Option<&'a str>,
    /// What it held when the action ran.
    pub after: Option<&'a str>,
    /// Whether the editor marked the design as changed.
    pub dirty: bool,
}

/// Check and text of everything that is wrong.
#[must_use]
pub fn listed_design_problems(seen: &ListedDesign<'_>) -> Vec<(&'static str, String)> {
    if seen.open == seen.listed {
        return vec![(
            "library-designs-differ",
            "both library rows hold the same design, so nothing can be told apart".to_owned(),
        )];
    }
    let mut found = Vec::new();
    if seen.before != Some(seen.open) {
        found.push((
            "other-design-still-open",
            "the first design was not open any more when the action was asked for".to_owned(),
        ));
    }
    if seen.after != Some(seen.listed) {
        let why = match seen.after {
            Some(after) if after == seen.open => "Cut Mode runs on the design that was open before",
            None => "Cut Mode runs without a design",
            Some(_) => "Cut Mode runs on another design than the listed one",
        };
        found.push(("action-ran-on-the-listed-design", why.to_owned()));
    }
    if seen.dirty {
        found.push((
            "listed-design-clean",
            "the design the action loaded is marked as changed".to_owned(),
        ));
    }
    found
}

#[cfg(test)]
mod tests {
    use super::{ListedDesign, listed_design_problems};

    const RAN: &str = "action-ran-on-the-listed-design";
    const OTHER: (&str, &str) = (
        "other-design-still-open",
        "the first design was not open any more when the action was asked for",
    );

    /// What the editor held around one action and the findings it must give.
    struct Case {
        before: Option<&'static str>,
        after: Option<&'static str>,
        dirty: bool,
        found: &'static [(&'static str, &'static str)],
    }

    const fn case(
        before: Option<&'static str>,
        after: Option<&'static str>,
        dirty: bool,
        found: &'static [(&'static str, &'static str)],
    ) -> Case {
        Case {
            before,
            after,
            dirty,
            found,
        }
    }

    #[test]
    fn an_action_on_the_wrong_design_is_named() {
        for Case {
            before,
            after,
            dirty,
            found,
        } in [
            case(Some("A"), Some("B"), false, &[]),
            case(
                Some("A"),
                Some("A"),
                false,
                &[(RAN, "Cut Mode runs on the design that was open before")],
            ),
            case(
                Some("A"),
                None,
                false,
                &[(RAN, "Cut Mode runs without a design")],
            ),
            case(
                Some("A"),
                Some("C"),
                false,
                &[(RAN, "Cut Mode runs on another design than the listed one")],
            ),
            case(Some("B"), Some("B"), false, &[OTHER]),
            case(
                None,
                Some("B"),
                true,
                &[
                    OTHER,
                    (
                        "listed-design-clean",
                        "the design the action loaded is marked as changed",
                    ),
                ],
            ),
        ] {
            let seen = ListedDesign {
                open: "A",
                listed: "B",
                before,
                after,
                dirty,
            };
            let expected: Vec<_> = found
                .iter()
                .map(|&(check, text)| (check, text.to_owned()))
                .collect();
            assert_eq!(
                listed_design_problems(&seen),
                expected,
                "{before:?} {after:?} {dirty}"
            );
        }
        let same = ListedDesign {
            open: "A",
            listed: "A",
            before: Some("A"),
            after: Some("A"),
            dirty: false,
        };
        assert_eq!(
            listed_design_problems(&same),
            [(
                "library-designs-differ",
                "both library rows hold the same design, so nothing can be told apart".to_owned()
            )]
        );
    }
}
