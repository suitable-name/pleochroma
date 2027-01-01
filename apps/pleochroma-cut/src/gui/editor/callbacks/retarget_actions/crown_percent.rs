//! The percent field of the Retarget dialog's crown handling. `RetargetModel` owns the field's
//! text, the field and the slider both write it, and this reads it into `crown_fraction`, the
//! number the proposal uses. A text that cannot be used stays as typed and is named.

use crate::{MainWindow, RetargetModel};
use pleochroma_editor::loading::eval_number;
use slint::{ComponentHandle, SharedString};

/// The fraction (0 to 1) that `text`, a percentage or a calculation, stands for; else what to type.
fn crown_fraction_from(text: &str) -> Result<f32, String> {
    let percent =
        eval_number(text, None).map_err(|error| error.message("Crown fraction", text))?;
    if (0.0..=100.0).contains(&percent) {
        Ok(pleochroma::cast::f64_to_f32(percent / 100.0))
    } else {
        Err("Type a number from 0 to 100.".to_owned())
    }
}

/// Writes the number, its text and no error: the dialog opens, or a default comes back.
pub(super) fn show_fraction(ui: &MainWindow, fraction: f32) {
    let model = ui.global::<RetargetModel>();
    model.set_crown_fraction(fraction);
    model.set_crown_percent_text(format!("{:.0}", fraction * 100.0).into());
    model.set_crown_percent_error(SharedString::default());
}

/// Answers `RetargetModel.crown_percent_edited`: a usable text sets the fraction and rebuilds
/// the proposal, any other only says why.
pub(super) fn setup_crown_percent_callback(ui: &MainWindow) {
    let ui_weak = ui.as_weak();
    ui.global::<RetargetModel>().on_crown_percent_edited(move || {
        let Some(ui) = ui_weak.upgrade() else {
            return;
        };
        let model = ui.global::<RetargetModel>();
        match crown_fraction_from(&model.get_crown_percent_text()) {
            Ok(fraction) => {
                model.set_crown_fraction(fraction);
                model.set_crown_percent_error(SharedString::default());
                model.invoke_proposal_changed();
            }
            Err(message) => model.set_crown_percent_error(message.into()),
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma_cut_ui_units::{Calls, on_ui_thread};

    #[test]
    fn a_percent_is_read_and_never_clamped() {
        for (text, expected) in [
            ("30", 0.3_f32),
            (" 45/2 ", 0.225),
            ("0", 0.0),
            ("100", 1.0),
            ("6,5", 0.065),
        ] {
            let fraction = crown_fraction_from(text).expect(text);
            assert!((fraction - expected).abs() < 1e-6, "{text}: {fraction}");
        }
        for text in ["100.1", "120", "-1", "-0.1", "nan", "inf"] {
            assert_eq!(
                crown_fraction_from(text),
                Err("Type a number from 0 to 100.".to_owned()),
                "{text}"
            );
        }
        for (text, message) in [
            ("ab", "Crown fraction 'ab' is not a number."),
            ("", "Crown fraction '' is not a number."),
            (
                "1/0",
                "Crown fraction '1/0' cannot be calculated: it divides by zero.",
            ),
        ] {
            assert_eq!(crown_fraction_from(text), Err(message.to_owned()), "{text}");
        }
    }

    /// Types `text` into the model's field.
    fn typed(model: &RetargetModel<'_>, text: &str) {
        model.set_crown_percent_text(text.into());
        model.invoke_crown_percent_edited();
    }

    /// Checks the number, the text, the error and the proposals asked for so far.
    fn assert_field(
        model: &RetargetModel<'_>,
        calls: usize,
        expected: (f32, &str, &str),
        asked: usize,
    ) {
        let (fraction, text, error) = expected;
        assert!(
            (model.get_crown_fraction() - fraction).abs() < 1e-6,
            "{}",
            model.get_crown_fraction()
        );
        assert_eq!(model.get_crown_percent_text().as_str(), text);
        assert_eq!(model.get_crown_percent_error().as_str(), error);
        assert_eq!(calls, asked, "{text}");
    }

    #[test]
    fn the_typed_percent_the_slider_and_the_error_follow_each_other() {
        on_ui_thread(|| {
            const RANGE: &str = "Type a number from 0 to 100.";
            const NO_NUMBER: &str = "Crown fraction 'ab' is not a number.";
            let ui = MainWindow::new().expect("the window");
            setup_crown_percent_callback(&ui);
            let asked = Calls::<()>::default();
            let sink = asked.sink();
            let model = ui.global::<RetargetModel>();
            model.on_proposal_changed(move || sink(()));
            model.set_scale_crown_by_ratio(false);
            model.set_crown_follows_pavilion(false);
            let mut calls = 0;
            let mut count = || {
                calls += asked.take().len();
                calls
            };

            show_fraction(&ui, 0.47);
            assert_field(&model, count(), (0.47, "47", ""), 0);
            typed(&model, "30");
            assert_field(&model, count(), (0.3, "30", ""), 1);
            typed(&model, "120");
            assert_field(&model, count(), (0.3, "120", RANGE), 1);
            typed(&model, "ab");
            assert_field(&model, count(), (0.3, "ab", NO_NUMBER), 1);
            model.set_crown_fraction(0.6);
            model.invoke_crown_slider_moved();
            assert_field(&model, count(), (0.6, "60", ""), 2);
            typed(&model, "60");
            assert_field(&model, count(), (0.6, "60", ""), 3);

            typed(&model, "ab");
            assert!(model.get_crown_text_blocks());
            model.set_crown_follows_pavilion(true);
            assert!(!model.get_crown_text_blocks());
            model.set_crown_follows_pavilion(false);
            assert!(model.get_crown_text_blocks());
            model.set_scale_crown_by_ratio(true);
            assert!(!model.get_crown_text_blocks());
            model.set_scale_crown_by_ratio(false);
            assert!(model.get_crown_text_blocks());
        });
    }
}
