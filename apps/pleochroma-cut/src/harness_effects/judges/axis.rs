//! What the scenarios that drag the axis handles must see to count.

/// The pull that takes a handle at `tip` towards `middle` of its line.
#[must_use]
pub const fn inward(middle: f32, tip: f32, pull: f32) -> f32 {
    if tip > middle { -pull } else { pull }
}

/// Why the handle, pulled by `pull` from `tip`, did not follow the pointer: it is drawn at
/// `end`.
///
/// The axis is a line, so its other end counts too.
#[must_use]
pub fn follow_problem(middle: f32, tip: f32, pull: f32, end: f32) -> Option<String> {
    let wanted = tip + pull;
    let other_end = 2.0f32.mul_add(middle, -end);
    let off = (end - wanted).abs().min((other_end - wanted).abs());
    if off < 0.5 {
        None
    } else {
        Some(format!("the handle is {off:.2} px from the pointer"))
    }
}

#[cfg(test)]
mod tests {
    use super::{follow_problem, inward};

    struct Case {
        tip: f32,
        pull: f32,
        end: f32,
        expected: Option<&'static str>,
    }

    const fn case(tip: f32, pull: f32, end: f32, expected: Option<&'static str>) -> Case {
        Case {
            tip,
            pull,
            end,
            expected,
        }
    }

    #[test]
    fn a_handle_that_stays_behind_the_pointer_is_named() {
        for (tip, expected) in [(280.0, -1.5_f32), (120.0, 1.5), (200.0, 1.5)] {
            assert_eq!(
                inward(200.0, tip, 1.5).to_bits(),
                expected.to_bits(),
                "{tip}"
            );
        }
        let cases = [
            case(280.0, -1.5, 278.5, None),
            case(
                280.0,
                -1.5,
                280.0,
                Some("the handle is 1.50 px from the pointer"),
            ),
            case(280.0, -1.5, 121.5, None),
            case(
                200.0,
                1.0,
                200.0,
                Some("the handle is 1.00 px from the pointer"),
            ),
            case(280.0, -1.5, 278.75, None),
            case(
                280.0,
                -1.5,
                279.0,
                Some("the handle is 0.50 px from the pointer"),
            ),
            case(
                280.0,
                -1.5,
                f32::NAN,
                Some("the handle is NaN px from the pointer"),
            ),
        ];
        for case in cases {
            assert_eq!(
                follow_problem(200.0, case.tip, case.pull, case.end).as_deref(),
                case.expected,
                "{} {} {}",
                case.tip,
                case.pull,
                case.end
            );
        }
    }
}
