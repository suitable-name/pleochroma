//! The order of the start: the messages and everything that can do without the design library
//! are wired before it is opened, and every start-up message has a kind.

use pleochroma_cut_test_support::app_source::{block, production_sources, source, sources};
use pleochroma_rules::SourceText;

/// What `setup_without_library` wires, each in one place.
const WITHOUT_LIBRARY_SETUPS: &[&str] = &[
    "setup_preferences_callbacks(",
    "setup_help_callbacks(",
    "setup_user_manual_callback(",
    "setup_editor_layout_callbacks(",
    "setup_update_check(",
    "setup_radv_workaround(",
];

fn position(code: &str, text: &str) -> usize {
    code.find(text).unwrap_or_else(|| panic!("no {text}"))
}

/// How often `code` calls `call`; the declaration of the function is no call.
fn calls(code: &str, call: &str) -> usize {
    code.match_indices(call)
        .filter(|&(at, _)| {
            let before = &code[..at];
            !before.ends_with("fn ")
                && !before
                    .chars()
                    .next_back()
                    .is_some_and(|ch| ch.is_alphanumeric() || ch == '_')
        })
        .count()
}

#[test]
fn the_library_is_opened_after_everything_that_can_do_without_it() {
    let main = "src/gui/main_window.rs";
    let build = block(main, "pub fn build_main_window(");
    assert!(position(&build, "messages::install(") < position(&build, "load_settings("));
    let setup = position(&build, "setup_without_library(");
    assert!(position(&build, "load_settings(") < setup);
    assert!(position(&build, "install_command_model(") < setup);
    assert!(setup < position(&build, "library_session::start("));
    assert!(!block(main, "fn wire_runtime(").contains("RenderContext::default()"));

    let without = block(
        "src/gui/main_window/callbacks.rs",
        "fn setup_without_library(",
    );
    let shipped: Vec<String> = production_sources()
        .iter()
        .filter(|file| file.path().starts_with("src/gui/"))
        .map(SourceText::code)
        .collect();
    for &call in WITHOUT_LIBRARY_SETUPS {
        let everywhere: usize = shipped.iter().map(|code| calls(code, call)).sum();
        assert_eq!(everywhere, 1, "{call}");
        assert_eq!(calls(&without, call), 1, "{call}");
    }
}

#[test]
fn the_palette_and_the_shortcut_list_are_wired_before_the_library() {
    let without = block(
        "src/gui/main_window/callbacks.rs",
        "fn setup_without_library(",
    );
    let shipped: Vec<String> = production_sources()
        .iter()
        .map(SourceText::code)
        .collect();
    for call in ["setup_shortcuts_overlay(", "setup_command_palette("] {
        let everywhere: usize = shipped.iter().map(|code| calls(code, call)).sum();
        assert_eq!(everywhere, 1, "{call}");
        assert_eq!(calls(&without, call), 1, "{call}");
    }
}

/// The last argument of every `show_toast` call of `file`, as it is written.
fn toast_kinds(file: &SourceText) -> Vec<String> {
    let code: Vec<char> = file.code().chars().collect();
    let view: Vec<char> = file.code_and_strings().chars().collect();
    let call: Vec<char> = "show_toast(".chars().collect();
    let mut kinds = Vec::new();
    for at in 0..code.len() {
        if !code[at..].starts_with(&call) || code[..at].ends_with(&['f', 'n', ' ']) {
            continue;
        }
        let mut depth = 0_usize;
        let mut arguments = Vec::new();
        let first = at + call.len();
        let mut start = first;
        for (end, &ch) in code.iter().enumerate().skip(first) {
            match ch {
                '(' | '[' | '{' => depth += 1,
                ')' | ']' | '}' if depth > 0 => depth -= 1,
                ')' => {
                    arguments.push(start..end);
                    break;
                }
                ',' if depth == 0 => {
                    arguments.push(start..end);
                    start = end + 1;
                }
                _ => {}
            }
        }
        let last = arguments
            .into_iter()
            .rev()
            .map(|range| view[range].iter().collect::<String>().trim().to_owned())
            .find(|argument| !argument.is_empty());
        kinds.extend(last);
    }
    kinds
}

#[test]
fn the_start_joins_the_messages_before_it_reads_anything() {
    let build = block("src/gui/main_window.rs", "pub fn build_main_window(");
    assert!(position(&build, "messages::install(") < position(&build, "load_settings("));

    let mut files = sources("src/gui/main_window", "rs");
    files.push(source("src/gui/main_window.rs"));
    files.push(source("src/gui/startup_settings.rs"));
    let kinds: Vec<(String, String)> = files
        .iter()
        .flat_map(|file| {
            toast_kinds(file)
                .into_iter()
                .map(|kind| (file.path().to_owned(), kind))
        })
        .collect();
    assert!(!kinds.is_empty(), "no start-up message was found");
    let strings: Vec<_> = kinds
        .iter()
        .filter(|(_, kind)| kind.starts_with('"'))
        .collect();
    assert!(strings.is_empty(), "{strings:?}");
}
