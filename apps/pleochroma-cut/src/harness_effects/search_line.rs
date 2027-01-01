//! The total of a search, read from its progress line.

/// The whole number after "of up to " in `text`.
///
/// `None` without the words or without a digit behind them.
#[must_use]
pub fn search_total_of(text: &str) -> Option<i32> {
    let (_, rest) = text.split_once("of up to ")?;
    let end = rest
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(rest.len());
    rest[..end].parse().ok()
}

#[cfg(test)]
mod tests {
    use super::search_total_of;

    #[test]
    fn the_progress_line_carries_the_total() {
        let cases = [
            ("Trying angles: step 120 of up to 335.", Some(335)),
            (
                "Fine-tuning: step 300 of up to 1005. At most about 10 s left.",
                Some(1005),
            ),
            ("", None),
            ("Starting the search...", None),
            ("step 3 of up to many", None),
        ];
        for (text, total) in cases {
            assert_eq!(search_total_of(text), total, "{text:?}");
        }
    }
}
