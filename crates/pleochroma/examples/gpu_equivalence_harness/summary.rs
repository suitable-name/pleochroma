//! Machine-readable record of one harness run.
//!
//! The report helpers in `common` and the phase modules feed every ULP comparison and
//! every Tier 3 image comparison into the run recorder as they print it, the named
//! checks without ULP statistics (layout echoes, RNG bit-exactness, determinism runs, polyhedron,
//! tools, chunking, wavefront, specialisation, event wavefront, exit collection) go through
//! [`record_check`], and `main` adds one pass/fail entry per check group. When `--json <path>` was given,
//! [`write_json`] serialises the lot: the run date passed on the command line (the
//! harness never reads the clock), the adapter label, `pleochroma::BUILD_ID`, the maximum
//! genuine ULP per tier, every ULP check's statistics, every image comparison's z-score
//! statistics and the overall verdict. The committed copy is
//! `docs/gpu_harness_last_run.json` (see `docs/gpu.md`).
//!
//! The JSON is written by hand: the example deliberately takes no serialisation
//! dependency (the crate's near-zero-dependency policy).

use std::{fmt::Write as _, path::Path};

use pleochroma::renderer::gpu::{
    estimator_check::{FurnaceResult, ImageComparisonResult},
    self_check_error::SelfCheck,
};

// The command line, the check verdict and the JSON literals need no GPU: they live in the
// library (`pleochroma::renderer::harness_summary`), where the normal `cargo test` runs their
// tests.
pub use pleochroma::renderer::harness_summary::{USAGE, check_verdict, parse_cli};
use pleochroma::renderer::{
    harness_record::HARNESS_SCHEMA,
    harness_summary::{UlpTuple, checks_array_json, json_string, ulp_tuple_invariant},
};

/// Which family of ULP comparisons a record belongs to; the summary reports the maximum
/// genuine ULP per family.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UlpTier {
    /// Per-function ULP budgets against the `optics::*` CPU functions (Tier 2).
    Tier2,
    /// The furnace anchor's per-tuple CPU-versus-GPU agreement.
    Furnace,
}

impl UlpTier {
    /// Every family, in the order the summary lists them.
    const ALL: [Self; 2] = [Self::Tier2, Self::Furnace];

    /// The key the family is reported under.
    const fn label(self) -> &'static str {
        match self {
            Self::Tier2 => "tier2_per_function",
            Self::Furnace => "furnace_per_tuple",
        }
    }
}

/// One ULP comparison as the report helpers see it.
///
/// "Genuine" ULP is the maximum over comparisons that were not exempted by the check's
/// absolute-difference floor; "raw" ULP includes the exempted ones.
#[derive(Clone, Copy, Debug)]
pub struct UlpComparison<'a> {
    /// The family this comparison belongs to.
    pub tier: UlpTier,
    /// The check's printed label.
    pub label: &'a str,
    /// How many values were compared.
    pub comparisons: usize,
    /// Maximum genuine ULP distance.
    pub max_genuine_ulp: u32,
    /// Maximum ULP distance including exempted near-zero comparisons.
    pub max_raw_ulp: u32,
    /// How many comparisons the absolute floor exempted.
    pub exempted: usize,
    /// The check's ULP budget, when the check reports one.
    pub budget: Option<u32>,
    /// Whether the check passed.
    pub passed: bool,
}

/// An owned [`UlpComparison`].
struct UlpRecord {
    tier: UlpTier,
    label: String,
    comparisons: u64,
    max_genuine_ulp: u64,
    max_raw_ulp: u64,
    exempted: u64,
    budget: Option<u64>,
    passed: bool,
}

/// One Tier 3 image comparison.
struct ImageRecord {
    label: String,
    width: u32,
    height: u32,
    total_pixels: u64,
    cpu_samples_per_pixel: u32,
    gpu_samples_per_pixel: u32,
    mean_z: f64,
    over_3_sigma_count: u64,
    over_3_sigma_expected_fraction: f64,
    max_abs_z: f64,
    largest_cluster: u64,
    /// The XYZ components (0 = X, 1 = Y, 2 = Z) whose own comparison fails.
    failing_channels: Vec<usize>,
    passed: bool,
}

mod json;
mod verdict_tree;
use json::identity_json;
use verdict_tree::Probe;

/// One check group's verdict.
struct GroupRecord {
    name: &'static str,
    passed: bool,
    /// The panic message when the group ended in a panic instead of a verdict.
    panic: Option<String>,
    /// The text of the [`SelfCheckError`](pleochroma::renderer::gpu::self_check_error::SelfCheckError)
    /// when a self-check of the group could not produce a measurement (naming the check).
    error: Option<String>,
    children: Vec<Probe>,
}

/// One check recorded by name: a layout echo, an RNG comparison, a determinism run and the like,
/// which have no ULP statistics of their own.
struct CheckRecord {
    name: String,
    /// How many values, cases or pixels the check compared.
    comparisons: u64,
    passed: bool,
}

/// One check the build left out, with the reason. A skipped check proves nothing, so it is
/// listed in the JSON and on the verdict line and never counts as a pass.
struct SkippedRecord {
    name: String,
    reason: String,
}

/// The reason of a check that needs the `stone-shadow` cargo feature.
const NO_STONE_SHADOW: &str = "built without the stone-shadow feature";

/// One energy anchor with its existing-output contribution diagnostics.
struct FurnaceRecord {
    label: String,
    result: FurnaceResult,
    passed: bool,
}

/// Everything recorded so far in this run. The run owns one and hands it down by `&mut` to every
/// check and to every `record_*` function: there is no process-wide recorder.
pub struct Recorder {
    ulp: Vec<UlpRecord>,
    images: Vec<ImageRecord>,
    groups: Vec<GroupRecord>,
    furnaces: Vec<FurnaceRecord>,
    checks: Vec<CheckRecord>,
    skipped: Vec<SkippedRecord>,
    pending: Vec<Probe>,
    /// The distinct adapter labels the production frame renderers of the run picked.
    frame_renderer_adapters: Vec<String>,
    /// The distinct stage-end lists (`8,16`; empty for one dispatch) those renderers ran with.
    frame_renderer_stage_ends: Vec<String>,
}

impl Recorder {
    /// Notes the adapter and the stage ends of one production frame renderer, once per distinct
    /// value, so the JSON shows which kernel layout (staged or single) was qualified.
    fn note_frame_renderer(&mut self, label: &str, stage_ends: &[u32]) {
        let ends = stage_ends.iter().map(u32::to_string).collect::<Vec<_>>();
        for (known, value) in [
            (&mut self.frame_renderer_adapters, label.to_owned()),
            (&mut self.frame_renderer_stage_ends, ends.join(",")),
        ] {
            if !known.contains(&value) {
                known.push(value);
            }
        }
    }

    pub const fn new() -> Self {
        Self {
            ulp: Vec::new(),
            images: Vec::new(),
            groups: Vec::new(),
            furnaces: Vec::new(),
            checks: Vec::new(),
            skipped: Vec::new(),
            pending: Vec::new(),
            frame_renderer_adapters: Vec::new(),
            frame_renderer_stage_ends: Vec::new(),
        }
    }

    /// The `tiers` entry for one ULP family; a family with no check reports `null`, never a
    /// vacuous "within budget".
    fn tier_json(&self, tier: UlpTier) -> String {
        let records: Vec<&UlpRecord> = self.ulp.iter().filter(|r| r.tier == tier).collect();
        if records.is_empty() {
            return format!("    {}: null", json_string(tier.label()));
        }
        let max_genuine_ulp = records.iter().map(|r| r.max_genuine_ulp).max().unwrap_or(0);
        let max_raw_ulp = records.iter().map(|r| r.max_raw_ulp).max().unwrap_or(0);
        let within_budget = records.iter().all(|r| r.passed);
        format!(
            "    {}: {{ \"checks\": {}, \"max_genuine_ulp\": {max_genuine_ulp}, \
             \"max_raw_ulp\": {max_raw_ulp}, \"within_budget\": {within_budget} }}",
            json_string(tier.label()),
            records.len()
        )
    }

    /// The verdict line of a finished run, built from what was recorded.
    fn verdict(&self, passed: bool, focused: bool) -> String {
        let suite = if focused {
            "TRANSPORT REGRESSION CHECKS PASSED (focused suite, not a full qualification)"
        } else {
            "ALL EXECUTED CHECKS PASSED"
        };
        let suite = if passed && self.complete() {
            suite
        } else {
            "FAILED"
        };
        let mut line = format!(
            "{suite}: {} groups, {} named checks, {} ULP checks, {} image comparisons, {} furnace anchors",
            self.groups.len(),
            self.checks.len(),
            self.ulp.len(),
            self.images.len(),
            self.furnaces.len()
        );
        if !self.skipped.is_empty() {
            let names: Vec<String> = self
                .skipped
                .iter()
                .map(|s| format!("{} ({})", s.name, s.reason))
                .collect();
            let _ = write!(
                line,
                "; {} check(s) SKIPPED, not qualified: {}",
                names.len(),
                names.join(", ")
            );
        }
        line
    }

    fn complete(&self) -> bool {
        !self.groups.is_empty()
            && self.groups.iter().all(|group| group.passed)
            && self.pending.is_empty()
            && self.skipped.is_empty()
    }

    /// The whole summary document.
    fn to_json(&self, header: &RunHeader<'_>, passed: bool) -> String {
        let complete = self.complete();
        let passed = passed && complete;
        let qualified = report_qualified(header.suite, passed, complete, build_status());
        let groups: Vec<String> = self
            .groups
            .iter()
            .map(|g| {
                let panic = g
                    .panic
                    .as_deref()
                    .map_or_else(|| "null".to_owned(), json_string);
                let error = g
                    .error
                    .as_deref()
                    .map_or_else(|| "null".to_owned(), json_string);
                let children = g.children.iter().map(Probe::json).collect::<Vec<_>>().join(", ");
                let passing = g.children.iter().filter(|probe| probe.passed()).count();
                format!(
                    "    {{ \"name\": {}, \"passed\": {}, \"panic\": {panic}, \"error\": {error}, \"probe_count\": {}, \"passed_probes\": {passing}, \"children\": [{children}] }}",
                    json_string(g.name), g.passed, g.children.len(),
                )
            })
            .collect();
        let skipped: Vec<String> = self
            .skipped
            .iter()
            .map(|s| {
                format!(
                    "    {{ \"name\": {}, \"reason\": {} }}",
                    json_string(&s.name),
                    json_string(&s.reason)
                )
            })
            .collect();
        let frame_adapters: Vec<String> = self
            .frame_renderer_adapters
            .iter()
            .map(|label| json_string(label))
            .collect();
        let frame_stage_ends: Vec<String> = self
            .frame_renderer_stage_ends
            .iter()
            .map(|ends| json_string(ends))
            .collect();
        let staged_env = std::env::var("PLEOCHROMA_STAGED")
            .ok()
            .map_or_else(|| "null".to_owned(), |value| json_string(&value));
        let check_rows: Vec<(String, u64, bool)> = self
            .checks
            .iter()
            .map(|c| (c.name.clone(), c.comparisons, c.passed))
            .collect();
        let checks = checks_array_json(&check_rows);
        let tiers: Vec<String> = UlpTier::ALL.iter().map(|&t| self.tier_json(t)).collect();
        let ulp_checks: Vec<String> = self.ulp.iter().map(UlpRecord::to_json).collect();
        let images: Vec<String> = self.images.iter().map(ImageRecord::to_json).collect();
        let furnaces: Vec<String> = self.furnaces.iter().map(FurnaceRecord::to_json).collect();
        let identity = identity_json(header);
        format!(
            "{{\n  \"schema\": {HARNESS_SCHEMA},\n  \"date\": {},\n  \"build_id\": {},\n  \"adapter\": {},\n{identity}  \
             \"frame_renderer_adapters\": [{}],\n  \"frame_renderer_stage_ends\": [{}],\n  \"pleochroma_staged_env\": {staged_env},\n  \"suite\": {},\n  \
             \"passed\": {passed},\n  \"qualified\": {qualified},\n  \"shader_diagnostic\": {},\n  \"numerical_dependency_verified\": {},\n  \"skipped_checks\": [\n{}\n  ],\n  \"checks\": {},\n  \"groups\": [\n{}\n  ],\n  \"tiers\": {{\n{}\n  }},\n  \
             \"ulp_checks\": [\n{}\n  ],\n  \"image_comparisons\": [\n{}\n  ],\n  \"furnace_components\": [\n{}\n  ]\n}}\n",
            json_string(header.date),
            json_string(header.build_id),
            json_string(header.adapter),
            frame_adapters.join(", "),
            frame_stage_ends.join(", "),
            json_string(header.suite),
            pleochroma::SHADER_DIAGNOSTIC,
            pleochroma::NUMERICAL_DEPENDENCY_VERIFIED,
            skipped.join(",\n"),
            checks,
            groups.join(",\n"),
            tiers.join(",\n"),
            ulp_checks.join(",\n"),
            images.join(",\n"),
            furnaces.join(",\n"),
        )
    }
}

impl Default for Recorder {
    fn default() -> Self {
        Self::new()
    }
}

/// Records one ULP comparison.
///
/// The ULP tuple comes from the check's own accumulator, the exempted count included.
///
/// A tuple no accumulator can produce (raw maximum below the genuine one, unequal maxima with no
/// exemption, more exemptions than comparisons, a pass over the budget, an empty population)
/// fails the probe with the violated invariant as its reason.
pub fn record_ulp(recorder: &mut Recorder, summary: &UlpComparison<'_>) {
    let tuple = UlpTuple {
        comparisons: summary.comparisons as u64,
        max_genuine_ulp: u64::from(summary.max_genuine_ulp),
        max_raw_ulp: u64::from(summary.max_raw_ulp),
        exempted: summary.exempted as u64,
        budget: summary.budget.map(u64::from),
        passed: summary.passed,
    };
    let invariant = ulp_tuple_invariant(&tuple);
    let passed = summary.passed && invariant.is_ok();
    let reason = invariant
        .err()
        .map(|why| format!("impossible ULP tuple: {why}"));
    let record = UlpRecord {
        tier: summary.tier,
        label: summary.label.to_owned(),
        comparisons: tuple.comparisons,
        max_genuine_ulp: tuple.max_genuine_ulp,
        max_raw_ulp: tuple.max_raw_ulp,
        exempted: tuple.exempted,
        budget: tuple.budget,
        passed,
    };
    recorder.pending.push(Probe::measured(
        summary.label,
        summary.comparisons,
        Some(passed),
        reason,
    ));
    recorder.ulp.push(record);
}

/// Records one named check and returns whether it passed. A check with zero comparisons fails.
/// `comparisons` is what the check compared: values, cases, bytes, pixels or runs.
pub fn record_check(recorder: &mut Recorder, name: &str, comparisons: usize, passed: bool) -> bool {
    let verdict = check_verdict(comparisons, passed);
    if comparisons == 0 {
        println!("  {name}: FAIL -- the check compared nothing");
    }
    recorder
        .pending
        .push(Probe::measured(name, comparisons, Some(verdict), None));
    recorder.checks.push(CheckRecord {
        name: name.to_owned(),
        comparisons: comparisons as u64,
        passed: verdict,
    });
    verdict
}

/// Records a required observation with its statistical decision and reason.
pub fn record_check_observed(
    recorder: &mut Recorder,
    name: &str,
    comparisons: usize,
    passed: Option<bool>,
    detail: &str,
) -> bool {
    let probe = Probe::measured(name, comparisons, passed, Some(detail.to_owned()));
    probe.display();
    let passed = probe.passed();
    recorder.checks.push(CheckRecord {
        name: name.to_owned(),
        comparisons: comparisons as u64,
        passed,
    });
    recorder.pending.push(probe);
    passed
}

pub fn record_dispatch(
    recorder: &mut Recorder,
    id: &str,
    evidence: verdict_tree::DispatchEvidence,
) {
    let probe = Probe::dispatch(id, evidence);
    probe.display();
    recorder.pending.push(probe);
}

pub use verdict_tree::DispatchEvidence;

pub fn record_diagnostic(
    recorder: &mut Recorder,
    id: &str,
    comparisons: usize,
    observation: String,
) {
    let probe = Probe::diagnostic(id, comparisons, observation);
    probe.display();
    recorder.pending.push(probe);
}

pub fn record_required_skip(recorder: &mut Recorder, name: &str, reason: &str) {
    let probe = Probe::skipped(name, reason);
    probe.display();
    recorder.pending.push(probe);
    recorder.skipped.push(SkippedRecord {
        name: name.to_owned(),
        reason: reason.to_owned(),
    });
}

const fn build_status() -> (bool, bool) {
    (
        pleochroma::SHADER_DIAGNOSTIC,
        pleochroma::NUMERICAL_DEPENDENCY_VERIFIED,
    )
}

fn report_qualified(
    suite: &str,
    passed: bool,
    complete: bool,
    (diagnostic, verified): (bool, bool),
) -> bool {
    suite == "full" && passed && complete && !diagnostic && verified
}

pub fn qualified(recorder: &Recorder, passed: bool, focused: bool) -> bool {
    let suite = if focused {
        "transport_regressions"
    } else {
        "full"
    };
    report_qualified(suite, passed, recorder.complete(), build_status())
}

/// Records one Tier 3 statistical image comparison.
pub fn record_image(
    recorder: &mut Recorder,
    label: &str,
    result: &ImageComparisonResult,
    passed: bool,
) {
    let record = ImageRecord {
        label: label.to_owned(),
        width: result.width,
        height: result.height,
        total_pixels: result.total_pixels as u64,
        cpu_samples_per_pixel: result.cpu_samples_per_pixel,
        gpu_samples_per_pixel: result.gpu_samples_per_pixel,
        mean_z: result.mean_z,
        over_3_sigma_count: result.over_3_sigma_count as u64,
        over_3_sigma_expected_fraction: result.over_3_sigma_expected,
        max_abs_z: result.max_abs_z,
        largest_cluster: result.cluster_sizes.first().copied().unwrap_or(0) as u64,
        failing_channels: result.failing_channels.clone(),
        passed,
    };
    recorder.pending.push(Probe::measured(
        label,
        result.total_pixels,
        Some(passed),
        None,
    ));
    recorder.images.push(record);
}

/// A named check group, run by [`run_groups`]: whether every check passed, or the error of a
/// self-check that could not produce a measurement. The group records into the run's recorder.
pub type Group<'a> = (
    &'static str,
    Box<dyn FnOnce(&mut Recorder) -> SelfCheck<bool> + 'a>,
);

/// Records the adapter a production frame renderer picked and the stage ends it runs with (once
/// per distinct value).
pub fn record_frame_renderer_adapter(recorder: &mut Recorder, label: &str, stage_ends: &[u32]) {
    recorder.note_frame_renderer(label, stage_ends);
}

/// A named group that runs `check`.
pub fn group<'a>(
    name: &'static str,
    check: impl FnOnce(&mut Recorder) -> SelfCheck<bool> + 'a,
) -> Group<'a> {
    (name, Box::new(check))
}

/// The message of a panic payload.
fn panic_message(payload: &(dyn std::any::Any + Send)) -> String {
    payload
        .downcast_ref::<&str>()
        .map(|message| (*message).to_owned())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "a panic with no text".to_owned())
}

/// Runs every group in order -- a failing or panicking group never stops the later ones --
/// records each group's verdict and returns whether all of them passed.
///
/// A self-check that could not produce a measurement (a refused submission, a poll timeout, a
/// failed mapping, a recorded device failure) returns a `SelfCheckError` naming the check; the
/// group ends as failed with that text in the console and in the JSON's `error` entry. A genuine
/// panic of a group is still caught and recorded in the `panic` entry, so no failure ends the
/// run without a summary.
pub fn run_groups(recorder: &mut Recorder, groups: Vec<Group<'_>>) -> bool {
    let mut all_passed = !groups.is_empty();
    for (name, run) in groups {
        let outcome =
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(&mut *recorder)));
        let (passed, panic, error) = match outcome {
            Ok(Ok(passed)) => (passed, None, None),
            Ok(Err(error)) => {
                let message = error.message().to_owned();
                println!("[{name}] FAIL -- a check could not run: {message}");
                (false, None, Some(message))
            }
            Err(payload) => {
                let message = panic_message(payload.as_ref());
                println!("[{name}] FAIL -- the group panicked: {message}");
                (false, Some(message), None)
            }
        };
        all_passed &= record_group(recorder, name, passed, panic, error);
    }
    execution_passed(recorder, all_passed)
}

pub fn execution_passed(recorder: &Recorder, passed: bool) -> bool {
    passed && recorder.complete()
}

/// Records one check group's overall verdict; `panic` is the message of a group that panicked and
/// `error` the text of a self-check that could not run (both recorded as failed).
fn record_group(
    recorder: &mut Recorder,
    name: &'static str,
    passed: bool,
    panic: Option<String>,
    error: Option<String>,
) -> bool {
    let mut children = std::mem::take(&mut recorder.pending);
    if (!passed && children.iter().all(Probe::accepts_group))
        || !children.iter().any(Probe::mandatory)
    {
        let reason = panic
            .as_ref()
            .or(error.as_ref())
            .cloned()
            .unwrap_or_else(|| {
                if passed {
                    "no probe was recorded".to_owned()
                } else {
                    "group reported an unrecorded failure".to_owned()
                }
            });
        children.push(Probe::measured(
            "group_execution",
            0,
            Some(false),
            Some(reason),
        ));
    }
    let passed = children.iter().all(Probe::accepts_group);
    println!(
        "[{name}] {} ({} of {} probes passed)",
        if passed { "PASS" } else { "FAIL" },
        children.iter().filter(|probe| probe.passed()).count(),
        children.len()
    );
    recorder.groups.push(GroupRecord {
        name,
        passed,
        panic,
        error,
        children,
    });
    passed
}

/// Runs a check that needs the `stone-shadow` feature with the checks `available` holds. A build
/// without the feature has none: the check is recorded as a mandatory skipped probe and fails the
/// group; the full run enables the feature.
pub fn run_or_skip_stone_shadow<S: ?Sized>(
    recorder: &mut Recorder,
    name: &str,
    available: Option<&S>,
    run: impl FnOnce(&mut Recorder, &S) -> SelfCheck<bool>,
) -> SelfCheck<bool> {
    let Some(checks) = available else {
        record_required_skip(recorder, name, NO_STONE_SHADOW);
        return Ok(false);
    };
    run(recorder, checks)
}

/// The final verdict line, built from what the recorder holds.
pub fn verdict_line(recorder: &Recorder, passed: bool, focused: bool) -> String {
    recorder.verdict(passed, focused)
}

/// Records one HDR furnace with its host-only decomposition of existing readback.
pub fn record_furnace(recorder: &mut Recorder, label: &str, result: &FurnaceResult, passed: bool) {
    let comparisons = result
        .total_cpu_samples
        .saturating_add(result.total_gpu_samples);
    recorder
        .pending
        .push(Probe::measured(label, comparisons, Some(passed), None));
    recorder.furnaces.push(FurnaceRecord {
        label: label.to_owned(),
        result: result.clone(),
        passed,
    });
}

/// What the harness knows about the adapter it ran on, for the header of the record.
pub struct AdapterIdentity {
    /// The adapter's name, device type, backend and ids.
    pub label: String,
    /// The adapter's driver name.
    pub driver: String,
    /// The adapter's driver info text.
    pub driver_info: String,
    /// The adapter's feature names.
    pub features: Vec<String>,
}

impl AdapterIdentity {
    /// The identity of a run that found no adapter.
    pub fn unavailable() -> Self {
        Self {
            label: "unavailable".to_owned(),
            driver: String::new(),
            driver_info: String::new(),
            features: Vec::new(),
        }
    }
}

/// The identifying header of a run summary.
pub struct RunHeader<'a> {
    /// Which suite ran: a focused regression pass is not a full qualification.
    pub suite: &'a str,
    /// The run date, `YYYY-MM-DD`, exactly as passed on the command line.
    pub date: &'a str,
    /// `pleochroma::BUILD_ID` of the binary that ran.
    pub build_id: &'a str,
    /// The adapter's name, device type and backend.
    pub adapter: &'a str,
    /// The adapter's driver name.
    pub driver: &'a str,
    /// The adapter's driver info text.
    pub driver_info: &'a str,
    /// The adapter's feature names.
    pub features: &'a [String],
}

/// The report document of `recorder`, for tests outside this module.
#[cfg(test)]
pub fn report_text(recorder: &Recorder, header: &RunHeader<'_>, passed: bool) -> String {
    recorder.to_json(header, passed)
}

#[cfg(test)]
pub fn emit_test_json(recorder: &Recorder, header: &RunHeader<'_>, passed: bool) {
    use std::io::Write as _;
    let json = recorder.to_json(header, passed);
    std::io::stdout()
        .lock()
        .write_all(json.as_bytes())
        .expect("write measured GPU evidence");
}

/// Writes the recorded run to `path` as JSON.
///
/// # Errors
///
/// Returns the I/O error from writing the file.
pub fn write_json(
    recorder: &Recorder,
    path: &Path,
    header: &RunHeader<'_>,
    passed: bool,
) -> std::io::Result<()> {
    let json = recorder.to_json(header, passed);
    std::fs::write(path, json)
}

#[cfg(test)]
mod recorder_tests;

#[cfg(test)]
mod report_json_tests;

#[cfg(test)]
mod cli_tests;

#[cfg(test)]
mod duplicate_key_tests;
