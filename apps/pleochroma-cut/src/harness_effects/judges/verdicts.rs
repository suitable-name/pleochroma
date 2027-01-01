//! What a scenario of the verdict and cutting sheet checks must see.

/// Why the stored angle of the Pavilion tier is not `-typed`; `None` when it is.
///
/// `typed` is the angle as the cutter types it, without a sign; `stored` is `None` when the
/// design has no Pavilion tier.
#[must_use]
pub fn pavilion_angle_problem(stored: Option<f64>, typed: f64) -> Option<String> {
    let Some(stored) = stored else {
        return Some("the design has no Pavilion tier".to_owned());
    };
    (stored.to_bits() != (-typed).to_bits())
        .then(|| format!("typed {typed} on the Pavilion tier, stored {stored}"))
}

/// What a design file's own solve, computed beside the app, says about its RI range.
#[derive(Debug)]
pub enum IndependentRange {
    /// The file did not read, solve or give a result.
    NotComputed,
    /// The design has no bound.
    Unbounded,
    /// The range text the sheet has to print.
    Text(String),
}

/// Whether the printed RI range cell of a sheet is what `expected` asks for.
#[must_use]
pub fn cell_shows(cell: &str, expected: &IndependentRange) -> bool {
    const ESTIMATE: &str = "Pleochroma estimate";
    match expected {
        IndependentRange::Text(range) => cell.starts_with(range.as_str()) && cell.contains(ESTIMATE),
        IndependentRange::Unbounded => !cell.contains(ESTIMATE),
        IndependentRange::NotComputed => false,
    }
}

/// What is set in the call of Accept itself.
#[derive(Clone, Copy, Debug)]
pub struct AfterAccept {
    pub plan_started: bool,
    pub busy: bool,
    pub design_changed: bool,
}

impl AfterAccept {
    /// What the call of Accept started although the design is another one; `None` when nothing.
    #[must_use]
    pub fn problem(&self) -> Option<String> {
        let found: Vec<&str> = [
            (self.plan_started, "a plan was started"),
            (self.busy, "the page is busy"),
            (self.design_changed, "the design changed"),
        ]
        .into_iter()
        .filter_map(|(is_so, text)| is_so.then_some(text))
        .collect();
        (!found.is_empty()).then(|| found.join(", "))
    }
}

#[cfg(test)]
mod tests {
    use super::{AfterAccept, IndependentRange, cell_shows, pavilion_angle_problem};

    /// One state after Accept: a plan started, the page busy, the design changed.
    struct Accepted(bool, bool, bool, Option<&'static str>);

    #[test]
    fn a_refused_fix_leaves_nothing_behind() {
        let cases = [
            Accepted(false, false, false, None),
            Accepted(true, false, false, Some("a plan was started")),
            Accepted(false, true, false, Some("the page is busy")),
            Accepted(false, false, true, Some("the design changed")),
            Accepted(true, true, false, Some("a plan was started, the page is busy")),
            Accepted(
                true,
                true,
                true,
                Some("a plan was started, the page is busy, the design changed"),
            ),
        ];
        for Accepted(plan_started, busy, design_changed, expected) in cases {
            let shown = AfterAccept {
                plan_started,
                busy,
                design_changed,
            };
            assert_eq!(shown.problem().as_deref(), expected, "{shown:?}");
        }
    }

    #[test]
    fn an_unbounded_design_prints_no_estimate() {
        let text = IndependentRange::Text("1.62 to 1.80".to_owned());
        let unbounded = IndependentRange::Unbounded;
        let cases = [
            ("1.62 to 1.80 (Pleochroma estimate)", &text, true),
            ("1.62 to 1.80", &text, false),
            ("1.55 to 1.70 (Pleochroma estimate)", &text, false),
            ("not set", &unbounded, true),
            ("", &unbounded, true),
            ("1.62 to 1.80 (Pleochroma estimate)", &unbounded, false),
            ("not set", &IndependentRange::NotComputed, false),
        ];
        for (cell, expected, shows) in cases {
            assert_eq!(cell_shows(cell, expected), shows, "{cell:?} for {expected:?}");
        }
    }

    #[test]
    fn a_pavilion_angle_is_stored_below_the_girdle() {
        let cases: [(Option<f64>, f64, Option<&str>); 6] = [
            (Some(-85.0), 85.0, None),
            (Some(-0.0), 0.0, None),
            (
                Some(85.0),
                85.0,
                Some("typed 85 on the Pavilion tier, stored 85"),
            ),
            (
                Some(-47.0),
                85.0,
                Some("typed 85 on the Pavilion tier, stored -47"),
            ),
            (
                Some(0.0),
                0.0,
                Some("typed 0 on the Pavilion tier, stored 0"),
            ),
            (None, 85.0, Some("the design has no Pavilion tier")),
        ];
        for (stored, typed, expected) in cases {
            assert_eq!(
                pavilion_angle_problem(stored, typed).as_deref(),
                expected,
                "{stored:?} for {typed}"
            );
        }
    }
}
