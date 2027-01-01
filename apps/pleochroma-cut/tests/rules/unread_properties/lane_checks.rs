//! Members the general rules cannot see: read back by Rust alone, hidden behind a field of the
//! same name, or gone together with the files that named them.

use pleochroma_cut_test_support::app_source::{production_sources, read, source, sources};
use pleochroma_rules::SourceText;

use super::{declarations, globals, tokens};

/// Whether `code` holds `name`, `_` and `-` being equal.
fn names(code: &str, name: &str) -> bool {
    code.replace('-', "_").contains(name)
}

/// The names of the fields of the struct `name` in `code`.
fn struct_fields<'a>(code: &'a str, name: &str) -> Vec<&'a str> {
    let head = format!("export struct {name} {{");
    let (_, rest) = code.split_once(&head).expect(name);
    let (body, _) = rest.split_once('}').expect("its end");
    body.split(',')
        .filter_map(|field| field.split_once(':'))
        .map(|(field, _)| field.trim())
        .collect()
}

#[test]
fn the_tune_chart_commands_are_gone() {
    let gone = "chart_commands";
    for file in production_sources().iter().chain(&sources("ui", "slint")) {
        assert!(!names(&file.code(), gone), "{}: {gone}", file.path());
    }
}

#[test]
fn the_paths_model_holds_what_is_drawn() {
    let code = source("ui/models/paths.slint").code();
    assert_eq!(
        struct_fields(&code, "PathsChip"),
        ["text", "tone", "direction", "tooltip"]
    );
    assert_eq!(
        struct_fields(&code, "PathsWeaknessRow"),
        ["sentence", "tooltip", "reported_only", "link", "layer"]
    );
    for card in ["PathsCard", "PathsBaseTile"] {
        assert!(!struct_fields(&code, card).contains(&"rocked_axis"), "{card}");
    }
    assert!(!code.contains("in property <int> stage:"));
}

/// The manual Design Paths builder has one owner for every property and callback.
#[test]
fn the_manual_paths_builder_has_one_owner() {
    let ports = sources("ui", "slint")
        .iter()
        .flat_map(|file| globals(file.path(), file.text()))
        .flat_map(|global| declarations(&global, &tokens(&global.body)))
        .map(|(_, member)| member)
        .filter(|member| member.name.starts_with("builder-"))
        .collect::<Vec<_>>();
    let mut names = Vec::new();
    for port in &ports {
        assert_eq!(port.global, "PathBuilderModel", "{}", port.label());
        assert_eq!(port.path, "ui/models/path_builder.slint", "{}", port.label());
        names.push(port.name.as_str());
    }
    names.sort_unstable();
    assert_eq!(
        names,
        [
            "builder-angle",
            "builder-angle-hint",
            "builder-apply",
            "builder-cancel",
            "builder-index-set",
            "builder-index-sets",
            "builder-intro",
            "builder-kind",
            "builder-meet",
            "builder-meets",
            "builder-meets-enabled",
            "builder-meets-placeholder",
            "builder-merge-reach",
            "builder-note",
            "builder-open",
            "builder-partner",
            "builder-partners",
            "builder-probe",
            "builder-probe-partners",
            "builder-probe-tier",
            "builder-refusal",
            "builder-refusal-on-angle",
            "builder-side",
            "builder-status",
            "builder-teeth",
            "builder-title",
            "builder-update",
            "builder-updates",
        ]
    );
}

#[test]
fn the_saved_plan_callbacks_have_callers_and_the_picture_flag_is_gone() {
    let planner: Vec<String> = sources("ui/components/rough_planner", "slint")
        .iter()
        .map(SourceText::code)
        .collect();
    for call in [
        "open_saved",
        "delete_saved",
        "export_saved",
        "show_result_in_library",
    ] {
        let call = format!("RoughPlanModel.{call}(");
        assert!(planner.iter().any(|code| code.contains(&call)), "{call}");
    }

    let flag = concat!("thumbnails", "_pending");
    let files = sources("ui", "slint")
        .into_iter()
        .chain(sources("src", "rs"))
        .chain(sources("tests", "rs"));
    for file in files {
        assert!(!names(&file.code(), flag), "{}: {flag}", file.path());
    }
    let fixture = read("scripts/ui_fixtures/rough_planner.py");
    assert!(!names(&fixture, flag), "the planner fixture: {flag}");
}

#[test]
fn the_queue_model_has_one_status_text() {
    let gone = "queue_status_tooltip";
    for file in production_sources().iter().chain(&sources("ui", "slint")) {
        assert!(!names(&file.code(), gone), "{}: {gone}", file.path());
    }
}
