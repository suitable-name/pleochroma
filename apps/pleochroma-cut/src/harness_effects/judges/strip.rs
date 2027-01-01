//! What the status strip must show while activities run.

/// The left and the right edge of an element, in window coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Span {
    /// The left edge.
    pub left: f32,
    /// The right edge.
    pub right: f32,
}

/// What is wrong on the status strip with `wanted` activities: check and text.
#[must_use]
pub fn strip_problems(
    strip: Option<Span>,
    chips: &[Span],
    details: Option<Span>,
    wanted: usize,
) -> Vec<(&'static str, String)> {
    let Some(strip) = strip else {
        return vec![("strip-shown", "there is no status strip".to_owned())];
    };
    let mut found = Vec::new();
    if chips.len() != wanted {
        found.push((
            "strip-chips-shown",
            format!(
                "the strip shows {} activity chip(s), {wanted} expected",
                chips.len()
            ),
        ));
    }
    for (at, chip) in chips.iter().enumerate() {
        if chip.left < strip.left - 0.5 || chip.right > strip.right + 0.5 {
            found.push((
                "strip-chips-inside",
                format!(
                    "chip {} spans {} to {}, the strip {} to {}",
                    at + 1,
                    chip.left,
                    chip.right,
                    strip.left,
                    strip.right
                ),
            ));
        }
    }
    match details {
        None => found.push((
            "strip-details-inside",
            "the strip shows no Details button".to_owned(),
        )),
        Some(button) if button.right > strip.right + 0.5 => found.push((
            "strip-details-inside",
            format!(
                "Details ends at {}, the strip at {}",
                button.right, strip.right
            ),
        )),
        Some(_) => {}
    }
    found
}

#[cfg(test)]
mod tests {
    use super::{Span, strip_problems};

    const fn span(left: f32, right: f32) -> Span {
        Span { left, right }
    }

    const STRIP: Option<Span> = Some(span(100.0, 500.0));
    const THREE: [Span; 3] = [span(120.0, 180.0), span(186.0, 246.0), span(252.0, 312.0)];
    const DETAILS: Option<Span> = Some(span(440.0, 490.0));

    /// Asserts the findings for three wanted chips.
    fn expect(
        strip: Option<Span>,
        chips: &[Span],
        details: Option<Span>,
        found: &[(&str, &str)],
    ) {
        let got = strip_problems(strip, chips, details, 3);
        let got: Vec<(&str, &str)> = got
            .iter()
            .map(|(check, text)| (*check, text.as_str()))
            .collect();
        assert_eq!(got, found, "{chips:?} {details:?}");
    }

    #[test]
    fn an_empty_strip_and_a_button_past_its_end_are_named() {
        const SHOWN: &str = "strip-chips-shown";
        const INSIDE: &str = "strip-chips-inside";
        const BUTTON: &str = "strip-details-inside";
        let [first, second, third] = THREE;

        expect(STRIP, &THREE, DETAILS, &[]);
        let at_tolerance = [span(99.5, 180.0), second, third];
        expect(STRIP, &at_tolerance, Some(span(440.0, 500.5)), &[]);
        expect(
            STRIP,
            &[],
            DETAILS,
            &[(SHOWN, "the strip shows 0 activity chip(s), 3 expected")],
        );
        expect(
            STRIP,
            &[first, second],
            DETAILS,
            &[(SHOWN, "the strip shows 2 activity chip(s), 3 expected")],
        );
        expect(
            STRIP,
            &[first, second, third, span(318.0, 378.0)],
            DETAILS,
            &[(SHOWN, "the strip shows 4 activity chip(s), 3 expected")],
        );
        expect(
            STRIP,
            &[first, second, span(450.0, 510.0)],
            DETAILS,
            &[(INSIDE, "chip 3 spans 450 to 510, the strip 100 to 500")],
        );
        expect(
            STRIP,
            &[span(90.0, 150.0), second, third],
            DETAILS,
            &[(INSIDE, "chip 1 spans 90 to 150, the strip 100 to 500")],
        );
        expect(
            STRIP,
            &THREE,
            None,
            &[(BUTTON, "the strip shows no Details button")],
        );
        expect(
            STRIP,
            &THREE,
            Some(span(480.0, 520.0)),
            &[(BUTTON, "Details ends at 520, the strip at 500")],
        );
        expect(
            None,
            &THREE,
            DETAILS,
            &[("strip-shown", "there is no status strip")],
        );
    }
}
