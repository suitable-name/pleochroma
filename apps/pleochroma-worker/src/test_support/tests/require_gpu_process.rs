//! The GPU gate as a real test process sees it: each case runs this test program again, on one
//! child test, with both GPU switches cleared and only the wanted one set. The parent's
//! environment is never changed.

use crate::test_support::{
    adapter::require_gpu,
    evidence::{Gap, certify, record_gpu_run},
    TempDir,
};
use std::{
    fs,
    io::ErrorKind,
    process::{Command, Output},
};

/// Tells the child test which case it is; without it the child does nothing.
const CASE_VAR: &str = "PLEOCHROMA_TEST_GATE_CASE";
/// The test name the child hands to the gate.
const LABEL: &str = "gate-child";
const BEFORE: &str = "gate child: before the gate";
const EXECUTED: &str = "gate child: executed past the gate";
/// The switch and the spelling that is no switch, written out: the child's environment must not
/// be built from the constant the gate reads.
const SWITCH: &str = "PLEOCHROMA_REQUIRE_GPU";
const OTHER_SPELLING: &str = "PLEOCHROMA_TESTS_REQUIRE_GPU";
const SKIP_RECORD: &str = "PLEOCHROMA_SKIP_RECORD";

/// The child side: calls the real gate with the adapter result of its case.
#[test]
fn require_gpu_child() {
    let Ok(case) = std::env::var(CASE_VAR) else {
        return;
    };
    println!("{BEFORE}");
    match case.as_str() {
        "record" => record_gpu_run(LABEL, "Child Adapter"),
        "found" | "missing" => {
            if require_gpu(case == "found", LABEL) {
                assert_eq!(std::hint::black_box(6) * 7, 42, "the gated assertion");
                println!("{EXECUTED}");
            }
        }
        other => panic!("unknown case {other}"),
    }
}

/// Runs one child test and returns its output and isolated skip record.
fn run_child(case: &str, switches: &[(&str, &str)]) -> (Output, String, String) {
    let module = module_path!();
    let module = module.split_once("::").expect("the crate comes first").1;
    let name = format!("{module}::require_gpu_child");
    let folder = TempDir::new("gpu-gate");
    let record_path = folder.join("skips.txt");
    let output = Command::new(std::env::current_exe().expect("the test program"))
        .args([&name, "--exact", "--nocapture", "--test-threads=1"])
        .env_remove(SWITCH)
        .env_remove(OTHER_SPELLING)
        .env(CASE_VAR, case)
        .envs(switches.iter().copied())
        .env(SKIP_RECORD, &record_path)
        .output()
        .expect("the child process starts");
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        text.contains("running 1 test"),
        "one child is selected: {text}"
    );
    assert!(text.contains(BEFORE), "the child reached the gate: {text}");
    let record = match fs::read_to_string(record_path) {
        Ok(record) => record,
        Err(error) if error.kind() == ErrorKind::NotFound => String::new(),
        Err(error) => panic!("read the child's skip record: {error}"),
    };
    (output, text, record)
}

/// A round that requires an adapter fails a GPU test that has none, with the gate's own words.
#[test]
fn a_required_round_without_an_adapter_fails_the_process() {
    let (output, text, record) = run_child("missing", &[(SWITCH, "1")]);
    assert!(!output.status.success(), "{text}");
    assert_eq!(record, "");
    assert!(
        text.contains(
            "gate-child: no usable GPU adapter, and PLEOCHROMA_REQUIRE_GPU=1 requires one"
        ),
        "{text}"
    );
    assert!(!text.contains(EXECUTED), "{text}");
}

/// Without the switch a missing adapter is a skip that names the test, also when the other
/// spelling is set, which is no switch.
#[test]
fn an_optional_round_without_an_adapter_skips_by_name() {
    for switches in [&[][..], &[(OTHER_SPELLING, "1")][..]] {
        let (output, text, record) = run_child("missing", switches);
        assert!(output.status.success(), "{switches:?}: {text}");
        let reason = "gate-child: no usable GPU adapter (PLEOCHROMA_REQUIRE_GPU=1 makes this fail)";
        assert!(text.contains(&format!("skipped: {reason}")), "{switches:?}: {text}");
        assert_eq!(
            record,
            format!("test_support::tests::require_gpu_process::require_gpu_child\t{reason}\n")
        );
        assert!(!text.contains(EXECUTED), "{switches:?}: {text}");
    }
}

/// With an adapter the gated assertions run, required or not.
#[test]
fn an_adapter_runs_the_gated_assertions() {
    for switches in [&[][..], &[(SWITCH, "1")][..]] {
        let (output, text, record) = run_child("found", switches);
        assert!(output.status.success(), "{switches:?}: {text}");
        assert!(text.contains(EXECUTED), "{switches:?}: {text}");
        assert_eq!(record, "");
    }
}

/// The evidence line records what the switch says in the running process.
#[test]
fn the_evidence_line_records_the_switch_the_process_saw() {
    for (switches, required) in [
        (&[(SWITCH, "1")][..], true),
        (&[(OTHER_SPELLING, "1")][..], false),
    ] {
        let (output, text, record) = run_child("record", switches);
        assert!(output.status.success(), "{text}");
        assert_eq!(record, "");
        let line = text
            .lines()
            .find_map(|line| line.find("GPU-EVIDENCE ").map(|at| &line[at..]))
            .expect("an evidence line");
        let log = format!(
            "running 1 test\ntest {LABEL} ... {line}\n\
             test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured\n"
        );
        let checked = certify(&log, LABEL);
        if required {
            // A build without the gpu feature records that, and is refused for it alone.
            match checked {
                Ok(evidence) => assert_eq!(evidence.adapter, "Child Adapter"),
                Err(gap) => assert!(
                    matches!(gap, Gap::Features(_)) && !cfg!(feature = "gpu"),
                    "{gap:?}"
                ),
            }
        } else {
            assert_eq!(checked, Err(Gap::NotRequired("unset".to_owned())));
        }
    }
}
