//! The guide driver uses the app's controls.

use pleochroma_cut_test_support::app_source::{source, sources};
use pleochroma_rules::{Breach, SourceText};

use super::hits;

fn direct_lines(source: &SourceText) -> Vec<String> {
    source.code().lines().map(str::trim).filter(|line| {
        (line.contains("invoke_") || line.contains(".set_") || line.contains("Model::set_"))
            && !line.contains(".set_context(")
            && !line.contains(".set_size(")
    }).map(str::to_owned).collect()
}

#[test]
fn the_guide_driver_never_stands_in_for_the_app() {
    for (sample, expected) in [
        (r#"callback: Some("EditorModel.invoke_solve"),"#, 0),
        (r#"named("Model.invoke_go_on"); model.invoke_go_on();"#, 1),
        ("model.set_value(1);", 1),
        ("EditorModel::set_x(&m, 1);", 1),
        ("model.invoke_go_on();", 1),
        ("// model.set_value(1)", 0),
        (r#"report.set_context("x");"#, 0),
        ("window.set_size(s);", 0),
        ("self.set = 1;", 0),
    ] {
        let sample = SourceText::new("a.rs", sample).unwrap_or_else(|| panic!("read sample"));
        assert_eq!(direct_lines(&sample).len(), expected, "{}", sample.text());
    }

    let mut files = sources("tests/ui_harness/scenarios/tutorials/drive", "rs");
    files.push(source("tests/ui_harness/scenarios/tutorials/drive.rs"));
    files.extend(sources("src", "rs").into_iter()
        .filter(|file| file.path().starts_with("src/harness_routes")));
    assert!(files.iter().any(|file| file.path() == "src/harness_routes.rs"));
    assert!(files.iter().any(|file| file.path().starts_with("src/harness_routes/")));
    for file in files {
        let violations = direct_lines(&file);
        assert!(violations.is_empty(), "{} drives the app past its controls:\n{}",
            file.path(), violations.join("\n"));
    }
}

fn material_editor_opened_by_hand(source: &SourceText) -> Vec<Breach> {
    hits(
        "harness_material_editor_opened_by_hand",
        source,
        &[
            "set_material_editor_open(true)",
            "set_material_editor_open(true,)",
        ],
    )
}

#[test]
fn no_scenario_opens_the_material_editor_by_hand() {
    for (sample, expected) in [
        ("viewport.set_material_editor_open(true);", 1),
        ("viewport\n    .set_material_editor_open(\n        true,\n    );", 1),
        ("viewport.set_material_editor_open(false);", 0),
        ("material_editor::open_on(&ui, \"\");", 0),
        ("// viewport.set_material_editor_open(true);", 0),
        ("let example = \"viewport.set_material_editor_open(true);\";", 0),
    ] {
        let source = SourceText::new("tests/ui_harness/scenarios/example.rs", sample)
            .expect("a Rust source sample");
        assert_eq!(material_editor_opened_by_hand(&source).len(), expected, "{sample}");
    }

    let breaches: Vec<_> = sources("tests/ui_harness/scenarios", "rs")
        .iter()
        .flat_map(material_editor_opened_by_hand)
        .collect();
    assert!(breaches.is_empty(), "{breaches:#?}");
}
