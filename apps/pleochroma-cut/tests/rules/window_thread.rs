//! What the window thread must not do: a call of `Design::solve` in shipped code stands only
//! where a worker runs it, and [`ON_A_WORKER`] says which.

use std::collections::BTreeMap;

use pleochroma_cut_test_support::app_source::{production_sources, source};
use pleochroma_rules::{Breach, SourceText};

use super::hits;

pub const RULE: &str = "solve_on_window_thread";

/// The calls that solve a design on the calling thread, including `solve_aligned` for masts
/// with provenance and `solved_arrangement` for the resulting planes.
const FORMS: &[&str] = &[
    ".solve()",
    ".solve_with(",
    ".solve_aligned()",
    "solved_arrangement(",
];

/// Every shipped call: `(file, count, which thread runs it)`.
const ON_A_WORKER: &[(&str, usize, &str)] = &[
    (
        "src/gui/color_pattern/render_caches.rs",
        1,
        "the color pattern preview worker",
    ),
    (
        "src/gui/editor/callbacks/retarget_actions/optimize_run/probe.rs",
        1,
        "the thread of the Retarget search",
    ),
    (
        "src/gui/editor/callbacks/retarget_actions/snapshot.rs",
        1,
        "the thread that solves the original of a Retarget",
    ),
    ("src/gui/editor/explore/detail.rs", 1, "the Paths detail worker"),
    ("src/gui/editor/explore/pictures.rs", 1, "the Paths pictures thread"),
    ("src/gui/editor/explore/run.rs", 1, "the Paths run thread"),
    (
        "src/gui/editor/finished_stone.rs",
        1,
        "a worker that resolves the finished stone",
    ),
    (
        "src/gui/editor/history_panel/render.rs",
        1,
        "the history thumbnails thread",
    ),
    (
        "src/gui/editor/loading/catalogue_planes.rs",
        1,
        "the library detail and batch threads",
    ),
    (
        "src/gui/editor/optimize_panel/pattern_job.rs",
        1,
        "the pattern optimize thread",
    ),
    ("src/gui/editor/optimize_solve.rs", 1, "the optimize search thread"),
    ("src/gui/editor/solve_service.rs", 1, "the worker of the solve service"),
    (
        "src/gui/editor/templates/thumbnails.rs",
        1,
        "the worker of the template thumbnails",
    ),
    (
        "src/gui/editor/view/panel.rs",
        1,
        "the empty placeholder, before the first frame",
    ),
    (
        "src/gui/solid_preview/cut_slider.rs",
        1,
        "only without masts, which the color pattern preview worker passes",
    ),
];

fn found_in(source: &SourceText) -> Vec<Breach> {
    hits(RULE, source, FORMS)
}

/// One message for each row that does not say what `found` holds or says no reason, and for
/// each file of `found` without a row.
fn compare(found: &BTreeMap<String, usize>, allowed: &[(&str, usize, &str)]) -> Vec<String> {
    let mut problems = Vec::new();
    for &(file, count, reason) in allowed {
        if reason.trim().is_empty() {
            problems.push(format!("{file}: the row has no reason"));
        }
        let actual = found.get(file).copied().unwrap_or_default();
        if actual != count {
            problems.push(format!("{file}: the table says {count}, the file has {actual}"));
        }
    }
    for file in found.keys() {
        if !allowed.iter().any(|row| row.0 == file) {
            problems.push(format!("{file}: solves a design and has no row"));
        }
    }
    problems
}

#[test]
fn the_window_thread_solves_no_design() {
    let samples: &[(&str, usize)] = &[
        ("fn f() { design.solve(); }", 1),
        ("fn f() {\n    design\n        .solve_with(control);\n}", 1),
        ("// design.solve()\nfn f() {}", 0),
        ("fn f() { let a = solved_arrangement(design); }", 1),
        ("use core::measure::{SolvedArrangement, solved_arrangement};", 0),
        ("fn f() { design.solve_aligned(); }", 1),
        ("fn f() {\n    design\n        .solve_aligned(\n        );\n}", 1),
        ("// design.solve_aligned()\nfn f() {}", 0),
        ("fn f() { self.resolve_aligned(); self.solve_aligned_preview(); }", 0),
        ("fn f() { self.resolve_with(superseded); }", 0),
        ("fn f() { self.refresh_from_solve_with(ui); }", 0),
        ("#[cfg(test)]\nmod tests {\n    fn f() { design.solve(); }\n}", 0),
    ];
    for &(text, expected) in samples {
        let source = SourceText::new("a.rs", text)
            .unwrap_or_else(|| panic!("read sample"))
            .without_test_items(&["ui-harness"]);
        assert_eq!(found_in(&source).len(), expected, "{text}");
    }
    let found = BTreeMap::from([("a.rs".to_owned(), 1)]);
    assert_eq!(compare(&found, &[("a.rs", 1, "a worker")]), [] as [String; 0]);
    assert_eq!(
        compare(&found, &[]),
        ["a.rs: solves a design and has no row"]
    );

    let mut counts = BTreeMap::new();
    for source in production_sources() {
        let found = found_in(&source).len();
        if found > 0 {
            counts.insert(source.path().to_owned(), found);
        }
    }
    let problems = compare(&counts, ON_A_WORKER);
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// The calls that run the whole manufacturability pass on the calling thread.
const PASS_FORMS: &[&str] = &[
    "solved_manufacturability_warnings(",
    "solved_manufacturability_warnings_until(",
    "tier_items_from_solved(",
];

/// The files that may make one of [`PASS_FORMS`]: `(file, which thread runs it)`.
const PASS_ON_A_WORKER: &[(&str, &str)] = &[
    (
        "src/gui/editor/auto_solve/dispatch.rs",
        "the background solve worker",
    ),
    (
        "src/gui/editor/view/solved_panel.rs",
        "the panel the solve worker and the plan worker build",
    ),
    (
        "src/gui/solid_preview/preview_state/plan_worker.rs",
        "the plan worker",
    ),
];

/// The breaches of a file that may not run the pass.
fn passes_in(source: &SourceText) -> Vec<Breach> {
    if PASS_ON_A_WORKER.iter().any(|row| row.0 == source.path()) {
        return Vec::new();
    }
    hits(RULE, source, PASS_FORMS)
}

#[test]
fn no_pass_runs_on_the_window_thread() {
    let call = "fn f() { tier_items_from_solved(design, solved, n_d); }";
    let samples: &[(&str, &str, usize)] = &[
        ("a.rs", call, 1),
        ("src/gui/editor/view/solved_panel.rs", call, 0),
        ("a.rs", "fn f() { solved_manufacturability_warnings_until(d, s, stop); }", 1),
        ("a.rs", "/// [`tier_items_from_solved(`] does it.\nfn f() {}", 0),
        ("a.rs", "fn f() { tier_items_from_solved_with_warnings(d, s, n, w); }", 0),
    ];
    for &(path, text, expected) in samples {
        let source = SourceText::new(path, text).unwrap_or_else(|| panic!("read sample"));
        assert_eq!(passes_in(&source).len(), expected, "{path}: {text}");
    }
    assert!(PASS_ON_A_WORKER.iter().all(|row| !row.1.is_empty()));

    let mut problems = Vec::new();
    for source in production_sources() {
        for breach in passes_in(&source) {
            problems.push(format!("{}:{}: {}", breach.path, breach.line, breach.text));
        }
        if source.path().starts_with("src/") && source.code().contains("FindingsPass") {
            problems.push(format!("{}: names FindingsPass", source.path()));
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// The forms that convert planes for the tracer.
const CONVERSIONS: &[&str] = &["GpuFacetPlane::try_new(", "to_gpu_planes(", "tracer_planes("];

/// Whether `path` is the sink that lands a solid frame on the window thread.
fn is_sink(path: &str) -> bool {
    path == "src/gui/solid_sink.rs" || path.starts_with("src/gui/solid_sink/")
}

fn conversions_in(source: &SourceText) -> Vec<Breach> {
    hits("plane_conversion_on_window_thread", source, CONVERSIONS)
}

#[test]
fn the_sink_converts_no_plane() {
    let samples: &[(&str, usize)] = &[
        ("fn f() { let planes = tracer_planes(&list); }", 1),
        ("fn f() { to_gpu_planes(&list); GpuFacetPlane::try_new(n, d); }", 2),
        ("fn f() { let planes = frame.tracer_planes; }", 0),
        ("// tracer_planes(list)\nfn f() {}", 0),
    ];
    for &(text, expected) in samples {
        let source = SourceText::new("a.rs", text).unwrap_or_else(|| panic!("read sample"));
        assert_eq!(conversions_in(&source).len(), expected, "{text}");
    }

    let mut files = 0;
    let mut problems = Vec::new();
    for source in production_sources() {
        if !is_sink(source.path()) {
            continue;
        }
        files += 1;
        for breach in conversions_in(&source) {
            problems.push(format!("{}:{}: {}", breach.path, breach.line, breach.text));
        }
    }
    assert!(files >= 4, "the sink's files were not read: {files}");
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// The text of `item` in `code`, from its name to the brace that closes its body.
fn body_of<'a>(code: &'a str, item: &str) -> &'a str {
    let start = code.find(item).unwrap_or_else(|| panic!("no {item}"));
    let mut depth = 0_usize;
    for (at, character) in code[start..].char_indices() {
        match character {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return &code[start..=start + at];
                }
            }
            _ => {}
        }
    }
    panic!("{item} has no closing brace");
}

/// The calls of `body` that solve a design or plan a run that needs a solve.
fn solving_calls(body: &str) -> Vec<&'static str> {
    [
        ".solve(",
        "build_run_plan",
        "prepare_anchor_hinges",
        "measure_anchor_hinges",
        "planned_lanes",
    ]
    .into_iter()
    .filter(|call| body.contains(call))
    .collect()
}

#[test]
fn the_click_reads_the_form_and_solves_nothing() {
    for (file, item) in [
        (
            "src/gui/editor/callbacks/solve_actions/optimize_run.rs",
            "fn begin_tier_optimize_run(",
        ),
        ("src/gui/editor/optimize_panel/mod.rs", "fn draft_from_ui("),
    ] {
        let code = source(file).code();
        assert_eq!(
            solving_calls(body_of(&code, item)),
            Vec::<&str>::new(),
            "{item}"
        );
    }
    let sample = "fn sample() { let plan = build_run_plan(design, &form); }";
    assert_eq!(
        solving_calls(body_of(sample, "fn sample(")),
        ["build_run_plan"]
    );
}
