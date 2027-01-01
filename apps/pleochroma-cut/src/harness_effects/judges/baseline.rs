//! The Baseline that Set Baseline has just stored, as the figures card words it.

/// Whether the Baseline that is held now is the one set at a press.
///
/// `label` is the card's line about the Baseline, `held` whether one is held at all. An opened
/// design holds a Baseline already, so `held` alone says nothing about a press.
#[must_use]
pub fn baseline_was_set(label: &str, held: bool) -> bool {
    held && label.starts_with("Baseline: set ")
}

#[cfg(test)]
mod tests {
    use super::baseline_was_set;

    #[test]
    fn the_baseline_of_the_opening_is_not_the_one_just_set() {
        for (label, held, expected) in [
            ("Baseline: set just now", true, true),
            ("Baseline: set 4 min ago", true, true),
            ("Baseline: opened just now", true, false),
            ("Baseline: after Optimize just now", true, false),
            ("", true, false),
            ("Baseline: set just now", false, false),
        ] {
            assert_eq!(baseline_was_set(label, held), expected, "{label:?} {held}");
        }
    }
}
