//! The designs the planner leaves out: the list's order and the words said on a change.
//!
//! Shared by the desktop library and planner windows and the browser screen.
//!
//! The mark itself lives in each library's store; this module only decides how the
//! excluded designs are listed and what the status line says after a change.

use std::collections::BTreeMap;

/// The menu label that excludes a design from the planner.
pub const EXCLUDE_FROM_PLANNER: &str = "Exclude from Planner";

/// The menu label that takes an excluded design back into the planner.
pub const INCLUDE_IN_PLANNER: &str = "Include in Planner";

/// Shown after every excluded design was restored.
pub const RESTORED_ALL_MESSAGE: &str = "All designs can be planned again.";

/// What a write changed, for the words said once it is done.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    /// One design was excluded or restored.
    One {
        /// The design's library id.
        id: i64,
        /// The title it was called by when the click was made.
        before: String,
        /// Whether it was excluded (`true`) or restored.
        excluded: bool,
    },
    /// Every excluded design was restored.
    All,
}

/// The excluded designs in the order the window lists them: by title without regard to
/// case, then by id. A design whose id the window's `int` cannot hold is not a library
/// entry and is left out.
#[must_use]
pub fn display_order(excluded: &BTreeMap<i64, String>) -> Vec<(i32, &str)> {
    let mut order: Vec<(&str, i64)> = excluded
        .iter()
        .map(|(&id, title)| (title.as_str(), id))
        .collect();
    order.sort_by_cached_key(|&(title, id)| (title.to_lowercase(), id));
    order
        .into_iter()
        .filter_map(|(title, id)| i32::try_from(id).ok().map(|id| (id, title)))
        .collect()
}

/// The words for the status line and the toast after `change`.
///
/// An excluded design is called by the title the library gave it (`listed`, as read after
/// the write); a restored one is gone from the list, so it is called by the title it had
/// when it was clicked.
#[must_use]
pub fn change_message(change: &Change, listed: &BTreeMap<i64, String>) -> String {
    match change {
        Change::All => RESTORED_ALL_MESSAGE.to_string(),
        Change::One {
            id,
            before,
            excluded,
        } => announcement(listed.get(id).unwrap_or(before), *excluded),
    }
}

/// What the status line and the toast say after one design was excluded or restored.
#[must_use]
pub fn announcement(title: &str, excluded: bool) -> String {
    if excluded {
        format!("Excluded \"{title}\" from planning. Plan again to see new layouts.")
    } else {
        format!("\"{title}\" can be planned again.")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn titles(entries: &[(i64, &str)]) -> BTreeMap<i64, String> {
        entries
            .iter()
            .map(|&(id, title)| (id, title.to_string()))
            .collect()
    }

    #[test]
    fn the_list_is_ordered_by_title_without_case_then_by_id() {
        let excluded = titles(&[(7, "round"), (3, "Oval"), (9, "True Cube"), (5, "Oval")]);
        assert_eq!(
            display_order(&excluded),
            vec![(3, "Oval"), (5, "Oval"), (7, "round"), (9, "True Cube")]
        );
        assert_eq!(display_order(&BTreeMap::new()), Vec::<(i32, &str)>::new());
    }

    #[test]
    fn an_id_beyond_the_window_int_is_left_out_of_the_list() {
        let beyond = i64::from(i32::MAX) + 1;
        let excluded = titles(&[(beyond, "Huge"), (2, "Small")]);
        assert_eq!(display_order(&excluded), vec![(2, "Small")]);
    }

    #[test]
    fn the_announcements_name_the_design_and_what_to_do_next() {
        assert_eq!(
            announcement("True Cube", true),
            "Excluded \"True Cube\" from planning. Plan again to see new layouts."
        );
        assert_eq!(
            announcement("True Cube", false),
            "\"True Cube\" can be planned again."
        );
    }

    #[test]
    fn the_words_after_a_write_name_the_design_by_the_title_the_library_gave_it() {
        let listed = titles(&[(3, "True Cube")]);
        let exclude = Change::One {
            id: 3,
            before: "Design #3".to_string(),
            excluded: true,
        };
        assert_eq!(
            change_message(&exclude, &listed),
            "Excluded \"True Cube\" from planning. Plan again to see new layouts."
        );
        // A design the list does not hold is called by the title it had when it was clicked.
        assert_eq!(
            change_message(&exclude, &BTreeMap::new()),
            "Excluded \"Design #3\" from planning. Plan again to see new layouts."
        );
        // A restored design has left the list.
        let restore = Change::One {
            id: 3,
            before: "True Cube".to_string(),
            excluded: false,
        };
        assert_eq!(
            change_message(&restore, &BTreeMap::new()),
            "\"True Cube\" can be planned again."
        );
        assert_eq!(
            change_message(&Change::All, &listed),
            "All designs can be planned again."
        );
    }

    #[test]
    fn the_exclude_labels_are_the_menu_texts() {
        assert_eq!(EXCLUDE_FROM_PLANNER, "Exclude from Planner");
        assert_eq!(INCLUDE_IN_PLANNER, "Include in Planner");
    }
}
