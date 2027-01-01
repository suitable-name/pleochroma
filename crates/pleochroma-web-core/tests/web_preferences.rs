//! Pins the browser's Preferences dialog to the sources that draw it and store its choices.
//!
//! The page is wasm32-only, so its dialog and callbacks are checked as text here; the stored
//! values behind them are tested natively in `src/settings/tests_preferences.rs`. The tests
//! skip when the web app is not next to this crate.

mod common;
mod parked_guards;

use common::{sources, web_app};
use pleochroma_web_core::palette::WEB_COMMANDS;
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

#[test]
fn the_preferences_dialog_opens_from_the_edit_menu_and_ctrl_comma() {
    let Some(app) = web_app() else {
        return;
    };
    let slint = sources(&app, "ui", "slint");
    let app_slint = source_of(&slint, "ui/app.slint");
    let flat = folded(app_slint);
    let menu_item = "title: \"Preferences... (Ctrl+,)\"; enabled: GuideModel.allows-advanced(); activated => { PreferencesModel.dialog-open = true; }";
    assert!(
        flat.contains(menu_item),
        "the Edit menu lacks the Preferences item, enabled by GuideModel.allows-advanced()"
    );
    let shortcut = "(event.modifiers.control || event.modifiers.meta) && !event.modifiers.shift && event.text == \",\" {";
    assert!(
        flat.contains(shortcut),
        "Ctrl+, has no shortcut arm in app.slint"
    );
    assert!(
        flat.contains("if GuideModel.allows-advanced() { PreferencesModel.dialog-open = true; } return accept;"),
        "Ctrl+, does not open the Preferences dialog, gated by GuideModel.allows-advanced()"
    );
    assert!(
        flat.contains("ConfirmModel.open || PreferencesModel.dialog-open;"),
        "the Preferences dialog is not part of dialog-open"
    );
    let mount = "if PreferencesModel.dialog-open: PreferencesDialog { x: 0; y: 0; width: root.width; height: root.height; }";
    assert!(
        flat.contains(mount),
        "app.slint does not mount PreferencesDialog"
    );
    assert!(
        flat.contains("export { PreferencesModel }"),
        "PreferencesModel is not exported from app.slint"
    );
    let tutorial = flat
        .find("if TutorialsModel.browser-open: TutorialBrowser")
        .expect("the TutorialBrowser mount");
    let preferences = flat
        .find("if PreferencesModel.dialog-open: PreferencesDialog")
        .expect("the Preferences mount");
    let startup = flat
        .find("if RenderModel.startup-active && !RenderModel.startup-hidden: StartupOverlay")
        .expect("the StartupOverlay mount");
    assert!(
        tutorial < preferences && preferences < startup,
        "the Preferences dialog sits after the TutorialBrowser and before the StartupOverlay"
    );
}

#[test]
fn every_close_route_raises_preferences_closed() {
    let Some(app) = web_app() else {
        return;
    };
    let slint = sources(&app, "ui", "slint");
    let dialog = source_of(&slint, "ui/components/preferences_dialog.slint");
    let flat = folded(dialog);
    assert_eq!(
        flat.matches("dialog-open = false").count(),
        1,
        "the dialog must clear dialog-open in close() only"
    );
    let close = "function close() { PreferencesModel.dialog-open = false; GuideModel.event(\"preferences_closed\"); }";
    assert!(
        flat.contains(close),
        "close() must clear dialog-open and raise preferences_closed"
    );
    assert_eq!(
        flat.matches("close();").count(),
        3,
        "Done, the backdrop and Escape each call close()"
    );
    assert!(
        flat.contains("if event.text == Key.Escape { close(); return accept; }"),
        "Escape must call close()"
    );
}

#[test]
fn the_snap_switch_is_the_snap_pill() {
    let Some(app) = web_app() else {
        return;
    };
    let slint = sources(&app, "ui", "slint");
    let dialog = source_of(&slint, "ui/components/preferences_dialog.slint");
    let flat = folded(dialog);
    assert!(
        flat.contains("title: \"Snap Angle and Depth When Dragging\";"),
        "the dialog has no Snap switch"
    );
    assert!(
        flat.contains("checked: !ManipulateModel.snap-off;"),
        "the switch does not show the Snap pill's state"
    );
    assert!(
        flat.contains("ManipulateModel.snap-off = !on; ManipulateModel.snap-toggled();"),
        "the switch does not write the Snap pill's state and raise its callback"
    );
    assert!(
        !dialog.contains("property <bool> snap"),
        "the dialog declares a second snap state instead of sharing ManipulateModel.snap-off"
    );
    let model = source_of(&slint, "ui/components/manipulate_model.slint");
    assert!(
        model.contains("in-out property <bool> snap-off: false;"),
        "ManipulateModel has no snap-off property"
    );
}

/// The browser's Advanced note says the same sentence as the desktop's.
#[test]
fn the_advanced_note_uses_the_desktop_sentence() {
    let Some(app) = web_app() else {
        return;
    };
    let desktop = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../apps/pleochroma-cut/ui/components/advanced_note.slint");
    let desktop_text = fs::read_to_string(&desktop).expect("the desktop is beside this crate");
    let sentence = "Some advanced settings are in use. Switch to Advanced to see them.";
    assert!(
        desktop_text.contains(sentence),
        "the desktop Advanced note no longer says {sentence:?}"
    );
    let slint = sources(&app, "ui", "slint");
    let note = source_of(&slint, "ui/components/advanced_note.slint");
    assert!(
        note.contains(sentence),
        "the browser Advanced note does not say the desktop's sentence"
    );
    assert!(
        folded(note).contains("font-size: 9px; color: Theme.text-muted;"),
        "the browser Advanced note text is not 9 px muted"
    );
}

#[test]
fn the_browser_preferences_use_the_desktop_words() {
    let Some(app) = web_app() else {
        return;
    };
    let desktop = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../apps/pleochroma-cut/ui/components/preferences_dialog.slint");
    let desktop_text = fs::read_to_string(&desktop).expect("the desktop is beside this crate");
    let slint = sources(&app, "ui", "slint");
    let dialog = source_of(&slint, "ui/components/preferences_dialog.slint");
    for word in [
        "Preferences",
        "Direct Manipulation",
        "Snap Angle and Depth When Dragging",
        "Done",
        "Close the preferences. Every choice is already saved.",
    ] {
        assert!(
            desktop_text.contains(word),
            "the desktop dialog lacks {word:?}"
        );
        assert!(dialog.contains(word), "the browser dialog lacks {word:?}");
    }
    let hint = "Snap the angle and depth handles while you drag them: 0.1 degree and 0.01 of depth, finer while you hold Shift, freely when this is off. The index handle always moves in whole teeth. It is the same switch as Snap in the Solid view.";
    assert!(desktop_text.contains(hint), "the desktop snap hint changed");
    assert!(
        dialog.contains(hint),
        "the browser snap hint is not the desktop's"
    );
    assert!(
        !desktop_text.contains("index-gear") && !dialog.contains("index-gear"),
        "a text still speaks of index-gear steps"
    );
}

/// The High Contrast switch is the desktop's switch word for word: the same title, detail
/// and hint, and it shows `PreferencesModel.high-contrast`.
#[test]
fn the_high_contrast_switch_uses_the_desktop_words() {
    let Some(app) = web_app() else {
        return;
    };
    let desktop = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../apps/pleochroma-cut/ui/components/preferences_dialog.slint");
    let desktop_text = fs::read_to_string(&desktop).expect("the desktop is beside this crate");
    let slint = sources(&app, "ui", "slint");
    let dialog = source_of(&slint, "ui/components/preferences_dialog.slint");
    for word in [
        "title: \"High Contrast\";",
        "detail: \"Near-black surfaces, white text and bright accents.\";",
        "hint: \"Draw the program with near-black surfaces, white text and bright accents, for easier reading. It takes effect at once. The standard controls keep their own subtle borders.\";",
    ] {
        assert!(
            desktop_text.contains(word),
            "the desktop dialog lacks {word:?}"
        );
        assert!(
            dialog.contains(word),
            "the browser dialog lacks the desktop's {word:?}"
        );
    }
    assert!(
        folded(dialog).contains("checked: PreferencesModel.high-contrast;"),
        "the High Contrast switch does not show PreferencesModel.high-contrast"
    );
}

#[test]
fn the_shortcut_list_and_the_docs_name_the_preferences_dialog() {
    let Some(app) = web_app() else {
        return;
    };
    let slint = sources(&app, "ui", "slint");
    let overlay = source_of(&slint, "ui/components/shortcut_overlay.slint");
    let flat = folded(overlay);
    assert!(
        flat.contains("{ group: \"Anywhere\", keys: \"Ctrl+,\", action: \"Preferences\" }"),
        "the shortcut list lacks Ctrl+, Preferences"
    );
    let sentence = "Preferences... (Ctrl+,) in the Edit menu holds the choices for the whole page; they are kept in this browser.";
    let guide = source_of(&slint, "ui/components/user_guide_dialog.slint");
    assert!(
        folded(guide).contains(sentence),
        "the User Guide does not describe the Preferences dialog"
    );
    let readme = fs::read_to_string(app.join("README.md")).expect("the web README");
    assert!(
        folded(&readme).contains(sentence),
        "the README does not describe the Preferences dialog"
    );
}

#[test]
fn the_preferences_model_imports_nothing() {
    let Some(app) = web_app() else {
        return;
    };
    let slint = sources(&app, "ui", "slint");
    let model = source_of(&slint, "ui/models/preferences_model.slint");
    assert!(
        !model
            .lines()
            .any(|line| line.trim_start().starts_with("import")),
        "preferences_model.slint must import nothing"
    );
    assert!(
        model.contains("export global PreferencesModel"),
        "preferences_model.slint does not export PreferencesModel"
    );
    assert!(
        folded(model).contains("in-out property <bool> dialog-open: false;"),
        "PreferencesModel lacks dialog-open"
    );
}

#[test]
fn the_snap_choice_is_restored_at_start_up_and_stored_on_every_toggle() {
    let Some(app) = web_app() else {
        return;
    };
    let rust = sources(&app, "src", "rs");
    let wire = source_of(&rust, "src/editor/preferences.rs");
    assert!(
        wire.contains("ManipulateModel")
            && wire.contains("set_snap_off")
            && wire.contains("preferences.snap_off"),
        "editor/preferences.rs does not apply the stored Snap choice"
    );
    let editor = source_of(&rust, "src/editor/mod.rs");
    assert!(
        editor.contains("preferences::wire(ui, ctx);"),
        "editor/mod.rs does not wire the stored Preferences"
    );
    let persist = source_of(&rust, "src/app/persist.rs");
    assert!(
        persist.contains("pub fn restore_preferences() -> WebPreferences"),
        "persist.rs has no restore_preferences"
    );
    assert!(
        persist.contains("preferences: app.preferences.clone(),"),
        "save_now drops the Preferences from the payload"
    );
    let startup = source_of(&rust, "src/app/mod.rs");
    assert!(
        startup.contains("web_app.preferences = persist::restore_preferences();"),
        "the app does not restore the Preferences at start-up"
    );
    let place = source_of(&rust, "src/views/manip/place.rs");
    assert!(
        place.contains("preferences.snap_off ="),
        "snap-toggled does not store the Snap choice"
    );
    assert!(
        place.contains("persist::schedule_save("),
        "snap-toggled does not save the Snap choice"
    );
}

#[test]
fn the_switch_is_in_the_header_and_in_the_preferences() {
    let Some(app) = web_app() else {
        return;
    };
    let slint = sources(&app, "ui", "slint");
    let header = source_of(&slint, "ui/components/header.slint");
    assert!(
        header.contains("import { ModeSwitch } from \"mode_switch.slint\";"),
        "the header does not import ModeSwitch"
    );
    let after_title =
        "vertical-alignment: center; } VerticalLayout { alignment: center; ModeSwitch {} }";
    assert_eq!(
        folded(header).matches(after_title).count(),
        2,
        "the header puts ModeSwitch right after the \"Pleochroma Web\" title in both layouts"
    );
    let switch = source_of(&slint, "ui/components/mode_switch.slint");
    for token in [
        "\"mode_switch\"",
        "GuideModel.allows-advanced()",
        "Simple Interface",
        "Advanced Interface",
    ] {
        assert!(switch.contains(token), "mode_switch.slint lacks {token:?}");
    }
    let dialog = source_of(&slint, "ui/components/preferences_dialog.slint");
    assert_eq!(
        dialog
            .matches("PreferencesModel.simple-mode-picked(")
            .count(),
        2,
        "the Interface section's Simple and Advanced choices each call simple-mode-picked"
    );
    let guide = source_of(&slint, "ui/models/guide_model.slint");
    assert!(
        guide.contains("public pure function shows-advanced() -> bool"),
        "guide_model.slint lacks shows-advanced()"
    );
    assert!(
        guide.contains(
            "return !PreferencesModel.simple-mode || (root.open && root.current.allow.advanced);"
        ),
        "shows-advanced() does not apply the desktop's rule"
    );
    let preferences = source_of(&slint, "ui/models/preferences_model.slint");
    assert!(
        preferences.contains("in-out property <bool> simple-mode: true;"),
        "PreferencesModel lacks simple-mode"
    );
    assert!(
        preferences.contains("callback simple-mode-picked(bool);"),
        "PreferencesModel lacks simple-mode-picked"
    );
}

#[test]
fn the_switch_uses_the_desktop_words() {
    let Some(app) = web_app() else {
        return;
    };
    let desktop =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/pleochroma-cut/ui/components");
    let desktop_header =
        fs::read_to_string(desktop.join("header.slint")).expect("the desktop header");
    let desktop_dialog =
        fs::read_to_string(desktop.join("preferences_dialog.slint")).expect("the desktop dialog");
    let slint = sources(&app, "ui", "slint");
    let switch = source_of(&slint, "ui/components/mode_switch.slint");
    for word in [
        "Simple Interface",
        "Advanced Interface",
        "Simple shows the controls most designs need. Advanced shows every control. It only hides or shows controls: your designs and settings are never changed. Change it any time.",
        "Show only the controls most designs need. Nothing is deleted or changed in your designs.",
        "Show every control. Nothing is deleted or changed in your designs.",
    ] {
        assert!(
            desktop_header.contains(word),
            "the desktop pill lacks {word:?}"
        );
        assert!(
            switch.contains(word),
            "the browser pill is not the desktop's {word:?}"
        );
    }
    let dialog = source_of(&slint, "ui/components/preferences_dialog.slint");
    for word in [
        "Simple shows the controls most designs need.",
        "Hide the controls most designs never touch. Nothing is lost: a hidden setting keeps its value and still applies, and you can switch back at any time.",
        "Advanced shows every control.",
        "Show every control, including the tuning of the solver, the render and the material.",
    ] {
        assert!(
            desktop_dialog.contains(word),
            "the desktop dialog lacks {word:?}"
        );
        assert!(
            dialog.contains(word),
            "the browser dialog is not the desktop's {word:?}"
        );
    }
}

#[test]
fn the_user_guide_and_readme_describe_simple_and_advanced() {
    let Some(app) = web_app() else {
        return;
    };
    let sentence = "Simple shows the controls most designs need. Advanced shows every control. Switching hides or shows controls and nothing else.";
    let slint = sources(&app, "ui", "slint");
    let guide = source_of(&slint, "ui/components/user_guide_dialog.slint");
    assert!(
        guide.contains("heading: \"Simple and Advanced\","),
        "the User Guide lacks the Simple and Advanced section heading"
    );
    assert!(
        folded(guide).contains(sentence),
        "the User Guide lacks the Simple and Advanced sentence"
    );
    let readme = fs::read_to_string(app.join("README.md")).expect("the web README");
    assert!(
        folded(&readme).contains("Simple and Advanced."),
        "the README lacks the Simple and Advanced section"
    );
    assert!(
        folded(&readme).contains(sentence),
        "the README lacks the Simple and Advanced sentence"
    );
}

#[test]
fn the_interface_choice_is_restored_at_start_up_and_stored_on_every_pick() {
    let Some(app) = web_app() else {
        return;
    };
    let rust = sources(&app, "src", "rs");
    let wire = folded(source_of(&rust, "src/editor/preferences.rs"));
    assert!(
        wire.contains("set_simple_mode(mode == Interface::Simple)"),
        "editor/preferences.rs does not show the stored interface mode at start-up"
    );
    assert_eq!(
        wire.matches("set_keep_look(").count(),
        1,
        "the Keep the Design's Look default is set once, at start-up"
    );
    assert!(
        wire.contains("set_keep_look(keep_look_default(mode))"),
        "the Keep the Design's Look default does not follow the stored mode"
    );
    assert!(
        wire.contains("on_simple_mode_picked"),
        "editor/preferences.rs does not handle simple-mode-picked"
    );
    assert!(
        wire.contains("set_interface(picked)"),
        "simple-mode-picked does not store the picked interface mode"
    );
    assert!(
        wire.contains("persist::schedule_save(&c)"),
        "a picked interface mode is not saved"
    );
    assert!(
        wire.contains("guide::raise(&c, INTERFACE_MODE_CHANGED)"),
        "a picked interface mode does not raise interface_mode_changed"
    );
    let guide = folded(source_of(&rust, "src/editor/guide.rs"));
    assert!(
        guide.contains("PreferencesModel>().get_simple_mode()"),
        "ui_facts does not read the interface mode from PreferencesModel"
    );
    assert!(
        guide.contains("interface: Some(")
            && guide.contains("Interface::Simple")
            && guide.contains("Interface::Advanced"),
        "ui_facts does not report the interface mode"
    );
}

#[test]
fn no_lesson_or_perform_sets_the_interface_mode() {
    let Some(app) = web_app() else {
        return;
    };
    for (path, text) in sources(&app, "ui", "slint") {
        let writes = text.replace("==", "");
        assert!(
            !writes.contains("simple-mode =") && !writes.contains("simple_mode ="),
            "{path} writes the interface mode directly instead of raising simple-mode-picked"
        );
    }
    for (path, text) in sources(&app, "src", "rs") {
        if path.starts_with("src/editor/guide") {
            assert!(
                !text.contains("set_simple_mode"),
                "{path} sets the interface mode outside the user's own switch"
            );
        }
    }
}

/// `title` without a trailing shortcut suffix (" (Alt+N)", " (?)"); a parenthesized word
/// that is no shortcut ("(PDF)", "(HTML)") stays part of the title.
fn without_shortcut_suffix(title: &str) -> &str {
    let split = title
        .strip_suffix(')')
        .and_then(|inner| inner.rsplit_once(" ("));
    let Some((base, keys)) = split else {
        return title;
    };
    if keys == "?" || keys.contains('+') {
        base
    } else {
        title
    }
}

/// Every literal `title:` of a `MenuItem` in `app.slint`, in file order.
fn menu_item_titles(app_slint: &str) -> Vec<String> {
    let mut titles = Vec::new();
    let mut expect_title = false;
    for line in app_slint.lines() {
        let trimmed = line.trim();
        if expect_title && trimmed.starts_with("title: \"") {
            let rest = trimmed.trim_start_matches("title: \"");
            titles.push(rest.split('"').next().unwrap_or_default().to_owned());
            expect_title = false;
        } else if trimmed == "MenuItem {" || trimmed == "if GuideModel.shows-advanced(): MenuItem {"
        {
            expect_title = true;
        }
    }
    titles
}

/// Every `keys:` entry of the shortcut list, split into its single key combinations.
fn shortcut_keys(overlay: &str) -> Vec<String> {
    let mut keys = Vec::new();
    for line in overlay.lines() {
        let Some((_, rest)) = line.split_once("keys: \"") else {
            continue;
        };
        let value = rest.split('"').next().unwrap_or_default();
        keys.extend(value.split(" / ").flat_map(|part| part.split(" or ")));
    }
    keys.iter().map(|key| key.trim().to_owned()).collect()
}

/// Every menu item of the browser's menu bar is a command of the palette: the lessons send
/// the learner to Ctrl+K by name, so nothing may be reachable from the menus alone.
#[test]
fn every_menu_item_is_a_palette_command() {
    let Some(app) = web_app() else {
        return;
    };
    let slint = sources(&app, "ui", "slint");
    let titles = menu_item_titles(source_of(&slint, "ui/app.slint"));
    assert!(titles.len() > 20, "found only {} menu items", titles.len());
    assert!(
        titles
            .iter()
            .any(|t| t.as_str() == "Command Palette... (Ctrl+K)")
    );
    for title in &titles {
        let base = without_shortcut_suffix(title);
        if base == "Command Palette..." {
            continue;
        }
        assert!(
            WEB_COMMANDS.iter().any(|command| command.title == base),
            "the menu item {title:?} is not a palette command: add a WEB_COMMANDS row for it"
        );
    }
}

/// Every shortcut the palette shows as a command's key is a key of the browser's shortcut
/// list (`shortcut_overlay.slint`).
#[test]
fn every_web_command_shortcut_is_in_the_shortcut_list() {
    let Some(app) = web_app() else {
        return;
    };
    let slint = sources(&app, "ui", "slint");
    let keys = shortcut_keys(source_of(&slint, "ui/components/shortcut_overlay.slint"));
    assert!(
        keys.len() > 10,
        "the shortcut list has only {} keys",
        keys.len()
    );
    for command in WEB_COMMANDS {
        let Some(shortcut) = command.shortcut else {
            continue;
        };
        let id = command.id;
        assert!(
            keys.iter().any(|key| key == shortcut),
            "{id} shows {shortcut:?}, which shortcut_overlay.slint does not list"
        );
    }
}

/// Fails when a group of the shortcut list is not drawn, or the tier table has another name
/// there or in the hint of the critical angle.
#[test]
fn the_shortcut_list_draws_every_group_and_says_tier_table() {
    let Some(app) = web_app() else {
        return;
    };
    let slint = sources(&app, "ui", "slint");
    let overlay = folded(source_of(&slint, "ui/components/shortcut_overlay.slint"));
    let mut groups: Vec<&str> = overlay
        .split("{ group: \"")
        .skip(1)
        .filter_map(|rest| rest.split('"').next())
        .collect();
    groups.dedup();
    assert!(groups.contains(&"The Tier Table"), "{groups:?}");
    for group in groups {
        let drawn = format!("ShortcutGroup {{ name: \"{group}\"; }}");
        assert!(overlay.contains(&drawn), "{group} is not drawn");
    }
    let stone = source_of(&slint, "ui/editor/stone_tab.slint");
    let bar_path = app.join("../../crates/pleochroma-ui-kit/ui/components/kit/critical_angle_bar.slint");
    let critical_angle = std::fs::read_to_string(bar_path).expect("the shared critical-angle bar reads");
    for text in [overlay.as_str(), stone, critical_angle.as_str()] {
        assert!(!text.to_lowercase().contains("tier list"));
    }
}

/// The palette opens from Edit > Command Palette... and from Ctrl+K and sits with the dialog
/// layer. What a chosen command does is the page tests' (`tests/page/palette.rs`).
#[test]
fn the_palette_opens_from_ctrl_k_and_the_edit_menu() {
    let Some(app) = web_app() else {
        return;
    };
    let slint = sources(&app, "ui", "slint");
    let app_slint = source_of(&slint, "ui/app.slint");
    let flat = folded(app_slint);
    let ctrl_k = "(event.modifiers.control || event.modifiers.meta) && !event.modifiers.shift && event.text == \"k\"";
    for wanted in [
        "title: \"Command Palette... (Ctrl+K)\"; enabled: !ConfirmModel.open; activated => { CommandPaletteModel.open-palette(); }",
        ctrl_k,
        "if !ConfirmModel.open { CommandPaletteModel.open-palette(); } return accept;",
        "CommandPaletteModel.open || ConfirmModel.open || PreferencesModel.dialog-open;",
        "if CommandPaletteModel.open: CommandPalette { x: 0; y: 0; width: root.width; height: root.height; }",
        "export { CommandPaletteModel, PaletteRow }",
    ] {
        assert!(flat.contains(wanted), "app.slint lacks {wanted:?}");
    }
    let mounts = [
        "if PreferencesModel.dialog-open: PreferencesDialog",
        "if CommandPaletteModel.open: CommandPalette",
        "if RenderModel.startup-active && !RenderModel.startup-hidden: StartupOverlay",
    ];
    let at: Vec<usize> = mounts
        .iter()
        .map(|mount| flat.find(mount).unwrap_or_else(|| panic!("no {mount:?}")))
        .collect();
    assert!(at[0] < at[1] && at[1] < at[2], "the palette mount order");
    assert!(
        !app_slint.contains("event.text == \"P\""),
        "Ctrl+Shift+P is bound"
    );
}

/// The shortcut list, the User Guide and the README name the command palette and Ctrl+K.
#[test]
fn the_shortcut_list_and_the_docs_name_the_command_palette() {
    let Some(app) = web_app() else {
        return;
    };
    let slint = sources(&app, "ui", "slint");
    let overlay = folded(source_of(&slint, "ui/components/shortcut_overlay.slint"));
    let row = "{ group: \"Anywhere\", keys: \"Ctrl+K\", action: \"Command Palette: find and run an action by name\" }";
    assert!(overlay.contains(row), "the shortcut list lacks Ctrl+K");
    let sentence = "Edit > Command Palette... (Ctrl+K) opens a searchable list of the page's actions: type part of a name, then press Enter to run it, and Esc closes it.";
    let guide = folded(source_of(&slint, "ui/components/user_guide_dialog.slint"));
    assert!(guide.contains(sentence), "the User Guide lacks the palette");
    let readme = fs::read_to_string(app.join("README.md")).expect("the web README");
    assert!(
        folded(&readme).contains(sentence),
        "the README lacks the palette"
    );
}

/// The handle markers and the grab radius follow `ManipulateModel.handle-scale`.
///
/// The overlay multiplies the marker size, border, stroke and letter by the scale, and the hit
/// test scales its radius through the shared `handle_hit_radius`.
#[test]
fn the_handle_markers_follow_the_handle_scale() {
    let Some(app) = web_app() else {
        return;
    };
    let slint = sources(&app, "ui", "slint");
    let model = source_of(&slint, "ui/components/manipulate_model.slint");
    assert!(
        model.contains("in property <float> handle-scale: 1.0;"),
        "ManipulateModel has no handle-scale property"
    );
    let overlay = folded(source_of(&slint, "ui/components/manipulate_overlay.slint"));
    assert!(
        overlay.contains("property <length> marker-size: (root.active ? 18px : 14px) * ManipulateModel.handle-scale;"),
        "the handle marker size does not follow ManipulateModel.handle-scale"
    );
    assert!(
        overlay.contains("2px * ManipulateModel.handle-scale")
            && overlay.contains("1.5px * ManipulateModel.handle-scale"),
        "the marker borders and strokes do not follow the handle scale"
    );
    assert!(
        overlay.contains(
            "property <float> letter-grow: 1.0 + (ManipulateModel.handle-scale - 1.0) * 0.5;"
        ),
        "the marker letter does not grow at half the marker's rate"
    );
    assert!(
        overlay.contains("font-size: 13px * root.letter-grow;"),
        "the marker letter size is fixed"
    );
    let rust = sources(&app, "src", "rs");
    let place = folded(source_of(&rust, "src/views/manip/place.rs"));
    assert!(
        place.contains("fit.length_to_image(handle_hit_radius(handle_scale))"),
        "hit_kind_at does not scale its hit radius with the shared handle_hit_radius"
    );
    assert!(
        place.contains("get_handle_scale()"),
        "the hit test does not read ManipulateModel.handle-scale"
    );
}
