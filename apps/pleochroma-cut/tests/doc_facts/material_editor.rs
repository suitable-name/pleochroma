//! What the hints of the Gem Material Editor state about the program's numbers.

use pleochroma_cut_test_support::app_source::source;
use pleochroma_editor::material_reference::curves::LINE_D_NM;
use pleochroma_rules::{Fact, Rel, check_facts};

const COEFFICIENTS: &str = "ui/components/material_editor/dispersion_coefficients.slint";

#[test]
fn the_readout_hint_names_the_line_the_program_uses() {
    let hint = source(COEFFICIENTS)
        .literals()
        .into_iter()
        .map(|literal| literal.text)
        .find(|text| text.starts_with("n_d:"))
        .expect("the readout \"nd\" has its hint");
    let stated: Vec<String> = hint
        .split_once("yellow light (")
        .and_then(|(_, rest)| rest.split_once(' '))
        .map(|(number, _)| number.to_owned())
        .into_iter()
        .collect();
    check_facts(&[Fact {
        row: "the wavelength of nd",
        file: COEFFICIENTS,
        stated,
        rel: Rel::Equal,
        code: vec![LINE_D_NM.to_string()],
    }]);
    assert!(
        hint.contains(&format!("({LINE_D_NM} nm, the sodium line)")),
        "{hint}"
    );

    let (before, after) = hint
        .split_once("A glass catalog may give it for")
        .expect("the hint names the other line");
    assert!(!before.contains("587.6"), "{hint}");
    assert!(after.contains("587.6"), "{hint}");
}
