//! Scenario rules for discarded helper results and stale comments.

use super::{sample, scenario_source};
use crate::hits;
use pleochroma_rules::{Breach, SourceText, flat};

/// Which of `words` the comments of `source` hold.
fn stale_words(source: &SourceText, words: &[&str]) -> Vec<String> {
    let comments: Vec<String> = source
        .comments()
        .into_iter()
        .map(|comment| comment.text)
        .collect();
    let comments = flat(&comments.join(" "));
    words
        .iter()
        .filter(|word| comments.contains(**word))
        .map(|word| (*word).to_owned())
        .collect()
}

#[test]
fn no_answer_of_a_helper_is_thrown_away() {
    const FILES: [&str; 9] = [
        "meet_pick.rs",
        "physics_keys.rs",
        "physics_keys/library_dispersion.rs",
        "own_material.rs",
        "own_material/damaged_start.rs",
        "own_material/held_save.rs",
        "panel_keyboard.rs",
        "panel_keyboard/cards.rs",
        "pattern_picker_drafts.rs",
    ];
    let thrown = |source: &SourceText| hits("harness_discarded-answer", source, &["let _ ="]);
    assert_eq!(thrown(&sample("a.rs", "fn f() { let _ = g(); }")).len(), 1);

    let found: Vec<Breach> = FILES
        .iter()
        .flat_map(|file| thrown(&scenario_source(file)))
        .collect();
    assert_eq!(found, [] as [Breach; 0]);
}

#[test]
fn the_scenario_docs_name_no_gap_that_is_closed() {
    let words = ["GAP", "icon-only"];
    let cases: [(&str, &[&str]); 4] = [
        ("// GAP: the button", &["GAP"]),
        ("//! two lines, icon-\n//! only", &[]),
        (r#"let text = "GAP";"#, &[]),
        ("// fine", &[]),
    ];
    for (text, expected) in cases {
        assert_eq!(
            stale_words(&sample("a.rs", text), &words),
            expected,
            "{text}"
        );
    }

    let old: &[(&str, &[&str])] = &[
        ("dialogs/overlays.rs", &["start-up scans", "tilt batches"]),
        (
            "dialogs/job_overlays.rs",
            &["not in the element tree", "GAP"],
        ),
        (
            "dialogs.rs",
            &["GAP", "fingerprint-mismatch", "shared with shortcuts.rs"],
        ),
        ("editor.rs", &words),
        ("editor/setup.rs", &words),
        ("editor/setup/tier_list.rs", &words),
    ];
    for &(file, words) in old {
        assert_eq!(
            stale_words(&scenario_source(file), words),
            [] as [String; 0],
            "{file}"
        );
    }
}
