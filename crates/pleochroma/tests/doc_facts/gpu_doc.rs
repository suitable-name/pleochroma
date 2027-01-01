//! Rows of `docs/gpu.md`: each states a fact of the GPU port and reads it from the text.

use pleochroma::geometry::tool::MAX_TOOL_PRIMITIVES;

use crate::support::{
    Doc, assert_names_are_string_literals, assert_same, env_names, manifest, number_word, numbers,
    source_const, source_number,
};

const HARNESS_DIR: &str = "examples/gpu_equivalence_harness";

/// The features that turning on `requested` turns on, `requested` included.
fn enabled_features(features: &toml::Table, requested: &str) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    let mut pending = vec![requested.to_owned()];
    while let Some(name) = pending.pop() {
        if found.contains(&name) {
            continue;
        }
        if let Some(entries) = features.get(&name).and_then(toml::Value::as_array) {
            for entry in entries.iter().filter_map(toml::Value::as_str) {
                if !entry.starts_with("dep:") && !entry.contains('/') {
                    pending.push(entry.to_owned());
                }
            }
        }
        found.push(name);
    }
    found
}

/// The `required-features` of the manifest's example `name`.
fn required_features(name: &str) -> Vec<String> {
    let manifest = manifest();
    let examples = manifest
        .get("example")
        .and_then(toml::Value::as_array)
        .expect("the manifest declares examples");
    examples
        .iter()
        .find(|example| example.get("name").and_then(toml::Value::as_str) == Some(name))
        .and_then(|example| example.get("required-features"))
        .and_then(toml::Value::as_array)
        .expect("the example has required features")
        .iter()
        .filter_map(toml::Value::as_str)
        .map(str::to_owned)
        .collect()
}

/// The harness commands of `gpu.md` turn on every feature the example requires, and the
/// text names the example's `required-features` as the manifest has them.
#[test]
fn gpu_doc_harness_commands_enable_the_required_features() {
    let doc = Doc::open("docs/gpu.md");
    let required = required_features("gpu_equivalence_harness");
    let listed = required
        .iter()
        .map(|feature| format!("\"{feature}\""))
        .collect::<Vec<_>>()
        .join(", ");
    doc.require(&format!("`required-features = [{listed}]`"));

    let features = manifest()
        .get("features")
        .and_then(toml::Value::as_table)
        .expect("the manifest has a [features] table")
        .clone();
    let mut commands = 0;
    for line in doc
        .text()
        .lines()
        .filter(|line| line.contains("--example gpu_equivalence_harness"))
    {
        commands += 1;
        let mut words = line
            .split_whitespace()
            .skip_while(|word| *word != "--features");
        let requested = words.nth(1).expect("the command names its features");
        let enabled: Vec<String> = requested
            .split(',')
            .flat_map(|feature| enabled_features(&features, feature))
            .collect();
        for feature in &required {
            assert!(
                enabled.contains(feature),
                "`--features {requested}` does not turn on {feature}: {line}"
            );
        }
    }
    assert!(commands >= 2, "gpu.md shows the harness command twice");
    Doc::open("../../Cargo.toml").require("[profile.probe]");
}

/// `docs/gpu.md` calls the staged megakernel the default and names its default stage
/// ends; both numbers are the ones of `DEFAULT_STAGE_ENDS` in `frame/staged.rs`, and the text
/// states no per-address HDR key or an always-built megakernel.
#[test]
fn gpu_doc_staged_default_stage_ends_are_the_code_default() {
    let doc = Doc::open("docs/gpu.md");
    doc.require("staged megakernel (`renderer/gpu/frame/staged.rs`, the default)");
    doc.require("**The staged megakernel (the default).**");
    doc.require("`PLEOCHROMA_STAGED=0` keeps the single megakernel");

    let code = numbers(&source_const(
        "src/renderer/gpu/frame/staged.rs",
        "DEFAULT_STAGE_ENDS",
    ));
    assert_eq!(code.len(), 2, "the default has two stage ends: {code:?}");
    assert_same(
        "first default stage end",
        doc.uint_after("by default after bounces "),
        code[0],
    );
    assert_same(
        "second default stage end",
        doc.uint_after(&format!("by default after bounces {} and ", code[0])),
        code[1],
    );
    assert!(!doc.contains("per-address HDR key"));
    assert!(!doc.contains("always-built megakernel"));
}

/// The `--features` list of every harness command line in `text`.
fn harness_feature_lists(text: &str) -> Vec<String> {
    text.lines()
        .filter(|line| line.contains("--example gpu_equivalence_harness"))
        .map(|line| {
            let mut words = line
                .split_whitespace()
                .skip_while(|word| *word != "--features");
            words
                .nth(1)
                .expect("the command names its features")
                .to_owned()
        })
        .collect()
}

/// Every harness command of `gpu.md` names the same feature list as
/// the harness's own doc (`main.rs`): `gpu,gpu-self-test,stone-shadow`, with `stone-shadow`
/// because the three tray-shadow checks are skipped without it.
#[test]
fn gpu_doc_harness_command_equals_the_one_of_the_example() {
    let own = Doc::open(&format!("{HARNESS_DIR}/main.rs"));
    let own_lists = harness_feature_lists(own.text());
    assert!(own_lists.len() >= 2, "main.rs shows the command twice");
    let expected = &own_lists[0];
    assert!(
        own_lists.iter().all(|list| list == expected),
        "{own_lists:?}"
    );
    let enabled = enabled_features(
        manifest()
            .get("features")
            .and_then(toml::Value::as_table)
            .expect("the manifest has a [features] table"),
        "gpu-self-test",
    );
    assert!(
        enabled.contains(&"gpu".to_owned()),
        "gpu-self-test implies gpu"
    );
    assert_eq!(expected, "gpu,gpu-self-test,stone-shadow");
    let doc = Doc::open("docs/gpu.md");
    let doc_lists = harness_feature_lists(doc.text());
    assert!(
        doc_lists.len() >= 2,
        "gpu.md shows the harness command twice"
    );
    for list in doc_lists {
        assert_eq!(&list, expected, "gpu.md and main.rs differ");
    }
}

/// The options and the exit codes the text gives for the harness are the ones it has.
#[test]
fn gpu_doc_harness_options_and_exit_codes_match_the_example() {
    let doc = Doc::open("docs/gpu.md");
    // The options are parsed by the library's `parse_cli`; the example's `summary.rs` re-exports it.
    let parser = Doc::open("src/renderer/harness_summary.rs");
    for word in doc.between("Add `-- ", "`").split_whitespace() {
        if word.starts_with("--") {
            parser.require(&format!("\"{word}\""));
        }
    }
    doc.require("0 all checks passed, 1 a check failed, 2 no adapter or a bad command line, 3 the requested summary file could not be written");
    let main = Doc::open(&format!("{HARNESS_DIR}/main.rs"));
    for variant in [
        "Passed = 0,",
        "CheckFailed = 1,",
        "NoAdapterOrBadArgs = 2,",
        "SummaryWriteFailed = 3,",
    ] {
        main.require(variant);
    }
    doc.require("`examples/gpu_equivalence_harness/summary.rs`");
}

/// The files of the summary writer's source: the module root `summary.rs` and every production
/// submodule it declares (`mod name;` not guarded by `#[cfg(test)]`).
fn summary_writer_sources() -> Vec<Doc> {
    let root = Doc::open(&format!("{HARNESS_DIR}/summary.rs"));
    let mut files = vec![format!("{HARNESS_DIR}/summary.rs")];
    let mut test_only = false;
    for line in root.text().lines() {
        let line = line.trim();
        if line == "#[cfg(test)]" {
            test_only = true;
            continue;
        }
        if line.is_empty() || line.starts_with("//") {
            continue;
        }
        if let Some(name) = line
            .strip_prefix("mod ")
            .and_then(|rest| rest.strip_suffix(';'))
            && !test_only
        {
            files.push(format!("{HARNESS_DIR}/summary/{name}.rs"));
        }
        test_only = false;
    }
    files.iter().map(|rel| Doc::open(rel)).collect()
}

/// The keys the text lists for the recorded run are the top-level
/// keys the harness writes (the committed JSON is a historical record of schema 1 and is marked
/// so), and the text names the schema the writer and the validator use.
#[test]
fn gpu_doc_recorded_run_keys_are_the_keys_the_harness_writes() {
    let doc = Doc::open("docs/gpu.md");
    // The writer's keys live in `summary.rs` and in the production submodules it declares
    // (`summary/json.rs` holds the build and driver identity keys).
    let summary = summary_writer_sources();
    let mut keys = 0;
    for line in doc.text().lines().filter(|line| line.starts_with("| `")) {
        let first = line
            .split('|')
            .nth(1)
            .expect("a table row has a first cell");
        for key in crate::support::backticked(first) {
            keys += 1;
            let pattern = format!("\\\"{key}\\\":");
            assert!(
                summary.iter().any(|source| source.contains(&pattern)),
                "doc facts: no file of the summary writer contains {pattern:?}"
            );
        }
    }
    assert_eq!(keys, 16, "the table lists sixteen keys");
    assert_same(
        "HARNESS_SCHEMA",
        doc.uint_after("current schema ("),
        source_number("src/renderer/harness_record.rs", "HARNESS_SCHEMA"),
    );
    let json = Doc::open("docs/gpu_harness_last_run.json");
    json.require("\"schema\": 1,");
    json.require("\"historical_only\":");
    doc.require("is a record of schema 1");
    doc.require("Schema 5 requires matched-draw and paired exit-estimator checks");
    doc.require("Schema 4 remains readable as historical");
    doc.require("cannot qualify a build");
}

/// Every `PLEOCHROMA_*` variable `gpu.md` names is read somewhere in the sources or the
/// examples.
#[test]
fn gpu_doc_environment_variables_exist_in_the_code() {
    let doc = Doc::open("docs/gpu.md");
    let names = env_names(doc.text());
    assert!(names.len() >= 7, "gpu.md names its variables: {names:?}");
    assert_names_are_string_literals(&names, "gpu.md");
}

/// `gpu.md` says how many `#[test]` functions `gpu_hardware_tests.rs` holds; the file
/// holds that many.
#[test]
fn gpu_doc_hardware_test_count_is_the_test_functions_of_the_file() {
    let doc = Doc::open("docs/gpu.md");
    let word = doc
        .before(" in `renderer/gpu/frame/gpu_hardware_tests.rs`")
        .rsplit(' ')
        .next()
        .expect("a word before the file name");
    let stated = number_word(word);
    let file = Doc::open("src/renderer/gpu/frame/gpu_hardware_tests.rs");
    let tests = file.text().matches("\n#[test]").count();
    assert_eq!(
        stated,
        u64::try_from(tests).expect("a small count"),
        "gpu.md and the #[test] functions of gpu_hardware_tests.rs"
    );
}

/// The tool, band and storage-buffer numbers of `gpu.md` are the constants of the code.
#[test]
fn gpu_doc_limits_are_the_code_constants() {
    let doc = Doc::open("docs/gpu.md");
    let tools = u64::try_from(MAX_TOOL_PRIMITIVES).expect("a small count");
    assert_eq!(doc.uint_after("`GPU_MAX_TOOL_PRIMITIVES` ("), tools);
    assert_eq!(doc.uint_after("megakernel (up to "), tools);
    assert_eq!(
        source_const("src/geometry/tool/pack.rs", "GPU_MAX_TOOL_PRIMITIVES"),
        "super::MAX_TOOL_PRIMITIVES"
    );
    assert_same(
        "MAX_ABSORPTION_BANDS",
        doc.uint_after("`MAX_ABSORPTION_BANDS` ("),
        source_number("src/renderer/buffers/material.rs", "MAX_ABSORPTION_BANDS"),
    );
    assert_same(
        "WAVEFRONT_STORAGE_BUFFERS",
        doc.uint_after("`WAVEFRONT_STORAGE_BUFFERS` stays "),
        source_number("src/renderer/gpu/context.rs", "WAVEFRONT_STORAGE_BUFFERS"),
    );
}

/// `gpu.md` says the event-wavefront kernels are bound to tool records (as
/// the section on them describes), and the code has the entry point and the limit error it names.
#[test]
fn gpu_doc_event_wavefront_tools_are_bound_and_the_code_has_them() {
    let doc = Doc::open("docs/gpu.md");
    assert!(!doc.contains("not yet bound to tool records"));
    doc.require("`EventWavefrontRenderer::accumulate_with_tools`");
    doc.require("`EwError::TooManyTools`");
    let renderer = Doc::open("src/renderer/gpu/event_wavefront/accumulate.rs");
    renderer.require("fn accumulate_with_tools");
    Doc::open("src/renderer/gpu/event_wavefront/mod.rs").require("TooManyTools");
}

/// The size and offsets of `GpuGemMaterial` in `gpu.md` are the ones its layout asserts pin.
#[test]
fn gpu_doc_material_layout_is_the_asserted_layout() {
    let doc = Doc::open("docs/gpu.md");
    let source = Doc::open("src/renderer/buffers/material.rs");
    let total = doc.uint_after("`GpuGemMaterial` is ");
    let curves_start = doc.uint_after("`GpuBiaxialCurves` (80 B, ");
    let inclusion_start = doc.uint_after("`GpuInclusionBlock` (304 B, ");
    assert_eq!(
        doc.uint_after("`GpuBiaxialCurves` ("),
        inclusion_start - curves_start
    );
    assert_eq!(
        doc.uint_after("`GpuInclusionBlock` ("),
        total - inclusion_start
    );
    source.require(&format!(
        "offset_of!(GpuGemMaterial, biaxial_curves) == {curves_start}"
    ));
    source.require(&format!(
        "offset_of!(GpuGemMaterial, inclusions) == {inclusion_start}"
    ));
    source.require(&format!("size_of::<GpuGemMaterial>() == {total}"));
}

/// The paragraph on the parameter block of the Ray-Traced GPU engine gives the size the
/// size assertion of `buffers/whitted.rs` holds, and names the two last rows with the offsets
/// their assertions hold.
#[test]
fn the_doc_gives_the_size_of_the_ray_traced_block() {
    let source = Doc::open("src/renderer/buffers/whitted.rs");
    let size = source.uint_after("size_of::<GpuWhittedParams>() == ");
    let mirror = source.uint_after("offset_of!(GpuWhittedParams, tray_mirror) == ");
    let sky = source.uint_after("offset_of!(GpuWhittedParams, sky_axis) == ");
    let doc = Doc::open("docs/gpu.md");
    doc.require(&format!(
        "`GpuWhittedParams.tray_mirror = (on 0/1, plane_y, R0, 0)` at offset {mirror}"
    ));
    doc.require(&format!(
        "`GpuWhittedParams.sky_axis = (x, y, z, 0)` at offset {sky}"
    ));
    doc.require(&format!("The block is {size} bytes."));
}

/// The same paragraph gives the offset of the axis in the Path-Traced uniform and the
/// uniform's size, as the assertions of `buffers/transport.rs` hold them.
#[test]
fn the_doc_gives_the_axis_of_the_path_traced_uniform() {
    let source = Doc::open("src/renderer/buffers/transport.rs");
    let size = source.uint_after("size_of::<GpuTransportParams>() == ");
    let sky = source.uint_after("offset_of!(GpuTransportParams, sky_axis) == ");
    Doc::open("docs/gpu.md").require(&format!(
        "`GpuTransportParams.sky_axis` at offset {sky} of their {size}-byte uniform."
    ));
}

/// The default stage ends and the largest number of ends in `gpu.md` are the staged
/// megakernel's constants.
#[test]
fn gpu_doc_stage_ends_are_the_staged_constants() {
    let doc = Doc::open("docs/gpu.md");
    let path = "src/renderer/gpu/frame/staged.rs";
    let stated = numbers(doc.between("by default after bounces ", ". "));
    assert_eq!(stated, numbers(&source_const(path, "DEFAULT_STAGE_ENDS")));
    doc.require("up to three ascending");
    assert_same("MAX_STAGE_ENDS", 3, source_number(path, "MAX_STAGE_ENDS"));
}

/// The test watchdog bounds of `gpu.md` (120 s, 30 minutes, report after 60 s) are the
/// constants of `test_support.rs` and of its watchdog, `test_support/watchdog.rs`.
#[test]
fn gpu_doc_watchdog_bounds_are_the_code_constants() {
    let doc = Doc::open("docs/gpu.md");
    let path = "src/renderer/gpu/test_support.rs";
    let watchdog = "src/renderer/gpu/test_support/watchdog.rs";
    assert_same(
        "ACQUIRE_BOUND",
        doc.uint_after("device take over "),
        source_number(path, "ACQUIRE_BOUND"),
    );
    assert_same(
        "PIPELINE_COMPILE_BOUND",
        doc.uint_after("pipeline compilation over "),
        source_number(path, "PIPELINE_COMPILE_BOUND"),
    );
    assert_same(
        "REPORT_AFTER",
        doc.uint_after("(already after "),
        source_number(watchdog, "REPORT_AFTER") * 60.0,
    );
    assert!(source_const(path, "ACQUIRE_BOUND").contains("from_secs"));
    assert!(source_const(path, "PIPELINE_COMPILE_BOUND").contains("from_mins"));
    assert!(source_const(watchdog, "REPORT_AFTER").contains("from_mins"));
}
