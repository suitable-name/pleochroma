//! Pins the browser's colors to the shared kit `Theme`: the page's `theme.slint` is the kit's
//! theme, no theme color is written as a hex literal in the page's Slint files, and the High
//! Contrast switch reaches the palette and the Solid picture.
//!
//! The page is wasm32-only, so its Slint files and Rust callbacks are checked as text here;
//! the stored choice is tested natively in `src/settings/tests_preferences.rs`, the replan in
//! `src/views_state/tests.rs`, the themed plan in `src/solid_refresh.rs` and the guide's
//! reading of the switch in `src/guide_judge/tests.rs`. The tests skip when the web app is
//! not next to this crate.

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

/// Literal colors that are data rather than theme colors: the color picker's own color
/// space, and the Gem Material Editor's gem-body color swatches (the
/// color each preset stands for, the same in every palette). `(file, literal, reason)`.
const ALLOWED_LITERALS: &[(&str, &str, &str)] = &[
    (
        "ui/components/color_picker.slint",
        "#ffffff",
        "the white corner of the saturation/brightness square and the handle outline",
    ),
    (
        "ui/components/color_picker.slint",
        "#ffffff00",
        "the transparent end of the saturation/brightness square's white gradient",
    ),
    (
        "ui/components/color_picker.slint",
        "#000000",
        "the black corner of the saturation/brightness square and the handle outline",
    ),
    (
        "ui/components/color_picker.slint",
        "#00000000",
        "the transparent end of the saturation/brightness square's black gradient",
    ),
    (
        "ui/components/color_picker.slint",
        "#ff0000",
        "the hue strip's red at 0 and 360 degrees",
    ),
    (
        "ui/components/color_picker.slint",
        "#ffff00",
        "the hue strip's yellow at 60 degrees",
    ),
    (
        "ui/components/color_picker.slint",
        "#00ff00",
        "the hue strip's green at 120 degrees",
    ),
    (
        "ui/components/color_picker.slint",
        "#00ffff",
        "the hue strip's cyan at 180 degrees",
    ),
    (
        "ui/components/color_picker.slint",
        "#0000ff",
        "the hue strip's blue at 240 degrees",
    ),
    (
        "ui/components/color_picker.slint",
        "#ff00ff",
        "the hue strip's magenta at 300 degrees",
    ),
    (
        "ui/editor/color_pattern/picker.slint",
        "#d64880",
        "the example web hex color named in the color pattern picker's hex field tooltip",
    ),
    (
        "ui/editor/material_editor.slint",
        "#1e40af",
        "the Blue body-color swatch data of the material editor",
    ),
    (
        "ui/editor/material_editor.slint",
        "#1d4ed8",
        "the Blue body-color swatch edge data of the material editor",
    ),
    (
        "ui/editor/material_editor.slint",
        "#be123c",
        "the Red body-color swatch data of the material editor",
    ),
    (
        "ui/editor/material_editor.slint",
        "#e11d48",
        "the Red body-color swatch edge data of the material editor",
    ),
    (
        "ui/editor/material_editor.slint",
        "#047857",
        "the Green body-color swatch data of the material editor",
    ),
    (
        "ui/editor/material_editor.slint",
        "#059669",
        "the Green body-color swatch edge data of the material editor",
    ),
    (
        "ui/editor/material_editor.slint",
        "#6b21a8",
        "the Violet body-color swatch data of the material editor",
    ),
    (
        "ui/editor/material_editor.slint",
        "#7c3aed",
        "the Violet body-color swatch edge data of the material editor",
    ),
    (
        "ui/editor/material_editor.slint",
        "#b45309",
        "the Yellow body-color swatch data of the material editor",
    ),
    (
        "ui/editor/material_editor.slint",
        "#d97706",
        "the Yellow swatch edge and Amber body-color swatch data of the material editor",
    ),
    (
        "ui/editor/material_editor.slint",
        "#be185d",
        "the Pink body-color swatch data of the material editor",
    ),
    (
        "ui/editor/material_editor.slint",
        "#db2777",
        "the Pink body-color swatch edge data of the material editor",
    ),
    (
        "ui/editor/material_editor.slint",
        "#0891b2",
        "the Teal body-color swatch data of the material editor",
    ),
    (
        "ui/editor/material_editor.slint",
        "#06b6d4",
        "the Teal body-color swatch edge data of the material editor",
    ),
    (
        "ui/editor/material_editor.slint",
        "#f59e0b",
        "the Amber body-color swatch edge data of the material editor",
    ),
];

/// Every `#` followed by 6 to 8 hex digits in `text` outside `//` line comments, in file
/// order: the shape of a hex color literal.
fn hex_literals(text: &str) -> Vec<String> {
    let mut found = Vec::new();
    for line in text.lines() {
        let code = line.split_once("//").map_or(line, |(code, _)| code);
        let bytes = code.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] != b'#' {
                i += 1;
                continue;
            }
            let start = i + 1;
            let mut end = start;
            while end < bytes.len() && bytes[end].is_ascii_hexdigit() {
                end += 1;
            }
            if (6..=8).contains(&(end - start)) {
                found.push(code[i..end].to_owned());
            }
            i = end.max(i + 1);
        }
    }
    found
}

/// Every hex color literal in the browser's Slint files is a data color listed with its
/// reason in [`ALLOWED_LITERALS`]; theme colors come from the kit `Theme` tokens, so the High
/// Contrast switch reaches them. Fails when a hex literal bypasses the theme again.
#[test]
fn every_web_color_comes_from_the_theme() {
    let Some(app) = web_app() else {
        return;
    };
    let slint = sources(&app, "ui", "slint");
    let files = slint.len();
    assert!(files > 40, "found only {files} Slint files");
    let mut stray = Vec::new();
    for (path, text) in &slint {
        for literal in hex_literals(text) {
            let allowed = ALLOWED_LITERALS
                .iter()
                .any(|(file, color, _)| *file == path.as_str() && *color == literal.as_str());
            if !allowed {
                stray.push(format!("{path}: {literal}"));
            }
        }
    }
    assert!(
        stray.is_empty(),
        "these Slint colors bypass the kit Theme: {stray:?}"
    );
    for (path, literal, reason) in ALLOWED_LITERALS {
        assert!(
            !reason.is_empty(),
            "{path}: {literal} needs a reason in ALLOWED_LITERALS"
        );
        let text = source_of(&slint, path);
        assert!(
            hex_literals(text)
                .iter()
                .any(|found| found.as_str() == *literal),
            "{path} no longer holds {literal}: drop it from ALLOWED_LITERALS"
        );
    }
}

/// The browser's `Theme` is the kit's: `ui/components/theme.slint` re-exports
/// `@pleochroma-kit/theme.slint`, whose `high-contrast` drives the shared palette; the build
/// script registers the kit's library paths and the manifest adds the kit as a build
/// dependency. The web-only `aset-dark-high-contrast` token is gone. Fails while the page
/// keeps its own dark-only copy of the tokens.
#[test]
fn the_browser_theme_is_the_kit_theme() {
    let Some(app) = web_app() else {
        return;
    };
    let slint = sources(&app, "ui", "slint");
    let theme = source_of(&slint, "ui/components/theme.slint");
    assert!(
        theme.contains("export { Theme } from \"@pleochroma-kit/theme.slint\";"),
        "ui/components/theme.slint does not re-export the kit Theme"
    );
    assert!(
        !theme.contains("export global Theme") && hex_literals(theme).is_empty(),
        "ui/components/theme.slint carries its own token values instead of the kit's"
    );
    assert!(
        !theme.contains("aset-dark-high-contrast"),
        "the unused web-only token aset-dark-high-contrast is still named"
    );
    let build = fs::read_to_string(app.join("build.rs")).expect("the web build script");
    assert!(
        build.contains("compile_with_config(") && build.contains("\"ui/app.slint\""),
        "build.rs does not compile ui/app.slint with a compiler configuration"
    );
    assert!(
        folded(&build).contains("with_library_paths(pleochroma_ui_kit::library_paths())"),
        "build.rs does not register the kit as a Slint library path"
    );
    let manifest = fs::read_to_string(app.join("Cargo.toml")).expect("the web manifest");
    let (_, after) = manifest
        .split_once("[build-dependencies]")
        .expect("the web manifest has no [build-dependencies]");
    let build_deps = after.split_once('[').map_or(after, |(section, _)| section);
    assert!(
        folded(build_deps).contains("pleochroma-ui-kit = { workspace = true }"),
        "the web manifest does not depend on pleochroma-ui-kit for its build script"
    );
    let kit =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../crates/pleochroma-ui-kit/ui/theme.slint");
    let kit_text = fs::read_to_string(&kit)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", kit.display()));
    assert!(
        folded(&kit_text)
            .contains("in-out property <bool> high-contrast <=> PleoPalette.high-contrast;"),
        "the kit Theme no longer binds high-contrast to the shared palette"
    );
}

/// The High Contrast switch is stored, applied at once and reported: the stored choice fills
/// `PreferencesModel.high-contrast` and the kit `Theme` at start-up; every toggle stores it,
/// saves, sets the model and the Theme, asks the views for a refresh and raises
/// `high_contrast_changed`; the guide's facts read it from `PreferencesModel`.
#[test]
fn the_high_contrast_switch_is_restored_applied_and_raised() {
    let Some(app) = web_app() else {
        return;
    };
    let rust = sources(&app, "src", "rs");
    let wire = folded(source_of(&rust, "src/editor/preferences.rs"));
    for token in [
        "ui.global::<Theme>() .set_high_contrast(preferences.high_contrast);",
        "model.set_high_contrast(preferences.high_contrast);",
    ] {
        assert!(
            wire.contains(token),
            "editor/preferences.rs does not apply the stored High Contrast choice at start-up: {token:?}"
        );
    }
    let handler = wire
        .split_once("model.on_high_contrast_changed")
        .map(|(_, rest)| rest)
        .expect("editor/preferences.rs does not handle high-contrast-changed");
    let at = |token: &str| {
        handler
            .find(token)
            .unwrap_or_else(|| panic!("the High Contrast handler lacks {token:?}"))
    };
    let order = [
        "preferences.high_contrast = on;",
        "persist::schedule_save(&c);",
        "ui.global::<PreferencesModel>().set_high_contrast(on);",
        "ui.global::<Theme>().set_high_contrast(on);",
        "crate::views::request_refresh(&c);",
        "guide::raise(&c, HIGH_CONTRAST_CHANGED);",
    ];
    let mut previous = 0;
    for token in order {
        let position = at(token);
        assert!(
            position >= previous,
            "a toggle must store, save, set the model and the Theme, refresh the views, then raise: {order:?}"
        );
        previous = position;
    }
    let guide = folded(source_of(&rust, "src/editor/guide.rs"));
    assert!(
        guide.contains("PreferencesModel>().get_high_contrast()")
            && guide.contains("high_contrast: Some(high_contrast)"),
        "ui_facts does not report High Contrast"
    );
    let slint = sources(&app, "ui", "slint");
    let model = source_of(&slint, "ui/models/preferences_model.slint");
    for declaration in [
        "in-out property <bool> high-contrast: false;",
        "callback high-contrast-changed(bool);",
    ] {
        assert!(
            model.contains(declaration),
            "PreferencesModel lacks {declaration:?}"
        );
    }
    let dialog_text = source_of(&slint, "ui/components/preferences_dialog.slint");
    let dialog = folded(dialog_text);
    assert!(
        dialog.contains("checked: PreferencesModel.high-contrast;"),
        "the High Contrast switch does not show PreferencesModel.high-contrast"
    );
    assert!(
        dialog.contains(
            "PreferencesModel.high-contrast = on; PreferencesModel.high-contrast-changed(on);"
        ),
        "the High Contrast switch does not write its state and raise high-contrast-changed"
    );
    let appearance = dialog_text
        .find("SectionHeading { text: \"Appearance\"; }")
        .expect("the Appearance heading");
    let scale = dialog_text
        .find("text: \"Interface Scale\";")
        .expect("the Interface Scale row");
    let contrast = dialog_text
        .find("title: \"High Contrast\";")
        .expect("the High Contrast switch");
    let direct = dialog_text
        .find("SectionHeading { text: \"Direct Manipulation\"; }")
        .expect("the Direct Manipulation heading");
    assert!(
        appearance < scale && scale < contrast && contrast < direct,
        "High Contrast must follow Interface Scale in the Appearance section"
    );
}

/// The frames the browser's Solid and Diagram tabs draw are planned in the palette the page
/// shows: the
/// view state's `Seen` carries `Theme.high-contrast` and a change of it is a replan, and every
/// plan call in `views/refresh.rs` (the design, the preview candidate and the Slice tool's
/// provisional tier) plans through `plan_for_theme` with that flag (no call
/// plans unthemed any more). The themed plan itself is pinned in `src/solid_refresh.rs`.
#[test]
fn the_solid_picture_is_planned_in_the_chosen_palette() {
    let Some(app) = web_app() else {
        return;
    };
    let rust = sources(&app, "src", "rs");
    let refresh = folded(source_of(&rust, "src/views/refresh.rs"));
    assert!(
        refresh.contains("high_contrast: ui.global::<Theme>().get_high_contrast(),"),
        "seen_now does not read Theme.high-contrast"
    );
    assert_eq!(
        refresh
            .matches("plan_for_theme(job, now.high_contrast)")
            .count(),
        3,
        "all three plan paths (the design, the preview candidate and the Slice tool's provisional tier) must plan in the chosen palette"
    );
    assert!(
        !refresh.contains("PreviewPipeline::plan("),
        "a plan call still bypasses the theme"
    );
    let views_state =
        fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/views_state.rs"))
            .expect("views_state.rs");
    assert!(
        views_state.contains("pub high_contrast: bool,")
            && views_state.contains("self.high_contrast != now.high_contrast"),
        "Seen does not compare the high-contrast flag"
    );
}

/// The User Guide's Preferences sentence and the README name High Contrast and say it takes
/// effect at once.
#[test]
fn the_user_guide_and_readme_name_high_contrast() {
    let Some(app) = web_app() else {
        return;
    };
    let sentence = "Preferences > High Contrast draws the page with near-black surfaces, white text and bright accents and takes effect at once.";
    let slint = sources(&app, "ui", "slint");
    let guide = source_of(&slint, "ui/components/user_guide_dialog.slint");
    assert!(
        folded(guide).contains(sentence),
        "the User Guide lacks the High Contrast sentence"
    );
    let readme = fs::read_to_string(app.join("README.md")).expect("the web README");
    assert!(
        folded(&readme).contains(sentence),
        "the README lacks the High Contrast sentence"
    );
}

/// A switch's knob stays visible in High Contrast: the kit `toggle-knob` is black there (white
/// normally), so it sits on an accent track or on the light-in-high-contrast `border-dialog`
/// off-track (the desktop's rule); the Preferences switch swaps the knob to `text-secondary`
/// while off instead. The README says the Solid picture follows High Contrast and does not
/// claim the Diagram's colors do (the diagram's own colors are fixed in `pleochroma_solid`).
#[test]
fn every_switch_knob_stays_visible_in_high_contrast() {
    let Some(app) = web_app() else {
        return;
    };
    let slint = sources(&app, "ui", "slint");
    let mut knob_files: Vec<&str> = slint
        .iter()
        .filter(|(_, text)| text.contains("Theme.toggle-knob"))
        .map(|(path, _)| path.as_str())
        .collect();
    knob_files.sort_unstable();
    assert_eq!(
        knob_files,
        [
            "ui/components/preferences_dialog.slint",
            "ui/editor/design_settings.slint",
            "ui/editor/new_design_dialog.slint",
        ],
        "a switch draws Theme.toggle-knob outside the checked switches"
    );
    for (path, track) in [
        (
            "ui/editor/design_settings.slint",
            "DesignSettingsModel.mirror ? Theme.accent-cyan : Theme.border-dialog;",
        ),
        (
            "ui/editor/new_design_dialog.slint",
            "NewDesignModel.mirror ? Theme.accent-cyan : Theme.border-dialog;",
        ),
    ] {
        let text = folded(source_of(&slint, path));
        assert!(
            text.contains(track),
            "{path}: the Mirror switch's off-track must be Theme.border-dialog, the track that is light in High Contrast"
        );
        assert!(
            text.contains("background: Theme.toggle-knob;"),
            "{path}: the Mirror switch's knob must be Theme.toggle-knob"
        );
    }
    let prefs = folded(source_of(&slint, "ui/components/preferences_dialog.slint"));
    assert!(
        prefs.contains("background: root.checked ? Theme.toggle-knob : Theme.text-secondary;"),
        "the Preferences switch's off knob must be Theme.text-secondary"
    );
    let readme = folded(&fs::read_to_string(app.join("README.md")).expect("the web README"));
    assert!(
        readme.contains("and takes effect at once. The Solid picture follows it."),
        "the README does not say the Solid picture follows High Contrast"
    );
    assert!(
        !readme.contains("Diagram pictures follow"),
        "the README claims the Diagram picture follows High Contrast, but its colors are fixed in pleochroma_solid"
    );
}

/// The browser's compare frames write no failure sentence of their own: they take the shared
/// ones, which name the renderer as the switch does.
#[test]
fn the_browser_takes_its_failure_texts_from_the_shared_module() {
    let Some(app) = web_app() else {
        return;
    };
    let rust = sources(&app, "src", "rs");
    let frames = folded(source_of(&rust, "src/editor/compare/frames.rs"));
    assert_eq!(frames.matches("picture_stopped_text(").count(), 1);
    assert_eq!(frames.matches("picture_unavailable_text(").count(), 3);
    for own in ["traced view", "compare window", "compare preview", "{holder:?}"] {
        assert!(!frames.contains(own), "compare/frames.rs says {own:?}");
    }
}

/// The part of `source` (folded Rust) after `opening` and before the next function.
fn after<'a>(source: &'a str, opening: &str) -> &'a str {
    let Some((_, rest)) = source.split_once(opening) else {
        panic!("the source has no {opening:?}");
    };
    rest.split_once(" fn ").map_or(rest, |(body, _)| body)
}

/// The browser chooses the palette of the pattern maps when it shows them, not when it asks
/// for them, and a High Contrast switch shows the other pair of an open comparison.
///
/// Fails when a request carries a palette again or the switch leaves the comparison alone.
#[test]
fn the_compare_strip_pattern_maps_follow_high_contrast() {
    let Some(app) = web_app() else {
        return;
    };
    let rust = sources(&app, "src", "rs");
    let strip = folded(source_of(&rust, "src/editor/compare/strip.rs"));
    assert!(after(&strip, "fn push_pattern_maps(").contains("get_high_contrast()"));
    assert!(!after(&strip, "fn pump(").contains("high_contrast"));
    let changed = after(&strip, "fn palette_changed(");
    for call in [
        "pipeline_planned = false",
        "push_pattern_maps(ctx, session_id)",
        "frames::request_frames(",
    ] {
        assert!(changed.contains(call), "palette_changed lacks {call:?}");
    }

    let preferences = folded(source_of(&rust, "src/editor/preferences.rs"));
    let switch = after(&preferences, "model.on_high_contrast_changed(");
    let theme = switch.find("ui.global::<Theme>().set_high_contrast(on)");
    let redraw = switch.find("compare::palette_changed(");
    assert!(
        theme.is_some() && redraw > theme,
        "the switch does not redraw the comparison after the theme is set"
    );

    let detail = folded(source_of(&rust, "src/editor/paths/detail.rs"));
    assert!(!after(&detail, "fn submit_map(").contains("high_contrast"));

    let figures =
        fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/solve/figures.rs"))
            .expect("the web-core figures module");
    assert!(figures.contains("PaletteMaps::of(&stack)"));
}
