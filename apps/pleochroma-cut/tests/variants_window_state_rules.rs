//! What the Variants view and its neighbours keep per window: facts of the source.
//! The behaviour behind them
//! (a released window gets no continuation, a stale history row is refused) is tested in
//! `gui::editor::variants` and `gui::editor::history_panel`, and in the UI harness scenarios
//! `variants_*`.

use std::collections::BTreeSet;

use pleochroma_cut_test_support::app_source::{block, flat_code, production_sources, source};
use pleochroma_rules::SourceText;

const VARIANTS_FOLDER: &str = "src/gui/editor/variants/";

/// The shipped sources of the variants folder, without test files and test items.
fn variants_sources() -> Vec<SourceText> {
    production_sources()
        .into_iter()
        .filter(|file| file.path().starts_with(VARIANTS_FOLDER))
        .collect()
}

/// The lines of `file` that hold thread-local or static state.
fn state_lines(file: &SourceText) -> Vec<usize> {
    file.code()
        .lines()
        .enumerate()
        .filter(|(_, line)| {
            let code = line.trim_start();
            code.contains("thread_local!")
                || code.contains("window_local!")
                || [
                    "static ",
                    "pub static ",
                    "pub(super) static ",
                    "pub(crate) static ",
                ]
                .iter()
                .any(|start| code.starts_with(start))
        })
        .map(|(at, _)| at + 1)
        .collect()
}

/// Nothing in the variants folder lives in a thread-local or a static.
/// The window's state is owned by its callbacks; the views that save a variant keep a
/// `VariantsHandle` of their own window.
#[test]
fn the_variants_folder_keeps_no_thread_local_or_static() {
    for file in variants_sources() {
        assert_eq!(
            state_lines(&file),
            [] as [usize; 0],
            "{} holds process or thread state at these lines",
            file.path()
        );
    }
}

/// No variants source asks the library for anything on the UI thread through a `try_lock`: the
/// default name comes from the listed page, every other read or write goes through
/// `vault_desk` or a `Vault` on a worker.
#[test]
fn no_variants_source_reads_the_library_with_a_try_lock() {
    for file in variants_sources() {
        assert!(
            !file.code().contains("try_lock"),
            "{} reads the library with try_lock on the UI thread",
            file.path()
        );
    }
}

/// A new file of the variants folder is held to both bans, because the folder is read.
#[test]
fn the_folder_and_not_a_list_says_what_the_variants_are() {
    let files = variants_sources();
    let paths: Vec<&str> = files.iter().map(SourceText::path).collect();
    assert!(paths.len() >= 9, "{paths:?}");
    assert!(
        paths.iter().all(|path| path.starts_with(VARIANTS_FOLDER)
            && !path.ends_with("tests.rs")
            && !path.contains("/tests/")),
        "{paths:?}"
    );
    assert!(
        paths.contains(&"src/gui/editor/variants/mod.rs"),
        "{paths:?}"
    );

    let lines = r#"thread_local! { }
static A: u8 = 1;
pub(crate) static B: u8 = 1;
// static C
let s = "static D";
fn f(x: &'static str) {}"#;
    let sample = SourceText::new("a.rs", lines).unwrap_or_else(|| panic!("read sample"));
    assert_eq!(state_lines(&sample), [1, 2, 3]);
}

/// The view hears of another design from the editor, so no timer looks for one.
#[test]
fn the_variants_folder_starts_no_timer() {
    for file in variants_sources() {
        let code = file.code();
        for word in ["TimerMode::Repeated", "WATCH_INTERVAL", "ticker"] {
            assert!(!code.contains(word), "{} holds `{word}`", file.path());
        }
    }
    let announcer = source("src/gui/editor/design_moved.rs").code();
    assert_eq!(announcer.matches("invoke_design_moved(").count(), 1);
}

/// The first name in backticks of every list line in the module doc of `source`, within the
/// section `heading` when one is given.
fn documented(source: &str, heading: Option<&str>) -> BTreeSet<String> {
    let mut inside = heading.is_none();
    let mut names = BTreeSet::new();
    for line in source
        .lines()
        .map_while(|line| line.strip_prefix("//!"))
        .map(str::trim)
    {
        if let Some(title) = line.strip_prefix("# ") {
            inside = heading == Some(title);
        } else if inside
            && let Some(entry) = line.strip_prefix("- ")
            && let Some(name) = entry.split('`').nth(1)
        {
            names.insert(name.to_owned());
        }
    }
    names
}

/// The modules `source` declares, `tests` left out.
fn declared(source: &str) -> BTreeSet<String> {
    source
        .lines()
        .filter_map(|line| line.trim().strip_prefix("mod ")?.strip_suffix(';'))
        .filter(|name| *name != "tests")
        .map(str::to_owned)
        .collect()
}

/// The names that only one of the module doc and the `mod` lines has.
fn differences(source: &str, heading: Option<&str>) -> Vec<String> {
    documented(source, heading)
        .symmetric_difference(&declared(source))
        .cloned()
        .collect()
}

#[test]
fn the_module_doc_names_the_modules_of_the_folder() {
    let sample = "//! # Where
//!
//! - [`a`]: one.
//! - [`extra`]: too many.

mod a;
mod missing;
mod tests;
";
    assert_eq!(differences(sample, Some("Where")), ["extra", "missing"]);

    let folder = include_str!("../src/gui/editor/variants/mod.rs");
    let none: [&str; 0] = [];
    assert_eq!(differences(folder, Some("Where things live")), none);
    let tests = include_str!("../src/gui/editor/variants/tests.rs");
    assert_eq!(differences(tests, None), none);
}

#[test]
fn every_action_that_waits_locks_the_page() {
    let actions = "src/gui/editor/variants/actions.rs";
    let trial = "src/gui/editor/variants/trial_save.rs";
    let comparing = "src/gui/editor/variants/comparing.rs";
    for (path, signature, lock) in [
        (actions, "fn save(", "start_operation("),
        (actions, "fn rename(", "start_operation("),
        (actions, "fn change_note(", "start_operation("),
        (actions, "fn remove(", "start_operation("),
        (actions, "fn open_variant(", "start_operation("),
        (trial, "fn save_design(", "set_busy(ui, "),
        (comparing, "fn compare(", "set_busy(ui, "),
    ] {
        let text = block(path, signature);
        let locked = text
            .find(lock)
            .unwrap_or_else(|| panic!("`{signature}` does not lock the page"));
        for job in ["run_in_background(", "vault_desk::"] {
            assert!(
                text.find(job).is_none_or(|at| locked < at),
                "`{signature}` locks after `{job}`"
            );
        }
    }
}

/// The text of the first call `name` in `code`, from its name up to the matching `)`.
///
/// `None` when the call is not there or has no end.
fn call<'a>(code: &'a str, name: &str) -> Option<&'a str> {
    let from = &code[code.find(name)?..];
    let mut depth = 0_usize;
    for (at, ch) in from.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return Some(&from[..=at]);
                }
            }
            _ => {}
        }
    }
    None
}

/// The text of a call ends at its own bracket.
#[test]
fn a_call_without_an_end_is_an_error() {
    for (code, expected) in [
        (
            "m::setup(a, f(b), c); variants();",
            Some("setup(a, f(b), c)"),
        ),
        ("m::setup(a, f(b", None),
        ("other();", None),
    ] {
        assert_eq!(call(code, "setup("), expected, "{code}");
    }
    let editor = flat_code("src/gui/editor/mod.rs");
    for wiring in ["setup_trials(", "setup_explore("] {
        assert!(
            call(&editor, wiring).is_some_and(|text| text.contains("variants")),
            "{wiring}"
        );
    }
}

/// The Trials view and the Paths view are given the window's handle when
/// they are wired, keep it in their own state and hand it to `save_design`.
#[test]
fn the_views_that_save_variants_carry_their_windows_handle() {
    let trials = flat_code("src/gui/editor/trials/actions.rs");
    let paths = flat_code("src/gui/editor/explore/apply.rs");
    assert!(
        trials.contains("&deps.variants,"),
        "Trials passes its handle"
    );
    assert!(
        paths.contains("save_design(ui, &deps.variants,"),
        "Paths passes its handle"
    );
    let editor = flat_code("src/gui/editor/mod.rs");
    for wiring in ["setup_trials(", "setup_explore("] {
        let wired = call(&editor, wiring)
            .unwrap_or_else(|| panic!("src/gui/editor/mod.rs: the call {wiring} has no end"));
        assert!(
            wired.contains("variants"),
            "{wiring} is given the variants handle"
        );
    }
}

/// The editor's guide and manipulation state are owned by the registry.
#[test]
fn the_editor_modules_declare_their_state_with_the_registry() {
    for path in ["src/gui/editor/guide/runtime.rs", "src/gui/editor/manipulate/mod.rs"] {
        let source = source(path);
        assert!(source.code().contains("window_local!"), "{path}");
        assert!(!source.code().contains("thread_local!"), "{path}");
    }
}
