//! Reading a source file of the crate as text, for the rules a behaviour test cannot see.

/// The words of `source` joined by single spaces, without the comment markers, so a sentence
/// that wraps over several lines reads as one.
#[must_use]
pub fn prose(source: &str) -> String {
    source
        .lines()
        .map(|line| {
            let line = line.trim_start();
            ["//!", "///", "//"]
                .iter()
                .find_map(|marker| line.strip_prefix(marker))
                .unwrap_or(line)
        })
        .flat_map(str::split_whitespace)
        .collect::<Vec<_>>()
        .join(" ")
}
