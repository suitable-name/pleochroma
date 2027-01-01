//! Statements of the documents that are not a single number: what a build includes, which
//! platforms the window supports, the reserved certificate prefixes, the shipped service limits
//! and the README's scene example. Each check names the sentence or file it protects.

use super::tree::{read_doc, worker_dir};
use std::fs;

fn source(rel: &str) -> String {
    let path = worker_dir().join(rel);
    fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()))
        .replace("\r\n", "\n")
}

fn collapsed(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The default build is the window plus the GPU; the library-only build needs
/// `--no-default-features`. The architecture document must not call the GPU optional or off.
pub fn build_statements() -> Vec<String> {
    let readme = collapsed(&read_doc("README.md").text);
    let architecture = collapsed(&read_doc("docs/architecture.md").text);
    let mut problems = Vec::new();
    for needle in ["--no-default-features", "Windows, macOS and Linux"] {
        if !readme.contains(needle) {
            problems.push(format!("README.md no longer says `{needle}`"));
        }
    }
    if architecture.contains("Optional, off by default") {
        problems.push("docs/architecture.md calls the GPU off by default".to_owned());
    }
    if !architecture.contains("library-only") {
        problems.push("docs/architecture.md does not name the library-only build".to_owned());
    }
    problems
}

/// The GPU is part of the default feature set, and the architecture document says so in its
/// GPU section.
pub fn gpu_default_statements() -> Vec<String> {
    let manifest = source("Cargo.toml");
    let default_line = manifest
        .lines()
        .find(|line| line.trim_start().starts_with("default ="))
        .unwrap_or_default();
    let mut problems = Vec::new();
    if !default_line.contains("\"gpu\"") {
        problems.push("Cargo.toml's default features no longer include gpu".to_owned());
    }
    let architecture = collapsed(&read_doc("docs/architecture.md").text);
    if !architecture.contains("### GPU On by default (`gpu` is part of the default features") {
        problems
            .push("docs/architecture.md's GPU section does not say it is on by default".to_owned());
    }
    problems
}

/// A live view takes the own lane plus every idle worker, so with workers joined it is a job.
pub fn live_view_statements() -> Vec<String> {
    let architecture = collapsed(&read_doc("docs/architecture.md").text);
    let needle = "a live view takes the own lane plus every idle worker, so with workers joined it becomes a Job";
    if architecture.contains(needle) {
        Vec::new()
    } else {
        vec!["docs/architecture.md no longer says a live view takes every idle worker".to_owned()]
    }
}

/// The README's Testing section points to docs/testing.md and ends before the scene and protocol
/// reference, which is its own section naming both documents.
pub fn testing_section_statements() -> Vec<String> {
    let readme = read_doc("README.md").text;
    let mut problems = Vec::new();
    let section = |heading: &str| -> Option<String> {
        let start = readme.find(&format!("\n{heading}\n"))? + 1;
        let body = &readme[start + heading.len()..];
        let end = body.find("\n## ").unwrap_or(body.len());
        Some(body[..end].to_owned())
    };
    match section("## Testing") {
        Some(body) if body.contains("](docs/testing.md)") => {}
        Some(_) => {
            problems.push("the README's Testing section does not link docs/testing.md".to_owned());
        }
        None => problems.push("the README has no Testing section".to_owned()),
    }
    match section("## Scene and protocol reference") {
        Some(body) => {
            for link in ["](docs/scene.md)", "](docs/protocol.md)"] {
                if !body.contains(link) {
                    problems.push(format!("the reference section lacks the link {link}"));
                }
            }
        }
        None => {
            problems.push("the README has no `Scene and protocol reference` section".to_owned());
        }
    }
    for file in ["docs/testing.md", "docs/scene.md", "docs/protocol.md"] {
        if !worker_dir().join(file).is_file() {
            problems.push(format!("{file} does not exist"));
        }
    }
    problems
}

/// `serve --config <file>` starts from the settings in the file: the README and both
/// help pages say so, and none still says that only the log folder is read from it.
pub fn config_flag_statements() -> Vec<String> {
    let readme = collapsed(&read_doc("README.md").text);
    let root = collapsed(pleochroma_worker::cli::USAGE_ROOT);
    let serve = collapsed(pleochroma_worker::cli::USAGE_SERVE);
    let mut problems = Vec::new();
    for (name, text, needle) in [
        (
            "README.md",
            &readme,
            "`serve` starts from the settings in the file",
        ),
        (
            "the root help",
            &root,
            "`serve` starts from it, as the window does",
        ),
        (
            "the serve help",
            &serve,
            "`serve` starts from the settings in the file",
        ),
    ] {
        if !text.contains(needle) {
            problems.push(format!("{name} no longer says `{needle}`"));
        }
    }
    if readme.contains("`serve` and `join` write their daily log file") {
        problems.push("README.md says --config only places the log of `serve`".to_owned());
    }
    problems
}

/// The help page and the README say which stream carries the log, and say it the way the code
/// decides it: `serve` and `join` write to standard output, a one-shot command to standard error.
pub fn output_stream_statements() -> Vec<String> {
    use pleochroma_worker::cli::{Command, LogStream, Plan, plan};
    let mut problems = Vec::new();
    let help = collapsed(pleochroma_worker::cli::USAGE_ROOT);
    let readme = collapsed(&read_doc("README.md").text);
    for (name, text, needle) in [
        (
            "the root help",
            &help,
            "OUTPUT STREAMS: a command that prints a result and ends (render, cert, --help, --version) \
             keeps standard output for that result; its log lines go to standard error. serve and join \
             write their log to standard output.",
        ),
        (
            "README.md",
            &readme,
            "A command that prints a result and ends (`render`, every `cert` command, `--help`, `--version`) \
             keeps standard output for that result alone, so a script can read it: its log lines go to \
             standard error. `serve` and `join` run for a long time and write their log to standard output.",
        ),
    ] {
        if !text.contains(needle) {
            problems.push(format!("{name} no longer says `{needle}`"));
        }
    }
    // The code decides the same way: a one-shot command logs to standard error, serve to standard output.
    let line = |words: &[&str]| -> Vec<String> { words.iter().map(ToString::to_string).collect() };
    match plan(&line(&["cert", "init", "--dir", "pki"])) {
        Plan::Run(command) if command.log_stream(false) == LogStream::Stderr => {}
        _ => problems.push("a `cert` command no longer logs to standard error".to_owned()),
    }
    match plan(&line(&["serve", "--insecure-no-tls"])) {
        Plan::Run(command @ Command::Serve(_))
            if command.log_stream(false) == LogStream::Stdout => {}
        _ => problems.push("`serve` no longer logs to standard output".to_owned()),
    }
    problems
}

/// A viewer label may not start with any of the three reserved prefixes.
pub fn reserved_prefix_statements() -> Vec<String> {
    let mut problems = Vec::new();
    let documents = [
        ("README.md", read_doc("README.md").text),
        ("docs/security.md", read_doc("docs/security.md").text),
        ("src/cli/mod.rs", source("src/cli/mod.rs")),
    ];
    for (name, text) in documents {
        let text = collapsed(&text);
        for prefix in ["worker:", "monitor:", "admin:"] {
            if !text.contains(prefix) {
                problems.push(format!("{name} never names the reserved prefix {prefix}"));
            }
        }
    }
    // The refusal is stated as one rule for all three, in each place a user reads it.
    let rule = "may not start with `worker:`, `monitor:` or `admin:`";
    let help = collapsed(pleochroma_worker::cli::USAGE_CERT_ISSUE_CLIENT);
    let help_rule = "name may not start with \"worker:\", \"monitor:\" or \"admin:\"";
    for (name, text, needle) in [
        ("README.md", collapsed(&read_doc("README.md").text), rule),
        (
            "docs/security.md",
            collapsed(&read_doc("docs/security.md").text),
            rule,
        ),
        ("the issue-client help", help, help_rule),
    ] {
        if !text.contains(needle) {
            problems.push(format!("{name} no longer says `{needle}`"));
        }
    }
    problems
}

/// The mDNS `v` value is worded by name, so it cannot go stale; a number there would have to
/// equal `PROTOCOL_VERSION`.
pub fn mdns_version_statements() -> Vec<String> {
    let text = collapsed(&read_doc("docs/security.md").text);
    let mut problems = Vec::new();
    let named = "`v`: the protocol version (`PROTOCOL_VERSION`);";
    let numbered = format!(
        "`v`: the protocol version ({});",
        pleochroma_net::messages::PROTOCOL_VERSION
    );
    if !text.contains(named) && !text.contains(&numbered) {
        problems.push(format!(
            "docs/security.md no longer says `{named}` for the mDNS `v` value"
        ));
    }
    problems
}

/// The allowlist refusal the README quotes is the line the code logs.
pub fn refusal_text_statements() -> Vec<String> {
    let readme = read_doc("README.md").text;
    let mut problems = Vec::new();
    if !readme.contains("rejecting viewer certificate") {
        problems.push("README.md no longer quotes `rejecting viewer certificate`".to_owned());
    }
    // The code logs `rejecting {role} certificate {hex}: not present in {path}`; the README
    // quotes it with the viewer role filled in.
    let tls = source("src/serve/tls.rs");
    if !tls.contains("rejecting {role} certificate {hex}: not present in {}") {
        problems.push("src/serve/tls.rs no longer logs the allowlist refusal".to_owned());
    }
    problems
}

/// The gui build supports three platforms and refuses the rest at compile time; the module
/// document names the five services.
pub fn platform_statements() -> Vec<String> {
    let module = source("src/platform/mod.rs");
    let mut problems = Vec::new();
    let gate = "#[cfg(all( feature = \"gui\", \
                not(any(windows, target_os = \"macos\", target_os = \"linux\")) ))] \
                compile_error!(";
    if !collapsed(&module).contains(gate) {
        problems
            .push("src/platform/mod.rs does not refuse a gui build for another target".to_owned());
    }
    problems
}

/// The shipped service files carry restart limits and the job variables, and say how NVIDIA
/// device nodes get created.
pub fn packaging_statements() -> Vec<String> {
    let mut problems = Vec::new();
    for unit in ["coordinator", "worker"] {
        let systemd = source(&format!("packaging/systemd/pleochroma-{unit}.service"));
        for needle in [
            "StartLimitIntervalSec",
            "StartLimitBurst",
            "RestartPreventExitStatus=2",
        ] {
            if !systemd.contains(needle) {
                problems.push(format!("pleochroma-{unit}.service lacks {needle}"));
            }
        }
        if !systemd.contains("nvidia-persistenced") {
            problems.push(format!(
                "pleochroma-{unit}.service does not name nvidia-persistenced"
            ));
        }
        let openrc = source(&format!("packaging/openrc/pleochroma-{unit}"));
        for needle in ["respawn_max=", "respawn_period="] {
            if !openrc.contains(needle) {
                problems.push(format!("openrc pleochroma-{unit} lacks {needle}"));
            }
        }
    }
    problems.extend(restart_limit_problems());
    if !collapsed(&read_doc("README.md").text).contains("`nvidia-persistenced` or a udev rule") {
        problems.push("README.md does not name the NVIDIA device node requirement".to_owned());
    }
    #[cfg(feature = "worker")]
    problems.extend(job_variable_problems());
    problems
}

/// The number after `key` on a line of its own in `text`.
fn setting(text: &str, key: &str) -> Option<u32> {
    text.lines()
        .find_map(|line| line.trim().strip_prefix(key))
        .and_then(|value| value.trim().parse().ok())
}

/// A permanently failing service stops being restarted: the starts allowed in the limit's time
/// can be reached at the restart spacing, and the hardening option stays on.
fn restart_limit_problems() -> Vec<String> {
    let mut problems = Vec::new();
    for unit in ["coordinator", "worker"] {
        let systemd = source(&format!("packaging/systemd/pleochroma-{unit}.service"));
        let openrc = source(&format!("packaging/openrc/pleochroma-{unit}"));
        for (name, limit, burst, delay) in [
            (
                "the systemd unit",
                setting(&systemd, "StartLimitIntervalSec="),
                setting(&systemd, "StartLimitBurst="),
                setting(&systemd, "RestartSec="),
            ),
            (
                "the OpenRC script",
                setting(&openrc, "respawn_period="),
                setting(&openrc, "respawn_max="),
                setting(&openrc, "respawn_delay="),
            ),
        ] {
            let reachable = matches!(
                (limit, burst, delay),
                (Some(limit), Some(burst), Some(delay))
                    if burst > 0 && burst.saturating_mul(delay) < limit
            );
            if !reachable {
                problems.push(format!(
                    "{name} of {unit} has no reachable limit: {burst:?} starts, {delay:?} s \
                     apart, in {limit:?} s"
                ));
            }
        }
        if !systemd
            .lines()
            .any(|line| line.trim() == "NoNewPrivileges=true")
        {
            problems.push(format!("pleochroma-{unit}.service drops NoNewPrivileges"));
        }
    }
    problems
}

/// The coordinator's service templates list the two job variables the code reads, beside the
/// asset-cache variables.
#[cfg(feature = "worker")]
fn job_variable_problems() -> Vec<String> {
    let mut problems = Vec::new();
    for (name, file) in [
        (
            "the systemd unit",
            "packaging/systemd/pleochroma-coordinator.service",
        ),
        (
            "the OpenRC conf.d file",
            "packaging/openrc/pleochroma-coordinator.confd",
        ),
    ] {
        let text = source(file);
        for variable in [
            pleochroma_worker::jobs::JOB_DIR_ENV,
            pleochroma_worker::jobs::JOB_RETENTION_HOURS_ENV,
        ] {
            if !text.contains(variable) {
                problems.push(format!("{name} ({file}) lacks {variable}"));
            }
        }
    }
    problems
}

/// The README's `json!({..})` as a value: the numbers are read from the README text, the three
/// entries that are Rust expressions are built from the types the README names.
#[cfg(feature = "worker")]
fn readme_scene_value() -> Result<(serde_json::Value, Vec<(String, f64)>), String> {
    use pleochroma::{
        geometry::cuts::StandardGemCuts,
        optics::{materials::GemMaterial, raytracer::LightingPreset},
    };
    let text = read_doc("README.md").text;
    let start = text
        .find("serde_json::json!({")
        .ok_or("the README has no scene example")?;
    let body = &text[start + "serde_json::json!({".len()..];
    let body = &body[..body.find("}))?").ok_or("the scene example does not end")?];
    let mut map = serde_json::Map::new();
    let mut numbers = Vec::new();
    for piece in body
        .split(',')
        .map(str::trim)
        .filter(|piece| !piece.is_empty())
    {
        let (key, value) = piece
            .split_once(':')
            .ok_or_else(|| format!("no key in `{piece}`"))?;
        let key = key.trim().trim_matches('"').to_owned();
        let value = value.trim();
        let parsed = match (
            key.as_str(),
            serde_json::from_str::<serde_json::Value>(value),
        ) {
            (_, Ok(number)) => {
                numbers.push((
                    key.clone(),
                    number.as_f64().ok_or("a README value is no number")?,
                ));
                number
            }
            ("lighting_preset", _) if value == "LightingPreset::Daylight" => {
                serde_json::to_value(LightingPreset::Daylight).map_err(|e| e.to_string())?
            }
            ("material", _) if value == "GemMaterial::diamond()" => {
                serde_json::to_value(GemMaterial::diamond()).map_err(|e| e.to_string())?
            }
            ("planes", _) if value == "StandardGemCuts::standard_round_brilliant()" => {
                serde_json::to_value(StandardGemCuts::standard_round_brilliant())
                    .map_err(|e| e.to_string())?
            }
            _ => return Err(format!("the example entry `{piece}` is not understood")),
        };
        map.insert(key, parsed);
    }
    Ok((serde_json::Value::Object(map), numbers))
}

/// The README's scene example deserializes into `SceneState` the way the example does, and the
/// fields hold the values the README states.
#[cfg(feature = "worker")]
pub fn scene_example_problems() -> Vec<String> {
    let (value, numbers) = match readme_scene_value() {
        Ok(parts) => parts,
        Err(problem) => return vec![problem],
    };
    let scene: pleochroma_net::SceneState = match serde_json::from_value(value) {
        Ok(scene) => scene,
        Err(e) => {
            return vec![format!(
                "the README scene example does not deserialize: {e}"
            )];
        }
    };
    let mut problems = Vec::new();
    if numbers.len() < 8 {
        problems.push(format!(
            "the README scene example has only {} numbers",
            numbers.len()
        ));
    }
    let held = serde_json::to_value(&scene).expect("a scene serializes");
    for (key, stated) in numbers {
        match held.get(&key).and_then(serde_json::Value::as_f64) {
            Some(found) if (found - stated).abs() < 1e-6 => {}
            other => problems.push(format!(
                "the README says {key} = {stated}, the scene holds {other:?}"
            )),
        }
    }
    problems
}
