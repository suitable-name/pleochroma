//! Pins for viewport behavior, visible hints and focus.

use std::path::Path;

use pleochroma_cut_test_support::app_source::{parts, production_sources, source};
use pleochroma_rules::SourceText;

fn displayed_literals(path: &str) -> Vec<String> {
    source(path).literals().into_iter()
        .filter_map(|literal| (!literal.import).then_some(literal.text))
        .collect()
}

/// The places of the app that have the parts of a scene ask `TrayLight` whether it has a lit
/// tray; the two that only have a preset ask the preset rule. Fails if a place writes the
/// three-part rule out.
#[test]
fn the_tray_scope_is_asked_in_one_place() {
    let scene_places = [
        "src/bridge/shader_cache.rs",
        "src/bridge/export_thread/scene_snapshot.rs",
        "src/bridge/render_thread/worker/frame.rs",
    ];
    let preset_only = [
        "src/bridge/render_thread/tray_shadow_worker.rs",
        "src/gui/startup_settings.rs",
    ];
    let preset_rule = concat!("tray_options", "_apply(");
    for file in scene_places {
        let code: String = parts(file).iter().map(SourceText::code).collect();
        assert!(
            code.contains(concat!("Tray", "Light {")),
            "{file} does not ask TrayLight"
        );
        assert!(!code.contains(preset_rule), "{file} writes the rule out");
    }
    for file in preset_only {
        let text = source(file);
        assert!(
            text.code().contains(preset_rule),
            "{file} does not ask the preset rule"
        );
    }
}

/// Shipped files that name one of the two lightings that stay with the viewer: how often, and
/// why.
const VIEWER_LIGHTS: &[(&str, usize, &str)] = &[
    (
        "src/gui/optics/offered_lighting.rs",
        4,
        "group and description tables of the lightings",
    ),
    (
        "src/bridge/preview_render.rs",
        1,
        "the fixed lighting of the tilt curves",
    ),
    (
        "src/settings/model/lighting_preset.rs",
        1,
        "the rig of the built-in Grading tray view",
    ),
    (
        "src/bridge/render_thread/tray_shadow_worker.rs",
        1,
        "resets the lighting in a cache key",
    ),
];

/// How often the code of `source` names one of the two lightings that stay with the viewer.
fn viewer_light_names(source: &SourceText) -> usize {
    source
        .code()
        .split(|ch: char| !(ch.is_alphanumeric() || ch == '_'))
        .filter(|word| matches!(*word, "Aset" | "IsoHemisphere"))
        .count()
}

/// The files that name the two lightings more or less often than their row of `table` says, and
/// the rows whose file names neither.
fn viewer_light_problems(found: &[(String, usize)], table: &[(&str, usize, &str)]) -> Vec<String> {
    let mut problems: Vec<String> = found
        .iter()
        .filter_map(|(file, names)| {
            let wanted = table
                .iter()
                .find(|row| row.0 == file.as_str())
                .map_or(0, |row| row.1);
            (*names != wanted).then(|| {
                format!(
                    "{file} has {names} names, the table says {wanted}; a decision whether \
                     something applies asks `TrayLight` (`pleochroma::render_setup`) or \
                     `LightingPreset::stays_with_viewer`"
                )
            })
        })
        .collect();
    problems.extend(
        table
            .iter()
            .filter(|row| {
                !found
                    .iter()
                    .any(|(file, names)| file.as_str() == row.0 && *names > 0)
            })
            .map(|row| format!("{}: the row is stale, the file names neither lighting", row.0)),
    );
    problems
}

/// Every mention of the two lightings in shipped code is a table or a fixed setting that is
/// listed with its reason; a decision about them is left to the shared function.
#[test]
fn only_tables_name_the_lightings_that_stay_with_the_viewer() {
    let found: Vec<(String, usize)> = production_sources()
        .iter()
        .map(|source| (source.path().to_owned(), viewer_light_names(source)))
        .filter(|(_, names)| *names > 0)
        .collect();
    assert_eq!(
        viewer_light_problems(&found, VIEWER_LIGHTS),
        [] as [String; 0]
    );
}

/// Every spelling of the two names in code counts, a longer name, a comment and a string do
/// not; the table is held to both directions.
#[test]
fn every_spelling_of_the_two_lightings_counts() {
    for (sample, wanted) in [
        ("matches!(preset, LightingPreset::Aset)", 1),
        ("LightingPreset::IsoHemisphere == preset", 1),
        ("use LightingPreset::{Aset};", 1),
        ("AsetAreaShares::new()", 0),
        ("// Aset", 0),
        ("let s = \"Aset\";", 0),
    ] {
        let source = SourceText::new("a.rs", sample).expect("a Rust sample");
        assert_eq!(viewer_light_names(&source), wanted, "{sample}");
    }

    let table: &[(&str, usize, &str)] = &[("a.rs", 2, "x")];
    let problems = |found: &[(&str, usize)]| {
        let found: Vec<(String, usize)> = found
            .iter()
            .map(|&(file, names)| (file.to_owned(), names))
            .collect();
        viewer_light_problems(&found, table)
    };
    assert_eq!(problems(&[("a.rs", 2)]), [] as [String; 0]);
    for (found, wanted) in [
        (&[("a.rs", 3)][..], "a.rs has 3 names, the table says 2"),
        (&[("a.rs", 1)][..], "a.rs has 1 names, the table says 2"),
        (&[][..], "a.rs: the row is stale"),
        (&[("a.rs", 2), ("b.rs", 1)][..], "b.rs has 1 names"),
    ] {
        let found = problems(found);
        assert_eq!(found.len(), 1, "{wanted}: {found:?}");
        assert!(found[0].starts_with(wanted), "{found:?}");
        if wanted.starts_with("b.rs") {
            assert!(found[0].contains("TrayLight"), "{found:?}");
        }
    }
}

/// The Tilt and Turn hints of the Lighting tab name the tab where the
/// Alt-drag exists (the Live tab), so a cutter on the Edit tab is not told to drag there.
#[test]
fn the_tilt_and_turn_hints_say_the_drag_is_on_the_live_tab() {
    let strings = displayed_literals("ui/components/parameters_panel/lighting_tab.slint");
    for opening in ["Tilt: how far", "Turn: the direction"] {
        let hint = strings
            .iter()
            .find(|string| string.starts_with(opening))
            .unwrap_or_else(|| panic!("no hint starts with {opening:?}"));
        assert!(hint.contains("Alt"), "{opening}: the hint names the drag");
        assert!(hint.contains("Live tab"), "{opening}: {hint}");
    }
}

/// The hint of "Suggest from the Photos" says that an empty answer can mean
/// that no structure was found in the photos (the button otherwise looks broken), and names no
/// British spelling or promotion of the photo features.
#[test]
fn the_suggest_from_the_photos_hint_explains_an_empty_answer() {
    let strings = displayed_literals("ui/rough_colour_window/fit.slint");
    let at = strings
        .iter()
        .position(|string| string == "Suggest from the Photos")
        .expect("the pill is in the window");
    let hint = strings.get(at + 1).expect("the pill has a hint");
    assert!(hint.contains("Start Fit first"), "{hint}");
    assert!(
        hint.contains("No suggestion can mean that no structure was found in the photos"),
        "{hint}"
    );
}

/// A `FocusScope` over a `TouchArea` takes the first click for the keyboard focus, so that the
/// control needs two: a heat map, a link, a dialog's backdrop. The window and the shared kit.
#[test]
fn no_focus_scope_takes_the_first_click_from_a_touch_area() {
    pleochroma_rules::assert_no_press_thief(
        Path::new(env!("CARGO_MANIFEST_DIR")),
        &["ui", "../../crates/pleochroma-ui-kit/ui"],
        150,
        &[],
    );
}

#[test]
fn the_release_and_the_closing_close_the_same_windows() {
    let closing = source("src/gui/window_close.rs");
    let release = source("src/gui/window_release.rs");
    let closing = closing.code();
    let release = release.code();
    let finish = closing.find("fn finish(").expect("the close decision finishes");
    let finish = &closing[finish..];
    let end = finish.find("\n    }").expect("the close decision ends");
    assert!(finish[..end].contains("close_secondary_windows()"));

    let start = release.find("fn release_window_state(").expect("a window release");
    let release_body = &release[start..];
    let end = release_body.find("\n}").expect("the release ends");
    assert!(release_body[..end].contains("close_secondary_windows()"));

    let start = release.find("fn close_secondary_windows(").expect("a shared close");
    let shared = &release[start..];
    let end = shared.find("\n}").expect("the shared close ends");
    let mut rest = &shared[..end];
    for call in [
        "close_compare_window(",
        "close_popout_for_app(",
        "close_planner_window(",
        "material_reference::close_window(",
        "close_help_window(",
    ] {
        assert!(!closing.contains(call), "{call} is shared through the release");
        assert_eq!(release.matches(call).count(), 1, "{call}");
        let at = rest.find(call).unwrap_or_else(|| panic!("{call} is out of order"));
        rest = &rest[at + call.len()..];
    }
}
