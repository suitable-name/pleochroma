//! Tests of the `render` and `tilt-video` commands. The fixtures every group shares are here;
//! the groups are in `tests/`.

use super::checks::{GPU_CONVERGENCE_UNUSED, gpu_convergence_hindered};
use super::*;
use crate::{
    outcome::{EXIT_OK, EXIT_USAGE},
    run_command_line, testing,
};
use pleochroma::{
    geometry::cuts::StandardGemCuts,
    optics::{inclusions::spec::InclusionSpec, materials::GemMaterial, raytracer::LightingPreset},
    renderer::accel::RenderAccel,
};
use pleochroma_net::{SceneState, scene::SceneEnvironment};
use pleochroma_render_jobs::{
    ComputeChoice, JobColorSpace, JobProgress, JobSink, JobStage, StillJob, TiltVideoJob,
    TransferChoice,
    job::{DesignInfo, JobCompute, OverlaySelection},
};

mod adaptive;
mod notes;
mod overrides;
mod raw;
mod runs;

/// The note is owed when a remote worker, the processor, snapshots or a kept path cache keep the
/// sums off the graphics card.
#[test]
fn the_convergence_note_comes_when_a_pass_leaves_the_graphics_card() {
    assert!(!gpu_convergence_hindered(false, false, false));
    for [remote_lane, cpu_only, sums_wanted] in [
        [false, false, true],
        [false, true, false],
        [false, true, true],
        [true, false, false],
        [true, false, true],
        [true, true, false],
        [true, true, true],
    ] {
        assert!(
            gpu_convergence_hindered(remote_lane, cpu_only, sums_wanted),
            "remote {remote_lane}, processor {cpu_only}, sums wanted {sums_wanted}"
        );
    }
    assert!(GPU_CONVERGENCE_UNUSED.starts_with("--gpu-convergence is not used: "));
    for flag in ["--progress-raw", "--persist-cache"] {
        assert!(GPU_CONVERGENCE_UNUSED.contains(flag), "{flag}");
    }

    #[cfg(feature = "adaptive-sampling")]
    {
        let folder = folder("render-job-convergence-note");
        let job = write_job(&folder, &job_with(&folder.join("out.png"), still_of(64)));
        let notes = |extra: &[&str]| {
            let mut words = vec!["render", job.as_str(), "--local", "cpu", "--adaptive"];
            words.extend_from_slice(extra);
            let outcome = run_words(&words);
            assert_eq!(outcome.exit, EXIT_OK, "{}", outcome.stderr);
            outcome.stderr.matches(GPU_CONVERGENCE_UNUSED).count()
        };
        assert_eq!(notes(&["--gpu-convergence"]), 1);
        assert_eq!(notes(&[]), 0);
    }
}

#[test]
fn a_ray_traced_job_is_refused_with_one_sentence_wherever_it_is_found() {
    use crate::args::engine_refusals;

    let path_traced = job_with(Path::new("out.png"), still_of(64));
    let mut ray_traced = path_traced.clone();
    ray_traced.engine.engine = pleochroma::renderer::engine::RenderEngine::RayTraced;
    let parser_refusal = |flags: &[&str]| {
        let words: Vec<String> = ["render", "a.job.json"]
            .iter()
            .chain(flags)
            .chain(&["--engine", "ray"])
            .map(|word| (*word).to_string())
            .collect();
        crate::args::parse(&words).expect_err("the parser refuses it")
    };
    let args_of = |flags: &[&str]| {
        let mut words = vec!["render", "a.job.json"];
        words.extend_from_slice(flags);
        render_args_of(&words)
    };

    let cache = args_of(&["--path-cache"]);
    let by_job = check_path_cache(&cache, &ray_traced).expect_err("the job is refused");
    assert_eq!(by_job.message, engine_refusals::PATH_CACHE);
    assert_eq!(parser_refusal(&["--path-cache"]), engine_refusals::PATH_CACHE);
    assert_eq!(
        engine_refusals::PATH_CACHE,
        "--path-cache is for the Path-Traced renderer: the Ray-Traced one has no light paths \
         to cache"
    );
    assert!(check_path_cache(&cache, &path_traced).is_ok());

    let tables = args_of(&["--optics-tables"]);
    let by_job = check_optics_tables(&tables, &ray_traced).expect_err("the job is refused");
    assert_eq!(by_job.message, engine_refusals::OPTICS_TABLES);
    assert_eq!(
        parser_refusal(&["--optics-tables"]),
        engine_refusals::OPTICS_TABLES
    );
    assert_eq!(
        engine_refusals::OPTICS_TABLES,
        "--optics-tables is for the Path-Traced renderer: the Ray-Traced one does not use \
         the tables"
    );
    assert!(check_optics_tables(&tables, &path_traced).is_ok());

    #[cfg(feature = "adaptive-sampling")]
    {
        let adaptive = args_of(&["--adaptive"]);
        let by_job = super::checks::adaptive_settings(
            &adaptive,
            &ray_traced,
            Estimator::ExitCollection,
        )
        .expect_err("the job is refused");
        assert_eq!(by_job.message, engine_refusals::ADAPTIVE);
        assert_eq!(parser_refusal(&["--adaptive"]), engine_refusals::ADAPTIVE);
    }
}

/// The smallest scene a job accepts: a round brilliant, 16 by 16, four bounces.
fn tiny_scene() -> SceneState {
    SceneState {
        engine: pleochroma::renderer::engine::EngineSpec::default(),
        width: 16,
        height: 16,
        yaw: 0.4,
        camera_roll: 0.0,
        stone_shadow: false,
        tray_reflection: 0.0,
        hdr_orientation: pleochroma::renderer::env_map::HdrOrientation::default(),
        pitch: 0.3,
        distance: 3.0,
        light_yaw: 0.85,
        light_pitch: 0.95,
        exposure: 1.0,
        max_bounces: 4,
        lighting_preset: LightingPreset::Daylight,
        material: GemMaterial::diamond(),
        planes: StandardGemCuts::standard_round_brilliant(),
        girdle_frosted: false,
        backdrop: 0.0,
        environment: SceneEnvironment::Studio,
        surface_glare: 1.0,
        tools: Vec::new(),
        fluorescence: pleochroma::optics::fluorescence::Fluorescence::default(),
        head_shadow_deg: 16.0,
        frosted_planes: Vec::new(),
        effects: pleochroma_net::scene::effects::SceneEffects::default(),
        // Branching, unlike the apps' exit collection: a plain run changes the estimator,
        // which the executor puts in the token.
        estimator: Estimator::Branching,
        camera_pan: [0.0, 0.0],
        stone_pose: [0.0, 0.0, 0.0],
    }
}

fn job_with(output: &Path, kind: JobKind) -> RenderJobFile {
    RenderJobFile {
        zoning: None,
        engine: pleochroma::renderer::engine::EngineSpec::default(),
        optical_diagnostics: None,
        format: 1,
        token: "9f2c4a7d1e0b48c3a65d2f71c8e4b903".to_string(),
        label: "Test job".to_string(),
        created_at: 1_791_302_580,
        design: DesignInfo::default(),
        scene: tiny_scene(),
        scene_backdrop_model: pleochroma_render_jobs::job::BACKDROP_MODEL_TRAY,
        hdr: None,
        compute: JobCompute {
            target: ComputeChoice::Local,
            transfer: TransferChoice::FullData,
            contribute_local: false,
        },
        output: output.to_string_lossy().into_owned(),
        kind,
    }
}

fn still_kind() -> JobKind {
    JobKind::Still(StillJob {
        samples_per_pixel: 2,
        color_space: JobColorSpace::Srgb,
        preset_label: String::new(),
        accel: RenderAccel::default(),
    })
}

fn video_kind() -> JobKind {
    JobKind::TiltVideo(TiltVideoJob {
        axis_index: 0,
        more_axes: Vec::new(),
        start_deg: 0.0,
        end_deg: 1.0,
        step_deg: 1.0,
        total_frames: 2,
        fps: 2,
        samples_per_pixel: 1,
        color_space: JobColorSpace::Srgb,
        overlay: OverlaySelection::default(),
        curves: None,
        more_curves: Vec::new(),
        curves_model: pleochroma_render_jobs::job::TILT_CURVES_FIGURE_MODEL,
        keep_frames: true,
        video_name: "tiny tilt".to_string(),
        accel: RenderAccel::default(),
        keep_path_cache: false,
    })
}

/// A still of `samples_per_pixel`.
fn still_of(samples_per_pixel: u32) -> JobKind {
    JobKind::Still(StillJob {
        samples_per_pixel,
        color_space: JobColorSpace::Srgb,
        preset_label: String::new(),
        accel: RenderAccel::default(),
    })
}

/// The job `load_job` reads.
fn load_plain_job(args: &RenderJobArgs) -> Result<RenderJobFile, CliError> {
    load_job(args).map(|(job, _)| job)
}

/// A fresh, empty folder for one test.
fn folder(name: &str) -> PathBuf {
    let folder = testing::temp_path(name);
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).expect("the test folder can be made");
    folder
}

fn write_job(folder: &Path, job: &RenderJobFile) -> String {
    let path = folder.join("tiny.job.json");
    // A writer stamps the format its content needs; a test that changed the content of the
    // fixture is written as a writer would write it.
    let mut job = job.clone();
    job.format = pleochroma_render_jobs::job::format_for(&job);
    std::fs::write(&path, codec::to_text(&job).expect("the job encodes"))
        .expect("the job file can be written");
    path.to_string_lossy().into_owned()
}

fn run_words(parts: &[&str]) -> crate::Outcome {
    let args: Vec<String> = parts.iter().map(|part| (*part).to_string()).collect();
    run_command_line(&args)
}

/// The `render` command line `words`, parsed.
fn render_args_of(words: &[&str]) -> RenderJobArgs {
    let words: Vec<String> = words.iter().map(|part| (*part).to_string()).collect();
    match crate::args::parse(&words) {
        Ok(crate::args::Command::Render(args)) => args,
        other => panic!("{words:?} should parse as a render command, got {other:?}"),
    }
}

fn read_raw(path: &Path) -> crate::raw_image::RawImage {
    crate::raw_image::RawImage::from_bytes(&std::fs::read(path).expect("the raw file is on disk"))
        .expect("a PLRAW1 file")
}
