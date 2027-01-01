//! The summary and exit status of the `ew_kernel_probe` example.

use pleochroma_example_support::ew_kernel_report as report;

fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| (*s).to_owned()).collect()
}

/// Any rejected shipped kernel gives exit status 1 and is named on the rejected line.
#[test]
fn a_rejected_kernel_exits_one() {
    let (code, lines) = report::summarize(3, &names(&["kernel_a (plain)"]), &names(&["v1"]), &[]);
    assert_eq!(code, 1);
    assert_eq!(lines[0], "kernels rejected: kernel_a (plain)");
    assert_eq!(lines[3], "shipped kernels built: 2 of 3");
}

/// A run that tried no shipped kernel shows nothing and exits 1.
#[test]
fn a_run_without_a_shipped_kernel_exits_one() {
    let (code, lines) = report::summarize(0, &[], &names(&["v1"]), &[]);
    assert_eq!(code, 1);
    assert_eq!(lines[3], "shipped kernels built: 0 of 0");
}

/// A run where only variants were skipped exits 0, and the skipped variants are listed
/// on their own line, not as rejected.
#[test]
fn skipped_variants_exit_zero_and_are_listed_apart_from_rejected() {
    let (code, lines) = report::summarize(3, &[], &names(&["v1"]), &names(&["v2", "v3"]));
    assert_eq!(code, 0);
    assert_eq!(lines[0], "kernels rejected: none");
    assert_eq!(lines[1], "variants built: v1");
    assert!(
        lines[2].ends_with("not a driver rejection): v2, v3"),
        "{}",
        lines[2]
    );
}
