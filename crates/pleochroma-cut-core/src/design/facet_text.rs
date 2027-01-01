//! The one formatter of the hover text of a facet, flat or concave.
//!
//! A flat facet and the surface of a concave tool are read off the stone the same way (what
//! it is, its angle, where it sits, which block it belongs to), so both texts are built here
//! and no UI keeps a formatter of its own. The index of a flat facet arrives as text because
//! how a tooth is spelled belongs to the wheel that draws it (tooth 0 is written as the tooth
//! count there), and a hover must read the same as the wheel.

use pleochroma::geometry::meet_solver::Block;

/// What a hover text is built from.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FacetHover<'a> {
    /// The facet's name as the hover shows it: the tier's display name, `"(unnamed)"` is
    /// substituted for an empty one.
    pub name: &'a str,
    /// The tier's own signed angle in degrees; the text shows its magnitude.
    pub angle_deg: f64,
    /// The block the facet belongs to, `None` when the design does not say.
    pub block: Option<Block>,
    /// What kind of facet this is.
    pub kind: FacetHoverKind<'a>,
}

/// The parts of a hover text that differ between a flat facet and a concave one.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FacetHoverKind<'a> {
    /// A flat facet.
    Flat {
        /// The index-wheel position as the wheel spells it, `None` for a facet without one
        /// (the table, the culet): no index is printed then.
        index_text: Option<&'a str>,
        /// The cheater offset in degrees the facet is rotated by; `0.0` prints nothing.
        cheater_offset_deg: f64,
        /// The margin over the critical angle in degrees, `None` when it means nothing for
        /// this facet (not a pavilion facet, or no valid refractive index).
        margin_deg: Option<f64>,
    },
    /// The surface of one concave tool.
    Concave {
        /// The tool's code (`CYL`, ...).
        tool_code: &'a str,
        /// The tool's azimuth in degrees.
        tool_azimuth_deg: f64,
        /// The tool's diameter as a ratio of the stone's width.
        diameter_ratio: f64,
    },
}

/// The hover text of a facet.
///
/// Flat: `"<name>  ·  <angle>°  ·  index <i>  ·  <block>"`, then `"  ·  cheater <+x>°"` when
/// the facet is rotated and a margin clause when [`FacetHoverKind::Flat::margin_deg`] is
/// given: `"N.N° above the critical angle"`, or `"N.N° below the critical angle (windows)"`
/// for a negative margin. Concave: `"<name>  ·  <angle>°  ·  tool <code>  ·  <block>  ·
/// azimuth <a>°  ·  diameter <d>"`. Angles have two decimals, as the cutting sheet prints
/// them.
#[must_use]
pub fn facet_hover_text(hover: &FacetHover<'_>) -> String {
    let name = if hover.name.is_empty() {
        "(unnamed)"
    } else {
        hover.name
    };
    let angle = hover.angle_deg.abs();
    let block = match hover.block {
        Some(Block::Crown) => "Crown",
        Some(Block::Pavilion) => "Pavilion",
        Some(Block::Girdle) => "Girdle",
        None => "?",
    };
    let mut parts: Vec<String> = vec![name.to_string(), format!("{angle:.2}°")];
    match hover.kind {
        FacetHoverKind::Flat {
            index_text,
            cheater_offset_deg,
            margin_deg,
        } => {
            if let Some(index) = index_text {
                parts.push(format!("index {index}"));
            }
            parts.push(block.to_string());
            if cheater_offset_deg != 0.0 {
                parts.push(format!("cheater {cheater_offset_deg:+.2}°"));
            }
            match margin_deg.filter(|m| m.is_finite()) {
                Some(margin) if margin >= 0.0 => {
                    parts.push(format!("{margin:.1}° above the critical angle"));
                }
                Some(margin) => {
                    parts.push(format!(
                        "{:.1}° below the critical angle (windows)",
                        -margin
                    ));
                }
                None => {}
            }
        }
        FacetHoverKind::Concave {
            tool_code,
            tool_azimuth_deg,
            diameter_ratio,
        } => {
            parts.push(format!("tool {tool_code}"));
            parts.push(block.to_string());
            parts.push(format!("azimuth {tool_azimuth_deg:.2}°"));
            parts.push(format!("diameter {diameter_ratio:.3}"));
        }
    }
    parts.join("  ·  ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat(margin_deg: Option<f64>, cheater_offset_deg: f64) -> FacetHover<'static> {
        FacetHover {
            name: "P1 (Pavilion Main)",
            angle_deg: -41.0,
            block: Some(Block::Pavilion),
            kind: FacetHoverKind::Flat {
                index_text: Some("96"),
                cheater_offset_deg,
                margin_deg,
            },
        }
    }

    #[test]
    fn a_margin_reads_as_above_or_below_the_critical_angle() {
        assert_eq!(
            facet_hover_text(&flat(Some(3.2), 0.0)),
            "P1 (Pavilion Main)  ·  41.00°  ·  index 96  ·  Pavilion  ·  3.2° above the critical angle"
        );
        let below = facet_hover_text(&flat(Some(-3.2), 0.0));
        assert!(
            below.ends_with("3.2° below the critical angle (windows)"),
            "{below}"
        );
        assert!(!below.contains("over critical"), "{below}");
    }

    #[test]
    fn no_margin_and_no_offset_print_nothing_and_a_nan_margin_is_dropped() {
        let plain = facet_hover_text(&flat(None, 0.0));
        assert!(
            !plain.contains("critical") && !plain.contains("cheater"),
            "{plain}"
        );
        let nan = facet_hover_text(&flat(Some(f64::NAN), 0.0));
        assert_eq!(nan, plain, "an undefined margin is not printed");
    }

    /// The doc of `facet_hover_text` gives the concave parts in the order the text prints
    /// them: the name, the angle, then the tool.
    #[test]
    fn the_doc_gives_the_concave_parts_in_the_printed_order() {
        let tool = FacetHover {
            name: "N",
            angle_deg: 30.0,
            block: Some(Block::Crown),
            kind: FacetHoverKind::Concave {
                tool_code: "CYL",
                tool_azimuth_deg: 12.0,
                diameter_ratio: 0.25,
            },
        };
        assert!(facet_hover_text(&tool).starts_with("N  ·  30.00°  ·  tool CYL  ·  Crown"));
        let code = include_str!("facet_text.rs")
            .split("#[cfg(test)]")
            .next()
            .expect("the file has code before its tests");
        assert!(
            code.contains("Concave: `\"<name>  ·  <angle>°  ·  tool <code>  ·  <block>  ·"),
            "the doc names the angle before the tool"
        );
        assert!(!code.contains("<name>  ·  tool <code>"));
    }

    #[test]
    fn a_cheatered_facet_shows_its_signed_offset() {
        let text = facet_hover_text(&flat(None, -0.5));
        assert!(text.ends_with("cheater -0.50°"), "{text}");
        assert!(facet_hover_text(&flat(None, 0.5)).ends_with("cheater +0.50°"));
    }

    #[test]
    fn a_facet_without_an_index_prints_no_index_and_a_concave_one_names_its_tool() {
        let table = FacetHover {
            name: "Table",
            angle_deg: 0.0,
            block: Some(Block::Crown),
            kind: FacetHoverKind::Flat {
                index_text: None,
                cheater_offset_deg: 0.0,
                margin_deg: None,
            },
        };
        assert_eq!(facet_hover_text(&table), "Table  ·  0.00°  ·  Crown");
        let tool = FacetHover {
            name: "",
            angle_deg: 30.0,
            block: Some(Block::Crown),
            kind: FacetHoverKind::Concave {
                tool_code: "CYL",
                tool_azimuth_deg: 12.0,
                diameter_ratio: 0.25,
            },
        };
        assert_eq!(
            facet_hover_text(&tool),
            "(unnamed)  ·  30.00°  ·  tool CYL  ·  Crown  ·  azimuth 12.00°  ·  diameter 0.250"
        );
    }
}
