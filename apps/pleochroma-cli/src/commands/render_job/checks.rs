//! The refusals of flags a run cannot honor, made before anything renders.

use crate::{
    args::{JobCommandKind, RenderJobArgs, engine_refusals},
    outcome::CliError,
};
use pleochroma::{color::HighlightRule, optics::tables::OpticsTables};
#[cfg(feature = "adaptive-sampling")]
use pleochroma::{optics::raytracer::Estimator, renderer::adaptive::AdaptiveSettings};
use pleochroma_render_jobs::{ComputeChoice, RenderJobFile, TransferChoice};

/// Refuses a `--highlights` other than the default when the picture would come back finished
/// from the coordinator, which tone-maps it under its own (the default) rule.
pub(super) fn check_highlights_reach_the_picture(
    args: &RenderJobArgs,
    job: &RenderJobFile,
    has_remote: bool,
) -> Result<(), CliError> {
    let compute = args.compute.unwrap_or(job.compute.target);
    let transfer = args.transfer.unwrap_or(job.compute.transfer);
    if args.highlights != HighlightRule::default()
        && has_remote
        && compute != ComputeChoice::Local
        && transfer == TransferChoice::FinalPicture
    {
        return Err(CliError::usage(format!(
            "--highlights {} needs the raw sample data here: a finished picture from the \
             coordinator is tone-mapped there under its own rule; add --transfer full",
            args.highlights.cli_word()
        )));
    }
    Ok(())
}

/// Refuses `--raw-out`, `--progress-raw` and `--sample-offset` where the render cannot deliver
/// them, rather than ignoring them:
///
/// - a finished picture from a coordinator (`--transfer final`) is tone-mapped there and
///   rendered from sample 0, so none of the three can apply to it;
/// - `--progress-raw` snapshots this computer's own accumulation while it builds up, which a
///   coordinator's share does not pass through;
/// - the Ray-Traced renderer has no random samples to start later;
/// - the offset plus the samples per pixel must fit the sample index.
pub(super) fn check_benchmark_outputs(
    args: &RenderJobArgs,
    job: &RenderJobFile,
    has_remote: bool,
) -> Result<(), CliError> {
    let mut flags = Vec::new();
    if args.raw_out.is_some() {
        flags.push("--raw-out");
    }
    if args.progress_raw.is_some() {
        flags.push("--progress-raw");
    }
    if args.sample_offset != 0 {
        flags.push("--sample-offset");
    }
    if flags.is_empty() {
        return Ok(());
    }
    let compute = args.compute.unwrap_or(job.compute.target);
    let transfer = args.transfer.unwrap_or(job.compute.transfer);
    let remote_lane = has_remote && compute != ComputeChoice::Local;
    if remote_lane && transfer == TransferChoice::FinalPicture {
        return Err(CliError::usage(format!(
            "{} need the raw sample data here: a finished picture from the coordinator is \
             tone-mapped there and starts at sample 0; add --transfer full",
            flags.join(", ")
        )));
    }
    if args.progress_raw.is_some() && remote_lane {
        return Err(CliError::usage(
            "--progress-raw snapshots the picture while this computer builds it up and cannot \
             follow a coordinator's share: use --compute local",
        ));
    }
    if args.sample_offset != 0 && job.engine.is_ray() {
        return Err(CliError::usage(
            "--sample-offset is for the Path-Traced renderer: the taps of the Ray-Traced one are \
             a fixed set, not a random sequence to start later",
        ));
    }
    if args
        .sample_offset
        .checked_add(job.samples_per_pixel())
        .is_none()
    {
        return Err(CliError::usage(format!(
            "--sample-offset {} plus the job's {} samples per pixel passes the largest sample \
             index ({})",
            args.sample_offset,
            job.samples_per_pixel(),
            u32::MAX
        )));
    }
    if let Some(file) = &args.raw_out
        && args.kind == JobCommandKind::Render
        && file.is_dir()
    {
        return Err(CliError::usage(format!(
            "--raw-out needs a file name for \"render\", but {} is a folder",
            file.display()
        )));
    }
    Ok(())
}

/// The adaptive-sampling settings of this run.
///
/// The flags win: with `--adaptive` (or a flag that implies it) the settings are the defaults
/// for the job's samples per pixel with the flags laid over them, whatever the job holds. Without
/// them the job's own `accel.adaptive` applies, capped at the job's samples per pixel; a job
/// without it renders without adaptive sampling (`None`).
///
/// Refused rather than ignored where the render cannot honor it: the Ray-Traced engine has no
/// noise to converge. A coordinator takes a share of the tiles of every pass; the export says so
/// when it cannot.
#[cfg(feature = "adaptive-sampling")]
pub(super) fn adaptive_settings(
    args: &RenderJobArgs,
    job: &RenderJobFile,
    estimator: Estimator,
) -> Result<Option<AdaptiveSettings>, CliError> {
    let from_job = job.accel().adaptive;
    if !args.adaptive.enabled && from_job.is_none() {
        return Ok(None);
    }
    if job.engine.is_ray() {
        return Err(CliError::usage(engine_refusals::ADAPTIVE));
    }
    if args.adaptive.enabled {
        let max_spp = job.samples_per_pixel();
        let mut wanted = args.adaptive;
        if estimator == Estimator::ExitCollection && wanted.min_spp.is_none() {
            wanted.min_spp = Some(collect_min_spp(max_spp));
        }
        return wanted.settings(max_spp).map_err(CliError::usage);
    }
    let Some(stored) = from_job else {
        return Ok(None);
    };
    let settings = AdaptiveSettings {
        max_spp: job.samples_per_pixel(),
        ..stored
    };
    settings
        .validate()
        .map_err(|e| CliError::design(format!("adaptive sampling in the job: {e}")))?;
    Ok(Some(settings))
}

/// The note of a run whose `--gpu-convergence` cannot apply (see [`gpu_convergence_hindered`]).
#[cfg(any(test, feature = "adaptive-sampling"))]
pub(super) const GPU_CONVERGENCE_UNUSED: &str = "--gpu-convergence is not used: it needs every pass on this computer's graphics card, no --progress-raw and no --persist-cache.";

/// Whether some pass does not run on this computer's graphics card, or snapshots or a kept path
/// cache need the sums on the way (`sums_wanted`).
#[cfg(any(test, feature = "adaptive-sampling"))]
pub(super) const fn gpu_convergence_hindered(
    remote_lane: bool,
    cpu_only: bool,
    sums_wanted: bool,
) -> bool {
    remote_lane || cpu_only || sums_wanted
}

/// The minimum samples per pixel adaptive sampling starts from when the estimator is exit
/// collection.
#[cfg(feature = "adaptive-sampling")]
const COLLECT_MIN_SPP: u32 = 64;

/// The minimum samples per pixel for an adaptive render of `max_spp` samples with exit
/// collection: 64, rounded down to a multiple of the pass size and clamped as
/// `AdaptiveSettings::validate` requires (at least one pass, at most `max_spp`).
#[cfg(feature = "adaptive-sampling")]
pub(super) fn collect_min_spp(max_spp: u32) -> u32 {
    let pass = AdaptiveSettings::provisional(max_spp).pass_spp;
    ((COLLECT_MIN_SPP.min(max_spp) / pass) * pass).max(pass)
}

/// Refuses `--path-cache` where it cannot be honored: a Ray-Traced job (the flag may also have
/// switched the job to it with `--engine ray`, which the parser already refuses) has no light
/// paths to cache. A job file's own `accel.path_cache` on a Ray-Traced job is not an error: the
/// renderer ignores it.
pub(super) fn check_path_cache(args: &RenderJobArgs, job: &RenderJobFile) -> Result<(), CliError> {
    if args.path_cache.enabled && job.engine.is_ray() {
        return Err(CliError::usage(engine_refusals::PATH_CACHE));
    }
    Ok(())
}

/// Refuses `--optics-tables` on a Ray-Traced job, which does not use the tables. The parser
/// refuses the same for `--engine ray`; this covers a job file that is Ray-Traced itself.
pub(super) fn check_optics_tables(
    args: &RenderJobArgs,
    job: &RenderJobFile,
) -> Result<(), CliError> {
    if args.optics_tables == OpticsTables::On && job.engine.is_ray() {
        return Err(CliError::usage(engine_refusals::OPTICS_TABLES));
    }
    Ok(())
}
