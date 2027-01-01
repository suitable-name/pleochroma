//! The frozen job a submission stands for.

use super::{JobError, MAX_JOB_PIXELS, state_file::result_file_name};
use pleochroma_net::messages::{JobId, JobSubmit, WireColorSpace, hash_hex, job_id_hex};
use pleochroma_render_jobs::{
    ComputeChoice, JobColorSpace, JobKind, RenderJobFile, StillJob, TransferChoice,
    job::{DesignInfo, HdrSource, JobCompute},
};

/// The frozen job a submission stands for: the desktop render queue's still-picture job.
///
/// # Errors
///
/// [`JobError::Invalid`] for a color space durable jobs do not write or a picture over
/// [`MAX_JOB_PIXELS`].
pub(super) fn job_file(
    id: &JobId,
    request: &JobSubmit,
    now: i64,
) -> Result<RenderJobFile, JobError> {
    let color_space = match request.color_space {
        WireColorSpace::Srgb => JobColorSpace::Srgb,
        WireColorSpace::DisplayP3 => JobColorSpace::DisplayP3,
        WireColorSpace::Rec2020 => JobColorSpace::Rec2020,
        WireColorSpace::AcesCg => {
            return Err(JobError::Invalid(
                "durable jobs write sRGB, Display P3 or Rec.2020 pictures, not ACEScg".to_owned(),
            ));
        }
    };
    let pixels = u64::from(request.scene.width) * u64::from(request.scene.height);
    if pixels > MAX_JOB_PIXELS {
        return Err(JobError::Invalid(format!(
            "a durable job is at most {MAX_JOB_PIXELS} pixels (got {pixels})"
        )));
    }
    let hdr = request.scene.hdr().map(|environment| HdrSource {
        path: format!("{}.hdr", hash_hex(&environment.content_hash)),
        sha256_hex: hash_hex(&environment.content_hash),
    });
    let mut job = RenderJobFile {
        engine: request.scene.engine,
        format: 0,
        token: job_id_hex(id),
        label: request.label.clone(),
        created_at: now,
        design: DesignInfo {
            title: request.label.clone(),
            ..DesignInfo::default()
        },
        scene: request.scene.clone(),
        scene_backdrop_model: pleochroma_render_jobs::job::BACKDROP_MODEL_TRAY,
        hdr,
        compute: JobCompute {
            target: ComputeChoice::Local,
            transfer: TransferChoice::FinalPicture,
            contribute_local: false,
        },
        output: result_file_name(id),
        kind: JobKind::Still(StillJob {
            samples_per_pixel: request.samples,
            color_space,
            preset_label: String::new(),
            accel: pleochroma::renderer::accel::RenderAccel::default(),
        }),
        optical_diagnostics: None,
        zoning: None,
    };
    // The Ray options of a Path-Traced scene (a desktop sends its dialog's taps) mean nothing,
    // and the file cannot carry them: they take their one canonical value.
    job.normalise_engine();
    // Like every writer of a job. A submission that asks for an option its lighting does not
    // take is refused before this (`Submission::submit`), so none is dropped without a word.
    job.normalise_tray_scope();
    job.format = pleochroma_render_jobs::format_for(&job);
    Ok(job)
}
