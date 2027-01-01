//! The summary and exit status of `ew_kernel_probe`, in a module the example and
//! `tests/ew_kernel_probe_report.rs` both use, so the test needs no GPU.

/// `names` joined by commas, `none` when empty.
fn list(names: &[String]) -> String {
    if names.is_empty() {
        "none".to_owned()
    } else {
        names.join(", ")
    }
}

/// The summary lines and the exit status of a probe run.
///
/// `tried` is how many shipped kernels were built or rejected. A shipped kernel the driver
/// rejected gives status 1, and so does a run that tried none, which shows nothing; variants
/// skipped because an anchor of the cut moved are listed apart from the rejected kernels and do
/// not change the status.
#[must_use]
pub fn summarize(
    tried: usize,
    rejected: &[String],
    built: &[String],
    skipped: &[String],
) -> (i32, Vec<String>) {
    let lines = vec![
        format!("kernels rejected: {}", list(rejected)),
        format!("variants built: {}", list(built)),
        format!(
            "variants skipped (an anchor of the cut moved, so the variant was never built; this \
             is not a driver rejection): {}",
            list(skipped)
        ),
        format!(
            "shipped kernels built: {} of {tried}",
            tried.saturating_sub(rejected.len())
        ),
    ];
    (i32::from(tried == 0 || !rejected.is_empty()), lines)
}
