//! The Render tab's metrics HUD text: the Zones (ASET-style) line and the mini bar's shares, as
//! pure functions over the analysis Worker's answer. The page's HUD only forwards them to its
//! window.

use crate::solve::AsetSharesData;

/// The four zone shares in percent, in the order Red, Green, Blue, Dark (Leak plus Lost), for the
/// HUD's mini bar.
#[must_use]
pub fn zones_pct(aset: &AsetSharesData) -> Vec<f32> {
    vec![
        aset.red_pct,
        aset.green_pct,
        aset.blue_pct,
        aset.leak_pct + aset.lost_pct,
    ]
}

/// The Zones (ASET-style) shares as the HUD's value line, whole percents: Red, Green, Blue and
/// Dark (Leak plus Lost). The label "Zones (ASET-style)" sits beside it in the HUD.
#[must_use]
pub fn zones_text(aset: &AsetSharesData) -> String {
    format!(
        "Red {:.0}% \u{b7} Green {:.0}% \u{b7} Blue {:.0}% \u{b7} Dark {:.0}%",
        aset.red_pct,
        aset.green_pct,
        aset.blue_pct,
        aset.leak_pct + aset.lost_pct,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shares() -> AsetSharesData {
        AsetSharesData {
            red_pct: 44.2,
            green_pct: 18.6,
            blue_pct: 16.1,
            leak_pct: 9.0,
            lost_pct: 12.1,
            contrast: 27.3,
        }
    }

    #[test]
    fn the_zones_line_names_four_zones_and_adds_the_dark_parts() {
        assert_eq!(
            zones_text(&shares()),
            "Red 44% \u{b7} Green 19% \u{b7} Blue 16% \u{b7} Dark 21%"
        );
    }

    #[test]
    fn the_mini_bar_takes_the_same_four_shares_in_order() {
        let bar = zones_pct(&shares());
        assert_eq!(bar.len(), 4);
        assert!((bar[0] - 44.2).abs() < 1e-4 && (bar[1] - 18.6).abs() < 1e-4);
        assert!((bar[2] - 16.1).abs() < 1e-4 && (bar[3] - 21.1).abs() < 1e-4);
    }
}
