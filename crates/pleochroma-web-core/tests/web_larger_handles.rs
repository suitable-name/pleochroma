//! Pins the browser's Larger Handles switch to the desktop's words and the sources that
//! store, apply and report it.
//!
//! The page is wasm32-only, so its dialog, model and callbacks are checked as text here; the
//! stored choice is tested natively in `src/settings/tests_preferences.rs` and the guide's
//! reading of it in `src/guide_judge/tests.rs`. The tests skip when the web app is not next
//! to this crate.

mod common;

use common::{sources, web_app};
use std::{fs, path::Path};

/// `text` with every run of whitespace folded to one space.
fn folded(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The text of `relative`, which `all` must contain.
fn source_of<'a>(all: &'a [(String, String)], relative: &str) -> &'a str {
    all.iter().find(|(path, _)| path == relative).map_or_else(
        || panic!("the web app has no {relative}"),
        |(_, text)| text.as_str(),
    )
}

/// The Larger Handles switch is the desktop's switch word for word, first under Direct
/// Manipulation, and it writes its own model property before raising its callback.
#[test]
fn the_larger_handles_switch_uses_the_desktop_words() {
    let Some(app) = web_app() else {
        return;
    };
    let desktop = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../apps/pleochroma-cut/ui/components/preferences_dialog.slint");
    let desktop_text = fs::read_to_string(&desktop).expect("the desktop is beside this crate");
    let slint = sources(&app, "ui", "slint");
    let dialog = source_of(&slint, "ui/components/preferences_dialog.slint");
    for word in [
        "Larger Handles",
        "Bigger drag handles, for touch screens and pens.",
        "Make the drag handles on the 3D stone and their hit areas larger, so they are easy to grab with a finger or a pen.",
    ] {
        assert!(
            desktop_text.contains(word),
            "the desktop dialog lacks {word:?}"
        );
        assert!(dialog.contains(word), "the browser dialog lacks {word:?}");
    }
    let flat = folded(dialog);
    assert!(
        flat.contains("checked: PreferencesModel.large-handles;"),
        "the switch does not show PreferencesModel.large-handles"
    );
    assert!(
        flat.contains(
            "PreferencesModel.large-handles = on; PreferencesModel.large-handles-changed(on);"
        ),
        "the switch does not write its state and raise large-handles-changed"
    );
    let direct = dialog
        .find("SectionHeading { text: \"Direct Manipulation\"; }")
        .expect("the Preferences dialog lacks the Direct Manipulation section");
    let larger = dialog
        .find("title: \"Larger Handles\";")
        .expect("Direct Manipulation lacks the Larger Handles switch");
    let snap = dialog
        .find("title: \"Snap Angle and Depth When Dragging\";")
        .expect("Direct Manipulation lacks the Snap switch");
    assert!(
        direct < larger && larger < snap,
        "Larger Handles is not the first switch under Direct Manipulation"
    );
    let model = source_of(&slint, "ui/models/preferences_model.slint");
    assert!(
        model.contains("in-out property <bool> large-handles: false;"),
        "PreferencesModel lacks large-handles"
    );
    assert!(
        model.contains("callback large-handles-changed(bool);"),
        "PreferencesModel lacks large-handles-changed"
    );
}

/// The stored Larger Handles choice is applied at start-up and every change is stored and saved.
///
/// A change also applies at once to `ManipulateModel.handle-scale` and redraws; the guide
/// reports it through `UiFacts.larger_handles`.
#[test]
fn the_larger_handles_choice_is_restored_and_stored_on_every_toggle() {
    let Some(app) = web_app() else {
        return;
    };
    let rust = sources(&app, "src", "rs");
    let wire = folded(source_of(&rust, "src/editor/preferences.rs"));
    assert!(
        wire.contains("set_handle_scale(handle_scale(preferences.large_handles))"),
        "editor/preferences.rs does not apply the stored Larger Handles scale at start-up"
    );
    assert!(
        wire.contains("set_large_handles(preferences.large_handles)"),
        "editor/preferences.rs does not restore PreferencesModel.large-handles at start-up"
    );
    let toggle = wire
        .split_once("on_large_handles_changed")
        .map(|(_, rest)| rest)
        .expect("editor/preferences.rs does not handle large-handles-changed");
    for token in [
        "preferences.large_handles = on;",
        "set_large_handles(on)",
        "set_handle_scale(handle_scale(on))",
        "persist::schedule_save(&c)",
        "crate::views::request_refresh(&c)",
    ] {
        assert!(
            toggle.contains(token),
            "the Larger Handles switch handler lacks {token:?}"
        );
    }
    let guide = folded(source_of(&rust, "src/editor/guide.rs"));
    assert!(
        guide.contains("PreferencesModel>().get_large_handles()")
            && guide.contains("larger_handles: Some(large_handles)"),
        "ui_facts does not report Larger Handles"
    );
}

/// The User Guide's Solid tab section and the README say what Larger Handles does.
#[test]
fn the_user_guide_and_readme_describe_larger_handles() {
    let Some(app) = web_app() else {
        return;
    };
    let sentence = "With Larger Handles on (Preferences), the handles are bigger and the line under the toolbar says what each one does.";
    let slint = sources(&app, "ui", "slint");
    let guide = source_of(&slint, "ui/components/user_guide_dialog.slint");
    assert!(
        folded(guide).contains(sentence),
        "the User Guide's Solid tab section lacks the Larger Handles sentence"
    );
    let readme = fs::read_to_string(app.join("README.md")).expect("the web README");
    assert!(
        folded(&readme).contains(sentence),
        "the README lacks the Larger Handles sentence"
    );
}
