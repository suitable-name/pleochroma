//! Saved-plan texts and plain rules for the desktop window and the browser screen.
//!
//! The banner of an opened or saved plan, the gravity note, the running-plan refusal, the
//! rows a save covers, and the records and rules of a loaded plan's designs. A loaded plan's
//! layouts, records and rules stay keyed by the plan's own design ids; only a library access
//! resolves them ([`super::results::effective_id`]).

use pleochroma_cut_core::rough_plan::{
    orientation::PlanSettingsOverrides,
    saved::{
        dto::{DesignShape, SavedDesignDto},
        naming::format_unix_date,
        staleness::DesignStatus,
    },
};
use std::collections::{BTreeMap, BTreeSet};

/// Shown when an open or import meets a running plan.
pub const PLAN_RUNNING_MESSAGE: &str = "Wait for the running plan to finish, or cancel it, first.";

/// Why a rename was not done: another plan has the name; `free` is one nobody has.
#[must_use]
pub fn name_taken_message(name: &str, free: &str) -> String {
    format!(
        "Another saved plan is called \"{name}\". Type another name, for example \"{free}\"."
    )
}

/// The line above a loaded plan's results. Pass the creation time as seconds of the clock
/// whose date is shown.
#[must_use]
pub fn banner_text(name: &str, wall_seconds: i64) -> String {
    format!(
        "Saved plan \"{name}\" \u{b7} {} \u{b7} Re-Plan uses the current model and settings",
        format_unix_date(wall_seconds)
    )
}

/// The note for a plan made with another specific gravity than the material list gives its
/// material: a re-plan weighs the stones with the list's.
#[must_use]
pub fn gravity_note(material: &str, saved: f64, listed: f64) -> Option<String> {
    let differs = (saved - listed).abs() > 1e-6 * saved.abs().max(listed.abs());
    differs.then(|| {
        format!(
            "The plan was made with a specific gravity of {saved} for {material}; the material list now gives {listed}, so planning again weighs the stones differently."
        )
    })
}

/// The titles and recorded shapes of a loaded plan's designs, by the plan's own design ids.
#[must_use]
pub fn recorded_designs(
    designs: &[SavedDesignDto],
) -> (BTreeMap<i64, String>, BTreeMap<i64, DesignShape>) {
    let titles = designs
        .iter()
        .map(|design| (design.entry_id, design.title.clone()))
        .collect();
    let shapes = designs
        .iter()
        .map(|design| (design.entry_id, design.shape()))
        .collect();
    (titles, shapes)
}

/// The rules a plan run takes from `overrides`, without the stone choices of the results it
/// replaces.
///
/// With `statuses` (a loaded plan's results are on screen) the design rules are moved from the
/// plan's design ids to the library entries the candidates have. Two source designs found as
/// one entry give that entry neither rule; a missing design has no candidate to carry one.
#[must_use]
pub fn rules_for_search(
    overrides: &PlanSettingsOverrides,
    statuses: &BTreeMap<i64, DesignStatus>,
) -> PlanSettingsOverrides {
    let mut search = overrides.clone();
    search.stones.clear();
    if statuses.is_empty() {
        return search;
    }
    let mut ambiguous = BTreeSet::new();
    for (id, rule) in std::mem::take(&mut search.designs) {
        if statuses.contains_key(&id)
            && let Some(local) = super::results::effective_id(statuses, id)
            && search.designs.insert(local, rule).is_some()
        {
            ambiguous.insert(local);
        }
    }
    search.designs.retain(|id, _| !ambiguous.contains(id));
    search
}

/// Why "save starred" cannot start without a star.
pub const NO_STARRED_LAYOUT: &str =
    "No layout is starred. Star at least one, or press Cancel and save all of them.";

/// Why a save cannot start without layouts.
pub const NO_LAYOUTS_TO_SAVE: &str = "There are no layouts to save. Plan first.";

/// The result rows a save covers: the starred ones for "save starred" (none when none is
/// starred), every row otherwise.
#[must_use]
pub fn rows_to_save(row_count: usize, keep: &[bool], selected_only: bool) -> Vec<usize> {
    (0..row_count)
        .filter(|&row| !selected_only || keep.get(row).copied().unwrap_or(false))
        .collect()
}

/// Why a save of these rows cannot start, or `None`.
#[must_use]
pub fn save_refusal(row_count: usize, keep: &[bool], selected_only: bool) -> Option<&'static str> {
    if row_count == 0 {
        Some(NO_LAYOUTS_TO_SAVE)
    } else if rows_to_save(row_count, keep, selected_only).is_empty() {
        Some(NO_STARRED_LAYOUT)
    } else {
        None
    }
}

/// The confirmation line after a save.
#[must_use]
pub fn saved_message(count: usize, name: &str) -> String {
    format!(
        "Saved {count} layout{} as \"{name}\".",
        if count == 1 { "" } else { "s" }
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma_cut_core::rough_plan::orientation::{RuleChoice, RuleSetting, StoneChoice};

    #[test]
    fn the_sentence_for_a_taken_name_is_the_same_in_both_apps() {
        assert_eq!(
            name_taken_message("Aqua", "Aqua (2)"),
            "Another saved plan is called \"Aqua\". Type another name, for example \"Aqua (2)\"."
        );
        let workspace = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        for caller in [
            "apps/pleochroma-cut/src/gui/rough_plan/saved/store.rs",
            "crates/pleochroma-web-core/src/plan_names.rs",
        ] {
            let Ok(text) = std::fs::read_to_string(workspace.join(caller)) else {
                continue;
            };
            assert!(text.contains("name_taken_message("), "{caller}");
            assert!(!text.contains("Another saved plan is called"), "{caller}");
        }
    }

    #[test]
    fn the_banner_names_the_plan_and_its_date() {
        assert_eq!(
            banner_text("Aqua pebble", 1_790_726_400),
            "Saved plan \"Aqua pebble\" \u{b7} 2026-09-30 \u{b7} Re-Plan uses the current model and settings"
        );
        // The epoch and a leap day.
        assert_eq!(
            banner_text("P", 0),
            "Saved plan \"P\" \u{b7} 1970-01-01 \u{b7} Re-Plan uses the current model and settings"
        );
        assert!(banner_text("P", 951_782_400).contains("2000-02-29"));
    }

    #[test]
    fn a_different_specific_gravity_is_noted_and_an_equal_one_is_not() {
        assert_eq!(gravity_note("Quartz", 2.65, 2.65), None);
        assert_eq!(gravity_note("Quartz", 2.65, 2.650_000_1), None);
        let note = gravity_note("Quartz", 2.65, 2.7).expect("2.65 and 2.7 differ");
        assert!(note.contains("2.65") && note.contains("2.7") && note.contains("Quartz"));
    }

    #[test]
    fn save_starred_covers_the_starred_rows_and_nothing_else() {
        let keep = [false, true, false, true];
        assert_eq!(rows_to_save(4, &keep, true), vec![1, 3]);
        assert_eq!(rows_to_save(4, &keep, false), vec![0, 1, 2, 3]);
        assert_eq!(rows_to_save(3, &[false; 3], true), Vec::<usize>::new());
        // A keep list shorter than the rows counts the missing ones as not starred.
        assert_eq!(rows_to_save(3, &[false, true], true), vec![1]);
        assert_eq!(rows_to_save(0, &[], true), Vec::<usize>::new());
        assert_eq!(rows_to_save(0, &[], false), Vec::<usize>::new());
    }

    #[test]
    fn a_save_of_nothing_says_what_is_missing() {
        assert_eq!(
            NO_LAYOUTS_TO_SAVE,
            "There are no layouts to save. Plan first."
        );
        assert_eq!(
            NO_STARRED_LAYOUT,
            "No layout is starred. Star at least one, or press Cancel and save all of them."
        );
        assert_eq!(save_refusal(0, &[], false), Some(NO_LAYOUTS_TO_SAVE));
        assert_eq!(save_refusal(0, &[], true), Some(NO_LAYOUTS_TO_SAVE));
        assert_eq!(save_refusal(2, &[false, false], true), Some(NO_STARRED_LAYOUT));
        assert_eq!(save_refusal(2, &[false, false], false), None);
        assert_eq!(save_refusal(2, &[true, false], true), None);
    }

    #[test]
    fn the_confirmation_counts_the_layouts() {
        assert_eq!(saved_message(1, "A"), "Saved 1 layout as \"A\".");
        assert_eq!(saved_message(3, "B"), "Saved 3 layouts as \"B\".");
    }

    /// Records stay under the plan's ids, also when a local match
    /// carries the number of another, missing design.
    #[test]
    fn recorded_designs_keep_the_plans_own_ids() {
        let design = |entry_id: i64, title: &str, ratio: f64| SavedDesignDto {
            entry_id,
            title: title.to_string(),
            fingerprint: [ratio, 0.5, 0.5],
            width_caliper: Some(ratio),
            extents_version: 1,
        };
        let (titles, shapes) =
            recorded_designs(&[design(3, "Found", 1.5), design(7, "Missing", 2.5)]);
        assert_eq!(titles.get(&3).map(String::as_str), Some("Found"));
        assert_eq!(titles.get(&7).map(String::as_str), Some("Missing"));
        assert_eq!(shapes.get(&3).map(|shape| shape.fingerprint[0]), Some(1.5));
        assert_eq!(
            shapes.get(&7).and_then(|shape| shape.width_caliper),
            Some(2.5)
        );
    }

    #[test]
    fn a_search_takes_the_rules_under_the_library_ids() {
        let ignore = |reason: &str| RuleSetting {
            choice: RuleChoice::Ignore,
            reason: reason.to_string(),
            remembered_weight: None,
        };
        let mut rules = PlanSettingsOverrides::default();
        rules.set_design(3, ignore("found"));
        rules.set_design(7, ignore("missing"));
        rules.set_stone_choice(
            0,
            0,
            StoneChoice {
                locked: true,
                ..StoneChoice::default()
            },
        );
        let fresh = rules_for_search(&rules, &BTreeMap::new());
        assert_eq!(fresh.designs, rules.designs);
        assert!(fresh.stones.is_empty());

        let matched = |local| DesignStatus::MatchedByTitle {
            resolved_entry_id: local,
        };
        let loaded = BTreeMap::from([(3, matched(7)), (7, DesignStatus::Deleted)]);
        let search = rules_for_search(&rules, &loaded);
        assert_eq!(search.designs, BTreeMap::from([(7, ignore("found"))]));

        let both = BTreeMap::from([(3, matched(9)), (7, matched(9))]);
        assert!(rules_for_search(&rules, &both).designs.is_empty());
    }
}
