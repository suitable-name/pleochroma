//! Reads the text of a scraped angle-settings row: the angle, the index list, the pavilion
//! reading of a facet label and the refractive-index check.

use crate::model::angle::AngleSetting;

/// Whether a facet label names a pavilion tier: `PF...`, `P` and a digit, or "pavilion".
pub(super) fn facet_reads_as_pavilion(facet: &str) -> bool {
    let upper = facet.trim().to_ascii_uppercase();
    upper.starts_with("PF")
        || (upper.starts_with('P') && upper.chars().nth(1).is_some_and(|c| c.is_ascii_digit()))
        || facet.to_ascii_lowercase().contains("pavilion")
}

/// The indices a row's index text names.
///
/// Entries are separated by `,`, a space or `;`. An entry that is a number keeps its sign, so
/// `-3` is the negative index. An entry that is not a number on its own and holds `-` between
/// digits is a scraped wheel run (`96-08-16`) and is cut at each `-`; a leading `-` of such an
/// entry is the sign of its first index. An entry of dashes alone is a separator. Anything else
/// that is not a finite number is left out and named in `warnings`.
pub(super) fn parse_index_list(a: &AngleSetting, warnings: &mut Vec<String>) -> Vec<f64> {
    let mut indices = Vec::new();
    let mut note_unreadable = |text: &str| {
        warnings.push(format!(
            "tier '{}' (order index {}): index '{text}' is not a number and was left out",
            a.facet, a.order_index
        ));
    };
    let entries = a.index.split([',', ' ', ';']).map(str::trim);
    for entry in entries.filter(|s| !s.is_empty()) {
        if let Ok(value) = entry.parse::<f64>() {
            if value.is_finite() {
                indices.push(value);
            } else {
                note_unreadable(entry);
            }
            continue;
        }
        let (negative, body) = entry
            .strip_prefix('-')
            .map_or((false, entry), |rest| (true, rest));
        for (position, part) in body.split('-').filter(|p| !p.is_empty()).enumerate() {
            match part.parse::<f64>() {
                Ok(value) if value.is_finite() => {
                    indices.push(if negative && position == 0 {
                        -value
                    } else {
                        value
                    });
                }
                _ => note_unreadable(part),
            }
        }
    }
    indices
}

/// Whether `value` is a refractive index the `.asc` reader accepts: finite and above 1.
pub(super) fn valid_refractive_index(value: f64) -> bool {
    value.is_finite() && value > 1.0
}

/// The angle in degrees of an angle cell, with an optional trailing degree sign.
///
/// Some stored rows hold U+FFFD in place of the degree sign, which is stripped too. `None` when
/// the text is no number.
#[must_use]
pub fn parse_angle_deg(angle: &str) -> Option<f64> {
    angle
        .trim()
        .trim_end_matches(['\u{b0}', '\u{fffd}'])
        .trim()
        .parse()
        .ok()
}

#[cfg(test)]
mod tests {
    use super::parse_angle_deg;

    #[test]
    fn an_angle_with_a_mangled_degree_sign_is_read() {
        for (text, expected) in [
            ("43.00\u{fffd}", Some(43.0)),
            ("42.70\u{b0}", Some(42.7)),
            (" 42.70 \u{b0} ", Some(42.7)),
            ("42.70", Some(42.7)),
            ("-41\u{b0}", Some(-41.0)),
            ("x", None),
            ("", None),
        ] {
            assert_eq!(parse_angle_deg(text), expected, "{text:?}");
        }
    }
}
