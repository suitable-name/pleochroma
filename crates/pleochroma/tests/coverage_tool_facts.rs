//! `scripts/coverage_tool.py branch-inventory` and `branch-compare`, run on a made source folder
//! with a made detailed llvm-cov export and test log. The export has the shape of
//! `llvm-cov export` (branch: line, column, end line, end column, true count, false count, file
//! id, expanded file id, kind 4; code region: the same without the false count, kind 0). Needs
//! Python 3.

use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

use serde_json::{Value, json};

const MOD_RS: &str = "mod idle;\nmod real;\n#[cfg(test)]\nmod checks;\n";

const REAL_RS: &str = r"pub fn pick(a: bool, b: bool) -> u8 {
    // a brace { in a comment, and '{' below
    if a && b { 1 } else { u8::from(b'{' == 0) }
}

#[cfg(test)]
mod tests {
    fn helper(x: bool) {
        if x {}
    }
}
";

const CHECKS_RS: &str = "fn probe(x: bool) {\n    while x {}\n}\n";

const IDLE_RS: &str = "pub fn idle(z: bool) {\n    if z {}\n}\n";

const TARGET: &str =
    "     Running unittests src/lib.rs (target/coverage/deps/pleochroma-0123456789abcdef)";

/// One measured run of the made folder: the sources and the outcome counts.
#[derive(Clone)]
struct Run {
    real: String,
    checks: bool,
    a: (u64, u64),
    b: (u64, u64),
    /// Outcomes of an added `if !b {}`, when the source has it.
    not_b: (u64, u64),
    real_listed: bool,
    idle_listed: bool,
    target: &'static str,
    /// How often the closure inside `pick` ran.
    closure: u64,
}

impl Default for Run {
    fn default() -> Self {
        Self {
            real: REAL_RS.to_owned(),
            checks: true,
            a: (1, 1),
            b: (1, 0),
            not_b: (0, 0),
            real_listed: true,
            idle_listed: false,
            target: TARGET,
            closure: 1,
        }
    }
}

/// The 1-based line and byte column of the first `needle` in `text`.
fn at(text: &str, needle: &str) -> (usize, usize) {
    text.lines()
        .enumerate()
        .find_map(|(line, body)| body.find(needle).map(|column| (line + 1, column + 1)))
        .unwrap_or_else(|| panic!("{needle} is not in the fixture"))
}

/// A branch record for the condition `condition`, found behind `lead`.
fn branch(text: &str, lead: &str, condition: &str, counts: (u64, u64)) -> Value {
    let (line, column) = at(text, &format!("{lead}{condition}"));
    let column = column + lead.len();
    json!([
        line,
        column,
        line,
        column + condition.len(),
        counts.0,
        counts.1,
        0,
        0,
        4
    ])
}

/// The function record of the function whose signature line holds `signature`.
fn function(file: &Path, text: &str, signature: &str, branches: &[Value]) -> Value {
    let (line, _) = at(text, signature);
    json!({
        "name": signature,
        "count": 1,
        "filenames": [file],
        "branches": branches,
        "regions": [[line, 1, line + 1, 2, 1, 0, 0, 0]],
    })
}

fn summary(file: &Path, branches: &[(u64, u64)]) -> Value {
    let covered: usize = branches
        .iter()
        .map(|&(yes, no)| usize::from(yes > 0) + usize::from(no > 0))
        .sum();
    json!({
        "filename": file,
        "summary": { "branches": { "count": 2 * branches.len(), "covered": covered } },
    })
}

/// A folder below the temporary folder, removed when dropped.
struct Root(PathBuf);

impl Root {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!(
            "pleochroma-coverage-tool-{name}-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("solver")).expect("a fixture folder");
        Self(root)
    }

    fn write(&self, path: &str, text: &str) {
        fs::write(self.0.join(path), text).expect("a fixture file");
    }

    fn read(&self, path: &str) -> Value {
        let text = fs::read_to_string(self.0.join(path)).expect("a ledger");
        serde_json::from_str(&text).expect("JSON")
    }

    fn tool(&self, args: &[&str]) -> Output {
        let python = if cfg!(windows) { "python" } else { "python3" };
        let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/coverage_tool.py");
        Command::new(python)
            .arg(script)
            .args(args)
            .current_dir(&self.0)
            .output()
            .expect("python can be started")
    }

    /// Writes the sources, the export and the log of `run`.
    fn measure(&self, run: &Run) {
        self.write("solver/mod.rs", MOD_RS);
        self.write("solver/real.rs", &run.real);
        self.write("solver/idle.rs", IDLE_RS);
        if run.checks {
            self.write("solver/checks.rs", CHECKS_RS);
        } else {
            let _ = fs::remove_file(self.0.join("solver/checks.rs"));
        }
        let real = self.0.join("solver/real.rs");
        let outside = self.0.join("outside/other.rs");
        let mut files = vec![summary(&outside, &[(1, 1)])];
        let mut functions = vec![function(
            &outside,
            CHECKS_RS,
            "fn probe",
            &[branch(CHECKS_RS, "while ", "x", (1, 1))],
        )];
        if run.real_listed {
            let text = &run.real;
            let has_not_b = text.contains("if !b {}");
            let mut all = vec![run.a, run.b, (1, 0)];
            // Two instantiations of `pick`: their counts add up.
            for (a, b) in [((run.a.0, 0), run.b), ((0, run.a.1), (0, 0))] {
                let mut records = vec![
                    branch(text, "if ", "a", a),
                    branch(text, "if a && ", "b", b),
                ];
                if has_not_b {
                    records.push(branch(text, "if ", "!b", run.not_b));
                }
                functions.push(function(&real, text, "pub fn pick", &records));
            }
            if has_not_b {
                all.push(run.not_b);
            }
            // A closure: its code starts inside the body of `pick`.
            let (line, column) = at(text, "u8::from");
            functions.push(json!({
                "name": "closure", "count": run.closure, "filenames": [real], "branches": [],
                "regions": [[line, column, line, column + 1, run.closure, 0, 0, 0]],
            }));
            functions.push(json!({
                "name": "helper", "count": 0, "filenames": [real],
                "branches": [branch(text, "        if ", "x", (1, 0))], "regions": [],
            }));
            files.push(summary(&real, &all));
        }
        if run.checks {
            let checks = self.0.join("solver/checks.rs");
            let records = [branch(CHECKS_RS, "while ", "x", (1, 1))];
            functions.push(function(&checks, CHECKS_RS, "fn probe", &records));
            files.push(summary(&checks, &[(1, 1)]));
        }
        if run.idle_listed {
            let idle = self.0.join("solver/idle.rs");
            let records = [branch(IDLE_RS, "if ", "z", (1, 1))];
            functions.push(function(&idle, IDLE_RS, "pub fn idle", &records));
            files.push(summary(&idle, &[(1, 1)]));
        }
        let export = json!({
            "type": "llvm.coverage.json.export",
            "version": "3.0.1",
            "data": [{ "files": files, "functions": functions }],
        });
        self.write("export.json", &export.to_string());
        let log = format!(
            "{}\nrunning 2 tests\ntest meet_solver::one ... ok\ntest meet_solver::two ... ok\n\
             skipped: OctabarX needs the design library\n",
            run.target
        );
        self.write("tests.log", &log);
    }

    fn inventory(&self, out: &str, extra: &[&str]) -> Output {
        let mut args = vec![
            "branch-inventory",
            "--export",
            "export.json",
            "--source",
            "solver",
            "--log",
            "tests.log",
            "--out",
            out,
        ];
        args.extend_from_slice(extra);
        self.tool(&args)
    }

    /// Measures `run` into `after.json` and compares it with `before.json`.
    fn compare(&self, run: &Run, extra: &[&str]) -> (Option<i32>, String) {
        self.measure(run);
        let output = self.inventory("after.json", &[]);
        assert!(output.status.success(), "{}", said(&output));
        let mut args = vec![
            "branch-compare",
            "--before",
            "before.json",
            "--after",
            "after.json",
        ];
        args.extend_from_slice(extra);
        let output = self.tool(&args);
        (output.status.code(), said(&output))
    }
}

impl Drop for Root {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn said(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

/// `(function, condition, test, true, false)` of every condition of `file`.
fn conditions(ledger: &Value, file: &str) -> Vec<(String, String, bool, u64, u64)> {
    ledger["files"][file]["conditions"]
        .as_array()
        .unwrap_or_else(|| panic!("{file} has no conditions: {ledger}"))
        .iter()
        .map(|c| {
            (
                c["function"].as_str().expect("a function").to_owned(),
                c["condition"].as_str().expect("a condition").to_owned(),
                c["test"].as_bool().expect("a flag"),
                c["true"].as_u64().expect("a count"),
                c["false"].as_u64().expect("a count"),
            )
        })
        .collect()
}

fn row(
    function: &str,
    condition: &str,
    test: bool,
    yes: u64,
    no: u64,
) -> (String, String, bool, u64, u64) {
    (function.to_owned(), condition.to_owned(), test, yes, no)
}

/// Both outcomes of every condition by source span, summed over instantiations, with test
/// code told apart by span and by `cfg(test)` module, the raw totals beside them and a file the
/// export lacks reported as unknown. Fails when outcomes are swapped or counted twice, a test
/// span counts as production, a missing file reads as covered or a file outside the folder
/// enters.
#[test]
fn the_inventory_maps_both_outcomes_by_span_and_keeps_unknown_files() {
    let root = Root::new("inventory");
    root.measure(&Run::default());
    root.write("rows.txt", "real.rs\nchecks.rs\n");
    let output = root.inventory("ledger.json", &["--rows", "rows.txt", "--report", "r.md"]);
    let text = said(&output);
    assert!(output.status.success(), "{text}");
    assert!(
        text.contains("rows: 6/8 branch outcomes, 0 of 0 functions uncalled over 2 files"),
        "{text}"
    );

    let ledger = root.read("ledger.json");
    assert_eq!(
        conditions(&ledger, "solver/real.rs"),
        [
            row("pick", "a", false, 1, 1),
            row("pick", "b", false, 1, 0),
            row("tests::helper", "x", true, 1, 0),
        ]
    );
    assert_eq!(
        conditions(&ledger, "solver/checks.rs"),
        [row("probe", "x", true, 1, 1)]
    );
    let files = ledger["files"].as_object().expect("files");
    let mut names: Vec<&str> = files.keys().map(String::as_str).collect();
    names.sort_unstable();
    assert_eq!(
        names,
        [
            "solver/checks.rs",
            "solver/idle.rs",
            "solver/mod.rs",
            "solver/real.rs"
        ]
    );
    assert_eq!(files["solver/idle.rs"]["detail"], "unknown");
    assert_eq!(files["solver/mod.rs"]["detail"], "no-code");
    assert_eq!(files["solver/checks.rs"]["test_file"], true);
    assert_eq!(files["solver/real.rs"]["test_file"], false);
    let functions = &files["solver/real.rs"]["functions"];
    assert_eq!(functions[0]["name"], "pick");
    assert_eq!(functions[0]["executed"], true);
    assert_eq!(functions[1]["executed"], Value::Null);
    assert_eq!(
        ledger["totals"],
        json!({
            "raw": { "sides": 8, "hit": 6 },
            "production": { "sides": 4, "hit": 3 },
            "test": { "sides": 4, "hit": 3 },
            "unknown_files": 1,
        })
    );
    assert_eq!(ledger["targets"], json!(["pleochroma src/lib.rs"]));
    assert_eq!(
        ledger["skips"],
        json!(["skipped: OctabarX needs the design library"])
    );
    let report = fs::read_to_string(root.0.join("r.md")).expect("a report");
    assert!(report.contains("never false"), "{report}");
}

/// An export without detail and a run of no test are refused. Fails when either yields a
/// ledger.
#[test]
fn a_summary_only_export_and_an_empty_run_are_refused() {
    let root = Root::new("refused");
    root.measure(&Run::default());
    root.write(
        "export.json",
        r#"{"type": "llvm.coverage.json.export", "data": [{"files": []}]}"#,
    );
    let output = root.inventory("ledger.json", &[]);
    assert_eq!(output.status.code(), Some(2), "{}", said(&output));
    assert!(said(&output).contains("no function records"));

    root.measure(&Run::default());
    root.write("tests.log", "running 0 tests\n");
    let output = root.inventory("ledger.json", &[]);
    assert_eq!(output.status.code(), Some(2), "{}", said(&output));
    assert!(said(&output).contains("no test that ran"));
    assert!(!root.0.join("ledger.json").exists());
}

/// A line-only LCOV file given as the export is refused. Fails when it yields a ledger or
/// an exit code other than the one of unreadable input.
#[test]
fn a_line_only_lcov_file_is_refused() {
    let root = Root::new("lcov");
    root.measure(&Run::default());
    root.write(
        "export.json",
        "TN:\nSF:solver/real.rs\nDA:3,1\nBRDA:3,0,0,1\nend_of_record\n",
    );
    let output = root.inventory("ledger.json", &[]);
    assert_eq!(output.status.code(), Some(2), "{}", said(&output));
    assert!(said(&output).contains("JSONDecodeError"), "{}", said(&output));
    assert!(!root.0.join("ledger.json").exists());
}

/// An unchanged run and a real improvement over moved lines pass. Fails when the
/// comparison keys on line numbers or reports a change where there is none.
#[test]
fn an_unchanged_run_and_an_improvement_over_moved_lines_pass() {
    let root = Root::new("passes");
    root.measure(&Run::default());
    assert!(root.inventory("before.json", &[]).status.success());

    let (code, text) = root.compare(&Run::default(), &[]);
    assert_eq!(code, Some(0), "{text}");
    let moved = Run {
        real: format!("// moved\n// down\n{REAL_RS}"),
        b: (1, 1),
        idle_listed: true,
        ..Run::default()
    };
    let (code, text) = root.compare(&moved, &[]);
    assert_eq!(code, Some(0), "{text}");
    assert!(
        text.contains("0 problems; 0 production outcomes still missed"),
        "{text}"
    );
}

/// Each loss is rejected, also while the global count grows: a lost side, swapped
/// outcomes, a missing file, a removed target, lost detail and a new uncovered outcome. Fails
/// when any of them passes.
#[test]
fn every_loss_is_rejected_even_while_the_total_grows() {
    let root = Root::new("losses");
    root.measure(&Run::default());
    assert!(root.inventory("before.json", &[]).status.success());
    let rejected = |run: &Run, reason: &str| {
        let (code, text) = root.compare(run, &[]);
        assert_eq!(code, Some(1), "{reason}: {text}");
        assert!(text.contains(reason), "{reason}: {text}");
    };

    let lost = Run {
        a: (1, 0),
        b: (1, 1),
        idle_listed: true,
        ..Run::default()
    };
    rejected(
        &lost,
        "lost hit side: solver/real.rs pick `a` #1 no longer false",
    );
    let swapped = Run {
        b: (0, 1),
        ..Run::default()
    };
    rejected(&swapped, "`b` #1 no longer true");
    let no_file = Run {
        checks: false,
        ..Run::default()
    };
    rejected(&no_file, "missing file: solver/checks.rs");
    let no_target = Run {
        target: "     Running tests/x.rs (target/coverage/deps/x-0123456789abcdef)",
        ..Run::default()
    };
    rejected(&no_target, "missing test target: pleochroma src/lib.rs");
    let no_detail = Run {
        real_listed: false,
        ..Run::default()
    };
    rejected(&no_detail, "lost detail: solver/real.rs is now unknown");
    let added = Run {
        real: REAL_RS.replace("    if a && b", "    if !b {}\n    if a && b"),
        not_b: (1, 0),
        ..Run::default()
    };
    rejected(
        &added,
        "newly uncovered: solver/real.rs pick `!b` #1 never false",
    );
}

/// Production turned into test code passes only with its documented reason, a
/// justification that fits nothing and a ledger with a record doubled are rejected. Fails when
/// a reclassification, a stale reason or a double count passes.
#[test]
fn reclassified_code_and_a_doubled_record_are_rejected() {
    let root = Root::new("reclassified");
    root.measure(&Run::default());
    assert!(root.inventory("before.json", &[]).status.success());
    let hidden = Run {
        real: format!("#[cfg(test)]\n{REAL_RS}"),
        ..Run::default()
    };
    let (code, text) = root.compare(&hidden, &[]);
    assert_eq!(code, Some(1), "{text}");
    assert!(
        text.contains("reclassified as test: solver/real.rs pick"),
        "{text}"
    );
    root.write(
        "why.json",
        r#"{"entries": [{"kind": "reclassified", "file": "solver/real.rs", "function": "pick",
            "reason": "the fixture's documented case"}]}"#,
    );
    let (code, text) = root.compare(&hidden, &["--justify", "why.json"]);
    assert_eq!(code, Some(0), "{text}");
    let (code, text) = root.compare(&Run::default(), &["--justify", "why.json"]);
    assert_eq!(code, Some(1), "{text}");
    assert!(text.contains("unused justification"), "{text}");

    let (code, text) = root.compare(&Run::default(), &[]);
    assert_eq!(code, Some(0), "{text}");
    let mut ledger = root.read("after.json");
    let records = ledger["files"]["solver/real.rs"]["conditions"]
        .as_array_mut()
        .expect("conditions");
    records.push(records[0].clone());
    root.write("after.json", &ledger.to_string());
    let output = root.tool(&[
        "branch-compare",
        "--before",
        "before.json",
        "--after",
        "after.json",
    ]);
    assert_eq!(output.status.code(), Some(1), "{}", said(&output));
    assert!(said(&output).contains("appears twice"), "{}", said(&output));
}

/// The command fails (exit code 1) and says `reason`.
fn assert_rejected(output: &Output, reason: &str) {
    let text = said(output);
    assert_eq!(output.status.code(), Some(1), "{reason}: {text}");
    assert!(text.contains(reason), "{reason}: {text}");
}

const COMPARE: [&str; 5] = [
    "branch-compare",
    "--before",
    "before.json",
    "--after",
    "after.json",
];

/// A profile mismatch warning, a stale or missing raw profile and a run with other flags
/// invalidate the comparison; matching fresh inputs pass. Fails when any of them is accepted.
#[test]
fn unsound_or_unlike_inputs_invalidate_the_comparison() {
    let root = Root::new("inputs");
    root.measure(&Run::default());
    fs::create_dir_all(root.0.join("target/coverage/deps")).expect("a target folder");
    root.write("target/one.profraw", "profile");
    root.write("target/coverage/deps/pleochroma-0123456789abcdef", "binary");
    let output = root.inventory("before.json", &["--profiles", "target"]);
    assert!(output.status.success(), "{}", said(&output));
    let ledger = root.read("before.json");
    assert_eq!(ledger["profiles"]["profiles"][0]["path"], "one.profraw");
    assert_eq!(
        ledger["profiles"]["objects"][0]["path"],
        "coverage/deps/pleochroma-0123456789abcdef"
    );

    // Cargo's build-dir layout: the binary lies in `out/`; a build script there is no object of
    // the run, however old it is. Fails when only `deps/` is searched or build scripts count.
    let out = root.0.join("layout/build/pleochroma/0123456789abcdef/out");
    fs::create_dir_all(&out).expect("a build folder");
    root.write("layout/one.profraw", "profile");
    root.write(
        "layout/build/pleochroma/0123456789abcdef/out/pleochroma-0123456789abcdef",
        "binary",
    );
    let script = "layout/build/pleochroma/0123456789abcdef/out/build_script_build-0123456789abcdef";
    root.write(script, "binary");
    fs::File::options()
        .write(true)
        .open(root.0.join(script))
        .and_then(|file| file.set_modified(std::time::SystemTime::UNIX_EPOCH))
        .expect("an old build script");
    let output = root.inventory("layout.json", &["--profiles", "layout"]);
    assert!(output.status.success(), "{}", said(&output));
    let ledger = root.read("layout.json");
    assert_eq!(
        ledger["profiles"]["objects"],
        json!([{
            "path": "build/pleochroma/0123456789abcdef/out/pleochroma-0123456789abcdef",
            "bytes": 6,
        }])
    );

    let other = root.inventory("after.json", &["--invocation", "other flags"]);
    assert!(other.status.success(), "{}", said(&other));
    assert_rejected(&root.tool(&COMPARE), "different invocation");

    fs::File::options()
        .write(true)
        .open(root.0.join("target/one.profraw"))
        .and_then(|file| file.set_modified(std::time::SystemTime::UNIX_EPOCH))
        .expect("an old profile");
    let output = root.inventory("after.json", &["--profiles", "target"]);
    assert_rejected(&output, "stale: one.profraw");
    fs::remove_file(root.0.join("target/one.profraw")).expect("the profile is removed");
    let output = root.inventory("after.json", &["--profiles", "target"]);
    assert_rejected(&output, "no raw profile");

    let log = fs::read_to_string(root.0.join("tests.log")).expect("the log");
    root.write(
        "tests.log",
        &format!("{log}warning: 4 functions have mismatched data\n"),
    );
    let output = root.inventory("after.json", &[]);
    assert_rejected(&output, "4 functions have mismatched data");
    assert_rejected(&root.tool(&COMPARE), "invalid input after");
}

/// The test counts exclude progress lines, and the rows of an earlier report
/// reconcile file by file, odd counts included. Fails when a wrong count, a dropped row, a
/// wrong total or a drift without a reason passes.
#[test]
fn counts_and_the_rows_of_an_earlier_report_must_reconcile() {
    let root = Root::new("rows");
    root.measure(&Run::default());
    let log = fs::read_to_string(root.0.join("tests.log")).expect("the log");
    root.write(
        "tests.log",
        &format!(
            "{log}test meet_solver::slow has been running for over 60 seconds\n\
             test meet_solver::later ... ignored, slow\n\
             test result: ok. 2 passed; 0 failed; 1 ignored; 0 measured\n"
        ),
    );
    let counted = ["--expect-passed", "2", "--expect-ignored", "1"];
    let output = root.inventory("ledger.json", &counted);
    assert!(output.status.success(), "{}", said(&output));
    let output = root.inventory("ledger.json", &["--expect-passed", "3"]);
    assert_rejected(&output, "2 tests passed, expected 3");

    let reconcile = |rows: &str| {
        root.write("rows.txt", rows);
        root.inventory("ledger.json", &["--rows", "rows.txt"])
    };
    let output = reconcile("real.rs 6 2 - -\nchecks.rs 2 0 - -\nTOTAL 8 2 - -\n");
    assert!(output.status.success(), "{}", said(&output));
    assert_rejected(
        &reconcile("real.rs 6 2 - -\n"),
        "file not among the rows: solver/checks.rs",
    );
    assert_rejected(
        &reconcile("real.rs 6 2 - -\nchecks.rs 2 0 - -\nTOTAL 9 2 - -\n"),
        "TOTAL says 9",
    );
    assert_rejected(
        &reconcile("real.rs 6 1 - -\nchecks.rs 2 0 - -\n"),
        "drift without reason: solver/real.rs: missed outcomes 1 then, 2 now",
    );
    let output = reconcile("real.rs 6 1 - - a condition gained a side\nchecks.rs 2 0 - -\n");
    assert!(output.status.success(), "{}", said(&output));
}

/// A closure that stops running, records that carry fewer outcomes than llvm-cov counts
/// (two conditions merged) and a gap no step owns are rejected. Fails when any of them passes.
#[test]
fn a_lost_closure_a_merged_condition_and_an_unowned_gap_are_rejected() {
    let root = Root::new("closures");
    root.measure(&Run::default());
    assert!(root.inventory("before.json", &[]).status.success());
    let closures = root.read("before.json")["files"]["solver/real.rs"]["closures"].clone();
    assert_eq!(closures[0]["function"], "pick");
    assert_eq!(closures[0]["executed"], true);

    let (code, text) = root.compare(
        &Run {
            closure: 0,
            ..Run::default()
        },
        &[],
    );
    assert_eq!(code, Some(1), "{text}");
    assert!(
        text.contains("closure no longer executed: solver/real.rs in pick"),
        "{text}"
    );

    root.measure(&Run::default());
    let mut export = root.read("export.json");
    let (_, b_column) = at(REAL_RS, "b {");
    for function in export["data"][0]["functions"]
        .as_array_mut()
        .expect("functions")
    {
        let records = function["branches"].as_array_mut().expect("branches");
        records.retain(|record| record[1] != json!(b_column));
    }
    root.write("export.json", &export.to_string());
    assert!(root.inventory("after.json", &[]).status.success());
    assert_rejected(
        &root.tool(&COMPARE),
        "records fewer than llvm-cov counts: solver/real.rs",
    );

    root.measure(&Run::default());
    root.write("owners.txt", "real.rs O1\n");
    let output = root.inventory("ledger.json", &["--owners", "owners.txt"]);
    assert_rejected(&output, "gap without an owner: solver/idle.rs");
    root.write("owners.txt", "real.rs O1\nidle.rs O2\n");
    let extra = ["--owners", "owners.txt", "--report", "r.md"];
    let output = root.inventory("ledger.json", &extra);
    assert!(output.status.success(), "{}", said(&output));
    let report = fs::read_to_string(root.0.join("r.md")).expect("a report");
    assert!(report.contains("- O2 solver/idle.rs"), "{report}");
}
