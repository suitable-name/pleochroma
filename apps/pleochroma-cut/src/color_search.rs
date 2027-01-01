//! The color pick's two search settings: "Search Budget" and "Maximum Elements".
//!
//! A pick in the Gem Material Editor is solved by a search over trial recipes. The budget is how
//! many of them one search may try before it stops and shows the closest color found so far
//! (the readout then says "search capped"), `0` for no limit. Maximum Elements is the most
//! elements the search combines in one recipe. Both are app settings. This module holds the
//! window-free parts: the text of the budget field and its messages, the range of the elements
//! box, and the stored values.

use crate::settings::SettingsPersister;
use pleochroma::optics::chromophore::DEFAULT_MAX_ITEMS;

/// The budget of a fresh settings file: the solver's own (`MAX_EVALS`).
pub const DEFAULT_BUDGET: u32 = 40_000;

/// The smallest budget other than `0`. Below it a search could not try every element alone.
pub const MIN_BUDGET: u32 = 2_000;

/// Shown when the field does not hold a whole number.
pub const BAD_BUDGET_MESSAGE: &str = "Search Budget must be a whole number (0 = no limit).";

/// Parses the field: a whole number of trial recipes, `0` for no limit. Surrounding blanks are
/// ignored.
///
/// # Errors
///
/// Returns the message for the editor for text that is not a whole number, or a budget above
/// zero and below [`MIN_BUDGET`].
pub fn parse_budget(text: &str) -> Result<u32, String> {
    let budget: u32 = text
        .trim()
        .parse()
        .map_err(|_| BAD_BUDGET_MESSAGE.to_string())?;
    if budget != 0 && budget < MIN_BUDGET {
        return Err(format!(
            "Search Budget must be 0 (no limit) or at least {MIN_BUDGET}."
        ));
    }
    Ok(budget)
}

/// `budget` within the range a search takes: `0` (no limit) stays `0`, and any other value is
/// at least [`MIN_BUDGET`].
#[must_use]
pub const fn clamp_budget(budget: u32) -> u32 {
    if budget != 0 && budget < MIN_BUDGET {
        MIN_BUDGET
    } else {
        budget
    }
}

/// The evaluations one search may spend under `budget`: no limit for `0`, and otherwise the
/// [`clamp_budget`] of it.
#[must_use]
pub fn evals_of(budget: u32) -> usize {
    match clamp_budget(budget) {
        0 => usize::MAX,
        evals => usize::try_from(evals).unwrap_or(usize::MAX),
    }
}

/// The stored budget; the default when there is no settings persister.
#[must_use]
pub fn stored_budget() -> u32 {
    SettingsPersister::installed_for_this_thread().map_or(DEFAULT_BUDGET, |persister| {
        persister.snapshot().settings.color_search_budget
    })
}

/// Stores `budget` through the settings persister. Returns whether there was one to write
/// through.
pub fn store_budget(budget: u32) -> bool {
    SettingsPersister::installed_for_this_thread().is_some_and(|persister| {
        persister.update(|file| file.settings.color_search_budget = budget);
        true
    })
}

/// The Maximum Elements of a fresh settings file: the solver's usual three.
pub const DEFAULT_MAX_ELEMENTS: u32 = 3;
/// The fewest elements the setting takes.
pub const FEWEST_ELEMENTS: u32 = 1;
/// The most elements the setting takes: the solver's own limit.
pub const MOST_ELEMENTS: u32 = 8;

/// `count` within the setting's range (a hand-edited settings file can hold anything).
#[must_use]
pub fn clamp_max_elements(count: u32) -> u32 {
    count.clamp(FEWEST_ELEMENTS, MOST_ELEMENTS)
}

/// The setting for the value the Maximum Elements box holds.
#[must_use]
pub fn elements_of_box(value: i32) -> u32 {
    clamp_max_elements(u32::try_from(value).unwrap_or(FEWEST_ELEMENTS))
}

/// The value the Maximum Elements box shows for the setting `count`.
#[must_use]
pub fn box_of_elements(count: u32) -> i32 {
    i32::try_from(clamp_max_elements(count)).unwrap_or(1)
}

/// The most items one candidate of the solver combines under the setting `count`.
#[must_use]
pub fn items_of(count: u32) -> usize {
    usize::try_from(clamp_max_elements(count)).unwrap_or(DEFAULT_MAX_ITEMS)
}

/// The stored Maximum Elements; the default when there is no settings persister.
#[must_use]
pub fn stored_max_elements() -> u32 {
    SettingsPersister::installed_for_this_thread().map_or(DEFAULT_MAX_ELEMENTS, |persister| {
        clamp_max_elements(persister.snapshot().settings.color_search_max_elements)
    })
}

/// Stores `count` (within the range) through the settings persister. Returns whether there was
/// one to write through.
pub fn store_max_elements(count: u32) -> bool {
    SettingsPersister::installed_for_this_thread().is_some_and(|persister| {
        persister.update(|file| {
            file.settings.color_search_max_elements = clamp_max_elements(count);
        });
        true
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::SettingsFile;
    use pleochroma::optics::chromophore::{MAX_EVALS, MAX_ITEMS_LIMIT};
    use pleochroma_rules::{Fact, Rel, check_facts, values_after};

    #[test]
    fn the_field_takes_a_whole_number_zero_or_at_least_the_minimum() {
        assert_eq!(parse_budget("40000"), Ok(40_000));
        assert_eq!(parse_budget("  250000 "), Ok(250_000));
        assert_eq!(parse_budget("0"), Ok(0));
        assert_eq!(parse_budget("2000"), Ok(MIN_BUDGET));
        for bad in ["", " ", "abc", "-1", "2.5", "1e6", "99999999999"] {
            assert_eq!(
                parse_budget(bad),
                Err(BAD_BUDGET_MESSAGE.to_string()),
                "{bad:?}"
            );
        }
        for small in ["1", "1999"] {
            let message = parse_budget(small).expect_err(small);
            assert!(message.contains("at least 2000"), "{message}");
        }
    }

    #[test]
    fn zero_is_no_limit_and_a_small_stored_budget_counts_as_the_minimum() {
        assert_eq!(evals_of(0), usize::MAX);
        assert_eq!(evals_of(40_000), 40_000);
        assert_eq!(evals_of(5), 2_000);
        assert!(evals_of(u32::MAX) >= 40_000);
    }

    #[test]
    fn the_default_is_the_solvers_own_budget() {
        assert_eq!(usize::try_from(DEFAULT_BUDGET), Ok(MAX_EVALS));
        assert_eq!(evals_of(DEFAULT_BUDGET), MAX_EVALS);
    }

    #[test]
    fn an_old_settings_file_loads_the_default_budget() {
        let parsed: SettingsFile =
            toml::from_str("[settings]\nexposure = 1.1\n").expect("an old file");
        assert_eq!(parsed.settings.color_search_budget, DEFAULT_BUDGET);
        assert_eq!(
            parsed.settings.color_search_max_elements,
            DEFAULT_MAX_ELEMENTS
        );
        let set: SettingsFile =
            toml::from_str("[settings]\ncolor_search_budget = 0\n").expect("no limit");
        assert_eq!(set.settings.color_search_budget, 0);
    }

    #[test]
    fn a_stored_budget_outside_the_range_loads_as_the_one_that_is_used() {
        let rows: [(i64, u32); 9] = [
            (-3, 2_000),
            (0, 0),
            (1, 2_000),
            (5, 2_000),
            (1_999, 2_000),
            (2_000, 2_000),
            (2_001, 2_001),
            (4_294_967_295, u32::MAX),
            (5_000_000_000, u32::MAX),
        ];
        for (stored, expected) in rows {
            let file: SettingsFile =
                toml::from_str(&format!("[settings]\ncolor_search_budget = {stored}\n"))
                    .expect("a budget");
            let loaded = file.settings.color_search_budget;
            assert_eq!(loaded, expected, "stored {stored}");
            assert_eq!(parse_budget(&loaded.to_string()), Ok(loaded), "stored {stored}");
            let evals = if loaded == 0 {
                usize::MAX
            } else {
                usize::try_from(loaded).unwrap_or(usize::MAX)
            };
            assert_eq!(evals_of(loaded), evals, "stored {stored}");
        }
    }

    #[test]
    fn the_settings_page_names_the_limits_of_the_two_keys() {
        let page = include_str!("../docs/settings.md");
        let row = page
            .lines()
            .find(|line| line.starts_with("| `color_search_budget`"))
            .expect("the row of the budget");
        let last_cell = row
            .trim_end()
            .trim_end_matches('|')
            .rsplit('|')
            .next()
            .unwrap_or_default()
            .trim()
            .trim_matches('`')
            .to_string();
        let mut stated = values_after(row, "below `");
        stated.extend(values_after(row, "counts as `"));
        stated.push(last_cell);
        check_facts(&[Fact {
            row: "the search budget",
            file: "docs/settings.md",
            stated,
            rel: Rel::Equal,
            code: vec![
                MIN_BUDGET.to_string(),
                MIN_BUDGET.to_string(),
                DEFAULT_BUDGET.to_string(),
            ],
        }]);
    }

    #[test]
    fn the_elements_box_is_kept_within_one_to_eight() {
        assert_eq!(clamp_max_elements(0), 1);
        assert_eq!(clamp_max_elements(3), 3);
        assert_eq!(clamp_max_elements(99), 8);
        assert_eq!(elements_of_box(-4), 1);
        assert_eq!(elements_of_box(5), 5);
        assert_eq!(elements_of_box(1_000), 8);
        assert_eq!(box_of_elements(0), 1);
        assert_eq!(box_of_elements(8), 8);
        assert_eq!(items_of(0), 1);
        assert_eq!(items_of(6), 6);
        assert_eq!(items_of(u32::MAX), 8);
    }

    #[test]
    fn the_default_elements_and_their_range_are_the_solvers_own() {
        assert_eq!(usize::try_from(DEFAULT_MAX_ELEMENTS), Ok(DEFAULT_MAX_ITEMS));
        assert_eq!(usize::try_from(MOST_ELEMENTS), Ok(MAX_ITEMS_LIMIT));
        assert_eq!(items_of(DEFAULT_MAX_ELEMENTS), DEFAULT_MAX_ITEMS);
    }
}
