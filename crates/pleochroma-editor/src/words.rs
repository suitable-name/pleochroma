//! Small text helpers of the sentence builders: the case of a first letter, short numbers.

/// `text` with its first letter in capitals.
#[must_use]
pub fn upper_first(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

/// `text` with its first letter in lower case.
#[must_use]
pub fn lower_first(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_lowercase().chain(chars).collect()
    })
}

/// At most `max_decimals` decimals, no trailing zeros. Zero is always `0`, also for a small
/// negative value that rounds to it.
#[must_use]
pub fn short_number(value: f64, max_decimals: usize) -> String {
    let mut text = format!("{value:.max_decimals$}");
    // Without a point the zeros at the end belong to the number (`100`).
    if text.contains('.') {
        let kept = text.trim_end_matches('0').trim_end_matches('.').len();
        text.truncate(kept);
    }
    if text == "-0" { "0".to_owned() } else { text }
}

#[cfg(test)]
mod tests;
