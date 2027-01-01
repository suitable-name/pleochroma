//! The list rows, the offered names and the compare boxes.

use super::{
    super::rows::{self, Choice, VariantEntry},
    entry,
};

/// One variant of the list with only an id and a name set; its save time is its id.
fn named(id: i64, name: &str) -> VariantEntry {
    entry(id, name, id, None, None)
}

// --- the list ------------------------------------------------------------------------------

#[test]
fn variants_are_listed_newest_first_and_say_where_they_came_from() {
    let list = vec![
        entry(1, "First", 100, None, None),
        entry(2, "Second", 200, Some(1), Some("Steeper crown")),
        entry(3, "Third", 300, Some(9), None),
    ];
    let built = rows::build_rows(&list, Some(2), 300, &|seconds| seconds);
    let ids: Vec<i64> = built.iter().map(|row| row.id).collect();
    assert_eq!(ids, vec![3, 2, 1]);
    // A parent that is not in the list (deleted) says nothing.
    assert_eq!(built[0].parent, "");
    assert_eq!(built[1].parent, "from: First");
    assert_eq!(built[2].parent, "");
    assert_eq!(built[1].note, "Steeper crown");
    assert_eq!(built[0].note, "");
    // Only the variant the design came from is marked.
    let marked: Vec<bool> = built.iter().map(|row| row.opened_from).collect();
    assert_eq!(marked, vec![false, true, false]);
}

#[test]
fn equal_times_are_ordered_by_id_newest_first() {
    let list = vec![
        entry(4, "A", 500, None, None),
        entry(5, "B", 500, None, None),
    ];
    let ids: Vec<i64> = rows::build_rows(&list, None, 500, &|seconds| seconds)
        .iter()
        .map(|row| row.id)
        .collect();
    assert_eq!(ids, vec![5, 4]);
}

#[test]
fn ages_read_as_plain_words() {
    let now = 10_000_000;
    let wall = |seconds| seconds;
    assert_eq!(rows::age_text(now, now, &wall), "Just now");
    assert_eq!(rows::age_text(now, now - 59, &wall), "Just now");
    assert_eq!(rows::age_text(now, now - 60, &wall), "1 minute ago");
    assert_eq!(rows::age_text(now, now - 120, &wall), "2 minutes ago");
    assert_eq!(rows::age_text(now, now - 3_600, &wall), "1 hour ago");
    assert_eq!(rows::age_text(now, now - 7_300, &wall), "2 hours ago");
    assert_eq!(rows::age_text(now, now - 86_400, &wall), "1 day ago");
    assert_eq!(rows::age_text(now, now - 3 * 86_400, &wall), "3 days ago");
    // A clock set back reads as just now.
    assert_eq!(rows::age_text(now, now + 500, &wall), "Just now");
}

#[test]
fn an_old_variant_shows_its_date_and_the_hover_text_is_exact() {
    // A fixed Unix second; sixty days later the age reads its date.
    let created = 1_709_618_828;
    let much_later = created + 60 * 86_400;
    assert_eq!(rows::age_text(much_later, created, &|seconds| seconds), "5 Mar 2024");
    assert_eq!(rows::exact_text(created), "2024-03-05 06:07:08");
    assert_eq!(rows::exact_text(0), "1970-01-01 00:00:00");

    let entries = [entry(1, "A", created, None, None)];
    let built = rows::build_rows(&entries, None, much_later, &|seconds| seconds + 3_600);
    assert_eq!(built[0].exact, "2024-03-05 07:07:08");
    assert_eq!(built[0].age, "5 Mar 2024");

    let built = rows::build_rows(&entries, None, much_later, &|seconds| seconds + 20 * 3_600);
    assert_eq!(built[0].age, "6 Mar 2024");
    assert_eq!(
        rows::age_text(created + 60, created, &|_| panic!("relative age needs no clock")),
        "1 minute ago"
    );
}

/// The name of a trial saved as a variant is chosen from the list as last read (a plain
/// slice, no store handle exists in the call), so a busy or poisoned store cannot block or
/// change it.
#[test]
fn a_trial_name_is_chosen_from_the_listed_page_without_the_library() {
    let list = vec![
        entry(1, "Trial 4", 1, None, None),
        entry(2, "Variant 3", 2, None, None),
    ];
    assert_eq!(rows::name_not_taken(&list, "Trial 5"), "Trial 5");
    assert_eq!(rows::name_not_taken(&list, "Trial 4"), "Variant 4");
    assert_eq!(rows::name_not_taken(&[], "Trial 4"), "Trial 4");
}

#[test]
fn the_offered_name_is_never_one_already_used() {
    assert_eq!(rows::default_name(&[]), "Variant 1");
    let two = vec![
        entry(1, "Variant 1", 1, None, None),
        entry(2, "Variant 2", 2, None, None),
    ];
    assert_eq!(rows::default_name(&two), "Variant 3");
    // A higher number wins over the count.
    let seven = vec![entry(1, "Variant 7", 1, None, None)];
    assert_eq!(rows::default_name(&seven), "Variant 8");
    // Other names count as variants too.
    let named_other = vec![entry(1, "Final", 1, None, None)];
    assert_eq!(rows::default_name(&named_other), "Variant 2");
    // Case does not make a name new.
    let lower = vec![entry(1, "variant 2", 1, None, None)];
    assert_eq!(rows::default_name(&lower), "Variant 3");
}

#[test]
fn names_and_notes_are_cleaned_and_limited() {
    assert_eq!(
        rows::clean_name("  Steeper crown "),
        Ok("Steeper crown".to_owned())
    );
    assert!(rows::clean_name("   ").is_err());
    assert!(rows::clean_name(&"x".repeat(rows::NAME_LIMIT + 1)).is_err());
    assert!(rows::clean_name(&"x".repeat(rows::NAME_LIMIT)).is_ok());
    assert_eq!(rows::clean_note("  "), Ok(None));
    assert_eq!(
        rows::clean_note(" low light "),
        Ok(Some("low light".to_owned()))
    );
    assert!(rows::clean_note(&"x".repeat(rows::NOTE_LIMIT + 1)).is_err());
}

/// The legal name "Variant 18446744073709551615" must not make the saturating increment loop
/// for ever; the offered name comes back, unused.
#[test]
fn the_offered_name_returns_after_the_largest_number_was_used() {
    let list = vec![named(1, "Variant 18446744073709551615")];
    let offered = rows::default_name(&list);
    assert_eq!(offered, "Variant 1");
    let crowded = vec![
        named(1, "Variant 18446744073709551615"),
        named(2, "Variant 1"),
        named(3, "Variant 2"),
    ];
    assert_eq!(rows::default_name(&crowded), "Variant 3");
}

/// Compare-box labels of a long list with repeated names (counted once, not scanned per
/// variant): a repeated name carries its save time, two saved in the same second are told
/// apart by their number, a unique name stays plain, and every label is distinct.
#[test]
fn labels_of_a_long_list_with_repeated_names_are_distinct_and_keep_the_wording() {
    let mut list: Vec<VariantEntry> = (1..=600).map(|id| named(id, "Trial")).collect();
    list.push(named(700, "Unique"));
    list.push(named(701, rows::CURRENT_LABEL));
    let (choices, labels) = rows::build_choices(&list, &|seconds| seconds);
    assert_eq!(choices.len(), list.len() + 1);
    assert_eq!(labels[0], rows::CURRENT_LABEL);
    let distinct: std::collections::BTreeSet<&String> = labels.iter().collect();
    assert_eq!(distinct.len(), labels.len(), "no two entries read the same");
    assert!(labels.iter().any(|label| label == "Unique"));
    assert_eq!(
        labels
            .iter()
            .filter(|label| label.starts_with("Trial (saved "))
            .count(),
        600
    );
}

/// The offered name is never one already in the list, also when the numbers below the top
/// are taken.
#[test]
fn the_offered_name_after_the_top_number_is_not_a_used_name() {
    let list: Vec<VariantEntry> = (1..=5)
        .map(|n| named(n, &format!("Variant {n}")))
        .chain(std::iter::once(named(9, "Variant 18446744073709551615")))
        .collect();
    let offered = rows::default_name(&list);
    assert!(
        !list
            .iter()
            .any(|entry| entry.name.eq_ignore_ascii_case(&offered)),
        "{offered} is already used"
    );
}

// --- the compare boxes ---------------------------------------------------------------------

#[test]
fn the_compare_boxes_offer_the_current_design_then_the_variants_newest_first() {
    let list = vec![
        entry(1, "Old", 100, None, None),
        entry(2, "New", 200, None, None),
    ];
    let (choices, labels) = rows::build_choices(&list, &|seconds| seconds);
    assert_eq!(
        choices,
        vec![Choice::Current, Choice::Variant(2), Choice::Variant(1)]
    );
    assert_eq!(labels, vec!["Current Design", "New", "Old"]);
}

#[test]
fn equal_variant_names_are_told_apart_in_the_boxes() {
    let list = vec![
        entry(1, "Same", 100, None, None),
        entry(2, "Same", 200, None, None),
        entry(3, "Current Design", 300, None, None),
    ];
    let (_, labels) = rows::build_choices(&list, &|seconds| seconds);
    let distinct: std::collections::BTreeSet<&String> = labels.iter().collect();
    assert_eq!(distinct.len(), labels.len(), "{labels:?}");
    assert!(
        labels[2].contains("saved 1970-01-01 00:03:20"),
        "{labels:?}"
    );
    assert!(labels[1].contains("Current Design"), "{labels:?}");

    let list = [
        entry(1, "Same", 100, None, None),
        entry(2, "Same", 200, None, None),
        entry(3, "Unique", 300, None, None),
    ];
    let (_, labels) = rows::build_choices(&list, &|seconds| seconds + 3_600);
    assert_eq!(labels[1], "Unique");
    assert_eq!(labels[2], "Same (saved 1970-01-01 01:03:20)");
}

#[test]
fn two_variants_with_one_name_saved_in_the_same_second_get_their_numbers() {
    let list = vec![
        entry(7, "Same", 100, None, None),
        entry(8, "Same", 100, None, None),
    ];
    let (_, labels) = rows::build_choices(&list, &|seconds| seconds);
    let distinct: std::collections::BTreeSet<&String> = labels.iter().collect();
    assert_eq!(distinct.len(), labels.len(), "{labels:?}");
    assert!(
        labels.iter().any(|label| label.contains("number 7")),
        "{labels:?}"
    );
}

#[test]
fn the_boxes_keep_their_designs_when_the_entries_change() {
    let (before, _) = rows::build_choices(
        &[entry(1, "A", 100, None, None), entry(2, "B", 200, None, None)],
        &|seconds| seconds,
    );
    // Boxes: current design (0) and A (2).
    let (after, _) = rows::build_choices(
        &[
            entry(1, "A", 100, None, None),
            entry(2, "B", 200, None, None),
            entry(3, "C", 300, None, None),
        ],
        &|seconds| seconds,
    );
    // Entries are now: current, C, B, A. A moved from 2 to 3.
    assert_eq!(rows::reselect(&before, 0, 2, &after), (0, 3));
}

#[test]
fn a_box_whose_design_was_deleted_falls_back_and_the_two_never_agree() {
    let (before, _) = rows::build_choices(
        &[entry(1, "A", 100, None, None), entry(2, "B", 200, None, None)],
        &|seconds| seconds,
    );
    // The second box was on B (index 1); B is gone.
    let (after, _) = rows::build_choices(&[entry(1, "A", 100, None, None)], &|seconds| seconds);
    assert_eq!(rows::reselect(&before, 0, 1, &after), (0, 1));
    // Both boxes on the same entry cannot happen: the second moves away.
    let (only, _) = rows::build_choices(&[], &|seconds| seconds);
    let (first, second) = rows::reselect(&only, 0, 0, &only);
    assert_eq!((first, second), (0, 0), "a lone entry can only name itself");
    let (two, _) = rows::build_choices(&[entry(1, "A", 100, None, None)], &|seconds| seconds);
    let (first, second) = rows::reselect(&two, 1, 1, &two);
    assert_ne!(first, second);
}

#[test]
fn a_pair_to_compare_needs_two_different_entries() {
    let (choices, _) = rows::build_choices(&[entry(1, "A", 100, None, None)], &|seconds| seconds);
    assert_eq!(
        rows::resolve_pair(&choices, 0, 1),
        Ok((Choice::Current, Choice::Variant(1)))
    );
    assert_eq!(
        rows::resolve_pair(&choices, 1, 1),
        Err("Choose two different designs to compare.")
    );
    assert_eq!(
        rows::resolve_pair(&choices, 0, 5),
        Err("Choose the two designs to compare.")
    );
    assert_eq!(
        rows::resolve_pair(&choices, -1, 0),
        Err("Choose the two designs to compare.")
    );
}
