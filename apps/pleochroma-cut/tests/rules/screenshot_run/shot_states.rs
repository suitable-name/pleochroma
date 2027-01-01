//! How a shot reaches its state: the Optimize tab as it opens, every section under its heading,
//! the default quality on the Render tab and the program's own Paths window.

use std::collections::BTreeSet;

use pleochroma_cut_test_support::app_source::{parts, sources};
use pleochroma_rules::{SlintTree, SourceText};

use super::{first_strings, item_of, occurrences, sample, screens, spoken_item};

/// The bindings whose strings a screen reader and the harness find as a label.
const LABEL_BINDINGS: [&str; 4] = ["text", "label", "title", "accessible-label"];

/// The strings bound to a label in the Slint sources of the app.
fn bound_labels() -> BTreeSet<String> {
    let mut labels = BTreeSet::new();
    for file in sources("ui", "slint") {
        let tree = SlintTree::new(&file);
        for (id, _) in tree.blocks().iter().enumerate() {
            for binding in tree.bindings(id) {
                if LABEL_BINDINGS.contains(&binding.name.as_str()) {
                    let quoted = binding.value.split('"').skip(1).step_by(2);
                    labels.extend(quoted.map(str::to_owned));
                }
            }
        }
    }
    labels
}

/// Every string inside the parentheses of each call `call` (which ends in `(`) in `text`.
fn call_strings(text: &str, call: &str) -> Vec<Vec<String>> {
    let mut calls = Vec::new();
    for (at, _) in text.match_indices(call) {
        if text[..at].ends_with(|ch: char| ch.is_alphanumeric() || ch == '_') {
            continue;
        }
        let mut found = Vec::new();
        let mut depth = 1_usize;
        let mut rest = text[at + call.len()..].chars();
        while let Some(ch) = rest.next() {
            match ch {
                '(' => depth += 1,
                ')' => depth -= 1,
                '"' => found.push(rest.by_ref().take_while(|&next| next != '"').collect()),
                _ => {}
            }
            if depth == 0 {
                break;
            }
        }
        calls.push(found);
    }
    calls
}

/// The headings the shots of `files` ask for by a written name.
fn headings_asked(files: &[SourceText]) -> BTreeSet<String> {
    let mut headings = BTreeSet::new();
    for file in files {
        let text = file.code_and_strings();
        for call in ["heading(", "stone_card_to_top("] {
            headings.extend(first_strings(&text, call));
        }
        // The first string of `stone_group` is the material, the second the card.
        for strings in call_strings(&text, "stone_group(") {
            headings.extend(strings.into_iter().skip(1));
        }
    }
    headings
}

/// The asked headings that no label of the app holds.
fn unbound(files: &[SourceText], bound: &BTreeSet<String>) -> Vec<String> {
    headings_asked(files)
        .into_iter()
        .filter(|heading| !bound.contains(heading))
        .collect()
}

#[test]
fn every_section_shot_names_a_heading_that_exists() {
    let control = sample(
        "tests/ui_screens/sample.rs",
        "fn a() { heading(\"No Such Heading\"); }",
    );
    let bound = bound_labels();
    assert_eq!(unbound(&[control], &bound), ["No Such Heading"]);
    let files = screens();
    let asked = headings_asked(&files);
    for expected in [
        "Figures",
        "COLOR",
        "Color Variants",
        "Gem Data",
        "Crystal Axis",
        "Clarity",
        "Girdle & Edges",
        "Faceting Machine",
    ] {
        assert!(asked.contains(expected), "{expected}: {asked:?}");
    }
    assert_eq!(unbound(&files, &bound), [] as [String; 0]);
    assert_eq!(occurrences(&files, "section_into_view("), 0);
}

#[test]
fn every_section_shot_checks_its_heading_in_the_crop() {
    let files = screens();
    for (file, item) in [
        ("ri_shots.rs", "fn material_reference_designs_at("),
        ("ri_shots.rs", "fn preferences_figures_at("),
        ("axis_shots.rs", "fn stone_tab("),
        ("physics_shots.rs", "fn stone_group("),
        ("physics_shots.rs", "fn faceting_machine("),
        ("physics_shots.rs", "fn material_section("),
        ("physics_shots.rs", "fn material_curves("),
        ("library_shots.rs", "fn tilt_performance_export("),
        ("color_shots.rs", "fn tiles_shot("),
    ] {
        let body = item_of(&files, file, item);
        assert!(body.contains("holds_row("), "{file} {item}: {body}");
    }
}

#[test]
fn opening_the_optimize_tab_presses_nothing() {
    let shot = spoken_item(&screens(), "editor_shots.rs", "fn optimizer_1(");
    for part in [
        "press_on(",
        "pointer_press(",
        "click_first(",
        "invoke_preset_changed(",
        "invoke_accessible_default_action(",
    ] {
        assert!(!shot.contains(part), "{part}: {shot}");
    }
    for part in [
        "\"Optimize Objective\"",
        "optimize_tab_shown(",
        "inspector_shot(",
    ] {
        assert!(shot.contains(part), "{part}: {shot}");
    }
    let named = parts("ui/components/editor_inspector/optimize_tab.slint")
        .iter()
        .any(|part| {
            let tab = SlintTree::new(part);
            (0..tab.blocks().len()).any(|id| {
                tab.bindings(id).into_iter().any(|binding| {
                    binding.name == "accessible-label"
                        && binding.value == "\"Optimize Objective\""
                })
            })
        });
    assert!(named, "no group is labelled \"Optimize Objective\"");
}

#[test]
fn the_render_tab_is_photographed_with_its_defaults() {
    let files = screens();
    let prepare = item_of(&files, "kit.rs", "fn prepare(");
    assert_ne!(prepare, "");
    for raised in ["apply_samples(", "apply_resolution("] {
        assert!(!prepare.contains(raised), "{raised}: {prepare}");
    }
    for (file, item, parts) in [
        (
            "kit.rs",
            "fn publish_quality(",
            &["apply_samples(", "apply_resolution(", "quality_raised"][..],
        ),
        (
            "nav.rs",
            "fn set_view_mode(",
            &["picture_needs(", "publish_quality("][..],
        ),
        (
            "library_shots.rs",
            "fn parameters(",
            &["default_quality_shown("][..],
        ),
        (
            "design_shots.rs",
            "fn place_on(",
            &["default_quality_shown("][..],
        ),
    ] {
        let body = item_of(&files, file, item);
        for part in parts {
            assert!(body.contains(part), "{file} {item} {part}: {body}");
        }
    }
}

/// Where a shot makes a window of its own, or builds the rows of one by hand.
fn own_windows(files: &[SourceText]) -> Vec<String> {
    files
        .iter()
        .flat_map(|file| {
            let code = file.code();
            ["Window::new(", "harness_rebuild_paths_grid("]
                .into_iter()
                .filter(move |part| code.contains(part))
                .map(move |part| format!("{}: {part}", file.path()))
        })
        .collect()
}

#[test]
fn no_shot_makes_a_window_of_its_own() {
    let control = sample(
        "tests/ui_screens/sample.rs",
        "fn a() { let w = PathsWindow::new(); }",
    );
    assert_eq!(own_windows(&[control]).len(), 1);
    let files = screens();
    assert_eq!(own_windows(&files), [] as [String; 0]);
    let popout = item_of(&files, "paths_real.rs", "fn popout(");
    for part in ["invoke_pop_out()", "paths_window()", "gallery_shown("] {
        assert!(popout.contains(part), "{part}: {popout}");
    }
}
