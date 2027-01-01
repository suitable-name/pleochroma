//! Which element is the button a scenario judges, and what a press of it must do.

/// An element with the wanted label, as a scenario found it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Candidate {
    /// Whether its accessible role is a button.
    pub is_button: bool,
    /// The width in logical pixels.
    pub width: f32,
    /// The height in logical pixels.
    pub height: f32,
    /// What it says about being enabled; `None` when it says nothing.
    pub enabled: Option<bool>,
}

/// The place of the one button that has a size.
///
/// # Errors
///
/// None or several; the text lists all candidates.
pub fn the_one_button(found: &[Candidate]) -> Result<usize, String> {
    let visible: Vec<usize> = found
        .iter()
        .enumerate()
        .filter(|(_, one)| one.is_button && one.width > 0.0 && one.height > 0.0)
        .map(|(at, _)| at)
        .collect();
    match visible.as_slice() {
        &[at] => Ok(at),
        _ => Err(format!(
            "{} visible buttons, expected one: {found:?}",
            visible.len()
        )),
    }
}

/// Why a press of a button in the state `enabled` did not do what it must.
///
/// A disabled one keeps the count, an enabled one raises it by one.
#[must_use]
pub fn press_problem(
    enabled: Option<bool>,
    wanted_enabled: bool,
    before: usize,
    after: usize,
) -> Option<String> {
    if enabled != Some(wanted_enabled) {
        return Some(format!(
            "the button says enabled {enabled:?}, expected {wanted_enabled}"
        ));
    }
    let wanted = before + usize::from(wanted_enabled);
    (after != wanted)
        .then(|| format!("the press took the number of trials from {before} to {after}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_button_is_judged_and_it_must_work_when_it_is_enabled() {
        let shown = Candidate {
            is_button: true,
            width: 120.0,
            height: 32.0,
            enabled: Some(false),
        };
        let flat = Candidate {
            height: 0.0,
            ..shown
        };
        let narrow = Candidate {
            width: 0.0,
            ..shown
        };
        let text = Candidate {
            is_button: false,
            ..shown
        };

        assert_eq!(the_one_button(&[shown]), Ok(0));
        assert_eq!(the_one_button(&[flat, shown]), Ok(1));
        assert_eq!(the_one_button(&[narrow, text, shown]), Ok(2));
        assert!(
            the_one_button(&[shown, shown])
                .is_err_and(|why| why.starts_with("2 visible buttons, expected one"))
        );
        assert!(the_one_button(&[flat]).is_err_and(|why| {
            why.starts_with("0 visible buttons") && why.contains("height: 0.0")
        }));
        assert_eq!(
            the_one_button(&[]),
            Err("0 visible buttons, expected one: []".to_owned())
        );

        let grew = |to: usize| format!("the press took the number of trials from 3 to {to}");
        let cases = [
            (Some(false), false, 3, None),
            (Some(false), false, 4, Some(grew(4))),
            (
                Some(true),
                false,
                3,
                Some("the button says enabled Some(true), expected false".to_owned()),
            ),
            (
                None,
                false,
                3,
                Some("the button says enabled None, expected false".to_owned()),
            ),
            (Some(true), true, 4, None),
            (Some(true), true, 3, Some(grew(3))),
            (Some(true), true, 5, Some(grew(5))),
            (
                Some(false),
                true,
                3,
                Some("the button says enabled Some(false), expected true".to_owned()),
            ),
        ];
        for (enabled, wanted_enabled, after, expected) in cases {
            assert_eq!(press_problem(enabled, wanted_enabled, 3, after), expected);
        }
    }
}
