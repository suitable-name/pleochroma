//! The comments of Design Paths, of the look tabs and of the color controls state the present rule.

use pleochroma_cut_test_support::app_source::{app_root, parts, source, sources};
use pleochroma_rules::{SourceText, flat};

#[test]
fn the_comments_of_the_color_controls_say_what_they_do() {
    for (name, gone) in [
        (
            "chromophore_picker.slint",
            "are reached with the mouse or a screen reader's default action",
        ),
        ("color_picker.slint", "by the fantasy mode's"),
        ("color_section.slint", "fitted to the three bands"),
        ("color_section.slint", "free color picker"),
        ("optics_sliders.slint", "moved to the Gem Data section"),
    ] {
        let lines: Vec<String> = parts(&format!("ui/components/material_editor/{name}"))
            .iter()
            .flat_map(pleochroma_rules::SourceText::comments)
            .map(|line| line.text)
            .collect();
        let comments = flat(&lines.join(" "));
        assert!(!comments.is_empty(), "{name}");
        assert!(!comments.contains(gone), "{name}: {gone}");
    }
}

fn numbered_plan_comments(file: &SourceText) -> Vec<usize> {
    file.comments().iter().filter_map(|line| {
        let words: Vec<_> = line.text.split(|ch: char| !ch.is_ascii_alphanumeric())
            .filter(|word| !word.is_empty())
            .collect();
        words.windows(2)
            .any(|pair| pair[0].eq_ignore_ascii_case("blueprint")
                && pair[1].starts_with(|ch: char| ch.is_ascii_digit()))
            .then_some(line.line)
    }).collect()
}

#[test]
fn no_comment_names_a_work_plan() {
    let source = SourceText::new(
        "sample.rs",
        concat!("// blue", "print 2.7\nconst TEXT: &str = \"blue", "print 2.7\";\n"),
    ).expect("a Rust sample");
    assert_eq!(numbered_plan_comments(&source), [1]);

    let findings: Vec<_> = sources("ui", "slint").into_iter()
        .chain(sources("src", "rs"))
        .chain(sources("tests", "rs"))
        .flat_map(|file| {
            let path = file.path().to_owned();
            numbered_plan_comments(&file).into_iter().map(move |line| format!("{path}:{line}"))
        })
        .collect();
    assert!(findings.is_empty(), "{}", findings.join("\n"));
}

fn documented_function_exists(reference: &str) -> bool {
    let Some((module, name)) = reference.rsplit_once("::") else {
        return false;
    };
    let base = format!("src/{}", module.replace("::", "/"));
    let declaration = format!("fn {name}(");
    [format!("{base}.rs"), format!("{base}/mod.rs")].iter()
        .filter(|path| app_root().join(path).is_file())
        .any(|path| !crate::hits("SLINT_COMMENT_FUNCTION", &source(path), &[&declaration]).is_empty())
}

#[test]
fn the_custom_material_comment_names_the_actual_opening_function() {
    let dialog = source("ui/components/material_editor_dialog.slint");
    let references: Vec<_> = dialog.comments().into_iter()
        .flat_map(|line| {
            line.text.split(|ch: char| !(ch.is_ascii_alphanumeric() || matches!(ch, '_' | ':')))
                .filter(|word| word.starts_with("gui::") && word.ends_with("::push_selected_custom_material_fields"))
                .map(str::to_owned)
                .collect::<Vec<_>>()
        })
        .collect();
    let [reference] = references.as_slice() else {
        panic!("one comment names the opening function: {references:?}");
    };
    assert!(documented_function_exists(reference), "{reference}");
    assert!(!documented_function_exists(
        "gui::optics::custom_materials::push_selected_custom_material_fields"
    ));
}

#[test]
fn no_comment_of_design_paths_points_to_a_plan() {
    for path in [
        "ui/components/path_card.slint",
        "ui/components/path_detail.slint",
        "ui/components/paths_gallery.slint",
        "ui/components/app/tab_3d_content.slint",
        "ui/paths_window.slint",
        "ui/models/paths.slint",
        "ui/components/parameters_panel/rig_gallery.slint",
        "ui/components/parameters_panel/stone_tab.slint",
    ] {
        let lines: Vec<String> = parts(path)
            .iter()
            .flat_map(pleochroma_rules::SourceText::comments)
            .map(|line| line.text)
            .collect();
        let comments = flat(&lines.join(" ")).to_lowercase();
        assert!(!comments.is_empty(), "{path}");
        for gone in [
            "blueprint",
            "rule 4",
            "rule 5",
            "rule 6",
            "rule 8",
            "about 400 px",
            "about 235 px",
            "the control it replaces",
            "as the dropdown's entries had",
            "the former gem data card",
        ] {
            assert!(!comments.contains(gone), "{path}: {gone}");
        }
    }
}
