//! The step of a sweep and the angles it goes through: the type that holds a step exactly, and
//! the step as the text of the dialogs' field.

use super::{MAX_STEP_DEG, check_step_deg, clamp_angle_deg, rendered_pose_count};
use pleochroma::cast::{f64_to_f32, f64_to_u32};
use pleochroma_editor::loading::eval_number;
use pleochroma_render_jobs::{job::MIN_STEP_DEG, tilt};

/// The step of a sweep in whole millionths of a degree, inside the range the dialogs take.
///
/// A Slint `float` cannot hold 0.1, so a step is never used as it comes from a model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TiltStep(u32);

impl TiltStep {
    /// 1 degree.
    pub const DEFAULT: Self = Self(1_000_000);

    /// The step nearest to `step_deg`, limited to the range; [`Self::DEFAULT`] for a number that
    /// is not finite.
    #[must_use]
    pub fn nearest(step_deg: f64) -> Self {
        if !step_deg.is_finite() {
            return Self::DEFAULT;
        }
        let limited = step_deg.clamp(MIN_STEP_DEG, MAX_STEP_DEG);
        Self(f64_to_u32((limited * 1e6).round()))
    }

    /// The step in millionths of a degree.
    #[must_use]
    pub const fn millionths(self) -> u32 {
        self.0
    }

    /// The step in degrees: exactly the number that is written, "0.1" for 100 000 millionths.
    #[must_use]
    pub fn degrees(self) -> f64 {
        f64::from(self.millionths()) / 1e6
    }
}

/// The angles of a video as the section holds them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TiltSweep {
    /// The first angle, in degrees.
    pub start_deg: f64,
    /// The last angle, in degrees.
    pub end_deg: f64,
    /// The tilt between two frames.
    pub step: TiltStep,
}

impl TiltSweep {
    /// The sweep of these values: the angles limited, the step as the number that was typed.
    #[must_use]
    pub const fn of(start_deg: f64, end_deg: f64, step: TiltStep) -> Self {
        Self {
            start_deg: clamp_angle_deg(start_deg),
            end_deg: clamp_angle_deg(end_deg),
            step,
        }
    }

    /// How many frames a video over `axes` axes has.
    #[must_use]
    pub fn frame_count(self, axes: usize) -> usize {
        tilt::pose_sequence(axes, self.start_deg, self.end_deg, self.step.degrees()).count()
    }

    /// How many of those frames are rendered; the others repeat an earlier picture.
    #[must_use]
    pub fn rendered_count(self, axes: usize) -> usize {
        rendered_pose_count(axes, self)
    }
}

/// The step a typed text means, read as every typed number of the app: a decimal comma and a small
/// calculation ("1/4") are fine.
///
/// # Errors
///
/// The sentence that names the range, for a text that is no step inside it.
pub fn step_of_text(text: &str) -> Result<TiltStep, String> {
    check_step_deg(eval_number(text, None).unwrap_or(f64::NAN)).map(TiltStep::nearest)
}

/// How the dialogs show `step`: the shortest number of its nearest `f32`; "1" for a step that is
/// not finite or does not fit.
#[must_use]
pub fn step_text(step: f64) -> String {
    let shown = f64_to_f32(step);
    if shown.is_finite() {
        shown.to_string()
    } else {
        "1".to_owned()
    }
}

/// Whether two step texts mean the same step: the same text, or two readable texts with the same
/// number ("0,1" and "0.10").
#[must_use]
pub fn same_step(a: &str, b: &str) -> bool {
    a == b || matches!((step_of_text(a), step_of_text(b)), (Ok(x), Ok(y)) if x == y)
}

/// Whether `text` can still become a small step by typing on: empty, or only zeros and at most one
/// separator ("0", "0.", "0,0").
#[must_use]
pub fn step_unfinished(text: &str) -> bool {
    let text = text.trim();
    text.chars().all(|c| matches!(c, '0' | '.' | ',')) && text.chars().filter(|c| *c != '0').count() <= 1
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The step a `float` stands for.
    fn of(step: f32) -> TiltStep {
        TiltStep::nearest(f64::from(step))
    }

    #[test]
    fn every_step_chip_gives_the_frames_and_the_repeats_of_the_exact_step() {
        for (chip, one_axis, two_axes, rendered) in [
            (0.05_f32, 3601, 14401, 7202),
            (0.1_f32, 1801, 7201, 3602),
            (0.25_f32, 721, 2881, 1442),
            (0.5_f32, 361, 1441, 722),
            (1.0_f32, 181, 721, 362),
            (0.01_f32, 18001, 72001, 36002),
        ] {
            let sweep = TiltSweep::of(-90.0, 90.0, of(chip));
            assert_eq!(sweep.frame_count(1), one_axis, "{chip}");
            assert_eq!(sweep.frame_count(2), two_axes, "{chip}");
            assert_eq!(sweep.rendered_count(2), rendered, "{chip}");
        }
    }

    #[test]
    fn a_step_is_the_number_that_was_typed() {
        for (input, degrees) in [
            (0.01_f32, 0.01_f64),
            (0.1, 0.1),
            (0.125, 0.125),
            (0.15, 0.15),
            (0.3, 0.3),
            (2.5, 2.5),
            (4.99, 4.99),
            (5.0, 5.0),
            (0.001, 0.01),
            (0.0, 0.01),
            (-1.0, 0.01),
            (5.001, 5.0),
            (100.0, 5.0),
            (f32::NAN, 1.0),
            (f32::INFINITY, 1.0),
            (f32::NEG_INFINITY, 1.0),
        ] {
            assert_eq!(
                of(input).degrees().to_bits(),
                degrees.to_bits(),
                "{input}"
            );
        }
        assert_eq!(of(0.1).millionths(), 100_000);
        assert_eq!(TiltStep::nearest(0.123_456_7).millionths(), 123_457);
    }

    #[test]
    fn a_sweep_limits_its_angles() {
        let wide = TiltSweep::of(-200.0, 200.0, TiltStep::DEFAULT);
        assert_eq!((wide.start_deg, wide.end_deg), (-90.0, 90.0));
        let unreadable = TiltSweep::of(f64::NAN, 10.0, TiltStep::DEFAULT);
        assert_eq!((unreadable.start_deg, unreadable.end_deg), (0.0, 10.0));
        let backwards = TiltSweep::of(10.0, -10.0, TiltStep::DEFAULT);
        assert_eq!(backwards.frame_count(1), 0);
        assert_eq!(backwards.frame_count(2), 0);
        assert_eq!(backwards.rendered_count(2), 0);
        let full = TiltSweep::of(-90.0, 90.0, TiltStep::DEFAULT);
        assert_eq!(full.frame_count(0), 0);
        assert_eq!(full.rendered_count(0), 0);
    }

    #[test]
    fn a_step_text_is_read_with_comma_and_point() {
        const RANGE: &str = "The tilt step must be between 0.01 and 5 degrees.";
        let read = |text: &str| step_of_text(text).map(TiltStep::millionths);
        for (text, millionths) in [
            ("0.25", 250_000),
            ("0,25", 250_000),
            (" 0.25 ", 250_000),
            ("1/4", 250_000),
            ("0.125", 125_000),
            ("0.1", 100_000),
            ("0.01", 10_000),
            ("5", 5_000_000),
        ] {
            assert_eq!(read(text), Ok(millionths), "{text:?}");
        }
        for text in [
            "", "abc", "1,2,3", "0,5 + 0.5", "0", "0.009", "5.01", "30", "-1", "NaN", "inf",
        ] {
            assert_eq!(read(text), Err(RANGE.to_owned()), "{text:?}");
        }
        for (step, shown) in [
            (f64::from(0.1_f32), "0.1"),
            (0.1, "0.1"),
            (0.125, "0.125"),
            (2.0, "2"),
            (10.0, "10"),
            (1.0e300, "1"),
            (f64::NAN, "1"),
            (f64::INFINITY, "1"),
        ] {
            assert_eq!(step_text(step), shown, "{step}");
        }
        assert_eq!(read(&step_text(f64::from(0.1_f32))), Ok(100_000));
    }

    #[test]
    fn two_spellings_of_one_step_are_the_same_step() {
        for (a, b, same) in [
            ("0.1", "0.1", true),
            ("0,1", "0.1", true),
            ("0.10", "0.1", true),
            ("1/10", "0.1", true),
            ("0.2", "0.1", false),
            ("abc", "abc", true),
            ("abc", "abd", false),
            ("10", "10.0", false),
            ("", "1", false),
            ("1", "", false),
        ] {
            assert_eq!(same_step(a, b), same, "{a:?} {b:?}");
        }
    }

    #[test]
    fn a_step_is_unfinished_only_while_it_can_still_grow_into_one() {
        for text in ["", "  ", "0", "0.", "0,", "0.0", "0,00", ".", " 0. "] {
            assert!(step_unfinished(text), "{text:?}");
        }
        for text in ["0.25", "1", "30", "abc", "-", "-0", "0.0.0", "0,0.0", "1/"] {
            assert!(!step_unfinished(text), "{text:?}");
        }
    }
}
