//! The Dispersion section's Slint glue against a standalone numeric reference: what the two
//! callbacks the dialog binds answer for published glass coefficients.

use super::*;
use pleochroma_cut_ui_units::on_ui_thread;
use slint::Model;

/// The published N-BK7 Sellmeier coefficients as typed: B1, B2, B3, C1, C2, C3 (µm²).
const BK7: [&str; 6] = [
    "1.03961212",
    "0.231792344",
    "1.01046945",
    "0.00600069867",
    "0.0200179144",
    "103.560653",
];

/// `n` of N-BK7 at `wavelength_um`, computed here from the Sellmeier equation.
fn reference_index(wavelength_um: f64) -> f64 {
    let squared = wavelength_um * wavelength_um;
    let terms = [
        (1.039_612_12, 0.006_000_698_67),
        (0.231_792_344, 0.020_017_914_4),
        (1.010_469_45, 103.560_653),
    ];
    let sum: f64 = terms.iter().map(|(b, c)| b * squared / (squared - c)).sum();
    (1.0 + sum).sqrt()
}

fn typed(texts: &[&str]) -> Vec<SharedString> {
    texts.iter().map(|text| SharedString::from(*text)).collect()
}

fn list(texts: &[&str]) -> ModelRc<SharedString> {
    ModelRc::new(VecModel::from(typed(texts)))
}

#[test]
fn each_curve_keeps_its_numbers_apart_from_the_others() {
    let mut kept = KindTexts::default();
    let bk7: Vec<String> = BK7.map(str::to_owned).to_vec();
    let blank = vec![String::new(); 6];

    refilled(&mut kept, 0, 1);
    assert_eq!(switched(&mut kept, 0, 2, &bk7), blank);
    assert_eq!(switched(&mut kept, 1, 1, &blank), blank);
    assert_eq!(switched(&mut kept, 0, 1, &blank), bk7);
    assert_eq!(switched(&mut kept, 3, 2, &bk7), bk7);
    assert_eq!(switched(&mut kept, -1, 2, &bk7), bk7);
    assert_eq!(switched(&mut kept, 2, 9, &bk7), bk7);
    assert_eq!(switched(&mut kept, 0, 2, &bk7), blank);
    refilled(&mut kept, 0, 2);
    assert_eq!(switched(&mut kept, 0, 1, &blank), blank);

    let before = kept.clone();
    refilled(&mut kept, -1, 1);
    refilled(&mut kept, 7, 1);
    assert_eq!(kept, before);
}

#[test]
fn the_dialog_asks_the_kept_numbers() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        setup_dispersion_callbacks(&ui);
        let model = ui.global::<DispersionEditorModel>();
        let blanks = [""; 6];

        model.invoke_curve_refilled(0, 1);
        let answer = model.invoke_switch_kind(0, 2, list(&BK7));
        assert_eq!(strings(&answer), blanks);
        let answer = model.invoke_switch_kind(0, 1, list(&blanks));
        assert_eq!(strings(&answer), BK7);
        let answer = model.invoke_switch_kind(0, 2, list(&BK7));
        assert_eq!(strings(&answer), blanks);
        model.invoke_curve_refilled(0, 2);
        let answer = model.invoke_switch_kind(0, 1, list(&blanks));
        assert_eq!(strings(&answer), blanks);
        model.invoke_curve_refilled(9, 0);
        let answer = model.invoke_switch_kind(9, 1, list(&BK7));
        assert_eq!(strings(&answer), BK7);
    });
}

#[test]
fn the_dialog_asks_the_shared_rule_for_old_numbers() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        setup_dispersion_callbacks(&ui);
        let model = ui.global::<DispersionEditorModel>();
        let numbers = |values: &[f32]| ModelRc::new(VecModel::from(values.to_vec()));
        let ask = |left_at: &[f32], now: &[f32]| {
            model.invoke_texts_still_fit(list(&["1.7"]), numbers(left_at), numbers(now))
        };

        assert!(ask(&[2.417], &[2.417]));
        assert!(!ask(&[2.417], &[1.768]));
        assert!(!ask(&[], &[1.768]));
    });
}

#[test]
fn no_text_at_all_reads_like_six_empty_fields() {
    let empty = evaluate(2, &[]);
    let blank = evaluate(2, &typed(&["", "", "", "", "", ""]));
    assert_eq!(empty.n_d.as_str(), "—");
    assert_eq!(empty.model_error.as_str(), "");
    assert_eq!(empty.hint, blank.hint);
}

fn strings(model: &ModelRc<SharedString>) -> Vec<String> {
    model.iter().map(String::from).collect()
}

/// The desktop's view of the published coefficients matches an
/// independent calculation to the four drawn places. Fails when the coefficient order is
/// changed on the way to the model (swapped C values give another index).
#[test]
fn published_glass_coefficients_give_the_reference_index_and_spread() {
    let view = evaluate(1, &typed(&BK7));
    assert!(view.valid, "{}", view.model_error);
    // The editor's lines: D 589.3 nm, F 486.1 nm, C 656.3 nm. At the catalogue's d line
    // (587.56 nm) the same glass reads 1.5168.
    let index = reference_index(0.589_3);
    let spread = reference_index(0.486_1) - reference_index(0.656_3);
    assert_eq!(format!("{index:.4}"), "1.5167");
    assert_eq!(view.n_d, "1.5167");
    assert_eq!(view.delta, format!("{spread:.4}").as_str());
    assert_eq!(view.delta, "0.0081");
    assert!((f64::from(view.n_d_value) - index).abs() < 1e-4);
    assert_eq!(
        strings(&view.labels),
        [
            "B1",
            "B2",
            "B3",
            "C1 (\u{b5}m\u{b2})",
            "C2 (\u{b5}m\u{b2})",
            "C3 (\u{b5}m\u{b2})"
        ]
    );
    assert_eq!(
        formula_of(2),
        "n = A + B/\u{3bb}\u{b2} + C/\u{3bb}\u{2074}, with the wavelength \u{3bb} in \u{b5}m."
    );
    assert_eq!(
        formula_of(0),
        "n\u{b2} = 1 + B1\u{b7}\u{3bb}\u{b2}/(\u{3bb}\u{b2} \u{2212} C1), with the wavelength \u{3bb} in \u{b5}m."
    );
}

/// A trailing character is refused with the field's sentence, no value of the usable
/// view stays behind, and switching the model kind with blank fields shows the hint only.
#[test]
fn a_malformed_field_and_a_blank_model_show_no_stale_values() {
    let mut bad = BK7;
    bad[3] = "0.006x";
    let view = evaluate(1, &typed(&bad));
    assert!(!view.valid);
    assert_eq!(
        strings(&view.field_errors)[3],
        "'0.006x' is not a number. Use digits and a decimal point, for example 0.0042."
    );
    assert_eq!(view.n_d, "\u{2014}");
    assert_eq!(view.model_json, "");
    assert_eq!(view.curve, "");

    let blank = evaluate(2, &typed(&["", "", "", "", "", ""]));
    assert_eq!(blank.n_d, "\u{2014}");
    assert_eq!(blank.model_error, "");
    assert_eq!(
        blank.hint,
        "Type the coefficients from a published fit, or copy them from a built-in material to start."
    );

    // Control: a plain Cauchy glass is usable.
    let cauchy = evaluate(2, &typed(&["1.5046", "0.0042", "0", "", "", ""]));
    assert!(cauchy.valid, "{}", cauchy.model_error);
}
