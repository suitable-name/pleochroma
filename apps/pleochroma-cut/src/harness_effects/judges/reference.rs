//! What the Material Reference scenarios must see of each callback and of the sorted table.
//!
//! Each judge answers why the handler was not seen, `None` when it was.

/// The place of Hardness among the columns of `MaterialReferenceModel.sort_column`.
pub const HARDNESS_COLUMN: i32 = 7;

/// One row of the table: its name and its Mohs range, -1 when none is recorded.
#[derive(Clone, Copy, Debug)]
pub struct HardnessRow<'a> {
    /// The material's name.
    pub name: &'a str,
    /// The lower end of the range.
    pub lo: f32,
    /// The upper end of the range.
    pub hi: f32,
}

/// The spectrum curves after the Absorption or Transmission segment was chosen.
///
/// `absorption` are the curve paths of the absorption mode, `shown` the ones on screen.
#[must_use]
pub fn curves_problem(
    absorption: &[String],
    shown: &[String],
    transmission: bool,
) -> Option<String> {
    if absorption.is_empty() || absorption.iter().any(String::is_empty) {
        return Some("the spectrum has no curve".to_owned());
    }
    if shown.len() != absorption.len() {
        return Some(format!(
            "{} curves, expected {}",
            shown.len(),
            absorption.len()
        ));
    }
    absorption
        .iter()
        .zip(shown)
        .enumerate()
        .find_map(|(index, (before, after))| {
            if transmission && before == after {
                Some(format!("curve {index} is still the absorption curve"))
            } else if !transmission && before != after {
                Some(format!("curve {index} is not the absorption curve"))
            } else {
                None
            }
        })
}

/// The design after Use for Design: its material and whether it has a color variant.
#[must_use]
pub fn used_variant_problem(
    material: Option<&str>,
    has_variant: bool,
    wanted: &str,
) -> Option<String> {
    if material != Some(wanted) {
        return Some(format!(
            "the design is made of {material:?}, expected {wanted:?}"
        ));
    }
    (!has_variant).then(|| "the design has no color variant".to_owned())
}

/// The picture after Preview As: whether it previews and what it traces.
#[must_use]
pub fn preview_problem(previewing: bool, traced: &str, wanted: &str) -> Option<String> {
    if !previewing {
        return Some("the view previews nothing".to_owned());
    }
    (!traced.starts_with(&format!("{wanted}|")))
        .then(|| format!("the picture traces {traced:?}, expected {wanted}"))
}

/// The dispersion figures of the rows after the scale switch: `changed` says whether they must
/// differ from `before`.
#[must_use]
pub fn scale_problem(before: &[String], after: &[String], changed: bool) -> Option<String> {
    if before.is_empty() {
        return Some("the table has no rows".to_owned());
    }
    match (changed, before == after) {
        (true, true) => Some("the dispersion figures did not change".to_owned()),
        (false, false) => Some("the dispersion figures did not come back".to_owned()),
        _ => None,
    }
}

/// The lower end of the Mohs range a row prints (`7.5–8`, `8`); `hi` when the text is no
/// range, such as the dash of a missing value.
#[must_use]
pub fn hardness_lower_end(shown: &str, hi: f32) -> f32 {
    shown
        .split('\u{2013}')
        .next()
        .and_then(|text| text.trim().parse().ok())
        .unwrap_or(hi)
}

/// Why the table is not sorted by hardness in the wanted direction.
///
/// The names of rows with equal ranges are not judged.
#[must_use]
pub fn hardness_sort_problem(
    column: i32,
    descending: bool,
    rows: &[HardnessRow<'_>],
    wanted_descending: bool,
) -> Option<String> {
    if column != HARDNESS_COLUMN {
        return Some(format!(
            "the sort column is {column}, expected {HARDNESS_COLUMN}"
        ));
    }
    if descending != wanted_descending {
        let word = |down: bool| if down { "descending" } else { "ascending" };
        return Some(format!(
            "the table is sorted {}, expected {}",
            word(descending),
            word(wanted_descending)
        ));
    }
    let mut without: Option<&str> = None;
    for row in rows {
        if row.hi < 0.0 {
            without.get_or_insert(row.name);
        } else if let Some(other) = without {
            return Some(format!(
                "{} has a hardness and stands behind {other}, which has none",
                row.name
            ));
        }
    }
    let recorded: Vec<&HardnessRow<'_>> = rows.iter().filter(|row| row.hi >= 0.0).collect();
    let wrong = if wanted_descending {
        std::cmp::Ordering::Less
    } else {
        std::cmp::Ordering::Greater
    };
    for (first, next) in recorded.iter().zip(recorded.iter().skip(1)) {
        let order = first
            .hi
            .total_cmp(&next.hi)
            .then_with(|| first.lo.total_cmp(&next.lo));
        if order == wrong {
            return Some(format!(
                "{} ({} to {}) stands before {} ({} to {})",
                first.name, first.lo, first.hi, next.name, next.lo, next.hi
            ));
        }
    }
    let all_same = recorded
        .iter()
        .zip(recorded.iter().skip(1))
        .all(|(first, next)| first.hi.total_cmp(&next.hi).is_eq());
    all_same.then(|| "all hardness values are the same".to_owned())
}

#[cfg(test)]
mod tests;
