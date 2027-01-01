//! What a direct-invoke row promises to hand to the captured clipboard and opener, and what is
//! wrong with what arrived.

const NO_COPY: &str = "a copy callback put nothing on the (captured) clipboard";
const EMPTY_COPY: &str = "a copy callback copied only empty text";
const NO_TARGET: &str = "an opener callback handed no target to the (captured) opener";

/// What a row's callback hands to the captured clipboard or opener.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Captures {
    /// Nothing; a capture is a finding.
    Nothing,
    /// A text that is not empty.
    Copies,
    /// A link, folder or file.
    Opens,
    /// It would, but this state has nothing to copy or open: the reason.
    NotHere(&'static str),
    /// The row's own check looks at it.
    ItsOwnCheck,
}

impl Captures {
    /// Whether the wait can end: what the row promises is there, or it promises nothing.
    #[must_use]
    pub const fn settled(self, copies: usize, opened: usize) -> bool {
        match self {
            Self::Copies => copies > 0,
            Self::Opens => opened > 0,
            Self::Nothing | Self::NotHere(_) | Self::ItsOwnCheck => true,
        }
    }

    /// What is wrong with what was captured. Never the text itself.
    #[must_use]
    pub fn problems(self, copies: &[String], opened: &[String]) -> Vec<String> {
        let missing = match self {
            Self::Copies if copies.is_empty() => Some(NO_COPY),
            Self::Copies if copies.iter().all(|text| text.trim().is_empty()) => Some(EMPTY_COPY),
            Self::Opens if opened.is_empty() => Some(NO_TARGET),
            _ => None,
        };
        let mut problems: Vec<String> = missing.map(str::to_owned).into_iter().collect();
        problems.extend(self.late_problems(copies, opened));
        problems
    }

    /// [`Self::problems`] for what came after the row was judged: only captures it did not
    /// promise.
    #[must_use]
    pub fn late_problems(self, copies: &[String], opened: &[String]) -> Vec<String> {
        let mut problems = Vec::new();
        if self == Self::ItsOwnCheck {
            return problems;
        }
        if self != Self::Copies && !copies.is_empty() {
            let characters: usize = copies.iter().map(|text| text.chars().count()).sum();
            problems.push(format!(
                "it copied {characters} characters, but its row says nothing of it"
            ));
        }
        if self != Self::Opens && !opened.is_empty() {
            problems.push("it opened a target, but its row says nothing of it".to_owned());
        }
        problems
    }
}

#[cfg(test)]
mod tests {
    use super::{Captures, EMPTY_COPY, NO_COPY, NO_TARGET};

    const COPIED: &str = "it copied 3 characters, but its row says nothing of it";
    const COPIED_ONE: &str = "it copied 1 characters, but its row says nothing of it";
    const OPENED: &str = "it opened a target, but its row says nothing of it";

    fn owned(texts: &[&str]) -> Vec<String> {
        texts.iter().map(|&text| text.to_owned()).collect()
    }

    /// The problems of a kind for no capture, a text, a blank text, a target, and both.
    type Row = (Captures, [&'static [&'static str]; 5]);

    #[test]
    fn a_capture_is_judged_by_what_its_row_promised() {
        let captured: [(&[&str], &[&str]); 5] = [
            (&[], &[]),
            (&["abc"], &[]),
            (&[" "], &[]),
            (&[], &["/x"]),
            (&["abc"], &["/x"]),
        ];
        let unsaid: [&[&str]; 5] = [
            &[],
            &[COPIED],
            &[COPIED_ONE],
            &[OPENED],
            &[COPIED, OPENED],
        ];
        let rows: [Row; 5] = [
            (Captures::Nothing, unsaid),
            (Captures::NotHere("no sweep"), unsaid),
            (
                Captures::Copies,
                [&[NO_COPY], &[], &[EMPTY_COPY], &[NO_COPY, OPENED], &[OPENED]],
            ),
            (
                Captures::Opens,
                [
                    &[NO_TARGET],
                    &[NO_TARGET, COPIED],
                    &[NO_TARGET, COPIED_ONE],
                    &[],
                    &[COPIED],
                ],
            ),
            (Captures::ItsOwnCheck, [&[], &[], &[], &[], &[]]),
        ];
        for (kind, expected) in rows {
            for ((copies, opened), wanted) in captured.into_iter().zip(expected) {
                let problems = kind.problems(&owned(copies), &owned(opened));
                assert_eq!(problems, owned(wanted), "{kind:?} {copies:?} {opened:?}");
                assert!(
                    problems
                        .iter()
                        .all(|text| !text.contains("abc") && !text.contains("/x")),
                    "{problems:?}"
                );
            }
        }

        let waits = [(0, 0), (1, 0), (0, 1)];
        let settled = |kind: Captures| waits.map(|(copies, opened)| kind.settled(copies, opened));
        assert_eq!(settled(Captures::Copies), [false, true, false]);
        assert_eq!(settled(Captures::Opens), [false, false, true]);
        for kind in [
            Captures::Nothing,
            Captures::NotHere("no sweep"),
            Captures::ItsOwnCheck,
        ] {
            assert_eq!(settled(kind), [true, true, true], "{kind:?}");
        }

        let both = (owned(&["abc"]), owned(&["/x"]));
        for (kind, wanted) in [
            (Captures::Nothing, &[COPIED, OPENED][..]),
            (Captures::Copies, &[OPENED][..]),
            (Captures::Opens, &[COPIED][..]),
            (Captures::ItsOwnCheck, &[][..]),
        ] {
            assert_eq!(kind.late_problems(&both.0, &both.1), owned(wanted), "{kind:?}");
            assert_eq!(kind.late_problems(&[], &[]), owned(&[]), "{kind:?}");
        }
    }
}
