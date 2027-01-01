//! The parser of `render` and `tilt-video`: one job file, the engine options and the check of
//! each of their values.

#[cfg(feature = "adaptive-sampling")]
use crate::args::types::AdaptiveArgs;
use crate::args::{
    engine_refusals,
    types::{Exposure, JobCommandKind, PathCacheArgs, RenderJobArgs},
    values::Cursor,
};
#[cfg(feature = "adaptive-sampling")]
use pleochroma::renderer::adaptive::NoiseMetric;
use pleochroma::{color::HighlightRule, optics::tables::OpticsTables};
use pleochroma_render_jobs::{ComputeChoice, LocalEngines, TransferChoice};
use std::path::PathBuf;

fn parse_local(word: &str) -> Result<LocalEngines, String> {
    LocalEngines::from_cli_word(word)
        .ok_or_else(|| format!("unknown engines {word:?} (expected cpu, gpu or cpu+gpu)"))
}

fn parse_compute(word: &str) -> Result<ComputeChoice, String> {
    ComputeChoice::from_cli_word(word)
        .ok_or_else(|| format!("unknown compute choice {word:?} (expected local, remote or both)"))
}

fn parse_transfer(word: &str) -> Result<TransferChoice, String> {
    TransferChoice::from_cli_word(word)
        .ok_or_else(|| format!("unknown transfer choice {word:?} (expected full or final)"))
}

fn parse_highlights(word: &str) -> Result<HighlightRule, String> {
    HighlightRule::from_cli_word(word)
        .ok_or_else(|| format!("unknown highlight rule {word:?} (expected whiten or keep-color)"))
}

/// The pattern `--color-pattern` names; whether the material has it is judged by the command.
fn parse_pattern_name(word: &str) -> Result<String, String> {
    let name = word.trim();
    if name.is_empty() {
        return Err("--color-pattern needs a pattern name, got an empty value".to_string());
    }
    Ok(name.to_string())
}

/// The name `--material` gives; whether it is a built-in material is judged by the command.
fn parse_material_name(word: &str) -> Result<String, String> {
    let name = word.trim();
    if name.is_empty() {
        return Err("--material needs a material name, got an empty value".to_string());
    }
    Ok(name.to_string())
}

/// The key `--color-variant` names; whether the job's material has it is judged by the command.
fn parse_variant_key(word: &str) -> Result<String, String> {
    let key = word.trim();
    if key.is_empty() {
        return Err("--color-variant needs a variant key, got an empty value".to_string());
    }
    Ok(key.to_string())
}

/// The Tray Reflection `--tray-reflection` gives, as the fraction the scene carries: a percent
/// from 0 (the matte tray) to 100 (a mirror), the unit of the app's slider.
fn parse_tray_reflection(word: &str) -> Result<f32, String> {
    let percent: f32 = word
        .trim()
        .parse()
        .map_err(|_| format!("--tray-reflection needs a percent from 0 to 100, got {word:?}"))?;
    if !(0.0..=100.0).contains(&percent) {
        return Err(format!(
            "--tray-reflection needs a percent from 0 to 100, got {word:?}"
        ));
    }
    Ok(percent / 100.0)
}

/// The Stone Pose `--stone-pose` gives: tilt and turn, or tilt, turn and spin, in degrees. Every
/// value must be a finite number; the range is applied when the pose is laid over the job.
fn parse_stone_pose(word: &str) -> Result<[f32; 3], String> {
    let refusal = || "--stone-pose takes TILT,TURN or TILT,TURN,SPIN in degrees".to_string();
    let mut values = [0.0_f32; 3];
    let mut count = 0;
    for part in word.split(',') {
        let slot = values.get_mut(count).ok_or_else(refusal)?;
        let value: f32 = part.trim().parse().map_err(|_| refusal())?;
        if !value.is_finite() {
            return Err(refusal());
        }
        *slot = value;
        count += 1;
    }
    if count < 2 {
        return Err(refusal());
    }
    Ok(values)
}

/// The renderer `--engine` names: `path` or `ray`.
fn parse_engine(word: &str) -> Result<pleochroma::renderer::engine::RenderEngine, String> {
    match word {
        "path" => Ok(pleochroma::renderer::engine::RenderEngine::PathTraced),
        "ray" => Ok(pleochroma::renderer::engine::RenderEngine::RayTraced),
        other => Err(format!(
            "unknown renderer {other:?} for --engine (expected path or ray)"
        )),
    }
}

/// The `HOST:PORT` `--remote` gives; whether a coordinator answers there is found out by the command.
fn parse_remote_address(word: &str) -> Result<String, String> {
    let address = word.trim();
    if address.is_empty() {
        return Err("--remote needs HOST:PORT, got an empty value".to_string());
    }
    Ok(address.to_string())
}

/// `render` or `tilt-video` before any flag is read: every option at its default.
fn blank_render_job(kind: JobCommandKind) -> RenderJobArgs {
    RenderJobArgs {
        stone_shadow: None,
        tray_reflection: None,
        stone_pose: None,
        engine: None,
        kind,
        job: PathBuf::new(),
        out: None,
        local: LocalEngines::default(),
        compute: None,
        transfer: None,
        remote: None,
        cert_dir: None,
        contribute_local: false,
        restart: false,
        quiet: false,
        highlights: HighlightRule::default(),
        material: None,
        color_variant: None,
        color_pattern: None,
        exposure: Exposure::AsJob,
        raw_out: None,
        progress_raw: None,
        sample_offset: 0,
        #[cfg(feature = "adaptive-sampling")]
        adaptive: AdaptiveArgs::default(),
        path_cache: PathCacheArgs::default(),
        optics_tables: OpticsTables::Off,
        verbose: false,
    }
}

/// Parses the words of `render` or `tilt-video`: one job file and the engine options.
pub(in crate::args) fn parse_render_job(
    kind: JobCommandKind,
    args: &[String],
) -> Result<RenderJobArgs, String> {
    let command = kind.word();
    let mut cursor = Cursor::new(command, args);
    let mut parsed = blank_render_job(kind);
    let mut job: Option<PathBuf> = None;
    while let Some(word) = cursor.token() {
        if word.starts_with('-') {
            apply_render_flag(kind, word, &mut cursor, &mut parsed)?;
        } else if job.is_some() {
            return Err(format!(
                "unexpected extra argument {word:?} for \"{command}\": give one job file \
                 (see --help)"
            ));
        } else {
            job = Some(PathBuf::from(word));
        }
    }
    parsed.job = job.ok_or_else(|| format!("\"{command}\" needs a job file (see --help)"))?;
    check_render_job_flags(&parsed)?;
    Ok(parsed)
}

/// Reads one flag of `render` or `tilt-video` (with its value, if it takes one) into `parsed`.
fn apply_render_flag(
    kind: JobCommandKind,
    word: &str,
    cursor: &mut Cursor<'_>,
    parsed: &mut RenderJobArgs,
) -> Result<(), String> {
    if apply_accel_flag(word, cursor, parsed)? {
        return Ok(());
    }
    let command = kind.word();
    match word {
        "--raw-out" => parsed.raw_out = Some(cursor.path("--raw-out")?),
        "--progress-raw" if kind == JobCommandKind::Render => {
            parsed.progress_raw = Some(cursor.path("--progress-raw")?);
        }
        "--progress-raw" => {
            return Err(
                "--progress-raw is for \"render\", not \"tilt-video\": a video's frames are \
                 not built up in steps (see --help)"
                    .to_string(),
            );
        }
        "--sample-offset" => {
            parsed.sample_offset = parse_sample_offset(cursor.value("--sample-offset")?)?;
        }
        "--out" if kind == JobCommandKind::Render => parsed.out = Some(cursor.path("--out")?),
        "--out" => {
            return Err(
                "--out is for \"render\"; use --out-dir with \"tilt-video\" (see --help)"
                    .to_string(),
            );
        }
        "--out-dir" if kind == JobCommandKind::TiltVideo => {
            parsed.out = Some(cursor.path("--out-dir")?);
        }
        "--restart" if kind == JobCommandKind::TiltVideo => parsed.restart = true,
        "--out-dir" | "--restart" => {
            return Err(format!(
                "{word} is for \"tilt-video\", not \"{command}\" (see --help)"
            ));
        }
        "--stone-shadow" => {
            parsed.stone_shadow = Some(match cursor.value("--stone-shadow")? {
                "on" => true,
                "off" => false,
                other => return Err(format!("--stone-shadow needs on or off, got {other:?}")),
            });
        }
        "--tray-reflection" => {
            parsed.tray_reflection =
                Some(parse_tray_reflection(cursor.value("--tray-reflection")?)?);
        }
        "--stone-pose" if kind == JobCommandKind::Render => {
            parsed.stone_pose = Some(parse_stone_pose(cursor.value("--stone-pose")?)?);
        }
        "--stone-pose" => {
            return Err(
                "--stone-pose is for \"render\", not \"tilt-video\". Tilt videos turn the stone \
                 themselves."
                    .to_string(),
            );
        }
        "--engine" => parsed.engine = Some(parse_engine(cursor.value("--engine")?)?),
        "--local" => parsed.local = parse_local(cursor.value("--local")?)?,
        "--compute" => parsed.compute = Some(parse_compute(cursor.value("--compute")?)?),
        "--transfer" => parsed.transfer = Some(parse_transfer(cursor.value("--transfer")?)?),
        "--remote" => parsed.remote = Some(parse_remote_address(cursor.value("--remote")?)?),
        "--cert-dir" => parsed.cert_dir = Some(cursor.path("--cert-dir")?),
        "--contribute-local" => parsed.contribute_local = true,
        "--quiet" => parsed.quiet = true,
        "--verbose" => parsed.verbose = true,
        "--meter" => parsed.exposure = Exposure::Metered,
        "--highlights" => parsed.highlights = parse_highlights(cursor.value("--highlights")?)?,
        "--material" => {
            parsed.material = Some(parse_material_name(cursor.value("--material")?)?);
        }
        "--color-variant" => {
            parsed.color_variant = Some(parse_variant_key(cursor.value("--color-variant")?)?);
        }
        "--color-pattern" => {
            parsed.color_pattern = Some(parse_pattern_name(cursor.value("--color-pattern")?)?);
        }
        other => {
            return Err(format!(
                "unknown flag {other:?} for \"{command}\" (see --help)"
            ));
        }
    }
    Ok(())
}

/// Reads one of the acceleration flags (the optics tables, the path cache, adaptive sampling in a
/// build with that feature) into `parsed`; `false` when `word` is not one of them.
fn apply_accel_flag(
    word: &str,
    cursor: &mut Cursor<'_>,
    parsed: &mut RenderJobArgs,
) -> Result<bool, String> {
    match word {
        "--optics-tables" => parsed.optics_tables = OpticsTables::On,
        "--path-cache" => parsed.path_cache.enabled = true,
        "--persist-cache" => {
            parsed.path_cache.enabled = true;
            parsed.path_cache.persist = true;
        }
        "--cache-dir" => parsed.path_cache.cache_dir = Some(cursor.path("--cache-dir")?),
        #[cfg(feature = "adaptive-sampling")]
        "--adaptive" => parsed.adaptive.enabled = true,
        #[cfg(feature = "adaptive-sampling")]
        "--gpu-convergence" => parsed.adaptive.gpu_convergence = true,
        #[cfg(feature = "adaptive-sampling")]
        "--target-noise" => {
            parsed.adaptive.target_noise =
                Some(parse_target_noise(cursor.value("--target-noise")?)?);
            parsed.adaptive.enabled = true;
        }
        #[cfg(feature = "adaptive-sampling")]
        "--min-spp" => {
            parsed.adaptive.min_spp = Some(parse_min_spp(cursor.value("--min-spp")?)?);
            parsed.adaptive.enabled = true;
        }
        #[cfg(feature = "adaptive-sampling")]
        "--noise-metric" => {
            parsed.adaptive.metric = Some(parse_noise_metric(cursor.value("--noise-metric")?)?);
            parsed.adaptive.enabled = true;
        }
        _ => return Ok(false),
    }
    Ok(true)
}

/// The rules that tie the flags of `render` and `tilt-video` together, checked once all are read.
fn check_render_job_flags(parsed: &RenderJobArgs) -> Result<(), String> {
    if parsed.remote.is_some() != parsed.cert_dir.is_some() {
        return Err("--remote and --cert-dir go together: give both or neither".to_string());
    }
    if matches!(
        parsed.compute,
        Some(ComputeChoice::Remote | ComputeChoice::Both)
    ) && parsed.remote.is_none()
    {
        return Err("--compute remote needs --remote and --cert-dir".to_string());
    }
    #[cfg(feature = "adaptive-sampling")]
    if parsed.adaptive.gpu_convergence && !parsed.adaptive.enabled {
        return Err(
            "--gpu-convergence moves the convergence check of --adaptive to the GPU: add \
             --adaptive (see --help)"
                .to_string(),
        );
    }
    let ray_traced = matches!(
        parsed.engine,
        Some(pleochroma::renderer::engine::RenderEngine::RayTraced)
    );
    #[cfg(feature = "adaptive-sampling")]
    if ray_traced && parsed.adaptive.enabled {
        return Err(engine_refusals::ADAPTIVE.to_string());
    }
    if ray_traced && parsed.path_cache.enabled {
        return Err(engine_refusals::PATH_CACHE.to_string());
    }
    if ray_traced && parsed.optics_tables == OpticsTables::On {
        return Err(engine_refusals::OPTICS_TABLES.to_string());
    }
    Ok(())
}

/// The error `--target-noise` names: a number above 0. Whether it fits the metric (below 1 for
/// the relative one) is judged with the metric and the job, by [`AdaptiveArgs::settings`].
#[cfg(feature = "adaptive-sampling")]
fn parse_target_noise(word: &str) -> Result<f32, String> {
    word.trim()
        .parse::<f32>()
        .ok()
        .filter(|value| value.is_finite() && *value > 0.0)
        .ok_or_else(|| {
            format!(
                "--target-noise needs a number above 0 (a fraction such as 0.01 for the relative \
                 metric, a Delta E such as 1.5 for the absolute one), got {word:?}"
            )
        })
}

/// The samples `--min-spp` names: a whole number from 1 up.
#[cfg(feature = "adaptive-sampling")]
fn parse_min_spp(word: &str) -> Result<u32, String> {
    word.trim()
        .parse::<u32>()
        .ok()
        .filter(|value| *value >= 1)
        .ok_or_else(|| {
            format!(
                "--min-spp needs a whole number from 1 up (samples per pixel before a tile may \
                 stop), got {word:?}"
            )
        })
}

/// The metric `--noise-metric` names: `relative` or `absolute`.
#[cfg(feature = "adaptive-sampling")]
fn parse_noise_metric(word: &str) -> Result<NoiseMetric, String> {
    match word.trim() {
        "relative" => Ok(NoiseMetric::RelativeLstar),
        "absolute" => Ok(NoiseMetric::AbsoluteDeltaE),
        other => Err(format!(
            "unknown noise metric {other:?} for --noise-metric (expected relative or absolute)"
        )),
    }
}

/// The first sample index `--sample-offset` names: a whole number from 0 up.
fn parse_sample_offset(word: &str) -> Result<u32, String> {
    word.trim().parse::<u32>().map_err(|_| {
        format!(
            "--sample-offset needs a whole number from 0 up (the first sample index), \
             got {word:?}"
        )
    })
}
