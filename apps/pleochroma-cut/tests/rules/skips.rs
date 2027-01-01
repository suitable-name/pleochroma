//! A test that skips says so past the capture of the test runner, so the summary of a round
//! can name it: `skip::report` in the app, `test_designs::report_skip` in the crates below it.
//! The runner hides what `println!` and `eprintln!` of a passed test print.

use pleochroma_cut_test_support::app_source::sources;
use pleochroma_rules::{Breach, SourceText, squeezed};

/// The crates below the app whose tests report their skips as the app's do.
const CRATES: [&str; 10] = [
    "pleochroma-solid",
    "pleochroma-editor",
    "pleochroma-vault",
    "pleochroma-cut-core",
    "pleochroma-formats",
    "pleochroma-web-core",
    "pleochroma",
    "pleochroma-mobile-core",
    "pleochroma-net",
    "pleochroma-rules",
];

/// The folders of the app whose runner prints everything, so a print there is seen.
const PRINTING: [&str; 4] = [
    "src/harness_",
    "tests/ui_harness/",
    "tests/ui_screens/",
    "tests/tutorial_videos/",
];

/// One breach for each `println!` or `eprintln!` whose text speaks of a skip. A line of a
/// timing run that is started by hand begins with `MEASURE ` and does not count.
fn hidden_skips(source: &SourceText) -> Vec<Breach> {
    let lines: Vec<&str> = source.text().lines().map(str::trim).collect();
    let mut from = 0;
    source
        .literals()
        .into_iter()
        .filter_map(|literal| {
            let before = squeezed(&source.code_in(from..literal.span.start));
            from = literal.span.end;
            let told = literal.text.to_ascii_lowercase().contains("skip")
                && !literal.text.starts_with("MEASURE ");
            (told && before.ends_with("println!(")).then(|| Breach {
                path: source.path().to_owned(),
                line: literal.line,
                rule: "HIDDEN_SKIP",
                text: lines
                    .get(literal.line - 1)
                    .copied()
                    .unwrap_or_default()
                    .to_owned(),
                words: Vec::new(),
            })
        })
        .collect()
}

#[test]
fn no_test_hides_its_skip() {
    let samples = [
        ("eprintln!(\"SKIP: no x\");", 1),
        ("println!(\n    \"skipping a: b\"\n);", 1),
        ("eprintln!(\"the skipped one {a}\");", 1),
        ("skip::report(\"a\", \"skipped\");", 0),
        ("let a = \"skipped\";", 0),
        ("// eprintln!(\"SKIP\")", 0),
        ("eprintln!(\"done\");", 0),
        ("println!(\"MEASURE CF-9 skipped=no\");", 0),
        ("eprintln!(\"SKIP a: b\");", 1),
        ("println!(\"skipping {test_name}: {reason}\");", 1),
        ("println!(\"V-O1: {} of 6 stones\", stones.len());", 0),
        ("report_skip(&format!(\"{test_name}: {reason}\"));", 0),
        ("writeln!(std::io::stderr(), \"skipped: a: no x\");", 0),
    ];
    for (text, expected) in samples {
        let sample = SourceText::new("a.rs", text).expect("a Rust sample");
        assert_eq!(hidden_skips(&sample).len(), expected, "{text}");
    }

    let app: Vec<SourceText> = ["src", "tests", "test-support/src"]
        .into_iter()
        .flat_map(|dir| sources(dir, "rs"))
        .filter(|file| !PRINTING.iter().any(|dir| file.path().starts_with(dir)))
        .collect();
    assert!(app.len() > 500, "only {} files of the app were read", app.len());
    let below: Vec<SourceText> = CRATES
        .into_iter()
        .map(|name| format!("../../crates/{name}"))
        .chain(["../../apps/pleochroma-worker".to_owned()])
        .flat_map(|base| ["src", "tests"].map(|dir| format!("{base}/{dir}")))
        .flat_map(|dir| sources(&dir, "rs"))
        .collect();
    assert!(
        below.len() > 1_000,
        "only {} files below the app were read",
        below.len()
    );
    for path in [
        "../../crates/pleochroma/src/renderer/gpu/test_support.rs",
        "../../crates/pleochroma-mobile-core/src/render/backend/tests_sky.rs",
        "../../crates/pleochroma-net/src/framing/mod.rs",
        "../../crates/pleochroma-rules/src/tests_exact.rs",
        "../../apps/pleochroma-worker/src/serve/live_render.rs",
        "../../apps/pleochroma-worker/src/test_support/tests/evidence.rs",
    ] {
        assert!(below.iter().any(|file| file.path() == path), "{path}");
    }

    let breaches: Vec<Breach> = app.iter().chain(&below).flat_map(hidden_skips).collect();
    assert_eq!(breaches, [] as [Breach; 0]);
}
