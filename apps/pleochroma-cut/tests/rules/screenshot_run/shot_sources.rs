//! What the sources of the shots must say: each window is sized before its picture, the comments
//! name what is there, a shot reaches the state its comment names, and the log names the folder
//! that was written.

use pleochroma_rules::{SourceText, flat};

use super::{first_strings, item_of, named, sample, screens, spoken_item};
use crate::settle::body;

/// The function that sizes each secondary window before it is photographed.
const SIZED_WINDOWS: [(&str, &[&str]); 5] = [
    ("ColorPatternWindow", &["fn pattern_variant("]),
    ("RoughPlannerWindow", &["fn planner_with_block("]),
    ("PathsWindow", &["fn popout("]),
    ("CompareWindow", &["fn compare_window_at("]),
    (
        "MaterialReferenceWindow",
        &["fn material_reference_designs_at("],
    ),
];

/// Where a secondary window is photographed at the size and scale it opened with.
fn unsized_windows(files: &[SourceText]) -> Vec<String> {
    let mut problems = Vec::new();
    for file in files {
        for window in first_strings(&file.code_and_strings(), "snap_window(") {
            let row = SIZED_WINDOWS.iter().find(|(name, _)| *name == window);
            let Some((_, functions)) = row else {
                problems.push(format!("{window} has no row"));
                continue;
            };
            for function in *functions {
                let sized = files
                    .iter()
                    .filter_map(|other| body(other, function))
                    .any(|code| code.contains("size_window(&window"));
                if !sized {
                    problems.push(format!("{window}: {function} does not size it"));
                }
            }
        }
    }
    problems.sort();
    problems.dedup();
    problems
}

#[test]
fn every_window_is_sized_before_its_picture() {
    let control = sample(
        "tests/ui_screens/sample.rs",
        "fn a() { sc.snap_window(\"NewWindow\", &window) }",
    );
    assert_eq!(unsized_windows(&[control]), ["NewWindow has no row"]);
    assert_eq!(unsized_windows(&screens()), [] as [String; 0]);
}

/// Texts that name something that is not there, with the file that held each ("": any file).
const WRONG_TEXTS: [(&str, &str); 13] = [
    ("config.rs", "the first write reports it"),
    ("nav.rs", "3 Schedule"),
    ("", concat!("Sched", "ule tab")),
    ("dialog_shots.rs", "check box"),
    ("dialog_shots.rs", "ZONE_CHECKBOX"),
    ("dialog_shots.rs", "ZONES_ABOVE_CHECKBOX"),
    ("color_shots.rs", "combo_open"),
    ("ri_shots.rs", "no later shot sees"),
    ("ri_shots.rs", "RANGE_90"),
    ("", "Parameters panel"),
    ("", "Lighting & Environment tab"),
    ("", "Render & Output tab"),
    ("", "catalog header"),
];

/// Where the comments or the code of the shots hold a wrong text.
fn wrong_texts(files: &[SourceText]) -> Vec<String> {
    let mut problems = Vec::new();
    for file in files {
        let path = file.path();
        let lines: Vec<String> = file.comments().into_iter().map(|line| line.text).collect();
        let comments = flat(&lines.join(" "));
        let code = flat(&file.code_and_strings());
        for (name, text) in WRONG_TEXTS {
            let applies = name.is_empty() || path.ends_with(&format!("/{name}"));
            if applies && (comments.contains(text) || code.contains(text)) {
                problems.push(format!("{path}: {text}"));
            }
        }
        if path.ends_with("/color_shots.rs") && comments.contains("combo") {
            problems.push(format!("{path}: a combo where tiles are drawn"));
        }
    }
    problems
}

#[test]
fn the_comments_of_the_shots_name_what_is_there() {
    let control = sample(
        "tests/ui_screens/nav.rs",
        "/// Shows a tab (3 Schedule).\nfn a() {}",
    );
    assert_eq!(
        wrong_texts(&[control]),
        ["tests/ui_screens/nav.rs: 3 Schedule"]
    );
    assert_eq!(wrong_texts(&screens()), [] as [String; 0]);
}

#[test]
fn the_tiers_shot_selects_its_tier() {
    let tiers = item_of(&screens(), "design_shots.rs", "fn tiers(");
    for part in ["select_tier(CROWN_TIER)", "handles_visible"] {
        assert!(tiers.contains(part), "{part}: {tiers}");
    }
}

#[test]
fn the_announcement_uses_the_configured_folder() {
    let files = screens();
    let write = spoken_item(&files, "main.rs", "fn write_shot(");
    assert!(write.contains("shown_out"), "{write}");
    for fixed in ["\"assets\"", "\"work/screens/desktop\""] {
        assert!(!write.contains(fixed), "{fixed}: {write}");
    }
    let config = named(&files, "config.rs").expect("config.rs").code();
    assert!(config.contains("shown_folder("), "{config}");
}
