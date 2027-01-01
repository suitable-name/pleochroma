//! The words of a step and the text of a crash or interrupted log.

use std::fmt::Write as _;

use pleochroma::diag::StepKind;

use super::{
    super::{breadcrumb::Leftover, session::utc_display},
    engine_display,
};
use crate::platform::{DeviceFacts, ExitInfo, ExitReason};

/// The step in plain words; a probe stage names itself.
pub(super) fn step_words(step: &Leftover) -> String {
    let words = step.kind.phrase(step.engine);
    if step.kind == StepKind::ProbeStage && !step.label.is_empty() && !words.contains(&step.label) {
        format!("{words} ({})", step.label)
    } else {
        words
    }
}

pub(super) struct LogEntry<'a> {
    pub(super) confirmed: bool,
    pub(super) words: &'a str,
    pub(super) step: &'a Leftover,
    pub(super) exit: Option<&'a ExitInfo>,
    pub(super) facts: &'a DeviceFacts,
    pub(super) version: &'a str,
    pub(super) when_ms: i64,
    pub(super) result: &'a str,
}

const fn reason_text(reason: ExitReason) -> &'static str {
    match reason {
        ExitReason::CrashNative => "native crash",
        ExitReason::Crash => "crash",
        ExitReason::Anr => "ANR (the app did not respond)",
        ExitReason::UserRequested => "closed by the user",
        ExitReason::LowMemory => "closed because the device ran low on memory",
        ExitReason::Other => "other",
    }
}

/// The text of a crash or interrupted log. It holds no design title, file name or path.
pub(super) fn log_text(entry: &LogEntry<'_>) -> String {
    let LogEntry {
        confirmed,
        words,
        step,
        exit,
        facts,
        version,
        when_ms,
        result,
    } = *entry;
    let mut text = String::new();
    if confirmed {
        let _ = writeln!(text, "Pleochroma crash log");
        let _ = writeln!(text, "The app closed unexpectedly while {words}.");
    } else {
        let _ = writeln!(text, "Pleochroma interrupted log");
        let _ = writeln!(text, "The app was closed while {words}.");
    }
    let _ = writeln!(text, "Time: {}", utc_display(when_ms));
    match exit {
        Some(exit) => {
            let _ = writeln!(text, "Exit reason: {}", reason_text(exit.reason));
            let _ = writeln!(text, "Exit description: {}", exit.description);
        }
        None if confirmed => {
            let _ = writeln!(
                text,
                "Exit reason: unknown (this Android release gives none; the same step was open at two starts in a row)"
            );
        }
        None => {
            let _ = writeln!(text, "Exit reason: unknown");
        }
    }
    let _ = writeln!(text, "Step: {}", breadcrumb_kind(step.kind));
    if !step.label.is_empty() {
        let _ = writeln!(text, "Kernel or stage: {}", step.label);
    }
    if !step.class.is_empty() {
        let _ = writeln!(text, "Pass class: {}", step.class);
    }
    if let Some(engine) = step.engine {
        let _ = writeln!(text, "Engine: {}", engine_display(engine));
    }
    if !result.is_empty() {
        let _ = writeln!(text, "Result: {result}");
    }
    if !step.gpu.is_empty() {
        let _ = writeln!(text, "Graphics card: {} ({})", step.gpu, step.driver);
    }
    let _ = writeln!(text, "App version: {version}");
    let _ = writeln!(text, "Device: {}", device_summary(facts));
    if let Some(trace) = exit.and_then(|exit| exit.trace_file.as_deref()) {
        if std::path::Path::new(trace)
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("pb"))
        {
            let _ = writeln!(text, "Trace file: {trace} (Android tombstone, protobuf)");
        } else {
            let _ = writeln!(text, "Trace file: {trace}");
        }
    }
    text
}

const fn breadcrumb_kind(kind: StepKind) -> &'static str {
    match kind {
        StepKind::AdapterRequest => "adapter request",
        StepKind::DeviceRequest => "device request",
        StepKind::CacheLoad => "shader cache load",
        StepKind::CacheCreate => "shader cache creation",
        StepKind::CacheSave => "shader cache save",
        StepKind::Compile => "shader compile",
        StepKind::FirstDispatch => "first dispatch",
        StepKind::FirstReadback => "first readback",
        StepKind::ProbeStage => "probe stage",
        StepKind::DebugCrash => "forced crash (debug build)",
    }
}

/// The one-line device summary of a log: model, Android release, ABI and memory. No id.
fn device_summary(facts: &DeviceFacts) -> String {
    let mut text = format!(
        "{} {}, Android {} (SDK {}), {}, {} MB RAM",
        facts.manufacturer,
        facts.model,
        facts.android_release,
        facts.sdk_int,
        facts.abi,
        facts.total_ram_mb
    );
    if let Some(soc) = &facts.soc_model {
        let _ = write!(text, ", SoC {soc}");
    }
    text
}
