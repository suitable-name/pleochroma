//! Job file text: reading and writing `*.job.json`.
//!
//! JSON has no way to hold NaN or infinity, and `serde_json` writes them as `null`
//! without complaint. [`to_text`] therefore reads its own output back before returning
//! it, so a job that could not be read again is refused when it is saved, not when it is
//! rendered.

use crate::job::{JOB_FORMAT_VERSION, RenderJobFile, format_for};
use serde::Deserialize;
use std::fmt;

/// Why a job file could not be written or read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JobFileError {
    /// The text is not a Pleochroma render job (not a JSON object with a `format`).
    NotAJobFile,
    /// The file was made by a newer version of Pleochroma.
    NewerFormat {
        /// The format in the file.
        found: u32,
        /// The newest format this version reads.
        supported: u32,
    },
    /// The text is a job file, but its content could not be read.
    Malformed(String),
    /// The job breaks a rule (the sentence names it).
    Invalid(String),
    /// The job cannot be written as text.
    Unencodable(String),
}

impl fmt::Display for JobFileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotAJobFile => write!(f, "This is not a Pleochroma render job file."),
            Self::NewerFormat { found, supported } => write!(
                f,
                "This job file was made by a newer version of Pleochroma (format {found}); this version reads format {supported}."
            ),
            Self::Malformed(message) => write!(f, "The job file could not be read: {message}"),
            Self::Invalid(message) => write!(f, "{message}"),
            Self::Unencodable(message) => write!(f, "The job could not be saved: {message}"),
        }
    }
}

impl std::error::Error for JobFileError {}

/// Writes a job as pretty JSON text ending in a newline.
///
/// # Errors
///
/// [`JobFileError::Invalid`] when the job breaks a rule or does not say the format its content
/// needs ([`format_for`]), and [`JobFileError::Unencodable`] when a number in it cannot be
/// written (NaN, infinity).
///
/// A reader accepts any format from the lowest the content needs (a file may be older than the
/// rung of its content), but a writer stamps exactly the format of the content: a job that
/// forgot to would write the file an older reader draws without that content.
pub fn to_text(job: &RenderJobFile) -> Result<String, JobFileError> {
    job.validate_stored()?;
    let stamped = format_for(job);
    if job.format != stamped {
        return Err(JobFileError::Invalid(format!(
            "The job says format {}, but a job with its content is written in format {stamped}.",
            job.format
        )));
    }
    let mut text = serde_json::to_string_pretty(job)
        .map_err(|error| JobFileError::Unencodable(error.to_string()))?;
    text.push('\n');
    ensure_reads_back(job, &text)?;
    Ok(text)
}

/// Reads `text` back and compares it with `value`, the value it was written from.
///
/// Parsing alone is not enough: JSON writes a NaN or an infinity as `null`, which an optional
/// number reads back as `None`, and a field serde skips is lost without a word. Both come back
/// as a different value (a NaN is not even equal to itself), so any difference means the file
/// would not hold the job.
///
/// The fields the file leaves out, and why none makes a legitimate job differ:
///
/// - The material's zones (`GemMaterial::zoning`) are refused by `validate` while set; they
///   travel in the job's own `zoning`.
/// - The material's own inclusion set (`GemMaterial::inclusions`) is refused by `validate` while
///   set; a writer moves it out with `RenderJobFile::move_material_inclusions_to_effects`, and
///   it travels in `scene.effects.material_inclusions`.
/// - The job's `engine` key is left out for a Path-Traced job, whose Ray options mean nothing;
///   they have one canonical value (`RenderJobFile::normalise_engine`), which the reader gives
///   the key it does not find.
/// - `effects.scratch` is a worker-only note that is the model basis in every job a writer
///   makes.
/// - The pose and lattice fields of a Bragg structure (`lattice_from_world`) are left out of
///   `effects.material_inclusions.structure`; they are the identity for a structure that is
///   not posed, which is the only one a writer makes.
///
/// A job that does hold one of them differently would not read back as written, and is refused.
fn ensure_reads_back<T>(value: &T, text: &str) -> Result<(), JobFileError>
where
    T: serde::de::DeserializeOwned + PartialEq,
{
    match serde_json::from_str::<T>(text) {
        Ok(back) if back == *value => Ok(()),
        Ok(_) => Err(JobFileError::Unencodable(
            "a number in the job is not a finite number, or a field of the job cannot be \
             written to the file, so the file would not read back as this job."
                .to_string(),
        )),
        Err(error) => Err(JobFileError::Unencodable(format!(
            "a number in the job is not a finite number ({error})."
        ))),
    }
}

/// What reading a job file switched off in it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ReadNotes {
    /// The file held the Stone Shadow under a lighting that does not take it.
    pub shadow_dropped: bool,
    /// The file held the Tray Reflection under a lighting that does not take it.
    pub reflection_dropped: bool,
}

/// Reads a job from JSON text and validates it.
///
/// The job may hold stale tilt curves (see [`RenderJobFile::validate_stored`]).
///
/// # Errors
///
/// [`JobFileError::NotAJobFile`], [`JobFileError::NewerFormat`],
/// [`JobFileError::Malformed`] or [`JobFileError::Invalid`], in that order of checking.
pub fn from_text(text: &str) -> Result<RenderJobFile, JobFileError> {
    from_text_with_notes(text).map(|(job, _)| job)
}

/// [`from_text`] that also says which options of the file it switched off.
///
/// # Errors
///
/// As [`from_text`].
pub fn from_text_with_notes(text: &str) -> Result<(RenderJobFile, ReadNotes), JobFileError> {
    read_supported_format(text, JOB_FORMAT_VERSION)
}

/// Checks the reader's format ceiling before deserializing the scene.
fn read_supported_format(
    text: &str,
    supported: u32,
) -> Result<(RenderJobFile, ReadNotes), JobFileError> {
    #[derive(Deserialize)]
    struct Probe {
        format: Option<u32>,
    }
    // Only an object can be a job file. Serde would also read a JSON array as the probe (a
    // struct accepts a sequence), so the first character is checked here.
    if !text.trim_start().starts_with('{') {
        return Err(JobFileError::NotAJobFile);
    }
    // The probe reads the text itself and skips every other key; a `format` that is not a
    // number is not one of ours either.
    let probe: Probe = serde_json::from_str(text).map_err(|_| JobFileError::NotAJobFile)?;
    let Some(found) = probe.format else {
        return Err(JobFileError::NotAJobFile);
    };
    if found > supported {
        return Err(JobFileError::NewerFormat { found, supported });
    }
    let mut job: RenderJobFile =
        serde_json::from_str(text).map_err(|error| JobFileError::Malformed(error.to_string()))?;
    // A legacy file holds a card level, not the tray radiance: convert it once, under the
    // file's own preset and light pose.
    job.upgrade_backdrop_model();
    // A file written before the Ray options of a Path-Traced job had one value holds the
    // dialog's own, in the scene's copy.
    job.normalise_engine();
    // The file as it was written is checked before anything in it is upgraded or removed.
    job.validate_original()?;
    job.upgrade_optical_model();
    job.drop_unused_legacy_curves();
    let had_shadow = job.scene.stone_shadow;
    let had_reflection = job.scene.tray_reflection > 0.0;
    if job.normalise_tray_scope() {
        job.format = format_for(&job);
    }
    let notes = ReadNotes {
        shadow_dropped: had_shadow && !job.scene.stone_shadow,
        reflection_dropped: had_reflection && job.scene.tray_reflection <= 0.0,
    };
    job.validate_stored()?;
    Ok((job, notes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::job::{
        JobKind, TiltVideoJob,
        test_support::{still_job, video_job},
    };

    fn round_trip(job: &RenderJobFile) -> RenderJobFile {
        let text = to_text(job).expect("the job encodes");
        assert!(text.ends_with('\n'));
        from_text(&text).expect("the job decodes")
    }

    #[test]
    fn a_still_round_trips_bitwise() {
        let job = still_job();
        let back = round_trip(&job);
        assert_eq!(back, job);
        assert_eq!(back.scene.exposure.to_bits(), job.scene.exposure.to_bits());
        assert_eq!(back.scene.yaw.to_bits(), job.scene.yaw.to_bits());
        assert_eq!(
            back.scene.surface_glare.to_bits(),
            job.scene.surface_glare.to_bits()
        );
        assert_eq!(
            back.scene.head_shadow_deg.to_bits(),
            job.scene.head_shadow_deg.to_bits()
        );
        for (a, b) in back.scene.planes.iter().zip(&job.scene.planes) {
            assert_eq!(a, b);
        }
        assert_eq!(back.scene.material, job.scene.material);
    }

    #[test]
    fn a_video_with_hdr_and_curves_round_trips_bitwise() {
        let job = video_job();
        let back = round_trip(&job);
        assert_eq!(back, job);
        let (JobKind::TiltVideo(a), JobKind::TiltVideo(b)) = (&back.kind, &job.kind) else {
            panic!("a video stays a video");
        };
        let (Some(a), Some(b)) = (&a.curves, &b.curves) else {
            panic!("the curves survive");
        };
        for (x, y) in a.brilliance.iter().zip(&b.brilliance) {
            assert_eq!(x.to_bits(), y.to_bits());
        }
        for (x, y) in a.extinction.iter().zip(&b.extinction) {
            assert_eq!(x.to_bits(), y.to_bits());
        }
    }

    #[test]
    fn legacy_path_jobs_omit_the_engine_and_ray_jobs_use_format_two() {
        use pleochroma::renderer::engine::{EngineSpec, RayOptions, RenderEngine};
        let legacy = still_job();
        let text = to_text(&legacy).unwrap();
        let value: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert!(value.get("engine").is_none());
        assert_eq!(value["format"], 1);
        assert_eq!(from_text(&text).unwrap().engine, EngineSpec::default());
        for taps in [1, 4, 8, 16] {
            let mut ray = legacy.clone();
            ray.engine = EngineSpec {
                engine: RenderEngine::RayTraced,
                ray: RayOptions {
                    aa_taps: taps,
                    fire: false,
                },
            };
            ray.scene.engine = ray.engine;
            ray.format = 2;
            let JobKind::Still(still) = &mut ray.kind else {
                unreachable!()
            };
            still.samples_per_pixel = u32::from(taps);
            assert_eq!(round_trip(&ray), ray);
            ray.format = 1;
            assert!(matches!(to_text(&ray), Err(JobFileError::Invalid(_))));
            ray.format = 2;
            if let JobKind::Still(still) = &mut ray.kind {
                still.samples_per_pixel = 32;
            }
            assert!(matches!(to_text(&ray), Err(JobFileError::Invalid(_))));
        }
        let mut ray_video = video_job();
        ray_video.engine.engine = RenderEngine::RayTraced;
        ray_video.scene.engine = ray_video.engine;
        ray_video.format = 2;
        if let JobKind::TiltVideo(video) = &mut ray_video.kind {
            video.samples_per_pixel = 8;
        }
        assert_eq!(round_trip(&ray_video), ray_video);
    }

    #[test]
    fn a_format_two_reader_refuses_a_shadowed_job() {
        let mut job = still_job();
        job.scene.stone_shadow = true;
        job.scene.lighting_preset = pleochroma::optics::raytracer::LightingPreset::LightTent;
        job.scene.backdrop = 0.9;
        job.format = crate::job::format_for(&job);
        let text = to_text(&job).expect("encode shadowed job");
        assert_eq!(
            read_supported_format(&text, 2),
            Err(JobFileError::NewerFormat {
                found: 3,
                supported: 2
            })
        );
        assert_eq!(from_text(&text).expect("read format 3"), job);
    }

    #[test]
    fn a_newer_format_is_refused_with_the_exact_sentence() {
        let newer = JOB_FORMAT_VERSION + 1;
        let error = from_text(&format!(r#"{{"format": {newer}}}"#)).unwrap_err();
        assert_eq!(
            error,
            JobFileError::NewerFormat {
                found: newer,
                supported: JOB_FORMAT_VERSION
            }
        );
        assert_eq!(
            error.to_string(),
            format!(
                "This job file was made by a newer version of Pleochroma (format {newer}); \
                 this version reads format {JOB_FORMAT_VERSION}."
            )
        );
    }

    /// a job with content that has a rung of its own above the plain ladder (here frosted
    /// planes) is written in the picture-content format, and a reader one format older refuses
    /// it instead of drawing it unfrosted.
    #[test]
    fn a_reader_one_format_older_refuses_a_picture_content_file() {
        let mut job = still_job();
        job.scene.frosted_planes = vec![3, 4, 30];
        job.format = crate::job::format_for(&job);
        // Rung 9 is the picture-content rung, not the newest format (the Ray-Traced zones take
        // format 10), so the test names the number.
        assert_eq!(job.format, 9);
        let text = to_text(&job).expect("encode frosted job");
        assert_eq!(
            read_supported_format(&text, 8),
            Err(JobFileError::NewerFormat {
                found: 9,
                supported: 8
            })
        );
        assert_eq!(from_text(&text).expect("read the newest format"), job);
    }

    /// a field serde skips is lost by the file, and the file would not read back as the
    /// job. Parsing alone did not see this; the comparison does.
    #[test]
    fn a_skipped_field_that_the_file_would_lose_is_unencodable() {
        let mut job = still_job();
        job.scene.effects.scratch.up.x = 0.5;
        assert!(matches!(to_text(&job), Err(JobFileError::Unencodable(_))));
        job.scene.effects.scratch = pleochroma::optics::raytracer::surface::ScratchBasis::MODEL;
        assert!(to_text(&job).is_ok());
    }

    /// JSON writes a NaN as `null`, which an optional number reads back as `None`: the
    /// text parses, but it is not the value that was written.
    #[test]
    fn a_nan_in_an_optional_float_does_not_read_back_as_the_value() {
        #[derive(Debug, PartialEq, serde::Serialize, Deserialize)]
        struct Holder {
            value: Option<f32>,
        }
        let nan = Holder {
            value: Some(f32::NAN),
        };
        let text = serde_json::to_string(&nan).unwrap();
        assert!(serde_json::from_str::<Holder>(&text).is_ok());
        assert!(matches!(
            ensure_reads_back(&nan, &text),
            Err(JobFileError::Unencodable(_))
        ));
        let fine = Holder { value: Some(0.25) };
        let text = serde_json::to_string(&fine).unwrap();
        assert_eq!(ensure_reads_back(&fine, &text), Ok(()));
    }

    /// A posed job survives the text bit for bit, and a format-7 reader refuses the file instead
    /// of rendering the stone unposed.
    #[test]
    fn a_posed_job_round_trips_and_a_format_seven_reader_refuses_it() {
        use crate::job::test_support::posed_still_job;
        let job = posed_still_job();
        assert_eq!(job.format, 8);
        let text = to_text(&job).expect("encode posed job");
        let value: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(value["format"], 8);
        assert!(value["scene"].get("stone_pose").is_some());
        assert_eq!(
            read_supported_format(&text, 7),
            Err(JobFileError::NewerFormat {
                found: 8,
                supported: 7
            })
        );
        let back = from_text(&text).expect("read format 8");
        assert_eq!(back, job);
        assert_eq!(
            back.scene.stone_pose.map(f32::to_bits),
            job.scene.stone_pose.map(f32::to_bits)
        );
    }

    /// A zoned job survives the text: its zones come back equal, the scene's material stays
    /// unzoned (the material's serde skips them), and a format-4 reader refuses the file.
    #[test]
    fn a_zoned_job_round_trips_and_a_format_four_reader_refuses_it() {
        use crate::job::test_support::zoned_still_job;
        let job = zoned_still_job();
        assert_eq!(job.format, 5);
        let text = to_text(&job).expect("encode zoned job");
        let value: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(value["format"], 5);
        assert!(value.get("zoning").is_some());
        assert!(value["scene"]["material"].get("zoning").is_none());
        assert_eq!(
            read_supported_format(&text, 4),
            Err(JobFileError::NewerFormat {
                found: 5,
                supported: 4
            })
        );
        let back = from_text(&text).expect("read format 5");
        assert_eq!(back, job);
        assert_eq!(back.zoning, job.zoning);
        assert!(back.scene.material.zoning.is_none());
    }

    /// a Ray-Traced job with color zones is written in format 10 and reads back
    /// with its zones; a file that says format 9 for that content is refused.
    #[test]
    fn a_ray_traced_zoned_job_round_trips() {
        use crate::job::test_support::ray_zoned_still_job;
        let job = ray_zoned_still_job();
        assert_eq!(job.format, 10);
        let text = to_text(&job).expect("encode Ray-Traced zoned job");
        let value: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(value["format"], 10);
        assert!(value.get("zoning").is_some());
        let back = from_text(&text).expect("read format 10");
        assert_eq!(back, job);
        assert!(back.zoning.is_some());
        let mut older = value;
        older["format"] = serde_json::json!(9);
        let error = from_text(&older.to_string()).unwrap_err();
        assert!(
            error.to_string().contains("needs at least format 10"),
            "{error}"
        );
    }

    /// A job lit by a turned HDR map survives the text bit for bit, and a format-5 reader refuses
    /// the file instead of lighting the map unturned.
    #[test]
    fn a_turned_hdr_job_round_trips_and_a_format_five_reader_refuses_it() {
        use crate::job::test_support::turned_hdr_still_job;
        let job = turned_hdr_still_job();
        assert_eq!(job.format, 6);
        let text = to_text(&job).expect("encode turned job");
        let value: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(value["format"], 6);
        assert!(value["scene"].get("hdr_orientation").is_some());
        assert_eq!(
            read_supported_format(&text, 5),
            Err(JobFileError::NewerFormat {
                found: 6,
                supported: 5
            })
        );
        let back = from_text(&text).expect("read format 6");
        assert_eq!(back, job);
        assert_eq!(
            back.scene.hdr_orientation.yaw.to_bits(),
            job.scene.hdr_orientation.yaw.to_bits()
        );
        assert!(back.scene.hdr_orientation.follows_camera);
    }

    /// A panned job survives the text bit for bit, and a format-6 reader refuses the file instead
    /// of rendering the stone centred.
    #[test]
    fn a_panned_job_round_trips_and_a_format_six_reader_refuses_it() {
        use crate::job::test_support::panned_still_job;
        let job = panned_still_job();
        assert_eq!(job.format, 7);
        let text = to_text(&job).expect("encode panned job");
        let value: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(value["format"], 7);
        assert!(value["scene"].get("camera_pan").is_some());
        assert_eq!(
            read_supported_format(&text, 6),
            Err(JobFileError::NewerFormat {
                found: 7,
                supported: 6
            })
        );
        let back = from_text(&text).expect("read format 7");
        assert_eq!(back, job);
        assert_eq!(
            back.scene.camera_pan.map(f32::to_bits),
            job.scene.camera_pan.map(f32::to_bits)
        );
    }

    /// Zones with a turned frame, a soft boundary and no axis following come back bit for bit:
    /// the omitted `follows_axis` reads as false and the frame's quaternion is not disturbed.
    #[test]
    fn rotated_soft_zones_without_axis_following_round_trip() {
        use crate::job::test_support::zoned_still_job;
        use pleochroma::optics::zoning::ZoneFrame;
        let mut job = zoned_still_job();
        let zoning = job.zoning.as_mut().expect("the job is zoned");
        zoning.frame = ZoneFrame::from_rotation_vector([0.3, 0.2, 0.1], [0.1, 0.0, 0.2]);
        zoning.boundary_softness_mm = 0.25;
        zoning.follows_axis = false;
        let back = round_trip(&job);
        assert_eq!(back, job);
        assert_eq!(back.zoning, job.zoning);
    }

    /// A job without zones writes no `zoning` key, so unzoned files keep the bytes they had
    /// before format 5.
    #[test]
    fn an_unzoned_job_writes_no_zoning_key() {
        let text = to_text(&still_job()).unwrap();
        let value: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert!(value.get("zoning").is_none());
        assert!(value["scene"]["material"].get("zoning").is_none());
        assert_eq!(value["format"], 1);
    }

    #[test]
    fn a_format_three_reader_refuses_a_tray_reflection_job() {
        let mut job = still_job();
        job.scene.tray_reflection = 0.04;
        job.scene.lighting_preset = pleochroma::optics::raytracer::LightingPreset::LightTent;
        job.scene.backdrop = 0.9;
        job.format = crate::job::format_for(&job);
        let text = to_text(&job).expect("encode reflective job");
        assert_eq!(
            read_supported_format(&text, 3),
            Err(JobFileError::NewerFormat {
                found: 4,
                supported: 3
            })
        );
        assert_eq!(from_text(&text).expect("read format 4"), job);
    }

    /// the three outcomes of the format probe with exact results: a file at the
    /// reader's ceiling is read, one above it is refused by number, and a file with a
    /// readable `format` but no content is malformed.
    #[test]
    fn the_format_probe_has_three_exact_outcomes() {
        let job = still_job();
        let text = to_text(&job).unwrap();
        assert_eq!(
            read_supported_format(&text, job.format),
            Ok((job, ReadNotes::default()))
        );
        assert_eq!(
            read_supported_format(r#"{"format": 9}"#, 8),
            Err(JobFileError::NewerFormat {
                found: 9,
                supported: 8
            })
        );
        let Err(JobFileError::Malformed(message)) = read_supported_format(r#"{"format": 1}"#, 8)
        else {
            panic!("a format without content is malformed");
        };
        assert!(message.starts_with("missing field"), "{message}");
    }

    /// the reader deserializes a small probe and then the job, both straight from the
    /// text. Parsing into a `serde_json::Value`, cloning it for the version probe and converting
    /// it into the job would hold the job several times, so the body must hold no `Value` and no
    /// clone.
    #[test]
    fn the_format_reader_does_not_build_a_value_tree() {
        let source = include_str!("codec.rs");
        let start = source
            .find("fn read_supported_format(")
            .expect("the reader exists");
        let rest = &source[start..];
        let end = rest.find("\n}").expect("the reader ends");
        let body = &rest[..end];
        assert!(!body.contains("Value"), "{body}");
        assert!(!body.contains(".clone()"), "{body}");
        assert_eq!(body.matches("serde_json::from_str").count(), 2, "{body}");
    }

    #[test]
    fn other_text_is_not_a_job_file() {
        for text in ["{}", "[1,2]", "not json", "", r#"{"format": "one"}"#] {
            assert_eq!(from_text(text), Err(JobFileError::NotAJobFile), "{text}");
        }
        assert_eq!(
            JobFileError::NotAJobFile.to_string(),
            "This is not a Pleochroma render job file."
        );
    }

    #[test]
    fn an_unknown_extra_field_is_accepted() {
        let text = to_text(&still_job()).unwrap();
        let mut value: serde_json::Value = serde_json::from_str(&text).unwrap();
        value["added_in_the_future"] = serde_json::json!({"anything": [1, 2, 3]});
        let back = from_text(&value.to_string()).expect("extra fields are ignored");
        assert_eq!(back, still_job());
    }

    #[test]
    fn a_missing_required_field_is_malformed() {
        let text = to_text(&still_job()).unwrap();
        let mut value: serde_json::Value = serde_json::from_str(&text).unwrap();
        value.as_object_mut().unwrap().remove("scene");
        let error = from_text(&value.to_string()).unwrap_err();
        assert!(matches!(error, JobFileError::Malformed(_)), "{error:?}");
        assert!(
            error
                .to_string()
                .starts_with("The job file could not be read: ")
        );
    }

    #[test]
    fn an_invalid_job_is_refused_on_both_sides() {
        let mut job = still_job();
        job.scene.width = 4;
        let error = to_text(&job).unwrap_err();
        assert_eq!(
            error.to_string(),
            "The picture size must be between 16 and 8192 pixels."
        );

        let text = to_text(&still_job()).unwrap();
        let mut value: serde_json::Value = serde_json::from_str(&text).unwrap();
        value["scene"]["width"] = serde_json::json!(4);
        let error = from_text(&value.to_string()).unwrap_err();
        assert!(matches!(error, JobFileError::Invalid(_)), "{error:?}");
    }

    /// The scene validator refuses a number that is not finite before the text is written, so
    /// the job is told which field it is; the unencodable path stays for the fields outside the
    /// scene (see `a_nan_in_a_curve_is_unencodable`).
    #[test]
    fn a_nan_in_the_scene_is_refused_by_name() {
        let mut job = still_job();
        job.scene.exposure = f32::NAN;
        let error = to_text(&job).unwrap_err();
        assert_eq!(
            error,
            JobFileError::Invalid("scene.exposure must be finite (got NaN)".to_string())
        );
    }

    #[test]
    fn a_nan_in_a_curve_is_unencodable() {
        let mut job = video_job();
        if let JobKind::TiltVideo(TiltVideoJob {
            curves: Some(curves),
            ..
        }) = &mut job.kind
        {
            curves.brilliance[10] = f32::INFINITY;
        }
        assert!(matches!(to_text(&job), Err(JobFileError::Unencodable(_))));
    }

    /// A still under the Grading tray with a lit backdrop, holding the given tray options,
    /// written as it was when both were valid there: format 3 for the shadow alone, 4 with a
    /// reflection.
    fn grading_job(shadow: bool, reflection: f32) -> RenderJobFile {
        let mut job = still_job();
        job.scene.lighting_preset = pleochroma::optics::raytracer::LightingPreset::IsoHemisphere;
        job.scene.backdrop = 0.9;
        job.scene.stone_shadow = shadow;
        job.scene.tray_reflection = reflection;
        job.format = if reflection > 0.0 { 4 } else { 3 };
        job
    }

    fn text_of(job: &RenderJobFile) -> String {
        serde_json::to_string(job).expect("the job is JSON")
    }

    /// a stored job under the Grading tray is read without exactly its two tray
    /// options, the notes name each, and it is written in the format of what is left. Fails
    /// when the reader refuses the file, keeps an option or reports one that was not there.
    #[test]
    fn a_stored_job_under_the_grading_tray_loses_its_tray_options() {
        use pleochroma::optics::raytracer::LightingPreset;
        for (shadow, reflection) in [(true, 0.0), (false, 0.04), (true, 0.04)] {
            let old = grading_job(shadow, reflection);
            assert!(old.validate_stored().is_err(), "refused in memory");
            let (job, notes) = from_text_with_notes(&text_of(&old)).expect("a stored job");
            let expected = ReadNotes {
                shadow_dropped: shadow,
                reflection_dropped: reflection > 0.0,
            };
            assert_eq!(notes, expected);
            assert!(!job.scene.stone_shadow);
            assert_eq!(job.scene.tray_reflection.to_bits(), 0.0_f32.to_bits());
            assert_eq!(job.format, 1, "a Path-Traced still without either");
            assert_eq!(job.validate(), Ok(()));
            let again = from_text_with_notes(&to_text(&job).expect("written"));
            assert_eq!(again, Ok((job, ReadNotes::default())));

            let mut tent = old;
            tent.scene.lighting_preset = LightingPreset::LightTent;
            let kept = from_text_with_notes(&text_of(&tent));
            assert_eq!(kept, Ok((tent, ReadNotes::default())));
        }
    }

    /// the exception is only for a file that was valid: a format below its content, a
    /// value out of range and the other lightings without the options stay refused.
    #[test]
    fn a_grading_tray_file_that_was_never_valid_is_refused() {
        use pleochroma::optics::raytracer::LightingPreset;
        let refused = |job: &RenderJobFile| from_text(&text_of(job)).unwrap_err().to_string();
        for (mut job, format) in [(grading_job(true, 0.0), 2), (grading_job(false, 0.04), 3)] {
            job.format = format;
            assert!(refused(&job).contains("needs at least format"), "{format}");
        }
        assert_eq!(
            refused(&grading_job(false, 1.5)),
            "Tray reflection must be between 0 and 100 %."
        );
        let sentence = "Stone shadow needs a studio light with a backdrop.";
        for preset in [LightingPreset::Aset, LightingPreset::UvLamp365] {
            let mut job = grading_job(true, 0.0);
            job.scene.lighting_preset = preset;
            assert_eq!(refused(&job), sentence, "{preset:?}");
        }
        let mut as_lit = grading_job(true, 0.0);
        as_lit.scene.backdrop = 0.0;
        assert_eq!(refused(&as_lit), sentence);
        let mut mapped = grading_job(true, 0.0);
        let (scene, source) = crate::job::test_support::hdr_scene();
        mapped.scene.environment = scene.environment;
        mapped.hdr = Some(source);
        assert_eq!(refused(&mapped), sentence);
    }

    /// the two options go and stale overlay curves stay with their stamp; a
    /// future curve model is refused before anything is removed.
    #[test]
    fn the_tray_exception_keeps_stale_curves_and_refuses_future_ones() {
        let mut job = grading_job(true, 0.0);
        job.kind = video_job().kind;
        crate::job::test_support::video_mut(&mut job).curves_model = 1;
        let (read, notes) = from_text_with_notes(&text_of(&job)).expect("a stored job");
        assert!(notes.shadow_dropped && !notes.reflection_dropped);
        assert_eq!(read.kind, job.kind);
        assert!(read.validate().is_err(), "the curves are still stale");
        crate::job::test_support::video_mut(&mut job).curves_model = 3;
        let error = from_text(&text_of(&job)).unwrap_err().to_string();
        assert!(error.contains("figure model 3"), "{error}");
    }
}
