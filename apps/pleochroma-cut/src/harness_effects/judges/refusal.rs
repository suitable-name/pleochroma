//! What the app must show after a text of the Cheater Offset field was refused.

/// What the app shows after a text of the Cheater Offset field was refused.
#[derive(Clone, Copy, Debug)]
pub struct RefusedOffset<'a> {
    /// The refused text.
    pub typed: &'a str,
    /// The message on screen, when one is shown.
    pub said: Option<&'a str>,
    /// The text the draft store holds.
    pub draft: &'a str,
    /// The text the field shows, when it is on screen.
    pub shown: Option<&'a str>,
    /// Whether the design is as before.
    pub design_kept: bool,
    /// Whether a solve was started.
    pub solve_started: bool,
}

impl RefusedOffset<'_> {
    /// Each thing that is wrong after `route`, as check name and sentence.
    #[must_use]
    pub fn problems(&self, route: &str) -> Vec<(&'static str, String)> {
        let mut problems = Vec::new();
        let expected = format!("Cheater offset '{}' is not a number.", self.typed);
        if self.said != Some(expected.as_str()) {
            problems.push((
                "refused-offset-says-why",
                format!("{route}: the message reads {:?}", self.said),
            ));
        }
        if self.draft != self.typed || self.shown != Some(self.typed) {
            problems.push((
                "refused-offset-keeps-draft",
                format!(
                    "{route}: held draft {:?}, field {:?}",
                    self.draft, self.shown
                ),
            ));
        }
        if !self.design_kept {
            problems.push((
                "refused-offset-changes-nothing",
                format!("{route}: the design changed"),
            ));
        }
        if self.solve_started {
            problems.push((
                "refused-offset-runs-no-solve",
                format!("{route}: a solve was started"),
            ));
        }
        problems
    }
}

#[cfg(test)]
mod tests;
