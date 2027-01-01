//! Whether the Help window shows the topic that was asked for.

/// What the Help window shows after a topic was asked for.
#[derive(Clone, Copy, Debug)]
pub struct TopicShown<'a> {
    /// The topic that was on screen before.
    pub before: Option<&'a str>,
    /// The topic of the current row of the chapter list.
    pub current: Option<&'a str>,
    /// The name of the open chapter in the list.
    pub chapter: Option<&'a str>,
    /// The title over the page.
    pub title: &'a str,
    /// The status line of the window.
    pub status: &'a str,
    /// The number of blocks of the page.
    pub blocks: usize,
}

impl TopicShown<'_> {
    /// Why this is not `wanted`, opened by the request; `None` when it is.
    #[must_use]
    pub fn problem(&self, wanted: &str) -> Option<String> {
        let Self {
            before,
            current,
            chapter,
            title,
            status,
            blocks,
        } = *self;
        if before == Some(wanted) {
            Some(format!(
                "{wanted} was on screen before, so this shows nothing"
            ))
        } else if current != Some(wanted) {
            Some(format!(
                "the page is at {current:?}, expected {wanted} (status {status:?})"
            ))
        } else if !status.is_empty() {
            Some(format!("the window says {status:?}"))
        } else if chapter != Some(title) {
            Some(format!(
                "the page is titled {title:?}, the open chapter is {chapter:?}"
            ))
        } else if blocks == 0 {
            Some("the page is empty".to_owned())
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WANTED: &str = "05-solving#what-solve-does";

    #[test]
    fn an_ignored_or_missing_topic_is_named() {
        let base = TopicShown {
            before: Some("README"),
            current: Some(WANTED),
            chapter: Some("Solving"),
            title: "Solving",
            status: "",
            blocks: 40,
        };
        assert_eq!(base.problem(WANTED), None);

        let ignored = TopicShown {
            current: Some("README"),
            ..base
        };
        assert_eq!(
            ignored.problem(WANTED).as_deref(),
            Some(
                "the page is at Some(\"README\"), expected 05-solving#what-solve-does (status \"\")"
            )
        );
        let no_chapter = TopicShown {
            status: "gone",
            ..ignored
        };
        assert_eq!(
            no_chapter.problem(WANTED).as_deref(),
            Some(
                "the page is at Some(\"README\"), expected 05-solving#what-solve-does (status \"gone\")"
            )
        );

        let no_heading = TopicShown {
            current: Some("05-solving"),
            status: "gone",
            ..base
        };
        let said = no_heading.problem(WANTED).unwrap_or_default();
        assert!(
            said.starts_with("the page is at Some(\"05-solving\"), expected"),
            "{said}"
        );
        let nowhere = TopicShown {
            current: None,
            ..base
        };
        let said = nowhere.problem(WANTED).unwrap_or_default();
        assert!(said.starts_with("the page is at None"), "{said}");

        let cases = [
            (
                TopicShown {
                    status: "gone",
                    ..base
                },
                "the window says \"gone\"",
            ),
            (
                TopicShown {
                    title: "Getting Started",
                    ..base
                },
                "the page is titled \"Getting Started\", the open chapter is Some(\"Solving\")",
            ),
            (
                TopicShown {
                    chapter: None,
                    ..base
                },
                "the page is titled \"Solving\", the open chapter is None",
            ),
            (TopicShown { blocks: 0, ..base }, "the page is empty"),
            (
                TopicShown {
                    before: Some(WANTED),
                    ..base
                },
                "05-solving#what-solve-does was on screen before, so this shows nothing",
            ),
        ];
        for (shown, expected) in cases {
            assert_eq!(shown.problem(WANTED).as_deref(), Some(expected), "{shown:?}");
        }
    }
}
