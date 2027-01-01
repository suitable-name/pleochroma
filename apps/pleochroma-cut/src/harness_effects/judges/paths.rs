//! What the Design Paths scenarios must see to count.

/// Why the detail page is not measured, or `None` when it is.
///
/// `groups` counts the figures, of which `measuring` still work and `lost` were not measured;
/// `note` is the line of the whole page.
#[must_use]
pub fn detail_problem(groups: usize, measuring: usize, lost: usize, note: &str) -> Option<String> {
    if !note.is_empty() {
        Some(note.to_owned())
    } else if groups == 0 {
        Some("the page shows no figures".to_owned())
    } else if measuring > 0 {
        Some(format!("{measuring} group(s) are still measured"))
    } else if lost > 0 {
        Some(format!("{lost} group(s) were not measured"))
    } else {
        None
    }
}

/// The sentence for a run that left nothing to dismiss.
const NO_CARD: &str = "there was no card to dismiss";

/// Why the cards `shown` and the count are not those of `all` without its first path.
#[must_use]
pub fn dismissed_problem(all: &[i32], shown: &[i32], count: i32) -> Option<String> {
    let Some((_, rest)) = all.split_first() else {
        return Some(NO_CARD.to_owned());
    };
    cards_problem(rest, shown, count, 1)
}

/// Why the cards `shown` and the count are not those of `all` again.
#[must_use]
pub fn restored_problem(all: &[i32], shown: &[i32], count: i32) -> Option<String> {
    if all.is_empty() {
        return Some(NO_CARD.to_owned());
    }
    cards_problem(all, shown, count, 0)
}

/// The list is judged first, then the count of dismissed paths.
fn cards_problem(wanted: &[i32], shown: &[i32], count: i32, counted: i32) -> Option<String> {
    if shown != wanted {
        Some(format!("the cards are {shown:?}, expected {wanted:?}"))
    } else if count != counted {
        Some(format!("{count} counted as dismissed, expected {counted}"))
    } else {
        None
    }
}

/// How many tiers the split adds by its note.
///
/// # Errors
///
/// The note names neither outcome.
pub fn split_adds(note: &str) -> Result<usize, String> {
    if note.contains("becomes two tiers") {
        Ok(1)
    } else if note.contains("stays one tier") {
        Ok(0)
    } else {
        Err(format!("the note names neither outcome: {note:?}"))
    }
}

#[cfg(test)]
mod tests {
    use super::{detail_problem, dismissed_problem, restored_problem, split_adds};

    #[test]
    fn a_dismiss_that_does_nothing_is_named() {
        const ALL: [i32; 3] = [4, 7, 9];
        let dismissed = |shown: &[i32], count| dismissed_problem(&ALL, shown, count);
        assert_eq!(
            dismissed(&[4, 7, 9], 0).as_deref(),
            Some("the cards are [4, 7, 9], expected [7, 9]")
        );
        assert_eq!(
            dismissed(&[4, 9], 1).as_deref(),
            Some("the cards are [4, 9], expected [7, 9]")
        );
        assert_eq!(
            dismissed(&[7, 9], 0).as_deref(),
            Some("0 counted as dismissed, expected 1")
        );
        assert_eq!(dismissed(&[7, 9], 1), None);

        let restored = |shown: &[i32], count| restored_problem(&ALL, shown, count);
        assert_eq!(
            restored(&[7, 9], 1).as_deref(),
            Some("the cards are [7, 9], expected [4, 7, 9]")
        );
        assert_eq!(
            restored(&[4, 7, 9], 1).as_deref(),
            Some("1 counted as dismissed, expected 0")
        );
        assert_eq!(restored(&[4, 7, 9], 0), None);

        let none = Some("there was no card to dismiss");
        assert_eq!(dismissed_problem(&[], &[], 0).as_deref(), none);
        assert_eq!(restored_problem(&[], &[], 0).as_deref(), none);
    }

    #[test]
    fn an_empty_detail_page_is_not_measured() {
        const LOST_PAGE: &str =
            "This page could not be measured. Close it and open it again to retry.";
        assert_eq!(
            detail_problem(0, 0, 0, "").as_deref(),
            Some("the page shows no figures")
        );
        assert_eq!(
            detail_problem(5, 2, 0, "").as_deref(),
            Some("2 group(s) are still measured")
        );
        assert_eq!(
            detail_problem(5, 0, 1, "").as_deref(),
            Some("1 group(s) were not measured")
        );
        assert_eq!(
            detail_problem(5, 0, 0, LOST_PAGE).as_deref(),
            Some(LOST_PAGE)
        );
        assert_eq!(detail_problem(0, 0, 0, "x").as_deref(), Some("x"));
        assert_eq!(detail_problem(5, 0, 0, ""), None);
    }

    #[test]
    fn a_split_note_names_its_outcome() {
        assert_eq!(
            split_adds("P1 becomes two tiers of 8 facets, 1 tooth either side."),
            Ok(1)
        );
        assert_eq!(
            split_adds("P1 stays one tier and holds both sets, 16 facets, 1 tooth either side."),
            Ok(0)
        );
        assert_eq!(
            split_adds(""),
            Err("the note names neither outcome: \"\"".to_owned())
        );
        assert_eq!(
            split_adds("P1 was split."),
            Err("the note names neither outcome: \"P1 was split.\"".to_owned())
        );
    }
}
