//! What the Risk column says about a row, as a type and as a word.

use super::*;

#[test]
fn a_row_says_its_risk_as_a_type_and_as_a_word() {
    for (risk, word) in [
        (RowRisk::NotChanged, "Not changed"),
        (RowRisk::NoMeasure, NO_VALUE),
        (RowRisk::Rated(Risk::Safe), "Safe"),
        (RowRisk::Rated(Risk::Marginal), "Marginal"),
        (RowRisk::Rated(Risk::Windows), "Windows"),
    ] {
        assert_eq!(risk.label(), word);
    }
    assert_eq!(RowRisk::NotChanged.label(), NOT_CHANGED_LABEL);
}
