//! The helpers of the tests of Trials and of the Tune view stand once, and no test of the two
//! waits for a worker without a limit. The Tune view never guesses a typed text from its angle
//! box, and ticks a tier only through the shared rule. One property says that Tune is the
//! chosen view, and the view has no Simple form.

use pleochroma_cut_test_support::app_source::{parts, source, sources};
use pleochroma_rules::{SlintTree, SourceText};
use std::{ffi::OsStr, path::Path};

/// The one file that holds the shared helpers.
const SHARED: &str = "test_support.rs";

/// Whether `path` is a file of tests: `tests.rs`, `*_tests.rs`, a part of such a module in its
/// folder, or the shared helpers.
fn is_test_file(path: &Path) -> bool {
    let tests = |stem: &str| stem == "tests" || stem.ends_with("_tests");
    let named = |part: Option<&OsStr>| part.and_then(OsStr::to_str).is_some_and(tests);
    named(path.file_stem())
        || named(path.parent().and_then(Path::file_name))
        || path.file_name().is_some_and(|name| name == SHARED)
}

/// Every test file below the folder `dir`.
fn test_files(dir: &str) -> Vec<SourceText> {
    sources(dir, "rs")
        .into_iter()
        .filter(|file| is_test_file(Path::new(file.path())))
        .collect()
}

/// The files of `files` that hold `needle`, once for every occurrence.
fn occurrences<'a>(files: &'a [SourceText], needle: &str) -> Vec<&'a str> {
    files
        .iter()
        .flat_map(|file| std::iter::repeat_n(file.path(), file.text().matches(needle).count()))
        .collect()
}

/// How often `source` reads the angle box outside `saved_angle`, which hands the box's text to
/// the typed-text store while the editor is held.
fn box_reads(source: &SourceText) -> usize {
    let reads = |text: &str| text.matches("get_angle_text(").count();
    let allowed = crate::settle::body(source, "fn saved_angle(").map_or(0, |body| reads(&body));
    reads(&source.code()).saturating_sub(allowed)
}

#[test]
fn the_tune_panel_never_reads_the_box() {
    let found: Vec<String> = sources("src/gui/editor/tune_panel", "rs")
        .iter()
        .filter(|source| box_reads(source) > 0)
        .map(|source| source.path().to_string())
        .collect();
    assert_eq!(found, Vec::<String>::new());

    let sample = |text: &str| SourceText::new("sample.rs", text).expect("a source file");
    assert_eq!(box_reads(&sample("fn accept() { model.get_angle_text(); }")), 1);
    assert_eq!(box_reads(&sample("// model.get_angle_text()\nfn accept() {}")), 0);
}

/// Whether `accept` asks if a trial can be recorded as its first step and settles right after:
/// a refused Accept leaves the typed angle where it is.
fn asks_the_trials_first(accept: &str) -> bool {
    let body = pleochroma_rules::flat(accept);
    let Some((_, body)) = body.split_once('{') else {
        return false;
    };
    body.trim_start()
        .strip_prefix("if !trials::can_record() {")
        .and_then(|rest| rest.split_once('}'))
        .is_some_and(|(refusal, rest)| {
            refusal.contains("return false;")
                && rest
                    .trim_start()
                    .starts_with("if !crate::gui::editor::drain_pending_edits(ui)")
        })
}

#[test]
fn accept_asks_the_trials_before_it_settles() {
    const ASK: &str = "if !trials::can_record() { return false; }";
    const SETTLE: &str = "if !crate::gui::editor::drain_pending_edits(ui) { return false; }";
    let accept = |steps: &str| format!("fn accept() -> bool {{ {steps} true }}");
    assert!(asks_the_trials_first(&accept(&format!("{ASK} {SETTLE}"))));
    for wrong in [
        format!("{SETTLE} {ASK}"),
        SETTLE.to_owned(),
        format!("{ASK} let picked = picked_now(ui, deps); {SETTLE}"),
        format!("if !trials::can_record() {{ }} {SETTLE}"),
    ] {
        assert!(!asks_the_trials_first(&accept(&wrong)), "{wrong}");
    }
}

#[test]
fn the_desktop_ticks_through_the_one_rule() {
    let actions = source("src/gui/editor/tune_panel/actions.rs");
    let accept = crate::settle::body(&actions, "fn accept(").expect("accept is there");
    for needle in ["tune_view::accept(", "record_trial("] {
        assert!(accept.contains(needle), "accept does not call {needle}");
    }
    for needle in [".extend(", "record_after_apply("] {
        assert!(!accept.contains(needle), "accept calls {needle}");
    }
    assert!(asks_the_trials_first(&accept), "accept enters the typed angle before it asks");
    let revert =
        crate::settle::body(&actions, "fn revert_with_acceptance(").expect("the revert is there");
    assert!(revert.contains("accepted.extend("));
    assert_eq!(actions.code().matches("accepted.extend(").count(), 1);
}

/// Whether `code` reads `TuneModel.active`; an assignment to it is no read.
fn reads_active(code: &str) -> bool {
    code.match_indices("TuneModel.active").any(|(at, form)| {
        let rest = code[at + form.len()..].trim_start();
        !rest.starts_with('=') || rest.starts_with("==")
    })
}

/// Whether a `TuneTab` of `source` stands under `if TuneModel.chosen`.
fn tune_tab_follows_chosen(source: &SourceText) -> bool {
    let tree = SlintTree::new(source);
    (0..tree.blocks().len()).any(|id| {
        tree.blocks()[id].kind == "TuneTab"
            && tree.condition(id).as_deref() == Some("TuneModel.chosen")
    })
}

#[test]
fn the_view_and_its_hub_ask_the_same_question() {
    let tab = parts("ui/components/editor_inspector/optimize_tab.slint");
    assert!(tab.iter().any(tune_tab_follows_chosen));

    let readers: Vec<String> = sources("ui", "slint")
        .iter()
        .filter(|found| !found.path().to_string().ends_with("models/tune.slint"))
        .filter(|found| reads_active(&found.code()))
        .map(|found| found.path().to_string())
        .collect();
    assert_eq!(readers, Vec::<String>::new());

    let hub: Vec<String> = sources("src/gui/editor/tune_panel", "rs")
        .iter()
        .filter(|found| found.code().contains("get_active("))
        .map(|found| found.path().to_string())
        .collect();
    assert_eq!(hub, Vec::<String>::new());

    assert!(reads_active("if TuneModel.active && x: TuneTab { }"));
    assert!(reads_active("on: TuneModel.active == true;"));
    assert!(!reads_active("picked => { TuneModel.active = true; }"));
}

/// Whether a property declaration of `code` is called `name`.
fn declares(code: &str, name: &str) -> bool {
    code.split([';', '{', '}']).any(|statement| {
        statement.contains("property")
            && statement
                .split(|ch: char| !ch.is_alphanumeric() && ch != '_')
                .any(|word| word == name)
    })
}

#[test]
fn the_tune_view_has_no_simple_form() {
    let model = source("ui/models/tune.slint").code();
    for name in ["advanced", "hidden_in_use"] {
        assert!(!declares(&model, name), "tune.slint declares {name}");
    }
    let view = source("ui/components/editor_inspector/tune_tab.slint").code();
    for needle in ["shows_advanced", "root.advanced"] {
        assert!(!view.contains(needle), "tune_tab.slint holds {needle}");
    }
    let hub: Vec<String> = sources("src/gui/editor/tune_panel", "rs")
        .iter()
        .filter(|found| found.code().contains("settings_in_use"))
        .map(|found| found.path().to_string())
        .collect();
    assert_eq!(hub, Vec::<String>::new());

    assert!(declares("in-out property <bool> advanced: false;", "advanced"));
}

#[test]
fn the_shared_helpers_stand_once() {
    let mut files = test_files("src/gui/editor/trials");
    files.extend(test_files("src/gui/editor/tune_panel"));
    assert!(files.len() >= 8, "the scan found {} files", files.len());
    for needle in ["score_design(", "CustomMaterialParams {"] {
        let holding = occurrences(&files, needle);
        assert!(
            matches!(holding.as_slice(), [path] if Path::new(path).ends_with(SHARED)),
            "{needle} stands in {holding:?}, expected {SHARED} once"
        );
    }
    let open = occurrences(&files, "Poll::Running { .. } => std::thread::yield_now()");
    assert!(open.is_empty(), "a wait without a limit in {open:?}");
}
