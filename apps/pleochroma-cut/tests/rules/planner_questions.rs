//! The modules of the Rough Planner's run test their own code: the core's functions are tested
//! in the core. Rust alone opens and closes the planner's two replace questions.

use pleochroma_cut_test_support::app_source::{source, sources};
use pleochroma_rules::flat;

/// Whether `code`, folded to one line, assigns the property `name` of the planner's model.
fn assigned(code: &str, name: &str) -> bool {
    let property = format!("RoughPlanModel.{name} =");
    let folded = flat(code);
    folded
        .match_indices(&property)
        .any(|(at, _)| !folded[at + property.len()..].starts_with('='))
}

#[test]
fn rust_alone_opens_and_closes_the_planner_questions() {
    assert!(assigned(
        "RoughPlanModel.confirm_replace_open = false;",
        "confirm_replace_open"
    ));
    assert!(!assigned(
        "if RoughPlanModel.confirm_replace_open == true",
        "confirm_replace_open"
    ));

    let declared = flat(&source("ui/models/rough_plan.slint").code());
    let properties = [
        ("bool", "confirm_replace_open"),
        ("int", "confirm_replace_count"),
        ("bool", "confirm_overwrite_open"),
        ("string", "confirm_overwrite_name"),
        ("string", "confirm_overwrite_detail"),
    ];
    let files = sources("ui", "slint");
    for (kind, name) in properties {
        assert!(
            declared.contains(&format!("in property <{kind}> {name}")),
            "{name} is no input"
        );
        assert!(
            !declared.contains(&format!("in-out property <{kind}> {name}")),
            "{name} is written from both sides"
        );
        for file in &files {
            assert!(
                !assigned(&file.code(), name),
                "{} assigns {name}",
                file.path()
            );
        }
    }
}

/// Whether `code`, folded to one line, imports something of the core only for tests.
fn borrows_core_for_tests(code: &str) -> bool {
    let folded = flat(code);
    ["use pleochroma_cut_core", "pub use pleochroma_cut_core"]
        .iter()
        .any(|import| folded.contains(&format!("#[cfg(test)] {import}")))
}

#[test]
fn no_module_of_the_run_borrows_core_code_for_its_tests() {
    assert!(borrows_core_for_tests(
        "#[cfg(test)]\nuse pleochroma_cut_core::a;"
    ));
    assert!(!borrows_core_for_tests("#[cfg(test)]\nmod tests;"));

    let production: Vec<_> = sources("src/gui/rough_plan/run", "rs")
        .into_iter()
        .filter(|file| {
            let name = file.path().rsplit('/').next().unwrap_or_default();
            name != "tests.rs" && !name.ends_with("_tests.rs") && !name.starts_with("tests_")
        })
        .collect();
    let borrowing: Vec<_> = production
        .iter()
        .filter(|file| borrows_core_for_tests(&file.code()))
        .map(|file| file.path().to_owned())
        .collect();
    assert!(borrowing.is_empty(), "{borrowing:?}");
    let run = production
        .iter()
        .find(|file| file.path() == "src/gui/rough_plan/run/mod.rs")
        .expect("the module of the run");
    assert!(!run.code().contains("fn validate_model"));
}
