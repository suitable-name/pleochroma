//! Source rules of what the browser's Rough Planner does while it waits for its Worker: the
//! layout list while a plan runs, the measuring of a rough and the words for a scan.

use super::{body, common::sources, common::web_app, of_kind, place, planner_screen, source};
use pleochroma_rules::{SlintTree, SourceText, squeezed};
use std::path::Path;

/// The Rust files under `src/planner` of the app, each with its code without white space.
fn planner_code(app: &Path) -> Vec<(String, String)> {
    sources(app, "src/planner", "rs")
        .into_iter()
        .map(|(path, text)| {
            let code = SourceText::new(&path, &text).expect("a Rust file").code();
            (path, squeezed(&code))
        })
        .collect()
}

/// How often `needle` stands in all files of `files`.
fn count_in(files: &[(String, String)], needle: &str) -> usize {
    files
        .iter()
        .map(|(_, code)| code.matches(needle).count())
        .sum()
}

#[test]
fn the_layout_list_is_written_only_when_no_plan_runs() {
    let Some(app) = web_app() else {
        return;
    };
    let planner = app.join("src/planner");
    let results = source(&planner, "results.rs");
    let push = body(&results, "push_results");
    let asked = place(&push, "is_running()", "push_results");
    let left = asked + place(&push[asked..], "return", "push_results");
    assert!(left < place(&push, "refresh_rows(", "push_results"));

    let allowed = [
        body(&source(&planner, "results/rows.rs"), "refresh_rows"),
        body(&results, "clear_outputs"),
        body(&results, "restore_previous"),
        body(&source(&planner, "mod.rs"), "reset_model"),
    ];
    let owned: usize = allowed
        .iter()
        .map(|text| text.matches("set_results(").count())
        .sum();
    assert_eq!(count_in(&planner_code(&app), "set_results("), owned);

    let outcome = source(&planner, "run/outcome.rs");
    let finish = body(&outcome, "finish");
    let ends = ["install(", "cancelled(", "fail("]
        .iter()
        .filter_map(|call| finish.find(call))
        .min()
        .expect("finish ends a run");
    assert!(place(&finish, "RunState::Idle", "finish") < ends);
    let cancel = body(&outcome, "cancel");
    assert!(place(&cancel, "RunState::Idle", "cancel") < place(&cancel, "cancelled(", "cancel"));
    let abandon = body(&source(&planner, "run/prepare.rs"), "abandon");
    assert!(place(&abandon, "RunState::Idle", "abandon") < place(&abandon, "fail(", "abandon"));
}

#[test]
fn the_planner_page_measures_no_rough_for_its_cards() {
    let Some(app) = web_app() else {
        return;
    };
    let files = planner_code(&app);
    for gone in ["ModelGeometry::of(", "measure_rough(", "volume_within("] {
        assert_eq!(count_in(&files, gone), 0, "{gone}");
    }
    assert_eq!(count_in(&files, "from_measured("), 1);
    let results = source(&app.join("src/planner"), "results.rs");
    let request = body(&results, "request_fill");
    place(&request, "from_measured(", "request_fill");
    place(&request, "state.plan_epoch!=epoch", "request_fill");
    place(
        &body(&results, "show_plan"),
        "request_fill(",
        "show_plan",
    );
}

#[test]
fn the_browser_asks_rust_whether_a_scan_is_read() {
    let Some(app) = web_app() else {
        return;
    };
    let mut cards = 0;
    let mut phrases = 0;
    for (path, file) in planner_screen(&app) {
        let flat = squeezed(file.text());
        for guess in [
            "base-kind==3&&RoughPlanModel.mesh-busy",
            "mesh-busy&&RoughPlanModel.base-kind==3",
            "mesh-busy?(RoughPlanModel.base-kind==3",
        ] {
            assert!(!flat.contains(guess), "{path} holds `{guess}`");
        }
        let tree = SlintTree::new(&file);
        for card in of_kind(&tree, "ScanCard") {
            cards += 1;
            let condition = squeezed(&tree.condition(card).unwrap_or_default());
            assert_eq!(condition, "RoughPlanModel.scan-card-shown", "{path}");
        }
        for id in 0..tree.blocks().len() {
            let under_reading = std::iter::once(id)
                .chain(tree.ancestors(id))
                .any(|at| {
                    tree.condition(at)
                        .is_some_and(|test| test.contains("scan-reading"))
                });
            for binding in tree.bindings(id) {
                let value = binding.value;
                if !value.contains("Reading the scan") && !value.contains("waits for the scan") {
                    continue;
                }
                phrases += 1;
                assert!(
                    under_reading || value.contains("scan-reading"),
                    "{path}: {value}"
                );
            }
        }
    }
    assert_eq!(cards, 1);
    assert_eq!(phrases, 3);

    let mut jobs = Vec::new();
    for (path, code) in planner_code(&app) {
        if !path.starts_with("src/planner/rough") {
            continue;
        }
        let parts: Vec<&str> = code.split("begin_mesh_job(").collect();
        for pair in parts.windows(2) {
            if !pair[0].ends_with("fn") {
                let call = pair[1].split(')').next().unwrap_or_default();
                assert!(call.contains("MeshJob::"), "{path}: {call}");
                jobs.push(call.contains("MeshJob::ReadScan"));
            }
        }
    }
    assert_eq!(jobs.len(), 3);
    assert_eq!(jobs.iter().filter(|&&reads| reads).count(), 1);

    let planner = app.join("src/planner");
    let rough = source(&planner, "rough.rs");
    for function in ["begin_mesh_job", "end_mesh_job"] {
        place(&body(&rough, function), "push_state(", function);
    }
    let scan = source(&planner, "rough/scan.rs");
    place(&body(&scan, "push"), "push_state(", "push");
}
