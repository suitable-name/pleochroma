//! Which tutorial events a change in the page raises, without the window.
//!
//! The page reads its controls, asks one of these functions what the change was, and raises the
//! answers through its lesson runner. Each compares a state before and after, as the desktop's
//! `library/tutorial_state.rs` and `raise_effect_events` do, so a step that waits for a state
//! ("Clear it", "Put everything back", "Off") is not finished by the next keystroke.
//!
//! - [`library_events`] and [`library_is_narrowed`]: the library's search box, filters and the
//!   Rough Planner's id filter. The lessons' reset step waits for the narrowed state
//!   [`library_is_narrowed`] reports, not for an event.
//! - [`auto_solve_event`]: the Auto list's Off or a time.

use crate::library_view::{ALL, LibraryQuery};
use pleochroma_editor::guide::{solving_events, viewing_events};

/// Whether a combo value restricts the list (empty and "All" do not).
fn restricts(value: &str) -> bool {
    let value = value.trim();
    !value.is_empty() && value != ALL
}

/// Whether the search, a filter or the Rough Planner's id filter narrows the list. The sort
/// order is not a filter, and "Show Ignored" only widens the list, so neither counts.
#[must_use]
pub fn library_is_narrowed(query: &LibraryQuery) -> bool {
    !query.text.trim().is_empty()
        || restricts(&query.shape)
        || restricts(&query.gear)
        || restricts(&query.tag)
        || query.concave_only
        || query.id_filter.is_some()
}

/// The tutorial events a change of the library query from `before` to `after` raises, in order.
#[must_use]
pub fn library_events(before: &LibraryQuery, after: &LibraryQuery) -> Vec<&'static str> {
    let mut raised = Vec::new();
    if before.text != after.text {
        if !after.text.trim().is_empty() {
            raised.push(viewing_events::LIBRARY_SEARCHED);
        } else if !before.text.trim().is_empty() {
            raised.push(viewing_events::LIBRARY_SEARCH_CLEARED);
        }
    }
    if before.shape != after.shape || before.gear != after.gear {
        raised.push(viewing_events::LIBRARY_SHAPE_OR_GEAR_CHOSEN);
    }
    if before.sort != after.sort {
        raised.push(viewing_events::LIBRARY_SORTED);
    }
    if before.tag != after.tag
        || before.concave_only != after.concave_only
        || before.show_ignored != after.show_ignored
    {
        raised.push(viewing_events::LIBRARY_FILTERED);
    }
    raised
}

/// The lesson event for choosing `budget_ms` in the Auto list: `Off` or a time.
#[must_use]
pub const fn auto_solve_event(budget_ms: u32) -> &'static str {
    if budget_ms == 0 {
        solving_events::AUTO_SOLVE_OFF
    } else {
        solving_events::AUTO_SOLVE_ON
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::library_view::LibrarySort;

    fn with_text(text: &str) -> LibraryQuery {
        LibraryQuery {
            text: text.to_owned(),
            ..LibraryQuery::default()
        }
    }

    #[test]
    fn an_untouched_library_is_not_narrowed() {
        assert!(!library_is_narrowed(&LibraryQuery::default()));
    }

    #[test]
    fn a_search_a_shape_a_gear_a_tag_or_the_concave_chip_narrows_it() {
        assert!(library_is_narrowed(&with_text("rbc")));
        for query in [
            LibraryQuery {
                shape: "Round".to_owned(),
                ..LibraryQuery::default()
            },
            LibraryQuery {
                gear: "96".to_owned(),
                ..LibraryQuery::default()
            },
            LibraryQuery {
                tag: "mine".to_owned(),
                ..LibraryQuery::default()
            },
            LibraryQuery {
                concave_only: true,
                ..LibraryQuery::default()
            },
        ] {
            assert!(library_is_narrowed(&query), "{query:?}");
        }
    }

    #[test]
    fn an_id_filter_narrows_the_library() {
        let query = LibraryQuery {
            id_filter: Some(vec![2]),
            ..LibraryQuery::default()
        };
        assert!(library_is_narrowed(&query));
    }

    #[test]
    fn spaces_the_all_entry_the_sort_and_show_ignored_are_no_filter() {
        let query = LibraryQuery {
            text: "   ".to_owned(),
            shape: ALL.to_owned(),
            gear: ALL.to_owned(),
            tag: ALL.to_owned(),
            show_ignored: true,
            sort: LibrarySort::Title,
            ..LibraryQuery::default()
        };
        assert!(!library_is_narrowed(&query));
    }

    #[test]
    fn typing_is_a_search_and_emptying_the_box_is_a_cleared_search() {
        let none = LibraryQuery::default();
        assert_eq!(
            library_events(&none, &with_text("r")),
            [viewing_events::LIBRARY_SEARCHED]
        );
        assert_eq!(
            library_events(&with_text("r"), &none),
            [viewing_events::LIBRARY_SEARCH_CLEARED]
        );
        assert_eq!(
            library_events(&with_text("r"), &with_text("rb")),
            [viewing_events::LIBRARY_SEARCHED]
        );
    }

    #[test]
    fn spaces_typed_into_an_empty_box_clear_nothing() {
        assert_eq!(
            library_events(&LibraryQuery::default(), &with_text("  ")),
            [] as [&str; 0]
        );
    }

    #[test]
    fn a_shape_or_gear_choice_a_sort_change_and_a_chip_change_each_report_their_own_event() {
        let none = LibraryQuery::default();
        let shape = LibraryQuery {
            shape: "Round".to_owned(),
            ..LibraryQuery::default()
        };
        assert_eq!(
            library_events(&none, &shape),
            [viewing_events::LIBRARY_SHAPE_OR_GEAR_CHOSEN]
        );
        let gear = LibraryQuery {
            gear: "72".to_owned(),
            ..LibraryQuery::default()
        };
        assert_eq!(
            library_events(&none, &gear),
            [viewing_events::LIBRARY_SHAPE_OR_GEAR_CHOSEN]
        );
        let sorted = LibraryQuery {
            sort: LibrarySort::OldestFirst,
            ..LibraryQuery::default()
        };
        assert_eq!(
            library_events(&none, &sorted),
            [viewing_events::LIBRARY_SORTED]
        );
        let widened = LibraryQuery {
            show_ignored: true,
            ..LibraryQuery::default()
        };
        assert_eq!(
            library_events(&none, &widened),
            [viewing_events::LIBRARY_FILTERED]
        );
        let tag = LibraryQuery {
            tag: "Round".to_owned(),
            ..LibraryQuery::default()
        };
        assert_eq!(
            library_events(&none, &tag),
            [viewing_events::LIBRARY_FILTERED]
        );
    }

    #[test]
    fn taking_a_filter_off_is_a_filter_change() {
        let round = LibraryQuery {
            shape: "Round".to_owned(),
            ..LibraryQuery::default()
        };
        let round_concave = LibraryQuery {
            concave_only: true,
            ..round.clone()
        };
        // Narrowing further and taking the chip off raise only LIBRARY_FILTERED; choosing
        // All Shapes raises the shape event; the reset step waits for the narrowed state, not
        // for an event.
        assert_eq!(
            library_events(&round, &round_concave),
            [viewing_events::LIBRARY_FILTERED]
        );
        assert_eq!(
            library_events(&round_concave, &round),
            [viewing_events::LIBRARY_FILTERED]
        );
        assert_eq!(
            library_events(&round, &LibraryQuery::default()),
            [viewing_events::LIBRARY_SHAPE_OR_GEAR_CHOSEN]
        );
    }

    #[test]
    fn off_and_a_time_are_the_two_auto_solve_events() {
        assert_eq!(auto_solve_event(0), solving_events::AUTO_SOLVE_OFF);
        for budget_ms in [150, 300, 1000, 3000] {
            assert_eq!(
                auto_solve_event(budget_ms),
                solving_events::AUTO_SOLVE_ON,
                "{budget_ms} ms"
            );
        }
    }

    #[test]
    fn the_auto_list_values_map_to_the_events_the_lessons_wait_for() {
        // The combo sends 0 for Off (a negative value is read as 0 too); see
        // `tier_table_commands.slint`.
        let off = u32::try_from(-1_i32).unwrap_or(0);
        assert_eq!(auto_solve_event(off), "auto_solve_off");
        assert_eq!(auto_solve_event(300), "auto_solve_on");
        assert_eq!(solving_events::SOLVE_REQUESTED, "solve_requested");
    }
}
