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
//! The unit tests of this example run with
//! `cargo test -p pleochroma --features gpu,gpu-self-test --example gpu_golden_capture`.

use std::path::{Path, PathBuf};

use glam::Vec3;
use pleochroma::renderer::gpu::{
    GpuContext, GpuFrameRenderer, GpuPipelineKind,
    event_wavefront::{EventWavefrontRenderer, KERNEL_SET_HASH},
};

mod compare;
mod meta;
mod scenes;

use compare::{
    ComparisonResult, Verdict, compare_buffers, format_comparison_table, write_f32_buffer,
};
use meta::{CaptureMeta, Waivers, json_escape};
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

const USAGE: &str = "Usage:
  gpu_golden_capture capture --out <dir> [--pipeline <megakernel|staged|event>] [--date <str>]
  gpu_golden_capture compare <dir_a> <dir_b> [--allow-shader-change] [--allow-adapter-mismatch]

capture needs a missing or empty <dir>. compare refuses (exit 2) when the two meta.json files
show different scenes, a different adapter or driver, or (within one pipeline) a different
shader hash. --allow-shader-change accepts the shader hash, --allow-adapter-mismatch the adapter
and the driver; different scenes are never accepted.";

enum CliCommand {
    Capture {
        out_dir: PathBuf,
        pipeline: String,
        date: Option<String>,
    },
    Compare {
        path_a: PathBuf,
        path_b: PathBuf,
        waivers: Waivers,
    },
}

fn parse_cli(mut args: impl Iterator<Item = String>) -> Result<CliCommand, String> {
    let cmd = args
        .next()
        .ok_or_else(|| "missing command (expected 'capture' or 'compare')".to_string())?;

    match cmd.as_str() {
        "capture" => {
            let mut out_dir: Option<PathBuf> = None;
            let mut pipeline = "megakernel".to_string();
            let mut date: Option<String> = None;

            while let Some(arg) = args.next() {
                match arg.as_str() {
                    "--out" => {
                        let val = args
                            .next()
                            .ok_or_else(|| "--out requires a directory path".to_string())?;
                        out_dir = Some(PathBuf::from(val));
                    }
                    "--pipeline" => {
                        let val = args.next().ok_or_else(|| {
                            "--pipeline requires an argument ('megakernel', 'staged' or 'event')"
                                .to_string()
                        })?;
                        pipeline = val;
                    }
                    "--date" => {
                        let val = args
                            .next()
                            .ok_or_else(|| "--date requires an argument".to_string())?;
                        date = Some(val);
                    }
                    other => {
                        return Err(format!("unknown option '{other}' for capture"));
                    }
                }
            }

            let out_dir =
                out_dir.ok_or_else(|| "missing required argument '--out <dir>'".to_string())?;
            Ok(CliCommand::Capture {
                out_dir,
                pipeline,
                date,
            })
        }
        "compare" => {
            let mut positional: Vec<String> = Vec::new();
            let mut waivers = Waivers::default();
            for arg in args {
                if arg == "--allow-shader-change" {
                    waivers.shader_change = true;
                } else if arg == "--allow-adapter-mismatch" {
                    waivers.adapter = true;
                } else if arg.starts_with("--") {
                    return Err(format!("unknown option '{arg}' for compare"));
                } else {
                    positional.push(arg);
                }
            }
            let mut positional = positional.into_iter();
            let path_a = positional
                .next()
                .ok_or_else(|| "missing first argument <a> for compare".to_string())?;
            let path_b = positional
                .next()
                .ok_or_else(|| "missing second argument <b> for compare".to_string())?;
            if positional.next().is_some() {
                return Err("compare takes exactly two paths".to_string());
            }
            Ok(CliCommand::Compare {
                path_a: PathBuf::from(path_a),
                path_b: PathBuf::from(path_b),
                waivers,
            })
        }
        "help" | "-h" | "--help" => Err(USAGE.to_string()),
        other => Err(format!("unknown command '{other}'\n\n{USAGE}")),
    }
}

fn get_date_string(date_override: Option<String>) -> String {
    date_override.unwrap_or_else(|| {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or_else(
                |_| "unknown-date".to_string(),
                |dur| format!("unix-timestamp-{}", dur.as_secs()),
            )
    })
}

/// The text of a capture's `meta.json`.
fn meta_json(
    adapter_info: &wgpu::AdapterInfo,
    date: &str,
    pipeline: &str,
    stage_ends: &str,
    shader_hash: u64,
    scenes: &[SceneBundle],
) -> String {
    let mut scene_json_entries = Vec::new();
    for s in scenes {
        scene_json_entries.push(format!(
            "    {{\n      \"name\": \"{}\",\n      \"file\": \"{}.f32\",\n      \"description\": \"{}\",\n      \"width\": {},\n      \"height\": {},\n      \"spp\": {},\n      \"max_bounces\": {},\n      \"sample_offset\": {},\n      \"material\": \"{}\",\n      \"estimator\": \"{}\"\n    }}",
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

    format!(
        "{{\n  \"adapter\": {{\n    \"name\": \"{}\",\n    \"vendor\": {},\n    \"device\": {},\n    \"device_type\": \"{:?}\",\n    \"backend\": \"{:?}\",\n    \"driver\": \"{}\",\n    \"driver_info\": \"{}\"\n  }},\n  \"date\": \"{}\",\n  \"build_id\": \"{}\",\n  \"pipeline\": \"{}\",\n  \"stage_ends\": \"{}\",\n  \"shader_src_fnv1a64\": \"0x{:016x}\",\n  \"scenes\": [\n{}\n  ]\n}}\n",
        json_escape(&adapter_info.name),
        adapter_info.vendor,
        adapter_info.device,
        adapter_info.device_type,
        adapter_info.backend,
        json_escape(&adapter_info.driver),
        json_escape(&adapter_info.driver_info),
        json_escape(date),
        json_escape(pleochroma::BUILD_ID),
        json_escape(pipeline),
        json_escape(stage_ends),
        shader_hash,
        scene_json_entries.join(",\n")
    )
}

fn write_meta_json(
    path: &Path,
    adapter_info: &wgpu::AdapterInfo,
    date: &str,
    pipeline: &str,
    stage_ends: &str,
    shader_hash: u64,
    scenes: &[SceneBundle],
) -> std::io::Result<()> {
    std::fs::write(
        path,
        meta_json(
            adapter_info,
            date,
            pipeline,
            stage_ends,
            shader_hash,
            scenes,
        ),
    )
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

/// The megakernel renderer, in one dispatch (`staged` false) or with the default staged split.
/// It acquires its own device, while `meta.json` records the adapter of the capture's context;
/// on a multi-GPU machine the two can differ, which would make the baseline mislabelled, so
/// that is warned about.
fn build_megakernel_renderer(adapter_info: &wgpu::AdapterInfo, staged: bool) -> GpuFrameRenderer {
    let mut r = match GpuFrameRenderer::new() {
        Ok(r) => r,
        Err(e) => {
            eprintln!("gpu_golden_capture: cannot build frame renderer: {e}");
            std::process::exit(2);
        }
    };
    r.set_pipeline_kind(GpuPipelineKind::Megakernel);
    if !staged {
        // An empty stage list: one megakernel dispatch, not the default staged split.
        r.set_stage_ends(Some(Vec::new()));
    }
    // The renderer's label is "name (Backend)"; a plain `contains` of the name would accept
    // "RTX 4090 Ti" for "RTX 4090".
    if r.adapter_label() != format!("{} ({:?})", adapter_info.name, adapter_info.backend) {
        eprintln!(
            "gpu_golden_capture: WARNING: the megakernel renderer uses adapter '{}' but meta.json will record '{}'; the capture is mislabelled. Re-run with a single GPU visible.",
            r.adapter_label(),
            adapter_info.name
        );
    }
    r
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

/// The renderer of one capture run: exactly one of the two is set.
struct Renderers {
    megakernel: Option<GpuFrameRenderer>,
    event: Option<EventWavefrontRenderer>,
}

impl Renderers {
    /// The stage ends the frame renderer runs with, comma-joined (`8,16`). Empty for one
    /// megakernel dispatch and for the event wavefront, which has no stages.
    fn stage_ends_text(&self) -> String {
        self.megakernel.as_ref().map_or_default(|renderer| {
            renderer
                .stage_ends()
                .iter()
                .map(u32::to_string)
                .collect::<Vec<_>>()
                .join(",")
        })
    }

    /// Renders `scene` into `accum` on whichever pipeline the run captures.
    fn accumulate(&mut self, scene: &SceneBundle, accum: &mut [Vec3]) -> Result<(), String> {
        let frame_scene = scene.as_frame_scene();
        if let Some(mr) = self.megakernel.as_mut() {
            mr.set_estimator(Some(scene.estimator));
            mr.accumulate(&frame_scene, scene.sample_offset, scene.spp, accum)
                .map_err(|e| e.to_string())
        } else if let Some(er) = self.event.as_mut() {
            er.set_estimator(Some(scene.estimator));
            pollster::block_on(er.accumulate(&frame_scene, scene.sample_offset, scene.spp, accum))
                .map_err(|e| e.to_string())
        } else {
            unreachable!("a run builds exactly one renderer")
        }
    }
}

/// Renders one scene and writes its `.f32` file; exits 1 on any failure.
fn capture_scene(scene: &SceneBundle, out_dir: &Path, renderers: &mut Renderers) {
    println!(
        "Rendering {} ({}x{}, spp={}, max_bounces={})...",
        scene.name, scene.width, scene.height, scene.spp, scene.max_bounces
    );
    let num_pixels = (scene.width * scene.height) as usize;
    let mut accum = vec![Vec3::ZERO; num_pixels];

    if let Err(e) = renderers.accumulate(scene, &mut accum) {
        eprintln!(
            "gpu_golden_capture: error accumulating scene {}: {e}",
            scene.name
        );
        std::process::exit(1);
    }

    let out_f32_path = out_dir.join(format!("{}.f32", scene.name));
    if let Err(e) = write_f32_buffer(&out_f32_path, &accum) {
        eprintln!(
            "gpu_golden_capture: failed to write {}: {e}",
            out_f32_path.display()
        );
        std::process::exit(1);
    }
}

/// Exits 2 unless `out_dir` is missing or empty: files of an earlier capture beside the new
/// `meta.json` would pass for one capture.
fn require_fresh_directory(out_dir: &Path) {
    let occupied = std::fs::read_dir(out_dir).is_ok_and(|mut entries| entries.next().is_some());
    if occupied {
        eprintln!(
            "gpu_golden_capture: {} is not empty; capture into a new directory",
            out_dir.display()
        );
        std::process::exit(2);
    }
}

fn run_capture(out_dir: &Path, pipeline_kind_str: &str, date_arg: Option<String>) {
    let pipeline = parse_pipeline(pipeline_kind_str);
    require_fresh_directory(out_dir);
    let ctx = acquire_context();
    let adapter_info = ctx.adapter.get_info();
    println!(
        "Adapter: {} ({:?}, backend={:?})",
        adapter_info.name, adapter_info.device_type, adapter_info.backend
    );

    let mut renderers = Renderers {
        megakernel: (pipeline != Pipeline::Event)
            .then(|| build_megakernel_renderer(&adapter_info, pipeline == Pipeline::Staged)),
        event: (pipeline == Pipeline::Event).then(|| EventWavefrontRenderer::new(ctx)),
    };

    if let Err(e) = std::fs::create_dir_all(out_dir) {
        eprintln!(
            "gpu_golden_capture: failed to create output directory {}: {e}",
            out_dir.display()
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

    for scene in &scenes {
        capture_scene(scene, out_dir, &mut renderers);
    }

    let meta_path = out_dir.join("meta.json");
    if let Err(e) = write_meta_json(
        &meta_path,
        &adapter_info,
        &date,
        pipeline_kind_str,
        &stage_ends,
        shader_hash,
        &scenes,
    ) {
        eprintln!(
            "gpu_golden_capture: failed to write metadata {}: {e}",
            meta_path.display()
        );
        std::process::exit(1);
    }

    println!("Capture completed successfully.");
}

/// Reads both captures' `meta.json` and exits 2 on a mismatch `waivers` do not accept (a missing
/// `meta.json` and different scenes are never accepted). Returns the first capture's metadata.
fn check_meta(path_a: &Path, path_b: &Path, waivers: Waivers) -> CaptureMeta {
    let (dir_a, dir_b) = if path_a.is_dir() && path_b.is_dir() {
        (path_a, path_b)
    } else {
        // Two bare .f32 files: look next to them.
        let (Some(a), Some(b)) = (path_a.parent(), path_b.parent()) else {
            eprintln!("gpu_golden_capture: cannot find the directories of the two files");
            std::process::exit(2);
        };
        (a, b)
    };
    let (a, b) = match (meta::read_meta(dir_a), meta::read_meta(dir_b)) {
        (Ok(a), Ok(b)) => (a, b),
        (a, b) => {
            for message in [a.err(), b.err()].into_iter().flatten() {
                eprintln!("gpu_golden_capture: {message}");
            }
            eprintln!("  Refusing to compare without both meta.json files.");
            std::process::exit(2);
        }
    };
    println!(
        "a: pipeline={} shader hash={} adapter={} driver={} build={}\nb: pipeline={} shader hash={} adapter={} driver={} build={}",
        a.pipeline,
        a.shader_hash,
        a.adapter,
        a.driver,
        a.build_id,
        b.pipeline,
        b.shader_hash,
        b.adapter,
        b.driver,
        b.build_id
    );
    let problems = meta::mismatches(&a, &b);
    if problems.is_empty() {
        return a;
    }
    eprintln!("\n!!! gpu_golden_capture: THE TWO CAPTURES ARE NOT COMPARABLE !!!");
    let mut refused = false;
    for p in &problems {
        let waived = p.waived_by(waivers);
        refused |= !waived;
        eprintln!(
            "  - {}{}",
            p.text,
            if waived {
                "\n    (accepted by a flag)"
            } else {
                ""
            }
        );
    }
    if refused {
        eprintln!(
            "  Refusing to compare. --allow-shader-change accepts a shader hash difference, \
             --allow-adapter-mismatch an adapter or driver difference; different scenes are never accepted."
        );
        std::process::exit(2);
    }
    eprintln!();
    a
}

/// Reads `path` as a buffer of `num_pixels` pixels; exits 1 when it cannot be read.
fn read_buffer_or_exit(path: &Path, num_pixels: usize) -> Vec<Vec3> {
    match compare::read_f32_buffer(path, num_pixels) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("gpu_golden_capture: cannot read {}: {e}", path.display());
            std::process::exit(1);
        }
    }
}

/// Compares two bare `.f32` files at the default scene size.
fn compare_files(path_a: &Path, path_b: &Path) -> Vec<ComparisonResult> {
    let name = path_a
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("custom");
    let (width, height, spp) = (
        scenes::DEFAULT_WIDTH,
        scenes::DEFAULT_HEIGHT,
        scenes::DEFAULT_SPP,
    );
    let num_pixels = (width * height) as usize;
    let buf_a = read_buffer_or_exit(path_a, num_pixels);
    let buf_b = read_buffer_or_exit(path_b, num_pixels);
    vec![compare_buffers(name, &buf_a, &buf_b, width, height, spp)]
}

/// Exits 1 when `file` (a scene's file in capture `label`) does not exist.
fn require_file(file: &Path, label: &str) {
    if !file.exists() {
        eprintln!(
            "gpu_golden_capture: missing file in {label}: {}",
            file.display()
        );
        std::process::exit(1);
    }
}

/// Compares every scene `meta` lists, from the two capture directories. A scene whose file is
/// missing from either directory ends the run (exit 1): the lists are the same, so nothing may
/// be skipped.
fn compare_directories(path_a: &Path, path_b: &Path, meta: &CaptureMeta) -> Vec<ComparisonResult> {
    let mut results = Vec::new();
    for s in &meta.scenes {
        let Some((width, height, spp)) = s.dimensions() else {
            eprintln!(
                "gpu_golden_capture: scene {} has an unreadable size or sample count in meta.json",
                s.name
            );
            std::process::exit(1);
        };
        let file_a = path_a.join(format!("{}.f32", s.name));
        let file_b = path_b.join(format!("{}.f32", s.name));
        require_file(&file_a, "<a>");
        require_file(&file_b, "<b>");

        let num_pixels = (width * height) as usize;
        let buf_a = read_buffer_or_exit(&file_a, num_pixels);
        let buf_b = read_buffer_or_exit(&file_b, num_pixels);
        results.push(compare_buffers(&s.name, &buf_a, &buf_b, width, height, spp));
    }
    results
}

/// Prints the table and every verdict beyond a clean pass, then exits: 1 for a FAIL or a REVIEW
/// result awaiting a decision, 0 when every scene is EXACT or TOL.
fn report_and_exit(results: &[ComparisonResult]) -> ! {
    print!("{}", format_comparison_table(results));

    let mut any_review = false;
    let mut any_fail = false;

    for r in results.iter().filter(|r| !r.verdict.is_pass()) {
        match r.verdict {
            // Filtered out above.
            Verdict::Exact | Verdict::Tol => {}
            Verdict::Review => {
                any_review = true;
                println!(
                    "REVIEW: {} had {} pixels with |z| > 3.0, cluster sizes: {:?}, mean z (X, Y, Z) = {:.3?}",
                    r.scene_name, r.stat_over_3_sigma, r.stat_cluster_sizes, r.stat_mean_z
                );
            }
            Verdict::Fail => {
                any_fail = true;
                println!(
                    "FAIL: {} had {} differing pixels (max abs: {:e}, max rel: {:e}), {} pixels with |z| > 3.0, clusters: {:?}, mean z (X, Y, Z) = {:.3?}",
                    r.scene_name,
                    r.differing_pixels,
                    r.max_abs_diff,
                    r.max_rel_diff,
                    r.stat_over_3_sigma,
                    r.stat_cluster_sizes,
                    r.stat_mean_z
                );
            }
        }
    }

    if any_fail {
        eprintln!("\ngpu_golden_capture: comparison FAILED.");
        std::process::exit(1);
    }
    if any_review {
        println!("\ngpu_golden_capture: REVIEW results require human/owner review per §7.2.");
        std::process::exit(1);
    }
    println!(
        "\ngpu_golden_capture: {} of {} scenes compared, all PASSED (EXACT or TOL).",
        results.len(),
        results.len()
    );
    std::process::exit(0)
}

fn run_compare(path_a: &Path, path_b: &Path, waivers: Waivers) {
    let meta = check_meta(path_a, path_b, waivers);

    let results = if path_a.is_file() && path_b.is_file() {
        compare_files(path_a, path_b)
    } else if path_a.is_dir() && path_b.is_dir() {
        compare_directories(path_a, path_b, &meta)
    } else {
        eprintln!("gpu_golden_capture: arguments must be either two directories or two .f32 files");
        std::process::exit(1);
    };

    if results.is_empty() {
        eprintln!("gpu_golden_capture: no scenes were compared");
        std::process::exit(1);
    }

    report_and_exit(&results);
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
            run_compare(&path_a, &path_b, waivers);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compare_files_reads_two_identical_files_as_exact() {
        let dir = std::env::temp_dir().join("gpu_golden_capture_compare_files_test");
        std::fs::create_dir_all(&dir).expect("the temp directory can be created");
        let path_a = dir.join("scene_a.f32");
        let path_b = dir.join("scene_b.f32");
        let pixels = (scenes::DEFAULT_WIDTH * scenes::DEFAULT_HEIGHT) as usize;
        let buffer: Vec<Vec3> = (0..pixels).map(|i| Vec3::new(i as f32, 1.0, 0.5)).collect();
        write_f32_buffer(&path_a, &buffer).expect("file a is written");
        write_f32_buffer(&path_b, &buffer).expect("file b is written");

        let results = compare_files(&path_a, &path_b);
        let _ = std::fs::remove_dir_all(&dir);

        assert_eq!(results.len(), 1);
        assert_eq!(results[0].verdict, Verdict::Exact);
        assert_eq!(results[0].scene_name, "scene_a");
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

        let text = meta_json(&info, "2026-12-04", "staged", "8,16", 0xabc, &scenes);
        let parsed = meta::parse_meta(&text);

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
}
