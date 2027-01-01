//! Native file dialogs are built in one file, owned by the window whose button was pressed.

use pleochroma_cut_test_support::app_source::{production_sources, source};
use pleochroma_rules::SourceText;

use super::hits;

const RULE: &str = "file-dialog-owner";
const PICKERS: &str = "src/gui/pickers.rs";
/// The message of a failed start, the one other native dialog.
const STARTUP_FAILURE: &str = "src/startup_failure.rs";
/// The secondary windows that open file dialogs live here.
const SECONDARY: [&str; 2] = ["src/gui/rough_plan/", "src/gui/rough_colour/"];
const MAIN_AS_OWNER: &str = "pick(&main,";

fn hands_the_main_window(source: &SourceText) -> usize {
    hits(RULE, source, &[MAIN_AS_OWNER]).len()
}

#[test]
fn a_file_dialog_belongs_to_the_window_it_was_opened_from() {
    let sources = production_sources();
    let mut builders: Vec<&str> = sources
        .iter()
        .filter(|source| !hits(RULE, source, &["rfd::"]).is_empty())
        .map(SourceText::path)
        .collect();
    builders.sort_unstable();
    assert_eq!(builders, [PICKERS, STARTUP_FAILURE]);
    // A failed start has no window to own its message, and it opens no file dialog.
    assert!(!source(STARTUP_FAILURE).code().contains("FileDialog"));
    let owned = hits(RULE, &source(PICKERS), &[".set_parent(&owner.window_handle())"]);
    assert_eq!(owned.len(), 1);
    let wrong: Vec<&str> = sources
        .iter()
        .filter(|source| SECONDARY.iter().any(|folder| source.path().starts_with(folder)))
        .filter(|source| hands_the_main_window(source) > 0)
        .map(SourceText::path)
        .collect();
    assert_eq!(wrong, Vec::<&str>::new());
}

#[test]
fn the_main_window_as_owner_is_found() {
    let sample = |text: &str| SourceText::new("x.rs", text).expect("a source file");
    assert_eq!(hands_the_main_window(&sample("pick( &main , request, f);")), 1);
    assert_eq!(hands_the_main_window(&sample("// pick(&main, request, f);")), 0);
    assert_eq!(
        hands_the_main_window(&sample("pick(&host.window, request, f);")),
        0
    );
}

const LOOKS_AT_THE_DISK: [&str; 4] = ["is_dir(", "is_file(", "exists(", "canonicalize("];
const FOLDER_MEMORY: &str = "src/gui/library/local/import/folder_memory.rs";
const START_FOLDER_NOTE: &str = "\"the start folder of a file dialog\"";

/// The text from the brace that opens at or after `at` to its partner; empty without one.
fn literal(code: &str, at: usize) -> &str {
    let Some(open) = code[at..].find('{').map(|offset| at + offset) else {
        return "";
    };
    let mut depth = 0_usize;
    for (offset, c) in code[open..].char_indices() {
        match c {
            '{' => depth += 1,
            '}' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return &code[open..=open + offset];
                }
            }
            _ => {}
        }
    }
    ""
}

/// How many `PickerRequest` braces of `code` hold a look at the disk.
fn probing_requests(code: &str) -> usize {
    code.match_indices("PickerRequest {")
        .map(|(at, _)| literal(code, at))
        .filter(|body| LOOKS_AT_THE_DISK.iter().any(|probe| body.contains(probe)))
        .count()
}

#[test]
fn no_request_for_a_file_dialog_asks_the_disk() {
    let sources = production_sources();
    for source in &sources {
        let path = source.path();
        assert_eq!(probing_requests(&source.code()), 0, "{path}");
        for name in ["starting_dir", "starting_dir_from_picker_field"] {
            let named = source
                .code()
                .split(|c: char| !(c.is_alphanumeric() || c == '_'))
                .any(|word| word == name);
            assert!(!named, "{path} names {name}");
        }
    }
    let memory = source(FOLDER_MEMORY);
    let code = memory.code();
    let at = code
        .find("fn last_import_directory")
        .expect("the remembered folder");
    let body = literal(&code, at);
    assert!(!body.is_empty() && !body.contains("is_dir("));
    let noted: Vec<(&str, usize)> = sources
        .iter()
        .map(|source| (source.path(), source.text().matches(START_FOLDER_NOTE).count()))
        .filter(|(_, count)| *count > 0)
        .collect();
    assert_eq!(noted, [(PICKERS, 1)]);
}

#[test]
fn a_request_that_asks_the_disk_is_found() {
    assert_eq!(
        probing_requests("PickerRequest { start_at: p.is_dir().then(|| p) }"),
        1
    );
    assert_eq!(probing_requests("PickerRequest { start_at: Some(p) }"), 0);
}

#[test]
fn the_window_handle_feature_is_on() {
    let manifest = include_str!("../../Cargo.toml");
    let slint = manifest
        .split_once("\nslint = {")
        .and_then(|(_, rest)| rest.split_once("] }"))
        .map(|(features, _)| features)
        .expect("the slint dependency lists its features");
    assert!(slint.contains("\"raw-window-handle-06\""));
}
