//! The texts of the traced refractive-index range: the chip and its hover.
//!
//! They are pure functions of a range and a list of materials ([`traced_texts`]), shared by every
//! front end. The chip says "(estimate)" wherever it shows the trace, and the materials the hover
//! lists follow `HIGH_BOUND_CALIBRATED`: the low bound only while the high bound is uncalibrated.

use crate::ri_range::{RiRange, SMALL_TILT_DEG, range_text};
use pleochroma::optics::materials::GemMaterial;
use std::{fmt::Write as _, sync::LazyLock};

/// How many materials the chip's hover names before "and N more".
const HOVER_MATERIALS: usize = 8;

/// The built-in materials with their index, ascending by index.
static BUILT_IN: LazyLock<Vec<(String, f64)>> = LazyLock::new(|| {
    let mut entries: Vec<(String, f64)> = GemMaterial::built_in()
        .iter()
        .map(|gem| (gem.name.clone(), f64::from(gem.dispersion.n_d())))
        .collect();
    entries.sort_by(|a, b| a.1.total_cmp(&b.1).then_with(|| a.0.cmp(&b.0)));
    entries
});

/// The built-in materials with their index at the sodium D line, ascending by index.
#[must_use]
pub fn built_in_indices() -> &'static [(String, f64)] {
    &BUILT_IN
}

/// An index as a material list shows it: three decimals, one trailing zero dropped ("1.654",
/// "2.61").
fn index_text(n: f64) -> String {
    let text = format!("{n:.3}");
    text.strip_suffix('0')
        .map_or_else(|| text.clone(), str::to_owned)
}

/// The chip's text and hover for `range`, or `None` when it has no low bound.
///
/// `materials` is the materials with their index, ascending. The hover starts with what the trace
/// is, names the bounds, lists the first eight materials the range allows and counts the rest.
/// `calibrated` is whether the high bound is judged (`HIGH_BOUND_CALIBRATED`).
#[must_use]
pub fn traced_texts(
    range: &RiRange,
    materials: &[(String, f64)],
    calibrated: bool,
) -> Option<(String, String)> {
    let statement = range.statement_as(calibrated)?;
    let chip = format!("RI {} (estimate)", range_text(&statement));
    let mut hover = format!(
        "Pleochroma estimate: traced at this design's angles, table up and tilted by \
         {SMALL_TILT_DEG:.0}\u{b0}. Below RI {:.2} the windowing passes the limit.",
        statement.low
    );
    if let Some(high) = statement.high {
        let _ = write!(
            hover,
            " Above RI {high:.2} the brilliance or the extinction falls short."
        );
    }
    let allowed: Vec<&(String, f64)> = materials
        .iter()
        .filter(|(_, n)| range.contains_as(*n, calibrated))
        .collect();
    let span = statement.high.map_or_else(
        || format!("from {:.2} up", statement.low),
        |high| format!("from {:.2} to {high:.2}", statement.low),
    );
    if allowed.is_empty() {
        let _ = write!(hover, "\n\nNo built-in material lies {span}.");
    } else {
        let names: Vec<String> = allowed
            .iter()
            .take(HOVER_MATERIALS)
            .map(|(name, n)| format!("{name} {}", index_text(*n)))
            .collect();
        let rest = allowed.len().saturating_sub(HOVER_MATERIALS);
        let more = if rest > 0 {
            format!(" and {rest} more")
        } else {
            String::new()
        };
        let _ = write!(
            hover,
            "\n\nBuilt-in materials {span}: {}{more}.",
            names.join(", ")
        );
    }
    hover.push_str("\n\nClick for the RI chart.");
    Some((chip, hover))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ri_range::test_ranges::range;

    /// A small list, ascending by index like the real one.
    fn materials() -> Vec<(String, f64)> {
        let mut entries: Vec<(String, f64)> = [
            ("Quartz", 1.544),
            ("Peridot", 1.654),
            ("Spinel", 1.718),
            ("Sapphire", 1.768),
            ("Almandine Garnet", 1.79),
            ("Zircon", 1.925),
            ("Cubic Zirconia", 2.15),
            ("Diamond", 2.417),
            ("Rutile", 2.61),
            ("Titanite", 2.0),
            ("Zircon Low", 1.81),
            ("Demantoid", 1.88),
            ("Sphene", 1.95),
            ("Hematite", 2.9),
        ]
        .into_iter()
        .map(|(name, n)| (name.to_owned(), n))
        .collect();
        entries.sort_by(|a, b| a.1.total_cmp(&b.1));
        entries
    }

    #[test]
    fn the_chip_says_estimate_and_the_low_bound_only_while_uncalibrated() {
        let range = range(1.768, Some(1.63), Some(2.31));
        let (chip, _) = traced_texts(&range, &materials(), false).expect("a low bound");
        assert_eq!(chip, "RI 1.63 and up (estimate)");
        let (chip, _) = traced_texts(&range, &materials(), true).expect("a low bound");
        assert_eq!(chip, "RI 1.63 to 2.31 (estimate)");
    }

    #[test]
    fn the_hover_lists_eight_materials_above_the_low_bound_and_counts_the_rest() {
        let (_, hover) =
            traced_texts(&range(1.768, Some(1.63), None), &materials(), false).expect("a low bound");
        assert!(hover.starts_with(
            "Pleochroma estimate: traced at this design's angles, table up and tilted by 10\u{b0}."
        ));
        assert!(hover.contains("Below RI 1.63 the windowing passes the limit."));
        // Thirteen materials are at or above 1.63; eight are named, five are counted.
        assert!(hover.contains("Built-in materials from 1.63 up: Peridot 1.654, Spinel 1.718"));
        assert!(hover.contains(" and 5 more."), "{hover}");
        assert!(!hover.contains("Quartz"));
        assert!(!hover.contains("atalog"));
        assert!(hover.ends_with("Click for the RI chart."));
    }

    #[test]
    fn a_calibrated_high_bound_narrows_the_list() {
        let range = range(1.768, Some(1.63), Some(2.0));
        let (_, open) = traced_texts(&range, &materials(), false).expect("a low bound");
        let (_, both) = traced_texts(&range, &materials(), true).expect("a low bound");
        assert!(open.contains(" and 5 more."), "{open}");
        assert!(!both.contains("Rutile"));
        assert!(
            both.contains("Built-in materials from 1.63 to 2.00: "),
            "{both}"
        );
        assert!(both.contains("Above RI 2.00"));
        // Nine materials work; the ninth (Titanite) is counted, not named.
        assert!(both.contains(" and 1 more."), "{both}");
    }

    #[test]
    fn a_range_without_a_low_bound_has_no_traced_chip() {
        assert!(traced_texts(&range(1.768, None, None), &materials(), false).is_none());
    }

    #[test]
    fn no_material_in_the_range_is_said_plainly() {
        let (_, hover) =
            traced_texts(&range(1.768, Some(3.0), None), &materials(), false).expect("a low bound");
        assert!(hover.contains("No built-in material lies from 3.00 up."));
        assert!(!hover.contains("more"));
    }

    #[test]
    fn indices_print_with_two_or_three_decimals() {
        assert_eq!(index_text(1.654), "1.654");
        assert_eq!(index_text(2.61), "2.61");
        assert_eq!(index_text(1.7), "1.70");
        assert_eq!(index_text(2.0), "2.00");
    }

    #[test]
    fn the_built_in_indices_are_ascending() {
        let entries = built_in_indices();
        assert_eq!(entries.len(), GemMaterial::built_in().len());
        for name in ["Sapphire", "Nanosital"] {
            assert!(entries.iter().any(|(entry, _)| entry == name), "{name}");
        }
        assert!(entries.windows(2).all(|pair| pair[0].1 <= pair[1].1));
        for gem in GemMaterial::built_in() {
            let n_d = f64::from(gem.dispersion.n_d());
            assert!(
                entries
                    .iter()
                    .any(|(name, n)| *name == gem.name && n.to_bits() == n_d.to_bits()),
                "{}",
                gem.name
            );
        }
    }
}
