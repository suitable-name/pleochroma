//! The order of the steps that touch a slider, number box or combo box, and what counts as a touch.

/// Which way a slider, number box or combo box is stepped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// One step towards the maximum.
    Up,
    /// One step towards the minimum.
    Down,
}

/// Steps a value and puts it back: up and down, or, when it is at its maximum, down and up.
///
/// # Errors
///
/// The value changed in neither direction, or did not come back.
pub fn step_and_restore(
    read: &mut dyn FnMut() -> Result<String, String>,
    step: &mut dyn FnMut(Step) -> Result<(), String>,
) -> Result<(), String> {
    let before = read()?;
    step(Step::Up)?;
    let back = if read()? == before {
        step(Step::Down)?;
        if read()? == before {
            return Err(format!(
                "did not move in either direction (it stayed at {before})"
            ));
        }
        Step::Up
    } else {
        Step::Down
    };
    step(back)?;
    let now = read()?;
    if now == before {
        Ok(())
    } else {
        Err(format!("did not come back to {before} (now {now})"))
    }
}

/// Steps a combo box to another entry and back.
///
/// `entries` is how many entries its open list shows.
///
/// # Errors
///
/// The list is empty, the shown entry changed in neither direction, or it did not come back. A box
/// that shows no entry must only take one.
pub fn step_combo(
    entries: usize,
    read: &mut dyn FnMut() -> Result<String, String>,
    step: &mut dyn FnMut(Step) -> Result<(), String>,
) -> Result<(), String> {
    if entries == 0 {
        return Err("its open list shows no entry".to_owned());
    }
    if read()?.is_empty() {
        step(Step::Up)?;
        return if read()?.is_empty() {
            Err("it takes no entry".to_owned())
        } else {
            Ok(())
        };
    }
    if entries == 1 {
        return Ok(());
    }
    step_and_restore(read, step)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    /// A value between 0 and 10 that steps by its own amounts.
    struct Fake {
        value: i32,
        up: i32,
        down: i32,
        taken: Vec<Step>,
    }

    /// One start value and step sizes, and what the touch must give.
    struct Case {
        value: i32,
        up: i32,
        down: i32,
        answer: Result<(), &'static str>,
        end: i32,
        taken: &'static [Step],
    }

    const UP_DOWN: &[Step] = &[Step::Up, Step::Down];
    const UP_DOWN_UP: &[Step] = &[Step::Up, Step::Down, Step::Up];

    const fn case(
        (value, up, down): (i32, i32, i32),
        answer: Result<(), &'static str>,
        end: i32,
        taken: &'static [Step],
    ) -> Case {
        Case {
            value,
            up,
            down,
            answer,
            end,
            taken,
        }
    }

    /// One list, the entry it starts on and what the touch must give.
    struct ComboCase {
        entries: usize,
        /// The box shows no entry until a step has raised the value.
        blank: bool,
        touch: Case,
    }

    const fn combo(entries: usize, blank: bool, touch: Case) -> ComboCase {
        ComboCase {
            entries,
            blank,
            touch,
        }
    }

    #[test]
    fn a_combo_box_must_change_and_come_back() {
        const NONE: &[Step] = &[];
        const UP: &[Step] = &[Step::Up];
        let cases = [
            combo(
                0,
                false,
                case((0, 1, 1), Err("its open list shows no entry"), 0, NONE),
            ),
            combo(1, false, case((0, 0, 0), Ok(()), 0, NONE)),
            combo(3, false, case((1, 1, 1), Ok(()), 1, UP_DOWN)),
            combo(11, false, case((10, 1, 1), Ok(()), 10, UP_DOWN_UP)),
            combo(
                2,
                false,
                case(
                    (5, 0, 0),
                    Err("did not move in either direction (it stayed at 5)"),
                    5,
                    UP_DOWN,
                ),
            ),
            combo(
                3,
                false,
                case((5, 1, 2), Err("did not come back to 5 (now 4)"), 4, UP_DOWN),
            ),
            combo(3, true, case((0, 1, 0), Ok(()), 1, UP)),
            combo(3, true, case((0, 0, 0), Err("it takes no entry"), 0, UP)),
        ];
        for ComboCase {
            entries,
            blank,
            touch,
        } in cases
        {
            let Case {
                value,
                up,
                down,
                answer,
                end,
                taken,
            } = touch;
            let fake = RefCell::new(Fake {
                value,
                up,
                down,
                taken: Vec::new(),
            });
            let mut read = || {
                let shown = fake.borrow().value;
                Ok(if blank && shown == value {
                    String::new()
                } else {
                    shown.to_string()
                })
            };
            let got = step_combo(entries, &mut read, &mut |step| {
                let mut fake = fake.borrow_mut();
                fake.value = match step {
                    Step::Up => (fake.value + fake.up).min(10),
                    Step::Down => (fake.value - fake.down).max(0),
                };
                fake.taken.push(step);
                Ok(())
            });
            let fake = fake.into_inner();
            let row = format!("{entries} entries, value {value}, up {up}, down {down}");
            assert_eq!(got, answer.map_err(str::to_owned), "{row}");
            assert_eq!(fake.value, end, "{row}");
            assert_eq!(fake.taken, taken, "{row}");
        }
    }

    #[test]
    fn a_missing_field_stops_before_a_fallback_or_inverse_action() {
        let steps = RefCell::new(Vec::new());
        let lost = "the field was replaced by a different owner";
        let result = step_and_restore(
            &mut || {
                if steps.borrow().is_empty() {
                    Ok("the original value".to_owned())
                } else {
                    Err(lost.to_owned())
                }
            },
            &mut |step| {
                steps.borrow_mut().push(step);
                Ok(())
            },
        );
        assert_eq!(result, Err(lost.to_owned()));
        assert_eq!(steps.into_inner(), [Step::Up]);
    }

    #[test]
    fn a_touched_slider_must_move_and_come_back() {
        let cases = [
            case((5, 1, 1), Ok(()), 5, UP_DOWN),
            case((0, 1, 1), Ok(()), 0, UP_DOWN),
            case((10, 1, 1), Ok(()), 10, UP_DOWN_UP),
            case(
                (5, 0, 0),
                Err("did not move in either direction (it stayed at 5)"),
                5,
                UP_DOWN,
            ),
            case((5, 1, 2), Err("did not come back to 5 (now 4)"), 4, UP_DOWN),
            case((5, 1, 0), Err("did not come back to 5 (now 6)"), 6, UP_DOWN),
            case(
                (5, 0, 1),
                Err("did not come back to 5 (now 4)"),
                4,
                UP_DOWN_UP,
            ),
        ];
        for Case {
            value,
            up,
            down,
            answer,
            end,
            taken,
        } in cases
        {
            let fake = RefCell::new(Fake {
                value,
                up,
                down,
                taken: Vec::new(),
            });
            let got = step_and_restore(&mut || Ok(fake.borrow().value.to_string()), &mut |step| {
                let mut fake = fake.borrow_mut();
                fake.value = match step {
                    Step::Up => (fake.value + fake.up).min(10),
                    Step::Down => (fake.value - fake.down).max(0),
                };
                fake.taken.push(step);
                Ok(())
            });
            let fake = fake.into_inner();
            let row = format!("value {value}, up {up}, down {down}");
            assert_eq!(got, answer.map_err(str::to_owned), "{row}");
            assert_eq!(fake.value, end, "{row}");
            assert_eq!(fake.taken, taken, "{row}");
        }
    }
}
