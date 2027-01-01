//! Whether "the card shows no block" is a statement about a card that could show one.

/// The heading of the block, as the card says it.
const HEADING: &str = "Where the light goes";

/// Why "the card shows no block" is not shown.
///
/// The card has nothing to hide, a row it keeps is not on screen, or the block is there. `kept`
/// is how the label of that row starts.
#[must_use]
pub fn absent_block_problem(
    state: &str,
    data_ready: bool,
    kept: Option<&str>,
    labels: &[String],
) -> Option<(&'static str, String)> {
    if !data_ready {
        return Some((
            "light-block-control",
            format!("{state}: the card does not hold the light this check is about"),
        ));
    }
    if let Some(start) = kept
        && !labels.iter().any(|label| label.starts_with(start))
    {
        return Some((
            "light-block-control",
            format!("{state}: no row starts with {start:?}"),
        ));
    }
    labels.iter().any(|label| label == HEADING).then(|| {
        (
            "light-block-shown",
            format!("{state}: the card shows the block"),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn labels(of: &[&str]) -> Vec<String> {
        of.iter().map(|&label| label.to_owned()).collect()
    }

    #[test]
    fn an_absent_block_needs_light_to_hide_and_an_open_card() {
        let open = labels(&["Copy the Figures", "Fold Figures", "Contrast 27.3"]);
        let mut block = open.clone();
        block.push(HEADING.to_owned());
        let folded = labels(&["Copy the Figures", "Show Figures"]);
        let kept = Some("Contrast ");
        let judged = |data_ready, kept, labels: &[String]| {
            absent_block_problem("the card", data_ready, kept, labels)
        };
        let no_light = (
            "light-block-control",
            "the card: the card does not hold the light this check is about".to_owned(),
        );
        let no_row = (
            "light-block-control",
            "the card: no row starts with \"Contrast \"".to_owned(),
        );
        let shown = (
            "light-block-shown",
            "the card: the card shows the block".to_owned(),
        );

        assert_eq!(judged(true, kept, &open), None);
        assert_eq!(judged(false, kept, &open), Some(no_light));
        assert_eq!(judged(true, kept, &folded), Some(no_row.clone()));
        assert_eq!(judged(true, kept, &block), Some(shown.clone()));
        assert_eq!(judged(true, None, &folded), None);
        assert_eq!(judged(true, None, &block), Some(shown));
        let unmeasured = labels(&["Contrast, not measured"]);
        assert_eq!(judged(true, kept, &unmeasured), Some(no_row));
    }
}
