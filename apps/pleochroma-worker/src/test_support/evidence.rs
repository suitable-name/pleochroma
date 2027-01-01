//! What a GPU round has to show for the served-image test, and the check of a saved log for it.
//!
//! A green exit alone proves nothing: a GPU test without an adapter returns early and passes, a
//! filter that matches nothing passes too. The test itself prints one evidence line after its
//! last assertion ([`record_gpu_run`]); [`certify`] accepts a log only with that line and with
//! a run that selected exactly that test and passed it.

use super::adapter::REQUIRE_GPU_VAR;

/// The served-image test a GPU round certifies.
pub const HYBRID_SPLIT_TEST: &str = "serve::tests::render_roundtrip::hybrid_gpu_and_cpu_split_sums_to_the_same_result_as_tracing_the_range_directly";

/// Names the saved log the certification check reads.
pub const GPU_ROUND_LOG_VAR: &str = "PLEOCHROMA_GPU_ROUND_LOG";

/// The start of an evidence line.
const MARKER: &str = "GPU-EVIDENCE";

/// What the evidence line of a certified run says.
#[derive(Debug, PartialEq, Eq)]
pub struct Evidence {
    /// The adapter that traced, as the server's `WELCOME` names it.
    pub adapter: String,
    /// The cargo features of the test build.
    pub features: String,
}

/// Why a log does not certify a GPU round.
#[derive(Debug, PartialEq, Eq)]
pub enum Gap {
    /// A test printed a skip line.
    Skipped(String),
    /// The run did not select exactly one test.
    NotOneSelected,
    /// The wanted test did not run.
    TestNotRun,
    /// The summary is not one passed test with none failed or ignored.
    NotPassed,
    /// No evidence line of the test: its assertions were not completed.
    NoEvidence,
    /// The run did not require an adapter; the value of the switch it saw.
    NotRequired(String),
    /// The build lacks a needed feature; the features it had.
    Features(String),
    /// The evidence line names no adapter.
    NoAdapter,
}

/// The evidence line of `test`: `require` is the value of the GPU switch the process saw.
#[must_use]
pub fn evidence_line(test: &str, require: Option<&str>, adapter: &str) -> String {
    let mut features = Vec::new();
    if cfg!(feature = "worker") {
        features.push("worker");
    }
    if cfg!(feature = "gpu") {
        features.push("gpu");
    }
    format!(
        "{MARKER} test={test} require={} features={} adapter={adapter}",
        require.unwrap_or("unset"),
        features.join(",")
    )
}

/// Prints the evidence line of `test`. Call it after the last assertion of the test.
pub fn record_gpu_run(test: &str, adapter: &str) {
    let require = std::env::var(REQUIRE_GPU_VAR).ok();
    eprintln!("{}", evidence_line(test, require.as_deref(), adapter));
}

/// Checks the saved output (standard output and standard error) of a run of `test` alone.
///
/// # Errors
///
/// The first [`Gap`] found: what the log does not prove.
pub fn certify(log: &str, test: &str) -> Result<Evidence, Gap> {
    if let Some(skip) = log
        .lines()
        .find(|line| line.contains("SKIPPED ") || line.contains("skipped: "))
    {
        return Err(Gap::Skipped(skip.trim().to_owned()));
    }
    if !log.lines().any(|line| line.trim() == "running 1 test") {
        return Err(Gap::NotOneSelected);
    }
    let started = format!("test {test} ...");
    if !log.lines().any(|line| line.starts_with(&started)) {
        return Err(Gap::TestNotRun);
    }
    let passed = "test result: ok. 1 passed; 0 failed; 0 ignored;";
    if !log.lines().any(|line| line.starts_with(passed)) {
        return Err(Gap::NotPassed);
    }
    let marker = format!("{MARKER} test={test} ");
    let fields = log
        .lines()
        .find_map(|line| line.split_once(&marker).map(|(_, fields)| fields))
        .ok_or(Gap::NoEvidence)?;
    let (fields, adapter) = fields.split_once(" adapter=").ok_or(Gap::NoAdapter)?;
    let value = |key: &str| {
        fields
            .split(' ')
            .find_map(|field| field.strip_prefix(key))
            .unwrap_or_default()
            .to_owned()
    };
    let require = value("require=");
    if require != "1" {
        return Err(Gap::NotRequired(require));
    }
    let features = value("features=");
    for needed in ["worker", "gpu"] {
        if !features.split(',').any(|feature| feature == needed) {
            return Err(Gap::Features(features));
        }
    }
    let adapter = adapter.trim();
    if adapter.is_empty() {
        return Err(Gap::NoAdapter);
    }
    Ok(Evidence {
        adapter: adapter.to_owned(),
        features,
    })
}
