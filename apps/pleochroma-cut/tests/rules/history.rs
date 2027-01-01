//! Stories about earlier code that the `HISTORY` rule cannot know by its own words.

use pleochroma_cut_test_support::app_source::sources;
use pleochroma_rules::flat;

/// Sentences of that kind in the comments of the planner's 3D view. Written in two parts, so
/// this file is not taken for one that says them.
const TOLD: &[&str] = &[
    concat!("used to ", "cover"),
    concat!("On the ", "old code"),
    concat!("the old ", "`placement()`"),
    concat!("was ", "unversioned"),
    concat!("queue ", "backed up"),
    concat!("compared the ", "title alone"),
];

#[test]
fn the_view_tells_no_history_in_other_words() {
    let files = sources("src/gui/rough_plan/view", "rs");
    assert!(!files.is_empty(), "no source was read");
    let mut found = Vec::new();
    for file in &files {
        let lines: Vec<String> = file.comments().into_iter().map(|line| line.text).collect();
        let text = flat(&lines.join(" "));
        for phrase in TOLD {
            if text.contains(phrase) {
                found.push(format!("{}: {phrase}", file.path()));
            }
        }
    }
    assert!(found.is_empty(), "{found:#?}");
}
