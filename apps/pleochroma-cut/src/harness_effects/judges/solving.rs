//! What counts as a solve that the Solve button started.

/// What the editor shows of its solve at one moment.
#[derive(Clone, Copy, Debug)]
pub struct SolveShown<'a> {
    /// How many solves the editor has started in the background so far.
    pub started: usize,
    /// Whether a solve runs.
    pub running: bool,
    /// `EditorModel.solve_state`.
    pub state: &'a str,
}

impl SolveShown<'_> {
    /// Why the design is not waiting for a solve; `None` when it is.
    #[must_use]
    pub fn unsolved_problem(&self) -> Option<String> {
        if self.state == "stale" && !self.running {
            return None;
        }
        Some(format!(
            "the design is not waiting for a solve: state {:?}, running {}",
            self.state, self.running
        ))
    }

    /// Whether a solve that started after `before` solves has ended well.
    #[must_use]
    pub fn solved_since(&self, before: usize) -> bool {
        self.started > before && !self.running && self.state == "solved"
    }
}

#[cfg(test)]
mod tests {
    use super::SolveShown;

    #[test]
    fn a_solve_counts_only_when_it_started_after_the_press() {
        let shown = |started, running, state| SolveShown {
            started,
            running,
            state,
        };
        assert_eq!(shown(4, false, "stale").unsolved_problem(), None);
        assert_eq!(
            shown(4, false, "solved").unsolved_problem().as_deref(),
            Some("the design is not waiting for a solve: state \"solved\", running false")
        );
        for (running, state) in [(true, "stale"), (true, "solving")] {
            assert!(shown(4, running, state).unsolved_problem().is_some(), "{state}");
        }
        let cases = [
            (shown(4, false, "solved"), false),
            (shown(5, true, "solving"), false),
            (shown(5, false, "failed"), false),
            (shown(5, false, "stale"), false),
            (shown(5, true, "solved"), false),
            (shown(5, false, "solved"), true),
        ];
        for (case, expected) in cases {
            assert_eq!(case.solved_since(4), expected, "{case:?}");
        }
    }
}
