//! Text facts about wgpu in this workspace:
//!
//! - queue submits and device polls exist in one file, `compute/submission.rs`, so every
//!   submission is checked for an index and every wait is bounded;
//! - target-specific manifest features and compiled wgpu backend capabilities agree.
//!
//! Needles are built by concatenation so that this file does not match itself.

use std::path::Path;

fn crate_dir() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

/// Every file below `dir` with one of `extensions` that reads as UTF-8, as (path relative to
/// `base`, text). Directories named `target` or `vendor`, and hidden ones, are not entered.
fn files_under(base: &Path, dir: &Path, extensions: &[&str]) -> Vec<(String, String)> {
    let mut found = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return found;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if path.is_dir() {
            if name != "target" && name != "vendor" && !name.starts_with('.') {
                found.extend(files_under(base, &path, extensions));
            }
        } else if path
            .extension()
            .is_some_and(|ext| extensions.iter().any(|wanted| ext == *wanted))
            && let Ok(text) = std::fs::read_to_string(&path)
        {
            let relative = path.strip_prefix(base).unwrap_or(&path);
            found.push((relative.to_string_lossy().replace('\\', "/"), text));
        }
    }
    found
}

/// The only file that may submit to a queue or build a poll.
const SUBMISSION_FILE: &str = "src/renderer/gpu/compute/submission.rs";

/// The hand-made GPU calls in `text`, comments left out and white space ignored (so a call
/// broken over lines counts): a queue submit, a poll type, a device poll with a poll type.
fn hand_made_gpu_calls(text: &str) -> Vec<&'static str> {
    let code: String = text
        .lines()
        .map(|line| line.split("//").next().unwrap_or(""))
        .collect::<String>()
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    let submit = concat!("queue", ".submit(");
    let mut found = Vec::new();
    let submits_a_queue = code.match_indices(submit).any(|(at, _)| {
        code[..at]
            .chars()
            .next_back()
            .is_none_or(|before| !(before.is_alphanumeric() || before == '_'))
    });
    if submits_a_queue {
        found.push(submit);
    }
    for needle in [concat!("Poll", "Type::"), concat!(".po", "ll(wgpu")] {
        if code.contains(needle) {
            found.push(needle);
        }
    }
    found
}

/// Queue submits and polls are called from `compute/submission.rs` only; a hand submit
/// whose result is dropped, or a hand-built unbounded wait, cannot come back anywhere in the
/// crate (sources, tests, benches, examples).
#[test]
fn queue_submits_and_device_polls_exist_in_the_submission_file_only() {
    let hand_submit = concat!("ctx.queue\n    .sub", "mit([]);\n");
    let hand_poll = concat!("let _ = ctx.device.po", "ll(wgpu::Poll", "Type::Poll);");
    assert_eq!(
        hand_made_gpu_calls(hand_submit).len(),
        1,
        "a submit over two lines"
    );
    assert_eq!(
        hand_made_gpu_calls(hand_poll).len(),
        2,
        "a poll type and a poll"
    );
    assert_eq!(
        hand_made_gpu_calls("stream.submit(item);\nwork_queue.submit(x);\n"),
        [] as [&str; 0]
    );
    assert_eq!(
        hand_made_gpu_calls("// ctx.queue.submit([]);\nlet x = 1;\n"),
        [] as [&str; 0]
    );

    let mut scanned = 0;
    let mut offenders = Vec::new();
    for dir in ["src", "tests", "benches", "examples"] {
        for (path, text) in files_under(crate_dir(), &crate_dir().join(dir), &["rs"]) {
            scanned += 1;
            if path == SUBMISSION_FILE {
                assert!(
                    !hand_made_gpu_calls(&text).is_empty(),
                    "the submission file no longer holds the calls it exists for"
                );
                continue;
            }
            let calls = hand_made_gpu_calls(&text);
            if !calls.is_empty() {
                offenders.push(format!("{path}: {calls:?}"));
            }
        }
    }
    assert!(scanned > 700, "the scan read {scanned} files");
    assert!(
        offenders.is_empty(),
        "queue submits or polls outside {SUBMISSION_FILE}: {offenders:#?}"
    );
}

/// Every file of the GPU renderers that submits without waiting on the submission, as (file,
/// the file whose code reports the device error after it, the call that reports it). A queue
/// that refuses a detached submission is an error of the call itself; an error the device
/// records (validation, out of memory) is read by that call. A new detached submission must be
/// added here with the place that reports its error.
const DETACHED_SITES: [(&str, &str, &str); 15] = [
    (
        "frame/cached_pass/submit.rs",
        "frame/cached_pass/submit.rs",
        "check_device_error(",
    ),
    (
        "frame/cached_pass/completion.rs",
        "frame/cached_pass/completion.rs",
        "check_device_error(",
    ),
    (
        "whitted/web_dispatch.rs",
        "whitted/web_dispatch.rs",
        "healthy()",
    ),
    (
        "frame/readback.rs",
        "frame/readback.rs",
        "check_device_error(",
    ),
    (
        "frame/dispatch_wavefront.rs",
        "frame/dispatch_wavefront.rs",
        "check_device_error(",
    ),
    (
        "frame/live/chunks.rs",
        "frame/live/chunks.rs",
        "check_device_error(",
    ),
    (
        "frame/resident.rs",
        "frame/resident.rs",
        "check_device_error(",
    ),
    (
        "frame/sorted.rs",
        "frame/dispatch.rs",
        "check_device_error(",
    ),
    (
        "frame/staged.rs",
        "frame/dispatch.rs",
        "check_device_error(",
    ),
    (
        "frame/async_impl.rs",
        "frame/async_impl.rs",
        "check_device_error(",
    ),
    (
        "event_wavefront/diagnostics.rs",
        "event_wavefront/accumulate.rs",
        "check_uncaptured_error(",
    ),
    (
        "event_wavefront/chunk.rs",
        "event_wavefront/accumulate.rs",
        "check_uncaptured_error(",
    ),
    (
        "event_wavefront/chunk/rounds.rs",
        "event_wavefront/accumulate.rs",
        "check_uncaptured_error(",
    ),
    (
        "event_wavefront/chunk/census.rs",
        "event_wavefront/accumulate.rs",
        "check_uncaptured_error(",
    ),
    (
        "event_wavefront/accumulate/live.rs",
        "event_wavefront/accumulate/live.rs",
        "check_uncaptured_error(",
    ),
];

/// The files that submit without a wait are exactly the audited ones, and each audited
/// place still holds the call that reports the device error.
#[test]
fn every_detached_submission_has_a_place_that_reports_the_device_error() {
    let gpu = crate_dir().join("src/renderer/gpu");
    let files = files_under(&gpu, &gpu, &["rs"]);
    assert!(files.len() > 200, "the scan read {} files", files.len());
    let needle = concat!("_deta", "ched(");
    let mut found: Vec<&str> = files
        .iter()
        .filter(|(path, text)| {
            !path.starts_with("compute/")
                && !path.contains("test")
                && text
                    .lines()
                    .any(|line| line.split("//").next().unwrap_or("").contains(needle))
        })
        .map(|(path, _)| path.as_str())
        .collect();
    found.sort_unstable();
    let mut audited: Vec<&str> = DETACHED_SITES.iter().map(|site| site.0).collect();
    audited.sort_unstable();
    assert_eq!(found, audited, "detached submissions and the audit differ");
    for (site, reporter, call) in DETACHED_SITES {
        let text = files
            .iter()
            .find(|(path, _)| path == reporter)
            .map_or_else(|| panic!("{reporter} is not a file"), |(_, text)| text);
        assert!(
            text.contains(call),
            "{site}: {reporter} no longer calls {call}"
        );
    }
}

/// Cargo selects the dependency before compilation; the crate does not need its source
/// directory to inspect the requested feature set.
fn wgpu_manifest_features(manifest: &toml::Table, target: &str) -> Vec<String> {
    let dependency = &manifest["target"][target]["dependencies"]["wgpu"];
    assert_eq!(dependency["optional"].as_bool(), Some(true));
    assert_eq!(dependency["workspace"].as_bool(), Some(true));
    let mut features: Vec<_> = dependency["features"]
        .as_array()
        .expect("wgpu features")
        .iter()
        .map(|feature| feature.as_str().expect("feature name").to_owned())
        .collect();
    features.sort_unstable();
    features
}

/// The `default` feature list of the wgpu package this crate resolves to, read from the
/// package's own manifest (`cargo metadata` of the locked graph, offline), sorted.
fn locked_wgpu_default_features() -> Vec<String> {
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let output = std::process::Command::new(cargo)
        .args([
            "metadata",
            "--format-version",
            "1",
            "--locked",
            "--offline",
            "--all-features",
        ])
        .current_dir(crate_dir())
        .output()
        .expect("cargo metadata starts");
    assert!(
        output.status.success(),
        "cargo metadata failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let metadata: serde_json::Value =
        serde_json::from_slice(&output.stdout).expect("cargo metadata prints JSON");
    let manifest_path = crate_dir().join("Cargo.toml");
    let own_id = metadata["packages"]
        .as_array()
        .expect("packages")
        .iter()
        .find(|package| {
            package["name"] == "pleochroma"
                && package["manifest_path"]
                    .as_str()
                    .is_some_and(|path| Path::new(path) == manifest_path)
        })
        .map(|package| package["id"].clone())
        .expect("this crate is in the metadata");
    let node = metadata["resolve"]["nodes"]
        .as_array()
        .expect("resolve nodes")
        .iter()
        .find(|node| node["id"] == own_id)
        .expect("this crate is resolved");
    let wgpu_ids: Vec<&serde_json::Value> = node["deps"]
        .as_array()
        .expect("deps")
        .iter()
        .filter(|dep| dep["name"] == "wgpu")
        .map(|dep| &dep["pkg"])
        .collect();
    assert_eq!(wgpu_ids.len(), 1, "one resolved wgpu: {wgpu_ids:?}");
    let package = metadata["packages"]
        .as_array()
        .expect("packages")
        .iter()
        .find(|package| &package["id"] == wgpu_ids[0])
        .expect("the resolved wgpu is a package");
    let mut defaults: Vec<String> = package["features"]["default"]
        .as_array()
        .expect("wgpu has a default feature list")
        .iter()
        .map(|feature| feature.as_str().expect("feature name").to_owned())
        .collect();
    defaults.sort_unstable();
    defaults
}

/// The native feature list of this crate's manifest equals the default features of the
/// locked wgpu, so a wgpu bump that changes its default set fails here.
#[test]
fn the_native_wgpu_feature_list_equals_the_default_features_of_the_locked_wgpu() {
    let manifest = std::fs::read_to_string(crate_dir().join("Cargo.toml")).expect("the manifest");
    let manifest: toml::Table = toml::from_str(&manifest).expect("Cargo.toml parses");
    let native_features = wgpu_manifest_features(&manifest, "cfg(not(target_arch = \"wasm32\"))");
    let wgpu_default_features = locked_wgpu_default_features();
    assert_eq!(native_features, wgpu_default_features);
}

#[test]
fn target_wgpu_features_are_available_from_the_crate_manifest_without_registry_sources() {
    let manifest = std::fs::read_to_string(crate_dir().join("Cargo.toml")).expect("the manifest");
    let manifest: toml::Table = toml::from_str(&manifest).expect("Cargo.toml parses");
    assert_eq!(
        wgpu_manifest_features(&manifest, "cfg(target_arch = \"wasm32\")"),
        ["fragile-send-sync-non-atomic-wasm", "std", "webgpu", "wgsl"],
    );
}

fn supported_wgpu_version(version: Option<&str>) -> Result<&str, &str> {
    let version =
        version.ok_or("selected wgpu dependency version was not reported by the build")?;
    let mut parts = version.split('.');
    let major = parts.next();
    let component = |part: &str| {
        let canonical = part == "0" || !part.starts_with('0');
        if canonical && !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()) {
            part.parse::<u32>().ok()
        } else {
            None
        }
    };
    let minor = parts.next().and_then(component);
    let patch = parts.next().and_then(component);
    if major == Some("31") && minor.is_some() && patch.is_some() && parts.next().is_none() {
        Ok(version)
    } else {
        Err("selected wgpu version is malformed or outside the supported 31.x API")
    }
}

#[test]
fn the_wgpu_version_probe_rejects_missing_ambiguous_and_unknown_build_records() {
    assert_eq!(supported_wgpu_version(Some("31.0.1")), Ok("31.0.1"));
    for version in [
        None,
        Some("unknown"),
        Some("31.0.1 31.0.2"),
        Some("31.x"),
        Some("32.0.0"),
        Some("31.+1.0"),
        Some("31.01.02"),
        Some("31.1.0-pre"),
    ] {
        assert!(supported_wgpu_version(version).is_err(), "{version:?}");
    }
}

#[cfg(feature = "gpu")]
#[test]
fn the_build_reports_the_selected_supported_wgpu_version() {
    let version = supported_wgpu_version(option_env!("PLEOCHROMA_WGPU_VERSION"))
        .unwrap_or_else(|error| panic!("{error}"));
    println!("compiled direct wgpu dependency {version}");
}

#[cfg(feature = "gpu")]
#[test]
fn compiled_wgpu_supports_wgsl_and_the_target_backends() {
    use wgpu::Backends;

    std::hint::black_box(wgpu::Instance::wgsl_language_features);
    let mut expected = Backends::empty();
    if cfg!(target_os = "windows") {
        expected |= Backends::DX12;
    }
    if cfg!(target_vendor = "apple") {
        expected |= Backends::METAL;
    }
    if cfg!(any(
        windows,
        target_os = "linux",
        target_os = "android",
        target_os = "freebsd"
    )) {
        expected |= Backends::VULKAN | Backends::GL;
    }
    if cfg!(target_os = "netbsd") {
        expected |= Backends::GL;
    }
    if cfg!(all(target_arch = "wasm32", not(target_os = "emscripten"))) {
        expected |= Backends::BROWSER_WEBGPU;
    }
    let compiled = wgpu::Instance::enabled_backend_features();
    assert!(
        compiled.contains(expected),
        "needs {expected:?}, built {compiled:?}"
    );
}
