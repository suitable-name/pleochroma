//! Tests of the package manifest and the build script: what a feature pulls in, and that the
//! comments of `Cargo.toml` say what the code does.

use toml::{Table, Value};

const MANIFEST: &str = include_str!("../Cargo.toml");
const BUILD_SCRIPT: &str = include_str!("../build.rs");

fn manifest() -> Table {
    toml::from_str(MANIFEST).expect("Cargo.toml parses")
}

fn section(name: &str) -> Table {
    manifest()
        .get(name)
        .and_then(Value::as_table)
        .cloned()
        .unwrap_or_else(|| panic!("Cargo.toml has a [{name}] section"))
}

fn feature(name: &str) -> Vec<String> {
    section("features")
        .get(name)
        .and_then(Value::as_array)
        .unwrap_or_else(|| panic!("the feature {name} exists"))
        .iter()
        .filter_map(|entry| entry.as_str().map(str::to_owned))
        .collect()
}

fn is_optional(dependency: Option<&Value>) -> bool {
    dependency
        .and_then(Value::as_table)
        .and_then(|table| table.get("optional"))
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

/// `bytemuck` was declared and enabled by `worker`, and nothing in the crate calls it.
#[test]
fn bytemuck_is_not_a_dependency_of_the_crate() {
    assert!(!section("dependencies").contains_key("bytemuck"));
    assert!(
        !feature("worker")
            .iter()
            .any(|entry| entry.contains("bytemuck"))
    );
}

/// `postcard` is called by tests only, so it is a dev-dependency and no feature
/// pulls it into a `--features worker` build.
#[test]
fn postcard_is_a_dev_dependency_only() {
    assert!(!section("dependencies").contains_key("postcard"));
    assert!(section("dev-dependencies").contains_key("postcard"));
    let features = section("features");
    for (name, entries) in &features {
        let entries = entries.as_array().expect("a feature is a list");
        assert!(
            !entries
                .iter()
                .any(|entry| entry.as_str().is_some_and(|e| e.contains("postcard"))),
            "the feature {name} pulls postcard in"
        );
    }
}

/// The payload codecs live in `pleochroma-net`; the codec bench calls them there, so neither
/// `lz4_flex` nor `zstd` is a dependency or dev-dependency of this crate.
#[test]
fn the_codec_crates_are_not_dependencies_of_the_worker() {
    for table in ["dependencies", "dev-dependencies"] {
        let entries = section(table);
        for name in ["lz4_flex", "zstd"] {
            assert!(!entries.contains_key(name), "{name} is in [{table}]");
        }
    }
}

/// The Slint compiler and the UI kit are build dependencies of the `gui` feature only,
/// so a library-only server does not build them; the icon step stays unconditional.
#[test]
fn the_slint_compiler_is_built_only_for_the_gui_feature() {
    let build = section("build-dependencies");
    for name in ["slint-build", "pleochroma-ui-kit"] {
        assert!(is_optional(build.get(name)), "{name} must be optional");
        assert!(
            feature("gui").contains(&format!("dep:{name}")),
            "the gui feature must enable {name}"
        );
    }
    assert!(
        !is_optional(build.get("winresource")),
        "winresource stays unconditional (the icon of a cross-compiled binary)"
    );
}

/// The build script compiles the window under `cfg(feature = "gui")`, not by a run-time
/// check of the environment (which would still need the build dependencies).
#[test]
fn the_build_script_gates_the_window_on_the_feature_not_the_environment() {
    assert!(BUILD_SCRIPT.contains("#[cfg(feature = \"gui\")]"));
    assert!(!BUILD_SCRIPT.contains("CARGO_FEATURE_GUI"));
}

/// The crate docs name items of the `worker` feature (and of the optional `pleochroma`
/// crate) as plain code spans. An intra-doc link to them gives an unresolved-link warning in
/// `cargo doc --no-default-features`.
#[test]
fn the_docs_do_not_link_to_items_that_need_the_worker_feature() {
    let lib = include_str!("lib.rs");
    let args = include_str!("cli/args.rs");
    for link in [
        "[`render_cmd::run`]",
        "[`coordinator`]",
        "[`join::run`]",
        "[`pleochroma::renderer::gpu_backend::GpuBackend`]",
    ] {
        assert!(!lib.contains(link), "lib.rs links {link}");
    }
    assert!(
        !args.contains("[`pleochroma::renderer::gpu_backend::GpuBackend::disabled`]"),
        "cli/args.rs links GpuBackend::disabled"
    );
}

/// The module docs of the always-built `serve` and `control::status` modules name
/// items of the `worker` feature as code spans, not as links.
#[test]
fn the_always_built_modules_do_not_link_to_worker_modules() {
    for (name, source) in [
        ("lib.rs", include_str!("lib.rs")),
        ("cli/args.rs", include_str!("cli/args.rs")),
        ("serve/mod.rs", include_str!("serve/mod.rs")),
        ("control/status.rs", include_str!("control/status.rs")),
    ] {
        for link in [
            "[`crate::coordinator",
            "[`super::jobs`]",
            "[`super::renders`]",
            "[`coordinator`]",
            "[`render_cmd::run`]",
            "[`join::run`]",
            "[`pleochroma::",
        ] {
            assert!(!source.contains(link), "{name} links {link}");
        }
    }
}

/// Comments that were not true are gone: the sentence that a build script cannot be
/// gated on its package's features, the claim that `serde_json` is for `render` only, the
/// named function that moved, the file name of the example that is a folder, the history.
#[test]
fn the_manifest_comments_describe_the_code() {
    for stale in [
        "a build script cannot be gated on its own package's features",
        "for the `render` subcommand only",
        "stream_emit::poll_for_client_message",
        "payload_codec_bench.rs",
        "wave 8",
        "`gpu_backend`'s own doc comment",
        "every material is GPU-supported",
        "logs first",
    ] {
        assert!(!MANIFEST.contains(stale), "Cargo.toml still says {stale:?}");
    }
}
