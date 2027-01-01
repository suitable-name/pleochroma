//! Source checks of the browser's History tools: the Baseline store and the places that set
//! it, and the trials store and the places that record and clear them, the same places the
//! desktop does.
//!
//! Reads the web app's sources next to this crate; a packaged copy without them skips.

mod common;

/// The body of the method starting at `signature` in `source`: from the signature to the next
/// method (`pub fn` at method indentation) or the end of the file.
fn body_of<'a>(source: &'a str, signature: &str) -> &'a str {
    let start = source
        .find(signature)
        .unwrap_or_else(|| panic!("`{signature}` exists"));
    let rest = &source[start..];
    let end = rest[1..]
        .find("\n    pub fn ")
        .map_or(rest.len(), |at| at + 1);
    &rest[..end]
}

/// The Baseline is installed where the desktop installs it: a design opening (`replace_design`),
/// an Optimize apply and a Retarget apply, and only the Baseline store raises the snapshot
/// event and owns its compare summary.
#[test]
fn the_baseline_is_set_where_the_desktop_sets_it() {
    let Some(app) = common::web_app() else {
        return;
    };
    let state =
        std::fs::read_to_string(app.join("src/app/state.rs")).expect("the app state source");
    let replace = body_of(&state, "pub fn replace_design(");
    assert!(
        replace.contains("baseline::install_opened"),
        "replace_design must install the opened design as the Baseline"
    );
    let optimize = common::sources(&app, "src/editor/optimize", "rs");
    assert!(
        optimize
            .iter()
            .any(|(_, text)| text.contains("Origin::Optimize")),
        "an Optimize apply must install its result as the Baseline"
    );
    let retarget = common::sources(&app, "src/editor/retarget", "rs");
    assert!(
        retarget
            .iter()
            .any(|(_, text)| text.contains("Origin::Retarget")),
        "a Retarget apply must install its result as the Baseline"
    );
    let sources = common::sources(&app, "src", "rs");
    let mut raises = 0;
    for (name, text) in &sources {
        if text.contains("SNAPSHOT_TAKEN") {
            assert!(
                name.starts_with("src/editor/baseline/"),
                "{name} raises SNAPSHOT_TAKEN outside the Baseline store"
            );
            raises += 1;
        }
    }
    assert!(raises > 0, "no source raises SNAPSHOT_TAKEN");
    let baseline = common::sources(&app, "src/editor/baseline", "rs");
    for (name, text) in &baseline {
        assert!(
            !text.contains("fn summary"),
            "{name} keeps its own summary instead of `compare_summary`"
        );
    }
}

/// Edit as Text raises its comparison event only from its own module, and the module is
/// declared and wired into the editor.
#[test]
fn edit_as_text_raises_the_diff_event_in_its_module() {
    let Some(app) = common::web_app() else {
        return;
    };
    let sources = common::sources(&app, "src", "rs");
    let mut raises = 0;
    for (name, text) in &sources {
        if text.contains("RAW_TEXT_DIFF_SHOWN") {
            assert_eq!(
                name, "src/editor/raw_text.rs",
                "{name} raises RAW_TEXT_DIFF_SHOWN outside the Edit as Text module"
            );
            raises += 1;
        }
    }
    assert!(raises > 0, "no source raises RAW_TEXT_DIFF_SHOWN");
    let module = sources
        .iter()
        .find(|(name, _)| name == "src/editor/raw_text.rs")
        .map(|(_, text)| text.as_str())
        .expect("the Edit as Text module src/editor/raw_text.rs exists");
    assert!(
        module.contains("raise(ctx, RAW_TEXT_DIFF_SHOWN)"),
        "raw_text.rs does not raise RAW_TEXT_DIFF_SHOWN when a comparison is shown"
    );
    let editor = sources
        .iter()
        .find(|(name, _)| name == "src/editor/mod.rs")
        .map(|(_, text)| text.as_str())
        .expect("src/editor/mod.rs exists");
    assert!(
        editor.contains("pub mod raw_text;"),
        "src/editor/mod.rs does not declare the raw_text module"
    );
    assert!(
        editor.contains("raw_text::wire(ui, ctx);"),
        "src/editor/mod.rs does not wire the Edit as Text dialog"
    );
}

/// The browser records trials where the desktop records them: it clears them when another
/// design opens (`replace_design`), records the design before and the candidate applied on an
/// Optimize apply, and records the design before on a Retarget apply.
#[test]
fn the_browser_records_trials_where_the_desktop_does() {
    let Some(app) = common::web_app() else {
        return;
    };
    let state =
        std::fs::read_to_string(app.join("src/app/state.rs")).expect("the app state source");
    let replace = body_of(&state, "pub fn replace_design(");
    assert!(
        replace.contains("trials::clear"),
        "replace_design must clear the trials of the design before"
    );
    let optimize = common::sources(&app, "src/editor/optimize", "rs");
    for needle in [
        "TrialOrigin::BeforeOptimize",
        "TrialOrigin::OptimizeCandidate",
    ] {
        assert!(
            optimize.iter().any(|(_, text)| text.contains(needle)),
            "an Optimize apply must record `{needle}`"
        );
    }
    let retarget = common::sources(&app, "src/editor/retarget", "rs");
    assert!(
        retarget
            .iter()
            .any(|(_, text)| text.contains("TrialOrigin::BeforeRetarget")),
        "a Retarget apply must record the design before it as a trial"
    );
}

/// Nothing in the browser's compare module commits an edit itself: "Keep After" goes through
/// the originating feature's Apply handler (the page tests of `compare_keep` drive that).
#[test]
fn keep_after_goes_through_the_apply_handler() {
    let Some(app) = common::web_app() else {
        return;
    };
    let compare = common::sources(&app, "src/editor/compare", "rs");
    for (name, text) in &compare {
        assert!(
            !text.contains("try_apply"),
            "{name} commits an edit through `try_apply` instead of the feature's Apply handler"
        );
    }
}

/// Variants are saved through the browser library's `save_variant` only in the Variants
/// module, and the Variants events are raised only there, where the desktop saves and
/// compares variants.
#[test]
fn variants_are_saved_and_compared_where_the_desktop_does_it() {
    let Some(app) = common::web_app() else {
        return;
    };
    let sources = common::sources(&app, "src", "rs");
    let mut raises = [0usize; 2];
    for (name, text) in &sources {
        for (index, event) in ["VARIANT_SAVED", "VARIANTS_COMPARED"]
            .into_iter()
            .enumerate()
        {
            if text.contains(event) {
                assert!(
                    name.starts_with("src/editor/variants/"),
                    "{name} raises {event} outside the Variants module"
                );
                raises[index] += 1;
            }
        }
        assert!(
            !text.contains("library::save_variant(") || name.starts_with("src/editor/variants/"),
            "{name} calls the library's save_variant outside the Variants module"
        );
    }
    assert!(raises[0] > 0, "no source raises VARIANT_SAVED");
    assert!(raises[1] > 0, "no source raises VARIANTS_COMPARED");
}

/// The browser keeps a trial three ways, as the desktop does: the Trials view's Keep as Trial
/// button, the flag on the current Steps row, and the Ctrl+Shift+K shortcut as the key arm of
/// `app.slint` that tests "k"/"K" with Control (or Meta) and Shift. That arm is gated on a
/// design being open, no text field focused, the guide's history lock, the Advanced interface
/// and no dialog open. The trial events are raised only in the trials module.
#[test]
fn keep_as_trial_has_the_desktops_three_ways_in() {
    let Some(app) = common::web_app() else {
        return;
    };
    for file in [
        "ui/editor/trials_view.slint",
        "ui/editor/inspector_history.slint",
    ] {
        let text = std::fs::read_to_string(app.join(file))
            .unwrap_or_else(|error| panic!("{file}: {error}"));
        assert!(
            text.contains("TrialsModel.keep-trial()"),
            "{file} does not call TrialsModel.keep-trial()"
        );
    }
    let app_slint = std::fs::read_to_string(app.join("ui/app.slint")).expect("app.slint");
    let arm = app_slint
        .split("else if (event.modifiers.control || event.modifiers.meta) && event.modifiers.shift")
        .skip(1)
        .find(|arm| arm.contains("(event.text == \"k\" || event.text == \"K\")"))
        .expect("app.slint has no Ctrl+Shift+K key arm");
    let arm = arm.split("} else if").next().unwrap_or(arm);
    for expected in [
        "AppModel.has-design",
        "!AppModel.text-focus",
        "GuideModel.allows-history()",
        "GuideModel.shows-advanced()",
        "!root.dialog-open",
        "TrialsModel.keep-trial()",
    ] {
        assert!(
            arm.contains(expected),
            "the Ctrl+Shift+K key arm of app.slint lacks `{expected}`: {arm}"
        );
    }
    let sources = common::sources(&app, "src", "rs");
    let mut raises = [0usize; 2];
    for (name, text) in &sources {
        for (index, event) in ["TRIAL_KEPT", "TRIAL_RESTORED"].into_iter().enumerate() {
            if text.contains(event) {
                assert!(
                    name.starts_with("src/editor/trials/"),
                    "{name} raises {event} outside the trials module"
                );
                raises[index] += 1;
            }
        }
    }
    assert!(raises[0] > 0, "no source raises TRIAL_KEPT");
    assert!(raises[1] > 0, "no source raises TRIAL_RESTORED");
}
