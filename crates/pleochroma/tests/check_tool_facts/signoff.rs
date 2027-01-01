//! Sign-off receipts and the mapping from the declared cases to actual tests.

use super::super::{Root, assert_success, script};
use pleochroma_rules::{TestTarget, test_paths, workspace_members};
use std::{fmt::Write as _, fs, path::Path};

const FEATURES: &str = "default,pleochroma/gpu";
const DIGEST: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

/// The part of a sign-off listing or run log that belongs to one target.
fn section(root: &Root, package: &str, file: &str, lines: &[&str]) -> String {
    let running = if file.starts_with("src/") {
        format!("unittests {file}")
    } else {
        file.to_owned()
    };
    format!(
        "     Running {running} (target/quick-release/deps/x-1)\n{}\t{FEATURES}\t{DIGEST}\n{}\n",
        root.marker(package, "exe/x"),
        lines.join("\n")
    )
}

/// The sign-off verdict on the run log `run` against a listing of two targets: the exit code
/// and the printed lines.
fn replay(root: &Root, spec: &str, run: &str) -> (Option<i32>, String) {
    root.write("spec.txt", spec);
    root.write("run.log", run);
    let output = root.run(&["signoff", "spec.txt", "list.log", "run.log"]);
    let text = String::from_utf8_lossy(&output.stdout).into_owned();
    (output.status.code(), text)
}

/// A conditional skip or missing receipt never supplies a pass, and identity cannot transfer
/// credit from another executable, target or feature selection.
#[test]
fn a_test_that_skipped_inside_is_not_signed_off() {
    let root = Root::new("skipped");
    let listed = ["gpu::cpu: test", "gpu::device: test"];
    let lib = |lines: &[&str]| section(&root, "a", "src/lib.rs", lines);
    root.write("list.log", &lib(&listed));
    let marker = format!("a:src/lib.rs {FEATURES}");
    let conditional = format!("{marker} conditional gpu::device");
    let family = format!("{marker} family gpu::\n{conditional}\n");
    let device = format!("{marker} case gpu::device\n{conditional}\n");
    let skip = "== check-skip gpu::device\tgpu::device: no usable GPU adapter";

    let skipped = lib(&[
        "test gpu::cpu ... ignored",
        "test gpu::device ... skipped: device: no usable GPU adapter",
        "ok",
        skip,
        "== check-receipts 1",
    ]);
    let passed = lib(&[
        "test gpu::device ... ok",
        "== check-reached gpu::device",
        "== check-receipts 1",
    ]);
    for (spec, run, wanted) in [
        (&family, skipped.clone(), "no test of the family passed"),
        (&device, skipped, "gpu::device: skipped ("),
        (&family, lib(&["test gpu::cpu ... ignored", "test gpu::device ... ignored",
            "== check-receipts 0"]), "no test of the family passed"),
        (&device, lib(&["test gpu::device ... ok"]), "no skip receipt"),
        (&device, lib(&["test gpu::device ... ok", "== check-receipts 0"]),
            "missing reached receipt"),
        (&device, passed.replace("check-receipts 1", "check-receipts 2"), "receipt count"),
        (&device, passed.replace("test gpu::device ... ok",
            "test gpu::device ... FAILED\ntest gpu::device ... ok"), "duplicate test result"),
        (&device, passed.replace("check-reached gpu::device", "check-reached other::device"),
            "belongs to no listed test"),
        (&device, lib(&["test gpu::device ... ok", "== check-skip \ta helper thread skipped",
            "== check-receipts 1"]), "belongs to no listed test"),
        (&device, passed.replace("src/lib.rs", "tests/two.rs"), "listed but not completed"),
        (&device, passed.replace(&root.marker("a", "exe/x"), &root.marker("a", "exe/y")),
            "listed but not completed"),
        (&device, passed.replace(FEATURES, "default"), "listed but not completed"),
        (&device, passed.replace(DIGEST, &"f".repeat(64)), "listed but not completed"),
    ] {
        let (code, text) = replay(&root, spec, &run);
        assert_eq!(code, Some(1), "{text}");
        assert!(text.contains(wanted), "{text}");
    }

    let (code, text) = replay(&root, &device, &passed);
    assert_eq!(code, Some(0), "{text}");
}

/// The real runner passes private files to the process and attaches skip and reached evidence
/// from the same binary to its output.
#[test]
fn the_runner_keeps_real_mixed_receipts_with_their_executable() {
    let root = Root::new("receipts");
    let python = if cfg!(windows) { "python" } else { "python3" };
    let run = |program: &str| {
        let output = root
            .tool(&["runner", "-", python, "-c", program])
            .env("CARGO_MANIFEST_DIR", root.0.join("a"))
            .env("PLEOCHROMA_CHECK_FEATURES", FEATURES)
            .env_remove("CHECK_RUNNER_PRINT")
            .output()
            .expect("python can be started");
        assert_success(&output);
        format!(
            "     Running unittests src/lib.rs (fixture)\n{}",
            String::from_utf8_lossy(&output.stdout)
        )
    };
    root.write("list.log", &run("print('gpu::cpu: test\\ngpu::a: test')"));
    let skipped_log = run(r"
import os
with open(os.environ['PLEOCHROMA_SKIP_RECORD'], 'a') as records:
    records.write('gpu::a\tno adapter\n')
print('test gpu::cpu ... ok\ntest gpu::a ... ok')
");
    assert!(skipped_log.contains("== check-skip gpu::a\tno adapter\n"));
    assert!(skipped_log.contains("== check-receipts 1\n"));
    let marker = format!("a:src/lib.rs {FEATURES}");
    let conditional = format!("{marker} conditional gpu::a\n");
    let family = format!("{marker} family gpu::\n{conditional}");
    let device = format!("{marker} case gpu::a\n{conditional}");
    let (code, text) = replay(&root, &family, &skipped_log);
    assert_eq!(code, Some(0), "{text}");
    let (code, text) = replay(&root, &device, &skipped_log);
    assert_eq!(code, Some(1), "{text}");
    assert!(text.contains("gpu::a: skipped (no adapter)"), "{text}");

    let reached_log = run(r"
import os
with open(os.environ['PLEOCHROMA_SIGNOFF_REACHED_RECORD'], 'a') as records:
    records.write('gpu::a\n')
print('test gpu::cpu ... ok\ntest gpu::a ... ok')
");
    assert!(reached_log.contains("== check-reached gpu::a\n"));
    assert!(reached_log.contains("== check-receipts 1\n"));
    let (code, text) = replay(&root, &device, &reached_log);
    assert_eq!(code, Some(0), "{text}");

    let no_reach = reached_log
        .replace("== check-reached gpu::a\n", "")
        .replace("== check-receipts 1", "== check-receipts 0");
    let (code, text) = replay(&root, &family, &no_reach);
    assert_eq!(code, Some(1), "{text}");
    assert!(text.contains("gpu::a: missing reached receipt"), "{text}");
}

/// One row of `scripts/signoff_cases.txt`.
struct Case {
    target: String,
    family: bool,
    conditional: bool,
    name: String,
}

impl Case {
    fn holds(&self, target: &str, name: &str) -> bool {
        target == self.target
            && if self.family {
                name.starts_with(&self.name)
            } else {
                name == self.name
            }
    }
}

fn shipped_cases() -> Vec<Case> {
    fs::read_to_string(script("signoff_cases.txt"))
        .expect("the sign-off cases can be read")
        .lines()
        .filter(|line| !line.trim().is_empty() && !line.starts_with('#'))
        .map(|line| {
            let row: Vec<&str> = line.split_whitespace().collect();
            assert_eq!(row.len(), 4, "{line}");
            assert_eq!(row[1], FEATURES, "{line}");
            Case {
                target: row[0].to_owned(),
                family: row[2] == "family",
                conditional: row[2] == "conditional",
                name: row[3].to_owned(),
            }
        })
        .collect()
}

/// Every test the logs hold: one per case, and one below each family's prefix.
fn all_tests(cases: &[Case]) -> Vec<(String, String)> {
    let mut tests: Vec<(String, String)> = cases
        .iter()
        .map(|case| {
            let name = if case.family {
                format!("{}sample", case.name)
            } else {
                case.name.clone()
            };
            (case.target.clone(), name)
        })
        .collect();
    tests.sort();
    tests
}

/// The listing and run log of `tests`; `state` gives a test's line in each, `None` leaves it
/// out.
fn logs(
    root: &Root,
    tests: &[(String, String)],
    state: impl Fn(&str, &str) -> (bool, Option<&'static str>),
) {
    let (mut list, mut run) = (String::new(), String::new());
    let mut current = "";
    let mut reached = Vec::new();
    let finish = |run: &mut String, reached: &mut Vec<&str>| {
        let count = reached.len();
        for name in reached.drain(..) {
            writeln!(run, "== check-reached {name}").expect("a String takes every write");
        }
        writeln!(run, "== check-receipts {count}").expect("a String takes every write");
    };
    for (target, name) in tests {
        if target != current {
            if !current.is_empty() {
                finish(&mut run, &mut reached);
            }
            current = target;
            let (package, file) = target.split_once(':').expect("package:root file");
            let head = section(root, package, file, &[]);
            list.push_str(&head);
            run.push_str(&head);
        }
        let (listed, result) = state(target, name);
        if listed {
            writeln!(list, "{name}: test").expect("a String takes every write");
        }
        if let Some(result) = result {
            writeln!(run, "test {name} ... {result}").expect("a String takes every write");
            if result == "ok" {
                reached.push(name.as_str());
            }
        }
    }
    finish(&mut run, &mut reached);
    root.write("list.log", &list);
    root.write("run.log", &run);
}

fn signoff(root: &Root) -> (Option<i32>, String) {
    let cases = script("signoff_cases.txt");
    let cases = cases.to_str().expect("a UTF-8 path");
    let output = root.run(&["signoff", cases, "list.log", "run.log"]);
    let text = String::from_utf8_lossy(&output.stdout).into_owned();
    (output.status.code(), text)
}

/// The verdict on one pin step using the case manifest that the pin runner ships.
fn linux_pin_signoff(root: &Root, step: &str) -> (Option<i32>, String) {
    let cases = script("linux_pin_cases.txt");
    let cases = cases.to_str().expect("a UTF-8 path");
    let output = root.run(&["pin-signoff", cases, step, FEATURES, "list.log", "run.log"]);
    let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&output.stderr));
    (output.status.code(), text)
}

/// The workspace member that owns the named Cargo target in the log fixture.
fn pin_target(members: &[String], package: &str, file: &str) -> String {
    let mut matching = members.iter().filter(|member| {
        Path::new(member).file_name().is_some_and(|leaf| leaf == package)
    });
    let directory = matching
        .next()
        .unwrap_or_else(|| panic!("there is no workspace member named {package}"));
    assert!(matching.next().is_none(), "multiple workspace members named {package}");
    format!("{directory}:{file}")
}

/// Each real Linux pin step requires all its named rows and accepts those rows in isolation.
#[test]
fn the_linux_pin_manifest_requires_every_case_of_the_requested_step() {
    const GROUPS: [(&str, &str, &str, &[&str]); 3] = [
        (
            "cpu-accumulate-pins",
            "pleochroma",
            "src/lib.rs",
            &[
                "renderer::gpu::pin_tests::cpu_accumulate_diamond_light_tent_pin",
                "renderer::gpu::pin_tests::cpu_accumulate_zircon_frosted_daylight_pin",
            ],
        ),
        (
            "sheet-bytes",
            "pleochroma-cut",
            "src/lib.rs",
            &[
                "gui::editor::identity_pins::edit_sheet_retarget_optimize::cutting_sheet_and_diagram_bytes_are_pinned",
            ],
        ),
        (
            "solid-identity-pins",
            "pleochroma-cut",
            "tests/solid_identity_pins.rs",
            &[
                "solid_identity_pin_box",
                "solid_identity_pin_crackotto_step_full_pipeline",
                "solid_identity_pin_rbc_445",
            ],
        ),
    ];
    let root = Root::new("linux-pin-manifest");
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let members = workspace_members(&workspace).expect("workspace members");
    for (step, package, file, cases) in GROUPS {
        let target = pin_target(&members, package, file);
        let cases: Vec<_> = cases
            .iter()
            .map(|&name| (target.clone(), name.to_owned()))
            .collect();
        logs(&root, &cases, |_, _| (true, Some("ok")));
        let (code, text) = linux_pin_signoff(&root, step);
        assert_eq!(code, Some(0), "{step}: {text}");

        for (_, omitted) in &cases {
            logs(&root, &cases, |_, name| {
                let present = name != omitted.as_str();
                (present, present.then_some("ok"))
            });
            let (code, text) = linux_pin_signoff(&root, step);
            assert_eq!(code, Some(1), "{step}: {text}");
            assert!(
                text.contains(&format!("{target} {omitted}: no test listed")),
                "{step}: {text}"
            );
        }
    }

    let (code, text) = linux_pin_signoff(&root, "unknown-step");
    assert_eq!(code, Some(1), "{text}");
    assert!(text.contains("no Linux pin rows for step unknown-step"), "{text}");
}

/// Successful result rows need exact receipts from the same feature selection and Cargo target.
#[test]
fn linux_pin_receipts_cannot_cross_the_feature_or_target_boundary() {
    let root = Root::new("linux-pin-receipts");
    let step = "solid-identity-pins";
    let file = "tests/solid_identity_pins.rs";
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let members = workspace_members(&workspace).expect("workspace members");
    let target = pin_target(&members, "pleochroma-cut", file);
    let cases = [
        "solid_identity_pin_box",
        "solid_identity_pin_crackotto_step_full_pipeline",
        "solid_identity_pin_rbc_445",
    ]
    .map(|name| (target.clone(), name.to_owned()));
    logs(&root, &cases, |_, _| (true, Some("ok")));
    let reached = fs::read_to_string(root.0.join("run.log")).expect("a run log");
    for (log, expected) in [
        (
            reached
                .replace("== check-reached solid_identity_pin_rbc_445\n", "")
                .replace("== check-receipts 3", "== check-receipts 2"),
            "solid_identity_pin_rbc_445: missing reached receipt",
        ),
        (
            reached.replace(FEATURES, "default"),
            "solid_identity_pin_rbc_445: listed but not completed by this executable",
        ),
        (
            reached.replace(file, "tests/other.rs"),
            "solid_identity_pin_rbc_445: listed but not completed by this executable",
        ),
    ] {
        root.write("run.log", &log);
        let (code, text) = linux_pin_signoff(&root, step);
        assert_eq!(code, Some(1), "{text}");
        assert!(text.contains(expected), "{text}");
    }
}

/// Every shader family, the array check, both limit checks and each crate's
/// thread-local test must be listed and pass under its own target. Fails when a case can be
/// left out, ignored or unfinished while another still runs.
#[test]
fn the_signoff_check_names_every_case_that_did_not_run() {
    let cases = shipped_cases();
    assert_eq!(cases.iter().filter(|case| case.family).count(), 4);
    assert_eq!(cases.iter().filter(|case| !case.conditional).count(), 10);
    assert_eq!(cases.iter().filter(|case| case.conditional).count(), 8);
    let tests = all_tests(&cases);
    let root = Root::new("signoff");

    logs(&root, &tests, |_, _| (true, Some("ok")));
    let (code, text) = signoff(&root);
    assert_eq!(code, Some(0), "{text}");

    for case in cases.iter().filter(|case| !case.conditional) {
        let miss = |problem: &str| format!("{} {}: {problem}", case.target, case.name);
        logs(&root, &tests, |target, name| {
            let held = case.holds(target, name);
            (!held, (!held).then_some("ok"))
        });
        let (code, text) = signoff(&root);
        assert_eq!(code, Some(1), "{text}");
        assert!(text.contains(&miss("no test listed")), "{text}");

        logs(&root, &tests, |target, name| {
            let result = if case.holds(target, name) {
                "ignored, on request"
            } else {
                "ok"
            };
            (true, Some(result))
        });
        let (code, text) = signoff(&root);
        assert_eq!(code, Some(1), "{text}");
        let expected = if case.family {
            "no test of the family passed"
        } else {
            "ignored"
        };
        assert!(text.contains(&miss(expected)), "{text}");

        logs(&root, &tests, |target, name| {
            (true, (!case.holds(target, name)).then_some("ok"))
        });
        let (code, text) = signoff(&root);
        assert_eq!(code, Some(1), "{text}");
        assert!(text.contains("listed but not completed"), "{text}");
    }
}

/// The names of this crate's cases are the paths of tests that exist. Fails
/// on a stale module path such as the former one of the shader validation.
#[test]
fn the_signoff_cases_of_this_crate_name_real_tests() {
    let own = concat!("crate", "s/pleochroma:");
    let crate_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let lib = test_paths(crate_dir, &TestTarget::Lib);
    let listed = test_paths(
        crate_dir,
        &TestTarget::Test("thread_locals_are_listed".to_owned()),
    );
    let mut checked = 0;
    for case in shipped_cases() {
        let Some(file) = case.target.strip_prefix(own) else {
            continue;
        };
        let paths = if file == "src/lib.rs" { &lib } else { &listed };
        assert!(
            paths.iter().any(|path| case.holds(&case.target, path)),
            "no test for {} {}",
            case.target,
            case.name
        );
        checked += 1;
    }
    assert_eq!(checked, 16);
}

/// An adapter-dependent shader test has a declared conditional case and writes its receipt
/// after the device assertions. A new conditional case must join the same evidence path.
#[test]
fn the_shader_signoff_cases_report_reaching_their_device_assertions() {
    use pleochroma_rules::{Scan, SourceText};

    let crate_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let sources: Vec<_> = Scan::new(crate_dir)
        .dir("src/renderer")
        .walk()
        .expect("shader sources")
        .iter()
        .filter(|file| {
            file.path.starts_with("src/renderer/shader_validation")
                && Path::new(&file.path)
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("rs"))
        })
        .map(|file| {
            let text = file.text().expect("shader source text");
            SourceText::new(&file.path, text).expect("a Rust shader test source")
        })
        .collect();
    let declared: Vec<_> = shipped_cases().into_iter().filter(|case| case.conditional).collect();
    let optional: usize = sources.iter().map(|file| {
        let code = file.code();
        code.matches("context_or_skip(").count() + code.matches("require_gpu(").count()
    }).sum();
    assert_eq!(optional, declared.len());
    for case in declared {
        let (_, leaf) = case.name.rsplit_once("::").expect("full conditional test path");
        let bodies: Vec<_> = sources
            .iter()
            .filter_map(|file| file.block_after(&format!("fn {leaf}(")))
            .collect();
        let [body] = bodies.as_slice() else {
            panic!("{} must have one test body", case.name);
        };
        assert!(body.contains("context_or_skip("), "{}", case.name);
        assert!(body.trim_end().ends_with("report_signoff_reached();"), "{}", case.name);
    }
}
