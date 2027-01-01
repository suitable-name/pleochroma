//! The texts of the harness use the names on screen and claim no gap that is closed.

use pleochroma_cut_test_support::app_source::source;

/// The names the screen does not show.
const NOT_ON_SCREEN: [&str; 6] = [
    "Cutting Table",
    "Attachments tab",
    "Files tab",
    "Cutting Instructions tab",
    "Lighting & Environment tab",
    "Render & Output tab",
];

/// The names of the three places.
const PLACES: [&str; 3] = ["Design", "Cutting Instructions", "Files & Downloads"];

fn literals(path: &str) -> Vec<String> {
    source(path)
        .literals()
        .into_iter()
        .map(|literal| literal.text)
        .collect()
}

fn comments(path: &str) -> String {
    source(path)
        .comments()
        .into_iter()
        .map(|comment| comment.text)
        .collect::<Vec<_>>()
        .join(" ")
}

#[test]
fn the_scenario_texts_name_what_the_app_has() {
    let mut shortcuts = literals("tests/ui_harness/scenarios/shortcuts.rs");
    shortcuts.extend(literals("tests/ui_harness/scenarios/shortcuts/overlay.rs"));
    for stale in NOT_ON_SCREEN {
        let found: Vec<&String> = shortcuts.iter().filter(|text| text.contains(stale)).collect();
        assert_eq!(found, [] as [&String; 0], "{stale}");
    }
    let tabs = literals("ui/components/app/tab_pill_row.slint");
    for place in PLACES {
        assert!(tabs.iter().any(|text| text == place), "{place}");
        assert!(shortcuts.iter().any(|text| text.contains(place)), "{place}");
    }
    let windows = comments("tests/ui_harness/scenarios/secondary_windows.rs");
    assert!(!windows.contains("GAP"), "{windows}");
    let pattern =
        comments("tests/ui_harness/scenarios/secondary_windows/secondary_windows_pattern.rs");
    assert!(!pattern.contains("is on the coverage allow list"), "{pattern}");
    let allowed = literals("tests/ui_harness/coverage_allow.rs");
    for button in ["Solve", "Accept", "Re-Open"] {
        let entry = format!("locate_window.slint|LocateWindow|\"{button}\"");
        assert!(!allowed.contains(&entry), "{entry}");
    }
}
