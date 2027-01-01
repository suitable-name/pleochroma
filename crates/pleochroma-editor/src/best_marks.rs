//! The one rule that marks the best entry of each column of the sweep table and the Trials
//! table: a value is best when it reads the same as the best value at the decimals the
//! table shows, and a column whose shown values are all equal marks none.

/// For each value of one column, whether it is the best of the column when the values are
/// shown with `decimals` decimals.
///
/// `None` values (an entry without the figure) never win. The best is the highest value
/// when `higher_is_better`, the lowest otherwise, and a value is marked when its shown text
/// equals the best's shown text. When every shown value is the same text, nothing stands
/// out in the column and no entry is marked.
pub fn best_in_column(
    values: &[Option<f64>],
    higher_is_better: bool,
    decimals: usize,
) -> Vec<bool> {
    let (low, high) = values
        .iter()
        .flatten()
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), &value| {
            (low.min(value), high.max(value))
        });
    let best = if higher_is_better { high } else { low };
    let best_text = format!("{best:.decimals$}");
    let all_equal = values
        .iter()
        .flatten()
        .all(|&value| format!("{value:.decimals$}") == best_text);
    if all_equal {
        return vec![false; values.len()];
    }
    values
        .iter()
        .map(|value| value.is_some_and(|value| format!("{value:.decimals$}") == best_text))
        .collect()
}

#[cfg(test)]
mod tests;
