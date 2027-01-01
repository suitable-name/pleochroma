//! Rules that hold a scenario to the places in the app it is named after.

use pleochroma_cut_test_support::app_source::{source, sources};
use pleochroma_rules::{SlintTree, SourceText, squeezed};

/// Each file that can open the Export dialog, with the route of the scenario that takes it.
///
/// The empty route is the header's chip: it shows a running export, and the scenarios of a
/// running export press it.
const EXPORT_OPENERS: [(&str, &str); 5] = [
    ("src/gui/commands/run.rs", "palette"),
    ("ui/app.slint", ""),
    ("ui/components/attachments_view.slint", "Files"),
    ("ui/components/gem_viewport/view_menus.slint", "toolbar"),
    (
        "ui/components/parameters_panel/render_output_tab.slint",
        "Render tab",
    ),
];

/// The ways a file opens the dialog, without white space.
const OPENING_FORMS: [&str; 3] = [
    "ExportModel.is_open=true",
    "CommandModel.run(\"tools.export_render\")",
    "global::<ExportModel>().set_is_open(true)",
];

fn opens_the_export_dialog(source: &SourceText) -> bool {
    let text = squeezed(&source.code_and_strings());
    OPENING_FORMS.iter().any(|form| text.contains(form))
}

/// The one scenario file whose code holds `head`.
fn scenario_file_with(head: &str) -> SourceText {
    let mut homes: Vec<SourceText> = Vec::new();
    for file in sources("tests/ui_harness/scenarios", "rs") {
        if file.code().contains(head) {
            homes.push(file);
        }
    }
    assert_eq!(homes.len(), 1, "files with `{head}`");
    homes.remove(0)
}

#[test]
fn every_way_to_the_export_dialog_has_a_route() {
    let samples = [
        ("ui/a.slint", "clicked => { ExportModel.is_open = true; }", true),
        (
            "ui/a.slint",
            "clicked => { CommandModel.run(\"tools.export_render\"); }",
            true,
        ),
        (
            "src/gui/a.rs",
            "ui.global::<ExportModel>().set_is_open(true);",
            true,
        ),
        ("ui/a.slint", "ExportModel.is_open = false;", false),
        ("ui/a.slint", "// ExportModel.is_open = true;", false),
        ("ui/a.slint", "RiChartModel.is_open = true;", false),
    ];
    for (path, text, expected) in samples {
        let sample = SourceText::new(path, text).expect("a source sample");
        assert_eq!(opens_the_export_dialog(&sample), expected, "{text}");
    }

    let mut openers = Vec::new();
    for (folder, extension) in [("ui", "slint"), ("src/gui", "rs")] {
        for file in sources(folder, extension) {
            if opens_the_export_dialog(&file) {
                openers.push(file.path().to_owned());
            }
        }
    }
    openers.sort_unstable();
    assert_eq!(openers, EXPORT_OPENERS.map(|(file, _)| file));

    let scenario = scenario_file_with("fn export_dialog_opens(");
    let literals = scenario.literals();
    for (_, route) in EXPORT_OPENERS {
        if !route.is_empty() {
            assert!(
                literals.iter().any(|literal| literal.text == route),
                "no route {route:?} in {}",
                scenario.path()
            );
        }
    }
}

#[test]
fn the_source_badge_is_found_by_its_component() {
    let tree = SlintTree::new(&source("ui/components/cutting_table.slint"));
    let kinds: Vec<&str> = tree
        .blocks()
        .iter()
        .enumerate()
        .filter(|&(id, _)| {
            tree.bindings(id).iter().any(|binding| {
                binding.name == "text"
                    && ["source_text", "source_short"]
                        .iter()
                        .any(|name| binding.value.contains(name))
            })
        })
        .map(|(_, block)| block.kind.as_str())
        .collect();
    assert_eq!(kinds, ["SourceBadge"; 3]);

    let scenario = scenario_file_with("fn badges(");
    assert!(
        scenario
            .literals()
            .iter()
            .any(|literal| literal.text == "SourceBadge"),
        "{} does not look for the badge",
        scenario.path()
    );
    assert!(!scenario.code().contains("WORDINGS"), "{}", scenario.path());
}
