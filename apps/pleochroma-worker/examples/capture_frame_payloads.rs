//! Captures real `FRAME` payloads to disk for the payload codec measurement
//! (`payload_codec_bench`).
//!
//! Renders one full-resolution delta per case with the production render core
//! ([`pleochroma_worker::render_core::trace_samples_with_gpu`], GPU when built with
//! `--features gpu` and an adapter is present, the CPU tracer otherwise) and writes the
//! exact bytes the emitter would put on the wire (`pleochroma_net::radiance::as_bytes`,
//! the call the emitter makes in `src/stream_emit/emitter/accum.rs`). Nothing here touches the
//! protocol.
//!
//! The delta is traced in sub-batches sized by the emitter's own ramp
//! ([`pleochroma_worker::BatchRamp`], aiming at [`pleochroma_worker::TARGET_SUBBATCH`] per
//! sub-batch, at most 2048 samples) and summed with `+=`, the way the emitter's pending delta
//! folds the tracer's sub-batches.
//!
//! Cases: scenes studio (`RingLights`) and light tent; materials
//! diamond and sapphire; 1080p and 4K; 8, 64 and 512 samples per delta. A case whose
//! projected trace time exceeds [`MAX_CAPTURE_SECS`] is skipped and reported. Files that
//! already exist at full size are kept, so an interrupted run resumes where it stopped.
//!
//! ```text
//! cargo run -p pleochroma-worker --features gpu --profile probe \
//!     --example capture_frame_payloads -- <output-dir>
//! ```
//!
//! Output files are named `<scene>-<material>-<w>x<h>-spp<n>.xyz` (raw little-endian
//! f32 XYZ sums, 12 bytes per pixel), which `payload_codec_bench` parses.

use std::{
    error::Error,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use glam::Vec3;
use pleochroma::{
    geometry::cuts::StandardGemCuts,
    optics::{
        materials::GemMaterial,
        raytracer::{BACKDROP_GREY, LightingPreset},
    },
    renderer::gpu_backend::GpuBackend,
};
use pleochroma_net::{SceneState, radiance};
use pleochroma_worker::{BatchRamp, TARGET_SUBBATCH, render_core::trace_samples_with_gpu};

/// Default cap on a capture's projected trace time, in seconds: longer captures are
/// skipped. The optional second argument overrides it.
const MAX_CAPTURE_SECS: f64 = 120.0;

/// Per-delta sample counts, ascending so the projection has a measured rate to go on.
const SAMPLE_COUNTS: [u32; 3] = [8, 64, 512];

/// Frame sizes: 1080p and 4K UHD.
const SIZES: [(u32, u32); 2] = [(1920, 1080), (3840, 2160)];

/// Builds the scene the GUI would send for its default camera and light pose.
fn scene(preset: LightingPreset, material: &GemMaterial, width: u32, height: u32) -> SceneState {
    SceneState {
        engine: pleochroma::renderer::engine::EngineSpec::default(),
        width,
        height,
        yaw: 0.60,
        camera_roll: 0.0,
        stone_shadow: false,
        tray_reflection: 0.0,
        hdr_orientation: pleochroma::renderer::env_map::HdrOrientation::default(),
        estimator: pleochroma::optics::raytracer::Estimator::Branching,
        pitch: 0.45,
        distance: 2.4,
        light_yaw: 0.85,
        light_pitch: 0.95,
        exposure: 1.0,
        max_bounces: 12,
        lighting_preset: preset,
        material: material.clone(),
        planes: StandardGemCuts::standard_round_brilliant(),
        girdle_frosted: false,
        // Tray radiance seen by every escape (`BACKDROP_GREY`, 0.23).
        backdrop: BACKDROP_GREY,
        environment: pleochroma_net::scene::SceneEnvironment::Studio,
        surface_glare: 1.0,
        tools: Vec::new(),
        fluorescence: pleochroma::optics::fluorescence::Fluorescence::default(),
        head_shadow_deg: 16.0,
        frosted_planes: Vec::new(),
        effects: pleochroma_net::scene::effects::SceneEffects::default(),
        camera_pan: [0.0, 0.0],
        stone_pose: [0.0, 0.0, 0.0],
    }
}

/// Cuts `samples` into sub-batches with the emitter's ramp: each size comes from
/// [`BatchRamp::next`], and `trace(first, n)` (which returns how long `n` samples starting at
/// `first` took) feeds the next one through [`BatchRamp::record`]. Returns the sizes in order.
fn run_subbatches(samples: u32, mut trace: impl FnMut(u32, u32) -> Duration) -> Vec<u32> {
    let mut ramp = BatchRamp::seeded(1, TARGET_SUBBATCH);
    let mut sizes = Vec::new();
    let mut done = 0;
    while done < samples {
        let n = ramp.next(samples - done);
        let elapsed = trace(done, n);
        ramp.record(n, elapsed);
        sizes.push(n);
        done += n;
    }
    sizes
}

/// Traces one delta of `samples` samples starting at `first_sample`, folding the ramp's
/// sub-batches into one summed buffer.
fn trace_delta(gpu: &GpuBackend, scene: &SceneState, first_sample: u32, samples: u32) -> Vec<Vec3> {
    let mut delta = vec![Vec3::ZERO; scene.width as usize * scene.height as usize];
    run_subbatches(samples, |done, n| {
        let start = Instant::now();
        let sub = trace_samples_with_gpu(gpu, scene, first_sample + done, n, 0);
        let elapsed = start.elapsed();
        for (acc, s) in delta.iter_mut().zip(&sub) {
            *acc += *s;
        }
        elapsed
    });
    delta
}

/// Renders and writes one case; returns the trace time in seconds.
fn capture_one(
    gpu: &GpuBackend,
    scene: &SceneState,
    samples: u32,
    path: &Path,
) -> Result<f64, Box<dyn Error>> {
    let start = Instant::now();
    // The second delta of a stream: [samples, 2 * samples).
    let delta = trace_delta(gpu, scene, samples, samples);
    let secs = start.elapsed().as_secs_f64();
    std::fs::write(path, radiance::as_bytes(&delta))?;
    Ok(secs)
}

/// Whether `path` already holds a full-size capture for `scene` (lets an interrupted
/// run resume without re-rendering what it already wrote).
fn is_complete(path: &Path, scene: &SceneState) -> bool {
    let expected =
        u64::from(scene.width) * u64::from(scene.height) * radiance::BYTES_PER_PIXEL as u64;
    std::fs::metadata(path).is_ok_and(|m| m.len() == expected)
}

/// Seconds per sample for `scene`, measured on a discarded 8-sample delta; used to
/// project a larger capture's time when no earlier case at this size was traced.
fn probe_rate(gpu: &GpuBackend, scene: &SceneState) -> f64 {
    let start = Instant::now();
    drop(trace_delta(gpu, scene, 0, SAMPLE_COUNTS[0]));
    start.elapsed().as_secs_f64() / f64::from(SAMPLE_COUNTS[0])
}

/// Entry point: `capture_frame_payloads <output-dir> [max-capture-secs]`.
fn main() -> Result<(), Box<dyn Error>> {
    let out_dir = PathBuf::from(
        std::env::args()
            .nth(1)
            .ok_or("usage: capture_frame_payloads <output-dir> [max-capture-secs]")?,
    );
    let max_secs = std::env::args()
        .nth(2)
        .map_or(Ok(MAX_CAPTURE_SECS), |arg| arg.parse::<f64>())?;
    std::fs::create_dir_all(&out_dir)?;

    let gpu = GpuBackend::acquire();
    println!(
        "adapter: {}",
        gpu.adapter_label()
            .unwrap_or_else(|| "none (CPU tracer)".to_string())
    );

    let scenes = [
        ("studio", LightingPreset::RingLights),
        ("tent", LightingPreset::LightTent),
    ];
    let materials = [
        ("diamond", GemMaterial::diamond()),
        ("sapphire", GemMaterial::sapphire()),
    ];

    // Warm-up: the first dispatch compiles/uploads; keep it out of the timings.
    let _ = trace_samples_with_gpu(&gpu, &scene(scenes[0].1, &materials[0].1, 64, 64), 0, 1, 0);

    for (scene_name, preset) in scenes {
        for (material_name, material) in &materials {
            for (width, height) in SIZES {
                let state = scene(preset, material, width, height);
                let mut secs_per_sample = 0.0_f64;
                for samples in SAMPLE_COUNTS {
                    let name =
                        format!("{scene_name}-{material_name}-{width}x{height}-spp{samples}.xyz");
                    let path = out_dir.join(&name);
                    if is_complete(&path, &state) {
                        println!("{name}: already captured, kept");
                        continue;
                    }
                    if secs_per_sample == 0.0 && samples > SAMPLE_COUNTS[0] {
                        secs_per_sample = probe_rate(&gpu, &state);
                    }
                    let projected = secs_per_sample * f64::from(samples);
                    if projected > max_secs {
                        println!("{name}: SKIPPED (projected {projected:.0} s)");
                        continue;
                    }
                    let secs = capture_one(&gpu, &state, samples, &path)?;
                    secs_per_sample = secs / f64::from(samples);
                    println!("{name}: {secs:.2} s");
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The sub-batches are the emitter's: a cold ramp starts with one sample, grows at
    /// most four-fold a step toward the 100 ms target (here 1 ms a sample, so toward 100
    /// samples, past the old fixed step of 64), and always covers the delta exactly.
    #[test]
    fn the_capture_sizes_its_sub_batches_with_the_emitters_ramp() {
        let mut first_samples = Vec::new();
        let sizes = run_subbatches(512, |first, n| {
            first_samples.push((first, n));
            Duration::from_millis(u64::from(n))
        });
        assert_eq!(sizes.iter().sum::<u32>(), 512);
        assert_eq!(sizes[0], 1, "a cold ramp starts at one sample");
        assert!(
            sizes.windows(2).all(|w| w[1] <= w[0] * 4),
            "growth is at most 4x a step: {sizes:?}"
        );
        assert!(sizes.iter().any(|&n| n > 64), "{sizes:?}");
        let mut next = 0;
        for (first, n) in first_samples {
            assert_eq!(first, next, "each sub-batch starts where the last ended");
            next += n;
        }
    }

    /// No sub-batch is larger than the emitter's ceiling of 2048 samples, however
    /// fast the tracer is.
    #[test]
    fn a_sub_batch_is_never_larger_than_the_emitters_ceiling() {
        let sizes = run_subbatches(10_000, |_, _| Duration::ZERO);
        assert_eq!(sizes.iter().sum::<u32>(), 10_000);
        assert_eq!(sizes.iter().copied().max(), Some(2048), "{sizes:?}");
    }

    /// The doc comment names the file where the emitter makes the `as_bytes` call
    /// and the sizing constants it quotes; both facts are read from the code here.
    #[test]
    fn the_doc_comments_agree_with_the_emitter() {
        let accum = include_str!("../src/stream_emit/emitter/accum.rs");
        assert!(
            accum.contains("as_bytes"),
            "the emitter no longer calls as_bytes in accum.rs"
        );
        let sizing = include_str!("../src/stream_emit/sizing.rs");
        assert!(sizing.contains("Duration::from_millis(100)"));
        assert!(sizing.contains("MAX_SUBBATCH: u32 = 2048"));
        let source = include_str!("capture_frame_payloads.rs");
        let docs = source.split("#[cfg(test)]").next().unwrap_or_default();
        assert!(docs.contains("src/stream_emit/emitter/accum.rs"));
        assert!(docs.contains("at most 2048 samples"));
        assert!(!docs.contains("emitter::emit"), "the stale pointer is back");
    }
}
