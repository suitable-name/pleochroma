//! GPU Golden Capture Tool (`gpu_golden_capture`).
//!
//! Captures and compares GPU frame outputs across kernel revisions by the §7.2 golden rule.
//!
//! # Usage
//!
//! Capture baseline or after-change golden files, into a directory that does not exist yet or is
//! empty (a capture that died midway must not leave files beside an older `meta.json`):
//! ```text
//! cargo run --profile probe -p pleochroma --features gpu,gpu-self-test --example gpu_golden_capture -- \
//!     capture --out target/gpu_golden/baseline
//! ```
//!
//! Compare two golden directories:
//! ```text
//! cargo run --profile probe -p pleochroma --features gpu,gpu-self-test --example gpu_golden_capture -- \
//!     compare target/gpu_golden/baseline target/gpu_golden/after_l5
//! ```
//!
//! `compare` reads both `meta.json` files and walks the scene list they record. It exits 2 when
//! the scenes (names, materials, sizes, samples, bounces, offsets, estimators), the adapter, the
//! driver or (within one pipeline) the stage ends or the shader hash differ.
//! `--allow-shader-change` accepts a shader or stage-end difference and `--allow-adapter-mismatch` an adapter or driver difference; a scene
//! difference is never accepted. NaN or Inf anywhere in either buffer is always a FAIL.
//!
//! Scenes 1 to 11 run the `Branching` estimator, the library default; scenes 12 and 13 run exit
//! collection, the estimator the applications run. `meta.json` names the estimator of each scene.
//! The pipelines are `megakernel` (one dispatch), `staged` (the default staged split) and `event`.
//! `meta.json` also records the stage ends the frame renderer ran with (`stage_ends`), read from
//! `GpuFrameRenderer::stage_ends`.
//!
//! The scene list, the `meta.json` reading and the comparison rule live in the library
//! (`pleochroma::renderer::golden_capture`), and their tests run under a plain `cargo test`. The
//! tests of this file (the capture files and `meta.json` writing) run with
//! `cargo test -p pleochroma --features gpu,gpu-self-test`.

use std::path::Path;

use pleochroma::renderer::gpu::{GpuContext, event_wavefront::KERNEL_SET_HASH};

mod audit;
mod capture;
mod cli;
mod compare;
mod meta;
mod renderers;
mod report;
mod scenes;

use cli::{CliCommand, get_date_string, parse_cli};
use meta::{Waivers, json_escape};
use renderers::{Observed, Renderers};
use scenes::{SceneBundle, all_scenes};

/// Generated WGSL source for the spectral transport megakernel.
const SHADER_SRC: &str = include_str!(concat!(
    env!("OUT_DIR"),
    "/spectral_transport.generated.wgsl"
));

/// Generated WGSL source of the staged megakernel (`spectral_transport_staged.wgsl` behind the
/// megakernel's prelude and bounce text), the unit the staged pipeline compiles.
const STAGED_SHADER_SRC: &str = include_str!(concat!(
    env!("OUT_DIR"),
    "/spectral_transport_staged.generated.wgsl"
));

/// The one-thread kernel the staged pipeline runs between two stages.
const STAGE_PREPARE_SRC: &str = include_str!("../../src/renderer/shaders/stage_prepare.wgsl");

/// Fowler-Noll-Vo 1a 64-bit hash.
fn fnv1a_64(bytes: &[u8]) -> u64 {
    const FNV_OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
    const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;
    let mut hash = FNV_OFFSET_BASIS;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    hash
}

/// The text of a capture's `meta.json`, or the reason it cannot be published: every listed
/// scene needs a submission the run observed.
fn meta_json(
    adapter_info: &wgpu::AdapterInfo,
    date: &str,
    shader_hash: u64,
    observed: &Observed<'_>,
    scenes: &[SceneBundle],
) -> Result<String, String> {
    let units: Vec<String> = pleochroma::SHADER_UNIT_DIGESTS
        .iter()
        .map(|(unit, digest)| {
            format!(
                "{{ \"unit\": \"{}\", \"digest\": \"{}\" }}",
                json_escape(unit),
                json_escape(digest)
            )
        })
        .collect();
    let mut scene_json_entries = Vec::new();
    for s in scenes {
        let paths = observed
            .submitted
            .iter()
            .find(|submission| submission.scene == s.name)
            .map(|submission| submission.paths.as_slice())
            .filter(|paths| !paths.is_empty())
            .ok_or_else(|| format!("scene {}: no submission was observed", s.name))?;
        let submitted = paths
            .iter()
            .map(|path| format!("\"{}\"", json_escape(path)))
            .collect::<Vec<_>>()
            .join(", ");
        scene_json_entries.push(format!(
            "    {{\n      \"name\": \"{}\",\n      \"file\": \"{}.f32\",\n      \"description\": \"{}\",\n      \"width\": {},\n      \"height\": {},\n      \"spp\": {},\n      \"max_bounces\": {},\n      \"sample_offset\": {},\n      \"material\": \"{}\",\n      \"estimator\": \"{}\",\n      \"submitted\": [{submitted}]\n    }}",
            json_escape(s.name),
            json_escape(s.name),
            json_escape(s.description),
            s.width,
            s.height,
            s.spp,
            s.max_bounces,
            s.sample_offset,
            json_escape(&s.material.name),
            s.estimator.cli_word()
        ));
    }

    Ok(format!(
        "{{\n  \"meta_version\": {},\n  \"observed_adapter\": \"{}\",\n  \"shader_units\": [{}],\n  \"adapter\": {{\n    \"name\": \"{}\",\n    \"vendor\": {},\n    \"device\": {},\n    \"device_type\": \"{:?}\",\n    \"backend\": \"{:?}\",\n    \"driver\": \"{}\",\n    \"driver_info\": \"{}\"\n  }},\n  \"date\": \"{}\",\n  \"build_id\": \"{}\",\n  \"pipeline\": \"{}\",\n  \"stage_ends\": \"{}\",\n  \"shader_src_fnv1a64\": \"0x{:016x}\",\n  \"scenes\": [\n{}\n  ]\n}}\n",
        meta::META_VERSION,
        json_escape(observed.adapter),
        units.join(", "),
        json_escape(&adapter_info.name),
        adapter_info.vendor,
        adapter_info.device,
        adapter_info.device_type,
        adapter_info.backend,
        json_escape(&adapter_info.driver),
        json_escape(&adapter_info.driver_info),
        json_escape(date),
        json_escape(pleochroma::BUILD_ID),
        json_escape(observed.pipeline),
        json_escape(observed.stage_ends),
        shader_hash,
        scene_json_entries.join(",\n")
    ))
}

/// The pipeline a capture runs.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Pipeline {
    /// The megakernel in one dispatch.
    Megakernel,
    /// The megakernel with the default staged split.
    Staged,
    /// The event wavefront.
    Event,
}

/// The pipeline `kind` names; exits 2 on any other name.
fn parse_pipeline(kind: &str) -> Pipeline {
    match kind {
        "megakernel" => Pipeline::Megakernel,
        "staged" => Pipeline::Staged,
        "event" => Pipeline::Event,
        other => {
            eprintln!(
                "gpu_golden_capture: unknown pipeline kind '{other}', expected 'megakernel', 'staged' or 'event'"
            );
            std::process::exit(2);
        }
    }
}

fn acquire_context() -> GpuContext {
    match GpuContext::acquire() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("gpu_golden_capture: cannot acquire GPU context: {e}");
            std::process::exit(2);
        }
    }
}

/// FNV-1a 64 of `sources` in order, each with `\r\n` read as `\n` (as `build.rs` does for its own
/// hashes, so a checkout's line endings do not change it) and followed by one `\n`.
fn sources_hash(sources: &[&str]) -> u64 {
    let mut text = String::new();
    for source in sources {
        text.push_str(&source.replace("\r\n", "\n"));
        text.push('\n');
    }
    fnv1a_64(text.as_bytes())
}

/// The hash `meta.json` records for the capture's pipeline. The `megakernel` pipeline records the
/// hash of the generated megakernel source. The `staged` pipeline records the megakernel source
/// (a class the staged kernel does not run, such as the optics tables or the tray variant, runs
/// the single megakernel), the generated staged source and the stage-prepare kernel, in that
/// order; `meta.json` records the stage ends beside it. The `event` pipeline records
/// `KERNEL_SET_HASH`.
fn pipeline_shader_hash(pipeline: Pipeline) -> u64 {
    match pipeline {
        Pipeline::Event => u64::from_str_radix(KERNEL_SET_HASH, 16)
            .expect("build.rs writes KERNEL_SET_HASH as 16 hex digits"),
        Pipeline::Megakernel => sources_hash(&[SHADER_SRC]),
        Pipeline::Staged => sources_hash(&[SHADER_SRC, STAGED_SHADER_SRC, STAGE_PREPARE_SRC]),
    }
}

/// Exits 2 unless `out_dir` is missing or empty: files of an earlier capture beside the new
/// `meta.json` would pass for one capture.
fn require_fresh_directory(out_dir: &Path, staging: &Path) {
    for dir in [out_dir, staging] {
        if meta::directory_is_occupied(dir) {
            eprintln!(
                "gpu_golden_capture: {} is not empty; capture into a new directory (remove a leftover .partial directory of a failed capture)",
                dir.display()
            );
            std::process::exit(2);
        }
    }
}

fn run_capture(out_dir: &Path, pipeline_kind_str: &str, date_arg: Option<String>) {
    let pipeline = parse_pipeline(pipeline_kind_str);
    // The capture is written beside `out_dir` and moved into place when complete, so a capture
    // that dies midway never leaves a directory a later `compare` could read as a golden.
    let staging = meta::staging_directory(out_dir);
    require_fresh_directory(out_dir, &staging);
    let ctx = acquire_context();
    let adapter_info = ctx.adapter.get_info();
    println!(
        "Adapter: {} ({:?}, backend={:?})",
        adapter_info.name, adapter_info.device_type, adapter_info.backend
    );

    // The renderer is built on the capture's context, and the adapter `meta.json` records is
    // read back from the renderer after its device is checked to be that context's.
    let mut renderers = match Renderers::build(&ctx, pipeline) {
        Ok(renderers) => renderers,
        Err(reason) => {
            eprintln!("gpu_golden_capture: {reason}");
            std::process::exit(2);
        }
    };
    let observed_adapter = match renderers.bound_adapter(&ctx) {
        Ok(label) => label,
        Err(reason) => {
            eprintln!("gpu_golden_capture: {reason}; refusing to capture");
            std::process::exit(2);
        }
    };

    if let Err(e) = std::fs::create_dir_all(&staging) {
        eprintln!(
            "gpu_golden_capture: failed to create output directory {}: {e}",
            staging.display()
        );
        std::process::exit(1);
    }

    let date = get_date_string(date_arg);
    let shader_hash = pipeline_shader_hash(pipeline);
    println!(
        "Shader hash ({}): 0x{:016x}",
        match pipeline {
            Pipeline::Event => "KERNEL_SET_HASH",
            Pipeline::Megakernel => "SHADER_SRC FNV-1a 64, line endings normalized",
            Pipeline::Staged =>
                "SHADER_SRC + STAGED_SHADER_SRC + STAGE_PREPARE_SRC FNV-1a 64, line endings normalized",
        },
        shader_hash
    );

    let stage_ends = renderers.stage_ends_text();
    let scenes = all_scenes();
    println!(
        "Capturing {} scenes to {} using pipeline '{}' (stage ends [{stage_ends}])...",
        scenes.len(),
        out_dir.display(),
        pipeline_kind_str
    );

    if let Err(reason) = capture::capture_scenes(&scenes, &staging, &mut renderers) {
        eprintln!("gpu_golden_capture: {reason}");
        std::process::exit(1);
    }

    let meta_path = staging.join("meta.json");
    let observed = Observed {
        pipeline: pipeline_kind_str,
        stage_ends: &stage_ends,
        adapter: &observed_adapter,
        submitted: &renderers.submitted,
    };
    let text = match meta_json(&adapter_info, &date, shader_hash, &observed, &scenes) {
        Ok(text) => text,
        Err(reason) => {
            eprintln!("gpu_golden_capture: {reason}; refusing to publish");
            std::process::exit(1);
        }
    };
    if let Err(e) = std::fs::write(&meta_path, text) {
        eprintln!(
            "gpu_golden_capture: failed to write metadata {}: {e}",
            meta_path.display()
        );
        std::process::exit(1);
    }
    if let Err(e) = meta::publish_capture(&staging, out_dir) {
        eprintln!(
            "gpu_golden_capture: cannot move {} to {}: {e}",
            staging.display(),
            out_dir.display()
        );
        std::process::exit(1);
    }

    println!("Capture completed successfully.");
}

/// Runs `compare` on the process's own output streams and exits with its status
/// ([`report::run_compare`]).
fn compare_and_exit(path_a: &Path, path_b: &Path, waivers: Waivers) -> ! {
    let code = report::run_compare(
        path_a,
        path_b,
        waivers,
        &mut std::io::stdout().lock(),
        &mut std::io::stderr().lock(),
    )
    .unwrap_or_else(|error| {
        eprintln!("gpu_golden_capture: cannot write the report: {error}");
        1
    });
    std::process::exit(i32::from(code))
}

fn main() {
    let options = match parse_cli(std::env::args().skip(1)) {
        Ok(cmd) => cmd,
        Err(msg) => {
            eprintln!("gpu_golden_capture: {msg}");
            std::process::exit(2);
        }
    };

    tracing_subscriber::fmt()
        .with_max_level(tracing::Level::WARN)
        .with_writer(std::io::stderr)
        .init();

    match options {
        CliCommand::Capture {
            out_dir,
            pipeline,
            date,
        } => {
            run_capture(&out_dir, &pipeline, date);
        }
        CliCommand::Compare {
            path_a,
            path_b,
            waivers,
        } => {
            compare_and_exit(&path_a, &path_b, waivers);
        }
    }
}

#[cfg(test)]
mod tests {
    use glam::Vec3;

    use super::{
        compare::{Verdict, write_f32_buffer},
        renderers::Submission,
        report::compare_files,
        *,
    };

    /// One observed submission on `path` for each of `scenes`.
    fn submissions(scenes: &[SceneBundle], path: &'static str) -> Vec<Submission> {
        scenes
            .iter()
            .map(|scene| Submission {
                scene: scene.name.to_owned(),
                paths: vec![path],
            })
            .collect()
    }

    /// Two bare files compare through the `meta.json` the capture wrote
    /// beside them, with the listed scene's size; a file the manifest does not list is refused.
    #[test]
    fn compare_files_reads_two_listed_files_as_exact_and_refuses_an_unlisted_one() {
        let info = wgpu::AdapterInfo::new(wgpu::DeviceType::DiscreteGpu, wgpu::Backend::Vulkan);
        let scenes: Vec<SceneBundle> = all_scenes().into_iter().take(1).collect();
        let dir = std::env::temp_dir().join("gpu_golden_capture_compare_files_test");
        std::fs::create_dir_all(&dir).expect("the temp directory can be created");
        let submitted = submissions(&scenes, "megakernel");
        let observed = Observed {
            pipeline: "megakernel",
            stage_ends: "",
            adapter: "x",
            submitted: &submitted,
        };
        let text = meta_json(&info, "2026-12-15", 1, &observed, &scenes).expect("publishable");
        std::fs::write(dir.join("meta.json"), text).expect("meta.json is written");
        let pixels = (scenes[0].width * scenes[0].height) as usize;
        let buffer: Vec<Vec3> = (0..pixels).map(|i| Vec3::new(i as f32, 1.0, 0.5)).collect();
        let listed = dir.join(format!("{}.f32", scenes[0].name));
        let unlisted = dir.join("stray.f32");
        write_f32_buffer(&listed, &buffer).expect("the listed file is written");
        write_f32_buffer(&unlisted, &buffer).expect("the unlisted file is written");
        let meta = meta::read_meta(&dir).expect("the written meta.json decodes");

        let results = compare_files((&listed, &meta), (&listed, &meta));
        let refused = compare_files((&unlisted, &meta), (&unlisted, &meta));
        let _ = std::fs::remove_dir_all(&dir);

        let results = results.expect("the listed scene compares");
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].verdict, Verdict::Exact);
        assert_eq!(results[0].scene_name, scenes[0].name);
        assert!(
            refused.is_err(),
            "identical bytes of an unlisted file compare"
        );
    }

    #[test]
    fn meta_json_round_trips_through_parse_meta() {
        let mut info = wgpu::AdapterInfo::new(wgpu::DeviceType::DiscreteGpu, wgpu::Backend::Vulkan);
        info.name = "Test GPU".to_string();
        info.vendor = 0x10de;
        info.device = 0x2684;
        info.driver = "test-driver".to_string();
        info.driver_info = "1.2.3".to_string();
        let scenes: Vec<SceneBundle> = all_scenes().into_iter().take(2).collect();

        let submitted = submissions(&scenes, "staged");
        let observed = Observed {
            pipeline: "staged",
            stage_ends: "8,16",
            adapter: "Test GPU (Vulkan)",
            submitted: &submitted,
        };
        let text = meta_json(&info, "2026-12-04", 0xabc, &observed, &scenes).expect("publishable");
        let parsed = meta::parse_meta(&text).expect("the written meta.json decodes");
        assert!(text.contains("\"meta_version\": 1"));
        assert!(text.contains("\"observed_adapter\": \"Test GPU (Vulkan)\""));

        assert!(parsed.adapter.starts_with("Test GPU "));
        assert_eq!(parsed.pipeline, "staged");
        assert_eq!(parsed.stage_ends, "8,16");
        assert_eq!(parsed.shader_hash, "0x0000000000000abc");
        assert_eq!(parsed.scenes.len(), scenes.len());
        for (meta_scene, scene) in parsed.scenes.iter().zip(&scenes) {
            assert_eq!(meta_scene.name, scene.name);
            assert_eq!(meta_scene.material, scene.material.name);
            assert_eq!(meta_scene.width, scene.width.to_string());
            assert_eq!(meta_scene.height, scene.height.to_string());
            assert_eq!(meta_scene.spp, scene.spp.to_string());
            assert_eq!(meta_scene.estimator, scene.estimator.cli_word());
        }
    }

    /// `Option::map_or_default` is the workspace's style (the toolchain has it); with
    /// no megakernel renderer (the event wavefront, or a failed build) `stage_ends_text` is the
    /// empty string that `meta.json` records for "no stages".
    #[test]
    fn stage_ends_text_is_empty_without_a_megakernel_renderer() {
        let renderers = Renderers {
            megakernel: None,
            event: None,
            pipeline: "megakernel",
            submitted: Vec::new(),
        };
        assert_eq!(renderers.stage_ends_text(), "");
    }
}
