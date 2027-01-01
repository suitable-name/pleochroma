//! Opt-in latency harness around the desktop's real progressive render stages.
//!
//! The harness serializes display processing to make phase attribution readable.
//! It deliberately does not start Slint's event loop, metrics workers or a database.
//! A completed image here is a CPU-side `SharedPixelBuffer`, not an on-screen frame.

#[cfg(feature = "render-bench")]
mod cancellation;
mod config;
#[cfg(feature = "render-bench")]
mod display;
mod report;
#[cfg(feature = "render-bench")]
mod run;
mod scene;
#[cfg(feature = "render-bench")]
mod session;
#[cfg(test)]
mod tests;

use anyhow::{Context, Result};
use config::Config;
use pleochroma::{optics::materials::GemMaterial, renderer::engine::EngineSpec};
#[cfg(feature = "render-bench")]
pub use run::run;
use serde::Serialize;
use serde_json::{Value, json};
use std::{io::Write, time::Instant};

#[derive(Clone, Copy, Serialize)]
struct Case {
    engine: EngineSpec,
    width: u32,
    height: u32,
    path_target: u32,
    denoise: bool,
    repeat: u32,
}

/// The place of a pass in the array `passes` of its case.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
struct PassNumber(usize);

impl PassNumber {
    const FIRST: Self = Self(0);

    const fn next(self) -> Self {
        Self(self.0 + 1)
    }
}

/// Where the finished report goes: one `save` when every case has run.
trait ReportSink {
    /// Writes `report` out; called exactly once per run.
    fn save(self, report: &Value) -> Result<()>;
}

impl ReportSink for report::Destination<'_> {
    fn save(self, report: &Value) -> Result<()> {
        Self::save(self, report)
    }
}

/// One renderer session of the harness: loads the scene of a stage and renders its case.
trait StageRunner {
    /// Loads design A or B (`second`) and renders `case`; the result carries `scene_prepare_ms`.
    fn run_stage(
        &mut self,
        config: &Config,
        case: &Case,
        material: &GemMaterial,
        second: bool,
        id: usize,
    ) -> Result<Value>;

    /// Waits for the background preparation of the session.
    fn drain(&mut self);
}

/// Runs every case of `config` into `report` and saves it once at the end.
fn run_cases<R: StageRunner>(
    config: &Config,
    material: &GemMaterial,
    mut report: Value,
    destination: impl ReportSink,
    mut new_session: impl FnMut() -> R,
) -> Result<()> {
    let mut failures = 0;
    for case in cases(config) {
        failures += run_sequence(config, material, case, &mut report, &mut new_session)?;
    }
    report["status"] = json!(if failures == 0 {
        "complete"
    } else {
        "completed_with_errors"
    });
    destination.save(&report)?;
    anyhow::ensure!(
        failures == 0,
        "{failures} benchmark cases failed; see {}",
        config.json.display()
    );
    eprintln!("Report: {}", config.json.display());
    Ok(())
}

/// The report before any case ran.
fn new_report(config: &Config, pipeline_cache_mode: &str) -> Value {
    json!({
        "schema_version": 1,
        "package_version": env!("CARGO_PKG_VERSION"),
        "gpu_feature": cfg!(feature = "gpu"),
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "available_parallelism": std::thread::available_parallelism().ok().map(std::num::NonZeroUsize::get),
        "configuration": config,
        "pipeline_cache_mode": pipeline_cache_mode,
        "limitations": LIMITATIONS,
        "cases": []
    })
}

const LIMITATIONS: [&str; 10] = [
    "Image-ready means CPU-side SharedPixelBuffer; no UI event loop, presentation, DB loading, metrics or remote workers.",
    "Display is serialized after each pass; real desktop tracing/display overlap and cadence are excluded.",
    "Requested final resolution is measured; the desktop's reduced-resolution initial preview is excluded.",
    "Ray visibility diagnostics run after timed rendering and are reported separately; acquisition is now lazy within first-use tracing.",
    "First use is a new backend/session, not a cleared driver or disk shader cache. Later sessions share process/driver caches.",
    "Time budget is soft: checked between passes; one acquisition, trace or display may overrun it.",
    "File inputs supply geometry/tools only; the selected built-in material, default pose/lighting, polished surfaces and no effects are used.",
    "Seed is the Path absolute sample-index base; Ray uses fixed deterministic AA taps starting at zero.",
    "Adaptive PassBudget uses observed timings: identical seeds do not guarantee identical later pass sizes across runs.",
    "Stage logging adds overhead to elapsed case latency; no values claim actual on-screen latency.",
];

fn cases(config: &Config) -> Vec<Case> {
    let mut cases = Vec::new();
    for repeat in 0..config.repeats {
        for &engine in &config.engines {
            for &(width, height) in &config.resolutions {
                // Ray target/denoiser are independent of the Path quality controls.
                let targets = if engine.is_ray() {
                    &config.path_targets[..1]
                } else {
                    &config.path_targets
                };
                let denoise = if engine.is_ray() {
                    &[false][..]
                } else {
                    &config.denoise
                };
                for &path_target in targets {
                    for &denoise in denoise {
                        cases.push(Case {
                            engine,
                            width,
                            height,
                            path_target,
                            denoise,
                            repeat,
                        });
                    }
                }
            }
        }
    }
    cases
}

fn run_sequence<R: StageRunner>(
    config: &Config,
    material: &GemMaterial,
    case: Case,
    report: &mut Value,
    new_session: impl FnOnce() -> R,
) -> Result<usize> {
    let id_base = report["cases"]
        .as_array()
        .context("report cases array")?
        .len();
    let (mut session, setup_ms) = measure(id_base, None, "session_acquire", new_session);
    let stages: &[(bool, &str)] = match config.scenarios.as_str() {
        "cold" => &[(false, "first_use_a")],
        "warm" => &[(false, "warmup_a"), (true, "warm_b"), (false, "warm_a")],
        _ => &[(false, "first_use_a"), (true, "warm_b"), (false, "warm_a")],
    };
    let mut failures = 0;
    for (index, &(second, role)) in stages.iter().enumerate() {
        let id = id_base + index;
        let result = session.run_stage(config, &case, material, second, id);
        let result = match result {
            Ok(mut result) => {
                result["setup_acquire_ms"] = json!(if index == 0 { setup_ms } else { 0.0 });
                if index == 0 {
                    result["first_image_ready_including_acquire_ms"] =
                        result["first_image_ready_ms"]
                            .as_f64()
                            .map(|ms| ms + setup_ms)
                            .map_or(Value::Null, |ms| json!(ms));
                }
                result
            }
            Err(error) => {
                failures += 1;
                json!({ "error": format!("{error:#}") })
            }
        };
        let entry = json!({ "case_id": id, "role": role, "input": case, "result": result });
        report["cases"]
            .as_array_mut()
            .context("report cases array")?
            .push(entry);
    }
    let ((), drain_ms) = measure(id_base, None, "drain_background_preparation", || {
        session.drain();
    });
    report["last_sequence_drain_ms"] = json!(drain_ms);
    Ok(failures)
}

/// Runs `work` as the stage `stage` and logs its begin and end; `pass` is `None` outside a pass.
fn measure<T>(
    case_id: usize,
    pass: Option<PassNumber>,
    stage: &str,
    work: impl FnOnce() -> T,
) -> (T, f64) {
    progress(&event(case_id, pass, stage, None));
    let start = Instant::now();
    let result = work();
    let ms = start.elapsed().as_secs_f64() * 1000.0;
    progress(&event(case_id, pass, stage, Some(ms)));
    (result, ms)
}

/// One log line: the begin of a stage without a time, its end with one.
fn event(case_id: usize, pass: Option<PassNumber>, stage: &str, elapsed_ms: Option<f64>) -> Value {
    elapsed_ms.map_or_else(
        || json!({ "case_id": case_id, "pass": pass, "stage": stage, "event": "begin" }),
        |ms| json!({ "case_id": case_id, "pass": pass, "stage": stage, "event": "end", "elapsed_ms": ms }),
    )
}

fn progress(value: &Value) {
    #[cfg(test)]
    tests::LINES.with_borrow_mut(|lines| lines.push(value.clone()));
    let mut stderr = std::io::stderr().lock();
    let _ = writeln!(stderr, "{value}");
    let _ = stderr.flush();
}
