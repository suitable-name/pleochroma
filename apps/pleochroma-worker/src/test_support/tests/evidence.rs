//! Tests of the GPU round's evidence check, and the check of a saved log itself.

use crate::test_support::evidence::{Evidence, GPU_ROUND_LOG_VAR, Gap, HYBRID_SPLIT_TEST, certify};

/// A log of a genuine run, written out by hand: one selected test, its evidence line after the
/// assertions and a passing summary.
fn genuine() -> String {
    format!(
        "running 1 test\n\
         test {HYBRID_SPLIT_TEST} ... GPU-EVIDENCE test={HYBRID_SPLIT_TEST} require=1 \
         features=worker,gpu adapter=Example Adapter 9000 (Vulkan)\n\
         ok\n\
         \n\
         test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 900 filtered out\n"
    )
}

/// `genuine` with `from` replaced by `to`; the replacement must change something.
fn altered(from: &str, to: &str) -> String {
    let log = genuine();
    assert!(log.contains(from), "the fixture holds {from:?}");
    log.replace(from, to)
}

fn gap(log: &str) -> Gap {
    certify(log, HYBRID_SPLIT_TEST).expect_err("the log must not certify")
}

#[test]
fn a_complete_log_certifies_with_its_adapter() {
    assert_eq!(
        certify(&genuine(), HYBRID_SPLIT_TEST),
        Ok(Evidence {
            adapter: "Example Adapter 9000 (Vulkan)".to_owned(),
            features: "worker,gpu".to_owned(),
        })
    );
}

/// The switch is `PLEOCHROMA_REQUIRE_GPU=1`: a run that saw no such value proves nothing, also
/// when another spelling of it was set.
#[test]
fn a_run_under_another_spelling_of_the_switch_is_refused() {
    let log = format!(
        "PLEOCHROMA_TESTS_REQUIRE_GPU=1\n{}",
        altered("require=1", "require=unset")
    );
    assert_eq!(gap(&log), Gap::NotRequired("unset".to_owned()));
}

#[test]
fn a_log_without_an_adapter_is_refused() {
    let log = altered("Example Adapter 9000 (Vulkan)", "");
    assert_eq!(gap(&log), Gap::NoAdapter);
}

#[test]
fn a_log_that_selected_no_test_is_refused() {
    let log = "running 0 tests\n\ntest result: ok. 0 passed; 0 failed; 0 ignored; 0 measured\n";
    assert_eq!(gap(log), Gap::NotOneSelected);
    let other = altered(&format!("test {HYBRID_SPLIT_TEST} ..."), "test other ...");
    assert_eq!(gap(&other), Gap::TestNotRun);
}

#[test]
fn a_log_of_an_ignored_or_failed_test_is_refused() {
    let ignored = altered(
        "1 passed; 0 failed; 0 ignored",
        "0 passed; 0 failed; 1 ignored",
    );
    assert_eq!(gap(&ignored), Gap::NotPassed);
    let failed = altered("ok. 1 passed; 0 failed", "FAILED. 0 passed; 1 failed");
    assert_eq!(gap(&failed), Gap::NotPassed);
}

/// A test that returned early for want of an adapter exits green; its skip line refuses the log.
#[test]
fn a_green_log_with_a_skip_line_is_refused() {
    let missing = "no usable GPU adapter";
    for skip in [
        format!("SKIPPED {HYBRID_SPLIT_TEST}: {missing}"),
        format!("skipped: {HYBRID_SPLIT_TEST}: {missing}"),
        format!("test {HYBRID_SPLIT_TEST} ... skipped: {HYBRID_SPLIT_TEST}: {missing}"),
    ] {
        let log = format!("{}{skip}\n", genuine());
        assert_eq!(gap(&log), Gap::Skipped(skip));
    }
}

#[test]
fn a_log_without_the_line_printed_after_the_assertions_is_refused() {
    let log = altered("GPU-EVIDENCE", "");
    assert_eq!(gap(&log), Gap::NoEvidence);
}

#[test]
fn a_log_of_a_build_without_the_gpu_feature_is_refused() {
    let log = altered("features=worker,gpu", "features=worker");
    assert_eq!(gap(&log), Gap::Features("worker".to_owned()));
}

/// The certified name is a test that exists; renaming the test must move the name with it.
#[test]
fn the_certified_test_name_is_the_served_image_test() {
    let source = include_str!("../../serve/tests/render_roundtrip.rs");
    let (module, name) = HYBRID_SPLIT_TEST
        .rsplit_once("::")
        .expect("a test path has a module");
    assert_eq!(module, "serve::tests::render_roundtrip");
    assert!(source.contains(&format!("fn {name}()")), "no test {name}");
}

/// Certifies the log named by `PLEOCHROMA_GPU_ROUND_LOG` (see `docs/testing.md`).
#[test]
#[ignore = "checks a saved GPU round log: set PLEOCHROMA_GPU_ROUND_LOG"]
fn certify_the_saved_gpu_round() {
    let Some(path) = std::env::var_os(GPU_ROUND_LOG_VAR) else {
        pleochroma_vault::test_designs::report_skip(&format!(
            "certify_the_saved_gpu_round: {GPU_ROUND_LOG_VAR} names no saved log"
        ));
        return;
    };
    let log = std::fs::read_to_string(&path).expect("the saved log can be read");
    let evidence = certify(&log, HYBRID_SPLIT_TEST).expect("the log certifies the GPU round");
    eprintln!("certified on {} ({})", evidence.adapter, evidence.features);
}
