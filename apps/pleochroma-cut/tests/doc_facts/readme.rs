//! What the README and the technical pages say about the window, the export folder, the
//! paths, the tabs and the compute choices.

use pleochroma_cut_test_support::{
    app_source::{self, production_sources, source, sources},
    markdown::Page,
};
use pleochroma_rules::SlintTree;

const EXPORT_FOLDER_QUESTION: &str = "Choose an Export Folder";

/// The value of the direct binding `name` of the block `id`.
fn binding_of(tree: &SlintTree, id: usize, name: &str) -> Option<String> {
    tree.bindings(id)
        .into_iter()
        .find(|binding| binding.name == name)
        .map(|binding| binding.value)
}

#[test]
fn every_window_sets_the_icon_the_readme_names() {
    let mut windows = 0;
    for file in sources("ui", "slint") {
        let tree = SlintTree::new(&file);
        for (id, block) in tree.blocks().iter().enumerate() {
            if block.component.is_none() || block.kind != "Window" {
                continue;
            }
            windows += 1;
            let icon = binding_of(&tree, id, "icon").unwrap_or_default();
            assert!(
                icon.contains("assets/icon.png\")"),
                "{}: {icon:?}",
                file.path()
            );
        }
    }
    assert!(windows >= 10, "{windows}");

    let section = Page::open("README.md").section("Icon and Console Behavior");
    for said in [
        "assets/icon.png",
        "assets/icon.ico",
        "because a window does not take the icon of the executable",
    ] {
        assert!(section.contains(said), "{said}: {section}");
    }
    assert!(app_source::read("build.rs").contains("\"assets/icon.ico\""));
}

#[test]
fn the_pages_name_the_question_for_the_export_folder() {
    let mut titles = Vec::new();
    for path in [
        "src/gui/render/render_export/wiring.rs",
        "src/gui/tilt/video_export/mod.rs",
    ] {
        let code = source(path).code_and_strings();
        for chunk in code.split("PickerKind::PickFolder").skip(1) {
            let title = chunk
                .split_once("title: Some(\"")
                .and_then(|(_, rest)| rest.split_once('"'))
                .map(|(title, _)| title.to_owned());
            titles.push(title.unwrap_or_default());
        }
    }
    assert_eq!(titles, [EXPORT_FOLDER_QUESTION; 3]);

    let export = Page::open("docs/export.md");
    let readme = Page::open("README.md");
    let quoted = format!("\"{EXPORT_FOLDER_QUESTION}\"");
    assert!(export.flat().contains(&quoted), "{quoted}");
    for page in [&export, &readme] {
        assert!(page.flat().contains("`export_directory`"));
    }
    assert!(!readme.flat().contains("Exports are unaffected by this"));
}

/// How many text fields of `path` have a `text` that names `bound`, or all of them for an empty
/// `bound`.
fn text_fields(path: &str, bound: &str) -> usize {
    const FIELDS: [&str; 5] = [
        "LineEdit",
        "TextEdit",
        "FollowField",
        "TypedField",
        "TypedText",
    ];
    let tree = SlintTree::new(&source(path));
    tree.blocks()
        .iter()
        .enumerate()
        .filter(|(_, block)| FIELDS.contains(&block.kind.as_str()))
        .filter(|(id, _)| {
            bound.is_empty()
                || binding_of(&tree, *id, "text").is_some_and(|value| value.contains(bound))
        })
        .count()
}

#[test]
fn only_the_certificate_folder_is_a_field_beside_a_picker() {
    let fields = [
        text_fields("ui/components/remote_worker_dialog.slint", "form_cert_dir"),
        text_fields(
            "ui/components/export_dialog/output_location.slint",
            "ExportModel.directory",
        ),
        text_fields(
            "ui/components/settings_dialog/environment_map_section.slint",
            "",
        ),
    ];
    assert_eq!(fields, [1, 0, 0]);

    let readme = Page::open("README.md");
    assert!(
        readme
            .flat()
            .contains("The certificate folder of the coordinator can also be typed or pasted.")
    );
    let export = Page::open("docs/export.md");
    for said in ["**Change...**", "**Choose...**", "**Browse...**"] {
        assert!(export.flat().contains(said), "{said}");
    }
}

#[test]
fn the_readme_names_the_places_and_tabs_of_the_window() {
    let panel = SlintTree::new(&source("ui/components/design_panel.slint"));
    let labels = (0..panel.blocks().len())
        .filter_map(|id| binding_of(&panel, id, "labels"))
        .find(|value| value.contains("\"Tiers\""))
        .expect("the labels of the tab row");
    let labels: Vec<&str> = labels.split('"').skip(1).step_by(2).collect();
    assert_eq!(labels.len(), 4, "{labels:?}");

    let readme = app_source::read("README.md");
    let paragraph = readme
        .split("\n\n")
        .find(|paragraph| paragraph.starts_with("`MainWindow` (`ui/app.slint`) layout"))
        .expect("the paragraph on the layout");
    let paragraph = Page::of(paragraph);
    let places = ["Design", "Cutting Instructions", "Files & Downloads"];
    for name in labels.iter().copied().chain(places) {
        let bold = format!("**{name}**");
        assert!(paragraph.flat().contains(&bold), "{bold}");
    }
    let screen = sources("ui", "slint");
    for place in places {
        assert!(
            screen
                .iter()
                .any(|file| file.literals().iter().any(|literal| literal.text == place)),
            "{place}"
        );
    }
    for gone in ["3D viewport", "attachments", "Edit sub-tab"] {
        assert!(!readme.contains(gone), "{gone}");
    }
}

#[test]
fn the_docs_name_the_three_compute_choices() {
    let export = Page::open("docs/export.md");
    let mut program = sources("ui", "slint");
    program.extend(production_sources());
    for choice in ["Local Only", "Remote Only", "Local + Remote"] {
        let bold = format!("**{choice}**");
        assert!(export.flat().contains(&bold), "{bold}");
        assert!(
            program
                .iter()
                .any(|file| file.literals().iter().any(|literal| literal.text == choice)),
            "{choice}"
        );
    }
    for gone in ["Compute: Both", "Compute: Remote"] {
        assert!(!export.flat().contains(gone), "{gone}");
    }

    let benchmark = Page::open("docs/live-render-benchmark.md");
    for gone in ["Ray Traced", "Path Traced"] {
        assert!(!benchmark.flat().contains(gone), "{gone}");
    }
    let settings = app_source::read("docs/settings.md");
    assert!(settings.contains("\n### Side Panel, Output Defaults and Stone Effects\n"));
}
