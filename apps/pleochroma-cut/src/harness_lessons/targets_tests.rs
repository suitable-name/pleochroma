//! Unit tests of [`super::targets`]: the table and the catalogue name the same targets, and
//! each row names the files that draw its outline.

use super::targets::{TARGETS, target};
use pleochroma_cut_test_support::app_source::sources;
use pleochroma_editor::guide::HIGHLIGHT_TARGETS;
use pleochroma_rules::{SourceText, flat};

/// The files that draw outlines for the whole editor, which no row names.
const NOT_NAMED_BY_ROWS: [&str; 2] = ["editor_view.slint", "editor_inspector.slint"];

/// Whether `code` draws the outline of the target `name`: it compares the guide's target with the
/// name, or lists it in a `targets` table.
fn draws(code: &str, name: &str) -> bool {
    let code = flat(code);
    code.contains(&format!("highlight_target == \"{name}\""))
        || (code.contains("property <[string]> targets:") && code.contains(&format!("\"{name}\"")))
}

#[test]
fn every_highlight_target_has_one_row() {
    let mut rows: Vec<&str> = TARGETS.iter().map(|row| row.name).collect();
    rows.sort_unstable();
    let mut listed: Vec<&str> = HIGHLIGHT_TARGETS
        .iter()
        .copied()
        .filter(|name| !name.is_empty())
        .collect();
    listed.sort_unstable();
    assert_eq!(rows, listed);
    assert_eq!(rows.len(), 49);

    assert!(target("solve_button").is_some_and(|row| !row.queries.is_empty()));
    assert!(target("no_such_target").is_none());
    assert!(target("").is_none());
    for row in TARGETS {
        assert!(!row.queries.is_empty(), "{}", row.name);
        assert!(!row.drawn_in.is_empty(), "{}", row.name);
    }
}

#[test]
fn every_row_names_the_files_that_draw_its_outline() {
    let files: Vec<(String, String)> = sources("ui/components", "slint")
        .iter()
        .map(|file| {
            (
                file.path().trim_start_matches("ui/components/").to_owned(),
                file.code_and_strings(),
            )
        })
        .collect();

    let mut not_drawn = Vec::new();
    for row in TARGETS {
        for path in row.drawn_in {
            let drawn = files
                .iter()
                .any(|(name, code)| name == path && draws(code, row.name));
            if !drawn {
                not_drawn.push(format!("{}: {path}", row.name));
            }
        }
    }
    assert_eq!(not_drawn, [] as [String; 0]);

    let mut not_named = Vec::new();
    for (path, code) in &files {
        if NOT_NAMED_BY_ROWS.contains(&path.as_str()) {
            continue;
        }
        for row in TARGETS {
            if draws(code, row.name) && !row.drawn_in.contains(&path.as_str()) {
                not_named.push(format!("{path}: {}", row.name));
            }
        }
    }
    assert_eq!(not_named, [] as [String; 0]);

    let sample = |text: &str| {
        SourceText::new("a.slint", text)
            .unwrap_or_else(|| panic!("read sample"))
            .code_and_strings()
    };
    let compared = sample("if GuideModel.highlight_target == \"save_button\": R {}");
    assert!(draws(&compared, "save_button"));
    let listed = sample("out property <[string]> targets: [\"\", \"snap_pill\"];");
    assert!(draws(&listed, "snap_pill"));
    let commented = sample("// if GuideModel.highlight_target == \"save_button\": R {}");
    assert!(!draws(&commented, "save_button"));

    let drawn_in = |name: &str| target(name).map(|row| row.drawn_in);
    for name in ["snap_pill", "slice_pill", "crystal_axis_toggle"] {
        assert_eq!(
            drawn_in(name),
            Some(&["solid_viewport/show_menu.slint"][..]),
            "{name}"
        );
    }
    assert_eq!(
        drawn_in("design_settings"),
        Some(&["editor_design_settings.slint", "design_panel.slint"][..])
    );
    // The Color Pattern step falls back to the Stone tab while the dialog is closed.
    let pattern = target("pattern_add_button").map(|row| format!("{:?}", row.queries));
    assert!(
        pattern.is_some_and(|queries| queries.ends_with("DockTab(\"stone\")]")),
        "the fallback of pattern_add_button"
    );
    assert_eq!(
        drawn_in("pattern_add_button"),
        Some(&["material_editor/color_pattern_section.slint"][..])
    );
}
