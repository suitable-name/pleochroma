//! `render` and `tilt-video`: render a job file written by the desktop app's render queue.
//!
//! The job is rendered by the very same executor the app runs
//! (`pleochroma_cut::gui::render_jobs::headless::run_job`), so a picture made from a script
//! is the one the app would have made, and a coordinator is used through the app's own
//! client. These two commands are the exception to "a command never prints or writes": they
//! write the picture or the frames themselves, and stream their progress to the writer they
//! are given (standard error for [`crate::run`], a buffer for [`crate::run_command_line`]).
//!
//! # Output
//!
//! Standard output is one line: the path written (the PNG; the MP4 or GIF; or the frame
//! folder when no video could be made). The rest goes through the progress writer:
//!
//! | Where | What |
//! |---|---|
//! | terminal | one line rewritten in place, and a line feed at the end |
//! | not a terminal | progress lines, as described below |
//! | always | `note: ...` lines, each distinct note once |
//!
//! Outside a terminal, a still prints a line each time the percentage crosses a multiple of 10,
//! and at least one a minute while an estimate exists; a video prints a line per finished frame.
//!
//! `--quiet` turns the progress lines off, never the notes.
//!
//! # Benchmark outputs
//!
//! `--raw-out` writes the finished linear image (the mean CIE XYZ of every pixel before the
//! tone map, and its sample count) as a `PLRAW1` file; `--progress-raw` also writes snapshots
//! at every power of two from 16 samples per pixel on; `--sample-offset` starts the render at
//! another absolute sample index, so a second render is independent of the first. None of them
//! changes the picture: without the flags a render is what it always was.
//!
//! # Adaptive sampling (a build with the `adaptive-sampling` feature)
//!
//! In a build with the optional `adaptive-sampling` feature, `--adaptive` (and `--target-noise`,
//! `--min-spp` and `--noise-metric`, each of which implies it) turns the job's samples per pixel
//! into a cap: a tile of 16 x 16 pixels stops once it is clean enough, so the picture needs fewer
//! samples. The settings are `AdaptiveSettings::provisional` for the job's sample count with the
//! flags laid over them. The render needs the Path-Traced engine; a coordinator with the feature
//! takes a share of the tiles. It says how many samples it saved in a note. It makes another
//! picture, so a tilt video's frames get a token of their own, like the flags below. Without the
//! feature the flags do not exist, and
//! a job's own `accel.adaptive` renders at the job's samples per pixel, without adaptive
//! sampling, with the note "Adaptive sampling off: this build has no adaptive sampling.".
//!
//! # Path cache
//!
//! `--path-cache` shades the stone from a cache of its light paths (guide section 8): the paths
//! are worked out once per pixel and every sample only looks the light up. The cache is used
//! only when it is kept (`placement::ONE_SHOT_NOTE` says so otherwise). `--persist-cache`
//! (which implies it) keeps the cache under `--cache-dir` (default: the app's `render_cache`
//! folder) so that a later render of the same view loads it. The flags win over the job's own
//! `accel.path_cache`; without them the job's setting applies (a tilt video persists only when
//! the job says `keep_path_cache`). A stone the cache cannot serve renders as without it and a
//! note says why. The picture is statistically the same, so the token and the frame folder do not
//! change.
//!
//! # Optics tables
//!
//! `--optics-tables` sets the process default of the optics lookup tables
//! (`pleochroma::optics::tables::set_default_optics_tables`) before the first frame is prepared,
//! and puts the previous default back afterwards. The processor reads the Fresnel amplitudes and
//! the absorption exponential from the tables, and the graphics card compiles the table variant
//! of its kernels, so a hybrid render uses them on both engines. A coordinator renders without
//! the tables (the job format carries no switch for it), and a note says so. The tables are
//! accurate to about 2e-5, not bit for bit, so the flag gives a tilt video a token of its own.
//!
//! # Estimator
//!
//! A run renders with exit collection, the estimator of the apps (`Estimator::APP_DEFAULT`),
//! which follows every light path to all its exits. The estimator is the process default
//! (`pleochroma::optics::raytracer::set_default_estimator`) from before the first frame is
//! prepared until the run ends. `--path-cache` and `--persist-cache` need the branching
//! estimator, the coin-flip one: they make that run branching, and one note says so. The processor tracer and this computer's GPU both implement exit
//! collection, and a coordinator renders with the estimator the scene carries, so the run
//! works with every `--local` and `--compute` choice. A stone with concave cuts or a ground or
//! rough surface renders with branching on every engine, so a frame shared between the
//! processor and the GPU never mixes the two estimators. Under exit collection the executor
//! turns off a job's own path cache, with a note. In a build with the
//! `adaptive-sampling` feature, `--adaptive` with no `--min-spp` starts from a minimum of 64
//! samples per pixel instead of 512 whenever the run renders with exit collection (rounded down
//! to a multiple of the pass size, and at most the samples per pixel), because the error of exit
//! collection is concentrated in few pixels. When the run's estimator differs from the one the
//! job file recorded, the executor gives the job a token of its own
//! (`changed_token(token, "estimator=<word>")`), so a tilt video never mixes frames made with
//! the two: the folder of the other estimator is refused, and `--restart` renders them again.
//! The process-wide settings (the estimator, the highlight rule and the optics tables) are set
//! while one lock is held, so two renders in one process never see each other's.
//!
//! # Changing the picture
//!
//! `--material NAME` renders the job's stone in another built-in material, at the job's girdle
//! width; `--color-variant KEY` renders the job's material (after `--material`, the new one) in
//! one of its built-in color variants, at the job's girdle width; `--color-pattern NAME` renders
//! the stone in one of its material's typical color patterns. `--highlights whiten` shows
//! over-bright colors with `pleochroma::color::HighlightRule::Whiten` instead of the default
//! rule (process-wide while the job runs); `--stone-shadow on|off` sets the job's Stone Shadow
//! (format 3 with it); `--tray-reflection PERCENT` sets the job's Tray Reflection (format 4 with
//! it, 5 with color zones, 6 with a turned HDR map); `--stone-pose TILT,TURN[,SPIN]` stands the
//! stone on the tray in that pose (format 8); `--meter` reads the job's exposure as the
//! compensation on top of the rig's light meter, as the app meters its live view. Each one gives
//! the job a token of its own, so a tilt video never mixes frames made with and without it.

mod checks;
mod overrides;
mod raw_sink;
mod sink;

use crate::{
    args::{Exposure, JobCommandKind, RenderJobArgs},
    outcome::{CliError, CommandResult, EXIT_DESIGN, EXIT_IO, EXIT_RENDER, Outcome},
};
#[cfg(feature = "adaptive-sampling")]
use checks::{GPU_CONVERGENCE_UNUSED, adaptive_settings, gpu_convergence_hindered};
use checks::{
    check_benchmark_outputs, check_highlights_reach_the_picture, check_optics_tables,
    check_path_cache,
};
use overrides::{apply_color_pattern, apply_color_variant, apply_material, apply_meter};
#[cfg(feature = "adaptive-sampling")]
use pleochroma::renderer::adaptive::{AdaptiveSettings, NoiseMetric};
use pleochroma::{
    color::{HighlightRule, highlight_rule, set_highlight_rule},
    optics::{
        raytracer::{Estimator, default_estimator, set_default_estimator},
        tables::{OpticsTables, default_optics_tables, set_default_optics_tables},
    },
    renderer::{
        gpu_backend::compile_hint,
        whitted::{approximation_notice, approximations},
    },
};
use pleochroma_cut::gui::render_jobs::headless::{
    HeadlessOptions, RawTapSink, RemoteEndpoint, RenderTaps, changed_token, gpu_compiled_in,
    run_job,
};
use pleochroma_render_jobs::{
    ComputeChoice, FailureKind, JobKind, JobOutcome, LocalEngines, RenderJobFile, codec,
};
use raw_sink::{RawFileSink, RawTarget};
use sink::StreamSink;
use std::{
    io::Write,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError, atomic::AtomicBool},
};

/// Held for a whole render: the process-wide settings a render reads (the stone estimator, the
/// highlight rule, the optics tables) are set and put back under it, so two renders in one
/// process (the tests run in parallel) never see each other's.
static PROCESS_SETTINGS: Mutex<()> = Mutex::new(());

/// Refuses a job file of the other kind, naming the command that runs it.
fn check_kind(kind: JobCommandKind, job: &RenderJobFile) -> Result<(), CliError> {
    match (kind, &job.kind) {
        (JobCommandKind::Render, JobKind::TiltVideo(_)) => Err(CliError::usage(
            "This job file holds a tilt video; run it with: pleochroma-cli tilt-video FILE",
        )),
        (JobCommandKind::TiltVideo, JobKind::Still(_)) => Err(CliError::usage(
            "This job file holds a still picture; run it with: pleochroma-cli render FILE",
        )),
        _ => Ok(()),
    }
}

/// The folder of the job file: relative paths in the job resolve against it.
fn job_folder(job: &Path) -> PathBuf {
    job.parent()
        .filter(|folder| !folder.as_os_str().is_empty())
        .map_or_else(|| PathBuf::from("."), Path::to_path_buf)
}

/// The note of a run whose cache flags made it branching.
const IMPLIED_BRANCHING_NOTE: &str = "Estimator: branching for this run (the path cache needs it).";

/// Whether the cache flags make the run branching.
const fn flags_imply_branching(args: &RenderJobArgs) -> bool {
    args.path_cache.enabled
}

/// The estimator of this run: branching when `--path-cache` or `--persist-cache` is given (see
/// [`flags_imply_branching`]), otherwise the apps' estimator, exit collection.
const fn effective_estimator(args: &RenderJobArgs) -> Estimator {
    if flags_imply_branching(args) {
        Estimator::Branching
    } else {
        Estimator::APP_DEFAULT
    }
}

/// The notes the estimator of this run owes.
///
/// That is the note that the cache flags made the run branching. A job's own path cache is the
/// executor's business: it drops it under exit collection with a note.
fn estimator_notes(args: &RenderJobArgs) -> Vec<&'static str> {
    let mut notes = Vec::new();
    if flags_imply_branching(args) {
        notes.push(IMPLIED_BRANCHING_NOTE);
    }
    notes
}

/// What adaptive sampling changes in the picture, as text for the job's token: the metric, the
/// target and the minimum.
#[cfg(feature = "adaptive-sampling")]
fn adaptive_change(settings: &AdaptiveSettings) -> String {
    let metric = match settings.metric {
        NoiseMetric::RelativeLstar => "relative",
        NoiseMetric::AbsoluteDeltaE => "absolute",
    };
    format!(
        "adaptive={metric}:{}:{}:grow8",
        settings.target_noise, settings.min_spp
    )
}

/// The sink for `--raw-out` and `--progress-raw`, with its folders made now so that a bad path
/// fails before the render and not after it; `None` when neither flag was given.
fn make_raw_sink(args: &RenderJobArgs) -> Result<Option<Arc<RawFileSink>>, CliError> {
    if args.raw_out.is_none() && args.progress_raw.is_none() {
        return Ok(None);
    }
    let target = args.raw_out.clone().map(|path| match args.kind {
        JobCommandKind::Render => RawTarget::File(path),
        JobCommandKind::TiltVideo => RawTarget::Folder(path),
    });
    let own_folder = match &target {
        Some(RawTarget::File(file)) => file.parent().filter(|p| !p.as_os_str().is_empty()),
        Some(RawTarget::Folder(folder)) => Some(folder.as_path()),
        None => None,
    };
    for folder in own_folder.into_iter().chain(args.progress_raw.as_deref()) {
        std::fs::create_dir_all(folder)
            .map_err(|e| CliError::io(format!("cannot create {}: {e}", folder.display())))?;
    }
    Ok(Some(Arc::new(RawFileSink::new(
        target,
        args.progress_raw.clone(),
    ))))
}

/// What the command line changes in the picture, as text: empty when the job renders as it was
/// frozen. The estimator is not part of it: the executor gives the job its estimator's token.
fn command_line_changes(args: &RenderJobArgs) -> String {
    let mut changes = Vec::new();
    if let Some(name) = &args.material {
        changes.push(format!("material={}", name.trim().to_ascii_lowercase()));
    }
    if let Some(key) = &args.color_variant {
        changes.push(format!("color-variant={}", key.trim().to_ascii_lowercase()));
    }
    if let Some(label) = &args.color_pattern {
        changes.push(format!(
            "color-pattern={}",
            label.trim().to_ascii_lowercase()
        ));
    }
    if args.highlights != HighlightRule::default() {
        changes.push(format!("highlights={}", args.highlights.cli_word()));
    }
    if let Some(enabled) = args.stone_shadow {
        changes.push(format!("stone-shadow={enabled}"));
    }
    if let Some(reflection) = args.tray_reflection {
        changes.push(format!("tray-reflection={reflection}"));
    }
    if let Some([tilt, turn, spin]) = args.stone_pose {
        changes.push(format!("stone-pose={tilt},{turn},{spin}"));
    }
    if args.exposure == Exposure::Metered {
        changes.push("meter".to_string());
    }
    if args.optics_tables == OpticsTables::On {
        changes.push("optics-tables".to_string());
    }
    changes.join(";")
}

/// The exit code a failed run ends the process with.
const fn failure_code(kind: FailureKind) -> i32 {
    match kind {
        FailureKind::Input => EXIT_DESIGN,
        FailureKind::Output => EXIT_IO,
        FailureKind::Render => EXIT_RENDER,
    }
}

/// The log filter `--verbose` uses when `RUST_LOG` is not set: warnings, the GPU backend's decline
/// reasons, the adaptive passes and the CPU+GPU split of every batch.
#[cfg(feature = "adaptive-sampling")]
const VERBOSE_FILTER: &str = "warn,pleochroma::renderer::gpu_backend=debug,pleochroma::adaptive=debug,pleochroma::hybrid=debug";

/// The log filter `--verbose` uses when `RUST_LOG` is not set: warnings, the GPU backend's decline
/// reasons and the CPU+GPU split of every batch.
#[cfg(not(feature = "adaptive-sampling"))]
const VERBOSE_FILTER: &str =
    "warn,pleochroma::renderer::gpu_backend=debug,pleochroma::hybrid=debug";

/// Installs the `--verbose` subscriber: log lines to standard error, filtered by `RUST_LOG` or
/// [`VERBOSE_FILTER`]. A subscriber that is already installed stays (the call is then a no-op).
fn install_verbose_logging() {
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new(VERBOSE_FILTER));
    // An error only means another subscriber is already installed.
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .try_init();
}

/// Renders the job file `args.job`, streaming progress to `progress`.
///
/// `terminal` says `progress` is a terminal, which rewrites one line instead of printing a
/// line per step.
///
/// # Errors
///
/// - [`CliError::io`] when the job file cannot be read;
/// - [`CliError::design`] when it is not a usable job file, or a `--color-variant` cannot be
///   sized for its stone;
/// - [`CliError::usage`] when it holds the other kind of job, its material has no such
///   `--color-variant`, `--highlights` would not reach a finished remote picture, or
///   `--raw-out`, `--progress-raw` or `--sample-offset` cannot be honored (a finished remote
///   picture, a remote share with `--progress-raw`, the Ray-Traced renderer with an offset), or
///   the adaptive-sampling flags (a build with that feature) cannot (the Ray-Traced renderer, a
///   value that breaks a rule of the settings);
/// - [`CliError::io`] when a raw folder cannot be made before the render, or a raw file cannot
///   be written during it (reported once the picture is done);
/// - a [`EXIT_RENDER`] error when the render was stopped, and the exit code of the failure
///   (`EXIT_DESIGN`, `EXIT_IO` or `EXIT_RENDER`) when it failed.
pub fn run(args: &RenderJobArgs, progress: &mut dyn Write, terminal: bool) -> CommandResult {
    if args.verbose {
        install_verbose_logging();
    }
    let (mut job, switched_off) = load_job(args)?;
    let mut notes: Vec<String> = Vec::new();
    notes.extend(switched_off);
    let estimator = effective_estimator(args);
    let remote = match (&args.remote, &args.cert_dir) {
        (Some(address), Some(cert_dir)) => Some(RemoteEndpoint {
            address: address.clone(),
            cert_dir: cert_dir.clone(),
        }),
        _ => None,
    };
    check_highlights_reach_the_picture(args, &job, remote.is_some())?;
    check_benchmark_outputs(args, &job, remote.is_some())?;
    #[cfg(feature = "adaptive-sampling")]
    let adaptive = adaptive_settings(args, &job, estimator)?;
    check_path_cache(args, &job)?;
    check_optics_tables(args, &job)?;
    notes.extend(estimator_notes(args).into_iter().map(str::to_owned));
    notes.extend(ray_note(&job));
    let raw_sink = make_raw_sink(args)?;
    let changes = command_line_changes(args);
    #[cfg(feature = "adaptive-sampling")]
    let mut changes = changes;
    #[cfg(feature = "adaptive-sampling")]
    if let (true, Some(settings)) = (args.adaptive.enabled, &adaptive) {
        // Another picture: a tilt video never mixes frames made with and without it. Settings
        // that come from the job file itself are part of the job's own token already.
        if !changes.is_empty() {
            changes.push(';');
        }
        changes.push_str(&adaptive_change(settings));
    }
    if !changes.is_empty() {
        job.token = changed_token(&job.token, &changes);
    }
    // Opt in; meaningful only for an adaptive render. It does not change the job token: it is
    // the same picture, measured on the GPU, and a render without it is byte-identical.
    #[cfg(feature = "adaptive-sampling")]
    let gpu_convergence = args.adaptive.gpu_convergence && adaptive.is_some();
    #[cfg(feature = "adaptive-sampling")]
    if gpu_convergence {
        let compute = args.compute.unwrap_or(job.compute.target);
        let remote_lane = remote.is_some() && compute != ComputeChoice::Local;
        let cpu_only = args.local == LocalEngines::Cpu;
        // Without `--persist-cache` no cache is used: a cache that is not kept is left off, and a
        // job's own needs the branching estimator.
        let sums_wanted = args.progress_raw.is_some() || args.path_cache.persist;
        if gpu_convergence_hindered(remote_lane, cpu_only, sums_wanted) {
            notes.push(GPU_CONVERGENCE_UNUSED.to_owned());
        }
    }
    let options = HeadlessOptions {
        local: args.local,
        remote,
        compute: args.compute,
        transfer: args.transfer,
        contribute_local: args.contribute_local.then_some(true),
        output: args.out.clone(),
        restart_frames: args.restart,
        taps: RenderTaps {
            sample_offset: args.sample_offset,
            sink: raw_sink
                .as_ref()
                .map(|sink| -> Arc<dyn RawTapSink> { Arc::<RawFileSink>::clone(sink) }),
            snapshots: args.progress_raw.is_some(),
            frame_name: None,
            #[cfg(feature = "adaptive-sampling")]
            adaptive,
            // Without the `adaptive-sampling` feature there are no flags; a job's own
            // `accel.adaptive` renders without adaptive sampling, with a note (the app's
            // executor).
            #[cfg(not(feature = "adaptive-sampling"))]
            adaptive: None,
            #[cfg(feature = "adaptive-sampling")]
            gpu_convergence,
            #[cfg(not(feature = "adaptive-sampling"))]
            gpu_convergence: false,
            // The flags win; without them the job's own `accel.path_cache` applies (the render
            // queue's executor fills it in). A kept cache does not change the picture's token:
            // it is the same picture, shaded from cached paths.
            path_cache: args.path_cache.settings(),
            cache_dir: args.path_cache.cache_dir.clone(),
            cache_disk_limit_bytes: None,
            cache_memory_cap_bytes: None,
        },
    };
    let ended =
        run_with_process_settings(args, estimator, &job, &options, &notes, progress, terminal);
    report_outcome(ended, raw_sink.as_deref())
}

/// The one-sentence notice of what the Ray-Traced engine leaves out of `job`'s scene; `None` for
/// the Path-Traced engine or when nothing is left out.
///
/// It reads the traced material (the effects applied) and the requested surface scene, as every
/// front end does.
fn ray_note(job: &RenderJobFile) -> Option<String> {
    if !job.engine.is_ray() {
        return None;
    }
    let words = job.scene.effects.surfaces();
    let traced = job.scene.traced_material();
    approximation_notice(&approximations(
        &traced,
        &job.scene.effects.surface_scene(&words),
    ))
}

/// Reads the job file `args.job` and lays the command line's changes over it: the renderer, the
/// material, the color variant and pattern, the metered exposure, the stone shadow and the tray
/// reflection (which recompute the job's format and refuse a light with no backdrop) and the stone
/// pose (format 8). Another material or color makes the curves of a video's overlay stale, so the
/// run measures them for the new stone.
///
/// The second value is the note for a stored tray option the job's lighting does not take and
/// that the job is therefore rendered without.
fn load_job(args: &RenderJobArgs) -> Result<(RenderJobFile, Option<String>), CliError> {
    let text = std::fs::read_to_string(&args.job)
        .map_err(|e| CliError::io(format!("cannot read {}: {e}", args.job.display())))?;
    let (mut job, read) =
        codec::from_text_with_notes(&text).map_err(|e| CliError::design(e.to_string()))?;
    if let Some(engine) = args.engine {
        job.engine.engine = engine;
        job.format = pleochroma_render_jobs::job::format_for(&job);
        job.scene.engine = job.engine;
        if job.engine.is_ray() {
            job.set_samples_per_pixel(job.engine.target_samples(1));
            if job.optical_diagnostics.is_some() {
                return Err(CliError::design(
                    "Optical diagnostics require --engine path.",
                ));
            }
        }
    }
    if let Some(enabled) = args.stone_shadow {
        job.scene.stone_shadow = enabled;
        job.format = pleochroma_render_jobs::job::format_for(&job);
        job.validate_stored()
            .map_err(|error| CliError::design(error.to_string()))?;
    }
    if let Some(reflection) = args.tray_reflection {
        job.scene.tray_reflection = reflection;
        job.format = pleochroma_render_jobs::job::format_for(&job);
        job.validate_stored()
            .map_err(|error| CliError::design(error.to_string()))?;
    }
    if let Some(pose) = args.stone_pose {
        job.scene.stone_pose = pleochroma::render_setup::StonePose::from_array(pose).to_array();
        job.format = pleochroma_render_jobs::job::format_for(&job);
        job.validate_stored()
            .map_err(|error| CliError::design(error.to_string()))?;
    }
    check_kind(args.kind, &job)?;
    let stone = (job.scene.material.clone(), job.zoning.clone());
    if let Some(name) = &args.material {
        apply_material(&mut job, name)?;
    }
    if let Some(key) = &args.color_variant {
        apply_color_variant(&mut job, key)?;
    }
    if let Some(label) = &args.color_pattern {
        apply_color_pattern(&mut job, label, args.color_variant.is_some())?;
    }
    if job.scene.material != stone.0 || job.zoning != stone.1 {
        job.outdate_curves();
    }
    if args.exposure == Exposure::Metered {
        apply_meter(&mut job);
    }
    Ok((job, tray_note(args, read)))
}

/// The note for the tray options reading the job file switched off; an option the command
/// line switches off itself is not mentioned.
fn tray_note(args: &RenderJobArgs, read: codec::ReadNotes) -> Option<String> {
    let shadow = read.shadow_dropped && args.stone_shadow != Some(false);
    let reflection =
        read.reflection_dropped && args.tray_reflection.is_none_or(|value| value > 0.0);
    let options = match (shadow, reflection) {
        (true, true) => "Stone Shadow and Tray Reflection",
        (true, false) => "Stone Shadow",
        (false, true) => "Tray Reflection",
        (false, false) => return None,
    };
    Some(format!(
        "{options} of the job file switched off: the Grading tray does not take {}.",
        if shadow && reflection { "them" } else { "it" }
    ))
}

/// Runs `job` with the process-wide settings the command line asks for in force (the stone
/// estimator `estimator` among them), and puts the previous ones back afterwards. The whole run
/// holds [`PROCESS_SETTINGS`]; a lock poisoned by a panicking render is taken over, never a
/// panic of its own.
fn run_with_process_settings(
    args: &RenderJobArgs,
    estimator: Estimator,
    job: &RenderJobFile,
    options: &HeadlessOptions,
    notes: &[String],
    progress: &mut dyn Write,
    terminal: bool,
) -> JobOutcome {
    // The rule, the optics tables and the estimator are process-wide: they are set before the
    // first frame is prepared and put back when `settings` drops, on every path.
    let settings = ProcessSettings::apply(estimator, args.highlights, args.optics_tables);
    // Ctrl+C is not trapped: a video's frames are written atomically, so the next run
    // continues from them.
    let cancel = AtomicBool::new(false);
    let samples_started = AtomicBool::new(false);
    let mut sink = StreamSink::new(progress, args.kind.word(), terminal, args.quiet)
        .with_samples_started(&samples_started);
    if args.local != LocalEngines::Cpu && !gpu_compiled_in() {
        sink.note("this build has no GPU support; rendering on the CPU.");
    }
    // A coordinator is a process of its own and renders without the optics tables.
    if args.optics_tables == OpticsTables::On
        && options.remote.is_some()
        && !matches!(options.compute, Some(ComputeChoice::Local))
    {
        sink.note(
            "--optics-tables applies to this computer only; a coordinator renders without the \
             tables.",
        );
    }
    for note in notes {
        sink.note(note);
    }
    // The line about compiling shaders goes to standard error, never with `--quiet`, and only
    // when this run can use the graphics card at all.
    let watching = !args.quiet && args.local != LocalEngines::Cpu && gpu_compiled_in();
    let ended = compile_hint::while_rendering(
        watching,
        &samples_started,
        &|line| eprintln!("{line}"),
        || run_job(job, &job_folder(&args.job), options, &cancel, &mut sink),
    );
    drop(settings);
    sink.finish();
    ended
}

/// The process-wide settings a render reads (the stone estimator, the highlight rule and the
/// optics tables), set for one render and put back when it drops, whether the render ended or
/// panicked. It holds [`PROCESS_SETTINGS`] for as long as it lives; a lock poisoned by a
/// panicking render is taken over, never a panic of its own.
struct ProcessSettings {
    previous_estimator: Estimator,
    previous_rule: HighlightRule,
    /// The tables' previous default, kept only when this render turned them on.
    previous_tables: Option<OpticsTables>,
    /// Released after the settings are put back, since fields drop after [`Drop::drop`] runs.
    _lock: MutexGuard<'static, ()>,
}

impl ProcessSettings {
    /// Takes [`PROCESS_SETTINGS`] and sets the estimator, the highlight rule and, when asked for,
    /// the optics tables, remembering the previous values.
    fn apply(estimator: Estimator, rule: HighlightRule, tables: OpticsTables) -> Self {
        let lock = PROCESS_SETTINGS
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let settings = Self {
            previous_estimator: default_estimator(),
            previous_rule: highlight_rule(),
            previous_tables: (tables == OpticsTables::On).then(default_optics_tables),
            _lock: lock,
        };
        set_default_estimator(estimator);
        set_highlight_rule(rule);
        if tables == OpticsTables::On {
            set_default_optics_tables(OpticsTables::On);
        }
        settings
    }
}

impl Drop for ProcessSettings {
    fn drop(&mut self) {
        set_default_estimator(self.previous_estimator);
        set_highlight_rule(self.previous_rule);
        if let Some(tables) = self.previous_tables {
            set_default_optics_tables(tables);
        }
    }
}

/// The command's result for how the job ended, with the notes about the raw files.
fn report_outcome(ended: JobOutcome, raw_sink: Option<&RawFileSink>) -> CommandResult {
    match ended {
        JobOutcome::Done { result, note } => {
            if let Some(message) = raw_sink.and_then(RawFileSink::take_error) {
                return Err(CliError::io(message));
            }
            let mut outcome = Outcome::text(format!("{}\n", result.display()));
            if let Some(note) = note {
                outcome = outcome.with_note(&format!("note: {note}"));
            }
            if raw_sink.is_some_and(|sink| sink.files_written() == 0) {
                outcome = outcome.with_note(
                    "note: no frame was rendered by this run (they were already on disk or \
                     copied from earlier poses), so no raw file was written",
                );
            }
            Ok(outcome.with_note(&format!("wrote {}", result.display())))
        }
        JobOutcome::Stopped { .. } => Err(CliError {
            code: EXIT_RENDER,
            message: "the render was stopped".to_string(),
        }),
        JobOutcome::Failed { kind, message, .. } => Err(CliError {
            code: failure_code(kind),
            message,
        }),
    }
}

#[cfg(test)]
mod tests;
