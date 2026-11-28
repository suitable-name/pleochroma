//! Machine-readable record of one harness run.
//!
//! The report helpers in `common` and the phase modules feed every ULP comparison and
//! every Tier 3 image comparison into a process-global recorder as they print it, the named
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

use std::{
    fmt::Write as _,
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
};

use pleochroma::renderer::gpu::estimator_check::{
    FurnaceComponents, FurnaceResult, ImageComparisonResult,
};

/// Usage text printed after a command-line error.
pub const USAGE: &str = "usage: gpu_equivalence_harness [--transport-regressions] [--json <path> --date <YYYY-MM-DD>]\n  \
     --transport-regressions   run only the focused transport regression checks\n  \
     --json <path>   write a machine-readable run summary to <path>\n  \
     --date <date>   run date recorded in that summary (required with --json; the harness \
     never reads the clock)";

/// Parsed command line.
#[derive(Debug, Default)]
pub struct CliOptions {
    /// Where to write the JSON summary, if requested.
    pub json_path: Option<PathBuf>,
    /// The run date recorded in the summary (`YYYY-MM-DD`); present exactly when
    /// `json_path` is.
    pub date: Option<String>,
    /// Run the focused transport regression suite rather than the full harness.
    pub transport_regressions: bool,
}

/// Parses the harness's command line (without the program name).
///
/// `--json <path>` and `--date <YYYY-MM-DD>` must be given together or not at all, so a
/// committed summary always carries the date of the run it records.
///
/// # Errors
///
/// Returns a one-line message for an unknown argument, a missing value, a malformed date,
/// or an unpaired `--json` / `--date`.
pub fn parse_cli(args: impl IntoIterator<Item = String>) -> Result<CliOptions, String> {
    let mut options = CliOptions::default();
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--transport-regressions" => options.transport_regressions = true,
            "--json" => {
                let path = args.next().ok_or("--json needs a path")?;
                options.json_path = Some(PathBuf::from(path));
            }
            "--date" => {
                let date = args.next().ok_or("--date needs a YYYY-MM-DD value")?;
                if !is_iso_date(&date) {
                    return Err(format!("--date must look like YYYY-MM-DD, got `{date}`"));
                }
                options.date = Some(date);
            }
            other => return Err(format!("unknown argument `{other}`")),
        }
    }
    if options.json_path.is_some() && options.date.is_none() {
        return Err("--json needs --date <YYYY-MM-DD>".to_owned());
    }
    if options.json_path.is_none() && options.date.is_some() {
        return Err("--date only applies together with --json".to_owned());
    }
    Ok(options)
}

/// Whether `text` has the shape `YYYY-MM-DD` (digits and two dashes; not a calendar check).
fn is_iso_date(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.len() == 10
        && bytes.iter().enumerate().all(|(index, byte)| {
            if index == 4 || index == 7 {
                *byte == b'-'
            } else {
                byte.is_ascii_digit()
            }
        })
}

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
    passed: bool,
}

/// One check group's verdict.
struct GroupRecord {
    name: &'static str,
    passed: bool,
    /// The panic message when the group ended in a panic instead of a verdict.
    panic: Option<String>,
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
    reason: &'static str,
}

/// The reason of a check that needs the `stone-shadow` cargo feature.
#[cfg(not(feature = "stone-shadow"))]
pub const NO_STONE_SHADOW: &str = "built without the stone-shadow feature";

/// One energy anchor with its existing-output contribution diagnostics.
struct FurnaceRecord {
    label: String,
    result: FurnaceResult,
    passed: bool,
}

/// Everything recorded so far in this process.
struct Recorder {
    ulp: Vec<UlpRecord>,
    images: Vec<ImageRecord>,
    groups: Vec<GroupRecord>,
    furnaces: Vec<FurnaceRecord>,
    checks: Vec<CheckRecord>,
    skipped: Vec<SkippedRecord>,
    /// The distinct adapter labels the production frame renderers of the run picked.
    frame_renderer_adapters: Vec<String>,
}

impl Recorder {
    const fn new() -> Self {
        Self {
            ulp: Vec::new(),
            images: Vec::new(),
            groups: Vec::new(),
            furnaces: Vec::new(),
            checks: Vec::new(),
            skipped: Vec::new(),
            frame_renderer_adapters: Vec::new(),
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
        if !passed {
            return "FAILED -- see diagnostics above".to_owned();
        }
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

    /// The whole summary document.
    fn to_json(&self, header: &RunHeader<'_>, passed: bool) -> String {
        let groups: Vec<String> = self
            .groups
            .iter()
            .map(|g| {
                let panic = g
                    .panic
                    .as_deref()
                    .map_or_else(|| "null".to_owned(), json_string);
                format!(
                    "    {{ \"name\": {}, \"passed\": {}, \"panic\": {panic} }}",
                    json_string(g.name),
                    g.passed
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
                    json_string(s.reason)
                )
            })
            .collect();
        let frame_adapters: Vec<String> = self
            .frame_renderer_adapters
            .iter()
            .map(|label| json_string(label))
            .collect();
        let staged_env = std::env::var("PLEOCHROMA_STAGED")
            .ok()
            .map_or_else(|| "null".to_owned(), |value| json_string(&value));
        let checks: Vec<String> = self.checks.iter().map(CheckRecord::to_json).collect();
        let tiers: Vec<String> = UlpTier::ALL.iter().map(|&t| self.tier_json(t)).collect();
        let ulp_checks: Vec<String> = self.ulp.iter().map(UlpRecord::to_json).collect();
        let images: Vec<String> = self.images.iter().map(ImageRecord::to_json).collect();
        let furnaces: Vec<String> = self.furnaces.iter().map(FurnaceRecord::to_json).collect();
        format!(
            "{{\n  \"schema\": 2,\n  \"date\": {},\n  \"build_id\": {},\n  \"adapter\": {},\n  \
             \"frame_renderer_adapters\": [{}],\n  \"pleochroma_staged_env\": {staged_env},\n  \"suite\": {},\n  \
             \"passed\": {passed},\n  \"skipped_checks\": [\n{}\n  ],\n  \"checks\": [\n{}\n  ],\n  \"groups\": [\n{}\n  ],\n  \"tiers\": {{\n{}\n  }},\n  \
             \"ulp_checks\": [\n{}\n  ],\n  \"image_comparisons\": [\n{}\n  ],\n  \"furnace_components\": [\n{}\n  ]\n}}\n",
            json_string(header.date),
            json_string(header.build_id),
            json_string(header.adapter),
            frame_adapters.join(", "),
            json_string(header.suite),
            skipped.join(",\n"),
            checks.join(",\n"),
            groups.join(",\n"),
            tiers.join(",\n"),
            ulp_checks.join(",\n"),
            images.join(",\n"),
            furnaces.join(",\n"),
        )
    }
}

impl CheckRecord {
    fn to_json(&self) -> String {
        format!(
            "    {{ \"name\": {}, \"comparisons\": {}, \"passed\": {} }}",
            json_string(&self.name),
            self.comparisons,
            self.passed
        )
    }
}

impl FurnaceRecord {
    fn to_json(&self) -> String {
        let r = &self.result;
        let components = r
            .gpu_components
            .as_ref()
            .map_or_else(|| "null".to_owned(), components_json);
        format!(
            "    {{ \"label\": {}, \"passed\": {}, \"analytic_target\": {}, \"cpu_mean\": {}, \
             \"gpu_mean\": {}, \"cpu_relative_error\": {}, \"gpu_relative_error\": {}, \
             \"cpu_gpu_z\": [{}, {}, {}], \"decomposition\": {} }}",
            json_string(&self.label),
            self.passed,
            xyz_json(r.analytic_target.to_array()),
            xyz_json(r.cpu_mean.to_array()),
            xyz_json(r.gpu_mean.to_array()),
            json_number(f64::from(r.cpu_relative_error)),
            json_number(f64::from(r.gpu_relative_error)),
            json_number(r.cpu_gpu_z[0]),
            json_number(r.cpu_gpu_z[1]),
            json_number(r.cpu_gpu_z[2]),
            components,
        )
    }
}

fn xyz_json(xyz: [f32; 3]) -> String {
    format!(
        "[{}, {}, {}]",
        json_number(f64::from(xyz[0])),
        json_number(f64::from(xyz[1])),
        json_number(f64::from(xyz[2]))
    )
}

fn components_json(c: &FurnaceComponents) -> String {
    let samples: Vec<String> = c.samples.iter().map(|sample| {
        let continuation = sample.continuation_xyz.map_or_else(|| "null".to_owned(), |v| xyz_json(v.to_array()));
        let residual = sample.residual_xyz.map_or_else(|| "null".to_owned(), |v| xyz_json(v.to_array()));
        format!("{{ \"reason\": {}, \"pixel\": {}, \"sample\": {}, \"final_xyz\": {}, \"continuation_xyz\": {}, \"residual_xyz\": {} }}",
            json_string(sample.reason), sample.pixel, sample.sample, xyz_json(sample.final_xyz.to_array()), continuation, residual)
    }).collect();
    format!(
        "{{ \"diagnostic_only\": true, \"residual_includes_integration_roundoff\": true, \
         \"continuation_includes_surface_nee\": true, \"residual_estimates\": \"hg_scatter_nee\", \
         \"expected_samples\": {}, \"valid_samples\": {}, \"malformed_buffers\": {}, \
         \"non_finite_samples\": {}, \"malformed_compat_samples\": {}, \"negative_residual_samples\": {}, \
         \"final_mean\": {}, \"continuation_mean\": {}, \"residual_mean\": {}, \
         \"residual_abs_floor\": {}, \"residual_rel_floor\": {}, \"samples\": [{}] }}",
        c.expected_samples,
        c.valid_samples,
        c.malformed_buffers,
        c.non_finite_samples,
        c.malformed_compat_samples,
        c.negative_residual_samples,
        xyz_json(c.final_mean.to_array()),
        xyz_json(c.continuation_mean.to_array()),
        xyz_json(c.residual_mean.to_array()),
        json_number(f64::from(c.residual_abs_floor)),
        json_number(f64::from(c.residual_rel_floor)),
        samples.join(", "),
    )
}

impl UlpRecord {
    fn to_json(&self) -> String {
        let budget = self
            .budget
            .map_or_else(|| "null".to_owned(), |b| b.to_string());
        format!(
            "    {{ \"tier\": {}, \"label\": {}, \"comparisons\": {}, \"max_genuine_ulp\": {}, \
             \"max_raw_ulp\": {}, \"exempted\": {}, \"budget\": {budget}, \"passed\": {} }}",
            json_string(self.tier.label()),
            json_string(&self.label),
            self.comparisons,
            self.max_genuine_ulp,
            self.max_raw_ulp,
            self.exempted,
            self.passed
        )
    }
}

impl ImageRecord {
    fn to_json(&self) -> String {
        format!(
            "    {{ \"label\": {}, \"width\": {}, \"height\": {}, \"total_pixels\": {}, \
             \"cpu_samples_per_pixel\": {}, \"gpu_samples_per_pixel\": {}, \"mean_z\": {}, \
             \"over_3_sigma_count\": {}, \"over_3_sigma_expected_fraction\": {}, \
             \"max_abs_z\": {}, \"largest_cluster\": {}, \"passed\": {} }}",
            json_string(&self.label),
            self.width,
            self.height,
            self.total_pixels,
            self.cpu_samples_per_pixel,
            self.gpu_samples_per_pixel,
            json_number(self.mean_z),
            self.over_3_sigma_count,
            json_number(self.over_3_sigma_expected_fraction),
            json_number(self.max_abs_z),
            self.largest_cluster,
            self.passed
        )
    }
}

/// The process-global recorder. The harness is single-threaded; the mutex only keeps the
/// static sound.
static RECORDER: Mutex<Recorder> = Mutex::new(Recorder::new());

/// Runs `f` on the recorder, tolerating a poisoned lock (a panicking check must not hide
/// what was recorded before it).
fn with_recorder<R>(f: impl FnOnce(&mut Recorder) -> R) -> R {
    f(&mut RECORDER.lock().unwrap_or_else(PoisonError::into_inner))
}

/// Records one ULP comparison.
pub fn record_ulp(summary: &UlpComparison<'_>) {
    let record = UlpRecord {
        tier: summary.tier,
        label: summary.label.to_owned(),
        comparisons: summary.comparisons as u64,
        max_genuine_ulp: u64::from(summary.max_genuine_ulp),
        max_raw_ulp: u64::from(summary.max_raw_ulp),
        exempted: summary.exempted as u64,
        budget: summary.budget.map(u64::from),
        passed: summary.passed,
    };
    with_recorder(|recorder| recorder.ulp.push(record));
}

/// Whether a check that compared `comparisons` values and `passed` its own gate counts as passed:
/// a check that compared nothing proves nothing.
const fn check_verdict(comparisons: usize, passed: bool) -> bool {
    passed && comparisons > 0
}

/// Records one named check and returns whether it passed. A check with zero comparisons fails.
/// `comparisons` is what the check compared: values, cases, bytes, pixels or runs.
pub fn record_check(name: &str, comparisons: usize, passed: bool) -> bool {
    let verdict = check_verdict(comparisons, passed);
    if comparisons == 0 {
        println!("  {name}: FAIL -- the check compared nothing");
    }
    with_recorder(|recorder| {
        recorder.checks.push(CheckRecord {
            name: name.to_owned(),
            comparisons: comparisons as u64,
            passed: verdict,
        });
    });
    verdict
}

/// Records one Tier 3 statistical image comparison.
pub fn record_image(label: &str, result: &ImageComparisonResult, passed: bool) {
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
        passed,
    };
    with_recorder(|recorder| recorder.images.push(record));
}

/// A named check group, run by [`run_groups`].
pub type Group<'a> = (&'static str, Box<dyn FnOnce() -> bool + 'a>);

/// Records the adapter a production frame renderer picked (once per distinct label).
pub fn record_frame_renderer_adapter(label: &str) {
    with_recorder(|recorder| {
        if !recorder
            .frame_renderer_adapters
            .iter()
            .any(|known| known == label)
        {
            recorder.frame_renderer_adapters.push(label.to_owned());
        }
    });
}

/// A named group that runs `check`.
pub fn group<'a>(name: &'static str, check: impl FnOnce() -> bool + 'a) -> Group<'a> {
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
/// A library check that panics (many `expect` a readback, and a rejected dispatch panics the
/// checks that read the device's failure flag) ends its group as failed, with the message in the
/// JSON, instead of ending the run with no summary.
pub fn run_groups(groups: Vec<Group<'_>>) -> bool {
    let mut all_passed = true;
    for (name, run) in groups {
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(run));
        let (passed, panic) = match outcome {
            Ok(passed) => (passed, None),
            Err(payload) => {
                let message = panic_message(payload.as_ref());
                println!("[{name}] FAIL -- the group panicked: {message}");
                (false, Some(message))
            }
        };
        all_passed &= passed;
        record_group(name, passed, panic);
    }
    all_passed
}

/// Records one check group's overall verdict; `panic` is the message of a group that panicked
/// (recorded as failed).
fn record_group(name: &'static str, passed: bool, panic: Option<String>) {
    with_recorder(|recorder| {
        recorder.groups.push(GroupRecord {
            name,
            passed,
            panic,
        });
    });
}

/// Records one check the build left out. It is listed in the JSON and on the verdict line and
/// does not count as passed.
#[cfg_attr(
    feature = "stone-shadow",
    expect(dead_code, reason = "only a build without stone-shadow skips checks")
)]
pub fn record_skipped(name: &str, reason: &'static str) {
    println!("{name}: SKIPPED ({reason}); this check is not qualified by this run");
    with_recorder(|recorder| {
        recorder.skipped.push(SkippedRecord {
            name: name.to_owned(),
            reason,
        });
    });
}

/// The final verdict line, built from what the recorder holds.
pub fn verdict_line(passed: bool, focused: bool) -> String {
    with_recorder(|recorder| recorder.verdict(passed, focused))
}

/// Records one HDR furnace with its host-only decomposition of existing readback.
pub fn record_furnace(label: &str, result: &FurnaceResult, passed: bool) {
    with_recorder(|recorder| {
        recorder.furnaces.push(FurnaceRecord {
            label: label.to_owned(),
            result: result.clone(),
            passed,
        });
    });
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
}

/// Writes the recorded run to `path` as JSON.
///
/// # Errors
///
/// Returns the I/O error from writing the file.
pub fn write_json(path: &Path, header: &RunHeader<'_>, passed: bool) -> std::io::Result<()> {
    let json = with_recorder(|recorder| recorder.to_json(header, passed));
    std::fs::write(path, json)
}

/// `text` as a JSON string literal. Control characters become spaces: none occurs in the
/// labels this harness produces, and dropping them keeps the output valid.
fn json_string(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if c.is_control() => out.push(' '),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// `value` as a JSON number, or `null` when it is NaN or infinite.
fn json_number(value: f64) -> String {
    if value.is_finite() {
        value.to_string()
    } else {
        "null".to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn focused_transport_mode_is_explicit_and_does_not_break_json_pairing() {
        assert!(!parse_cli([]).unwrap().transport_regressions);
        let args = [
            "--transport-regressions",
            "--json",
            "run.json",
            "--date",
            "2026-10-23",
        ];
        let options = parse_cli(args.map(str::to_owned)).unwrap();
        assert!(options.transport_regressions);
        assert!(
            parse_cli(["--transport-regressions", "--json", "run.json"].map(str::to_owned))
                .is_err()
        );
        let header = RunHeader {
            suite: "transport_regressions",
            date: "2026-10-23",
            build_id: "test",
            adapter: "test",
        };
        let json = Recorder::new().to_json(&header, true);
        assert!(json.contains("\"suite\": \"transport_regressions\""));
    }

    #[test]
    fn a_check_with_zero_comparisons_fails_and_every_check_is_named_in_the_json() {
        assert!(check_verdict(1, true));
        assert!(!check_verdict(0, true));
        assert!(!check_verdict(5, false));
        let mut recorder = Recorder::new();
        recorder.checks.push(CheckRecord {
            name: "layout echo".to_owned(),
            comparisons: 16,
            passed: true,
        });
        let header = RunHeader {
            suite: "full",
            date: "2026-11-20",
            build_id: "test",
            adapter: "test",
        };
        let json = recorder.to_json(&header, true);
        assert!(
            json.contains("{ \"name\": \"layout echo\", \"comparisons\": 16, \"passed\": true }")
        );
        assert!(recorder.verdict(true, false).contains("1 named checks"));
    }
}
