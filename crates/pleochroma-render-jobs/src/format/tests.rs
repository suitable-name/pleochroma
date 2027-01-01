//! The format ladder: what `format_for` stamps and what the reader accepts.

use super::*;
use crate::{
    codec::{from_text, to_text},
    job::test_support::{curves, posed_still_job, still_job, video_job},
    tilt,
};
use pleochroma::optics::{
    absorption::AbsorptionBand,
    fluorescence::{EmissionBand, Fluorescence, FluorescentEmitter},
    raytracer::surface::{FacetSurface, PolishPreset},
};

fn rolled() -> RenderJobFile {
    let mut job = still_job();
    job.scene.camera_roll = 0.3;
    job
}

fn frosted() -> RenderJobFile {
    let mut job = still_job();
    job.scene.frosted_planes = vec![3, 4, 30];
    job
}

fn with_effects() -> RenderJobFile {
    let mut job = still_job();
    job.scene.effects.facet_surfaces =
        vec![FacetSurface::from_preset(PolishPreset::Fine, 0.3).packed(); 4];
    job
}

fn with_tools() -> RenderJobFile {
    let mut job = still_job();
    job.scene.tools = vec![pleochroma::geometry::ToolPrimitive {
        kind: 0,
        sweep_kind: 0,
        pad: [0; 2],
        origin: [0.0; 4],
        axis: [0.0; 4],
        profile: [0.0; 4],
        sweep_dir: [0.0; 4],
    }];
    job
}

fn two_axes() -> RenderJobFile {
    let mut job = video_job();
    if let JobKind::TiltVideo(video) = &mut job.kind {
        video.more_axes = vec![1];
        video.more_curves = vec![curves()];
        let axes: Vec<u32> = video.axes_iter().collect();
        let count = tilt::pose_count(&axes, video.start_deg, video.end_deg, video.step_deg);
        video.total_frames = u32::try_from(count).expect("the sweep is small");
    }
    job
}

/// The jobs whose content takes rung 9 and that the scene validator accepts.
fn rung_nine_jobs() -> Vec<RenderJobFile> {
    vec![rolled(), frosted(), with_effects(), two_axes()]
}

/// the tool padding field is `pad` in Rust (no public underscore field, so no lint
/// exception) but keeps the stored key `_pad`, so a job file written before the rename still
/// loads and a new file reads the same in an older program.
#[test]
fn a_tool_keeps_the_stored_padding_key_after_the_field_rename() {
    let mut job = still_job();
    // A ball of radius 0.1 above the table (`ToolPrimitive::ball`; kind 0 is the ball): a tool
    // the scene validator accepts, so the job is written.
    job.scene.tools = vec![pleochroma::geometry::ToolPrimitive {
        kind: 0,
        sweep_kind: 0,
        pad: [0; 2],
        origin: [0.0, 0.3, 0.0, 0.1],
        axis: [0.0, 0.0, 1.0, 0.0],
        profile: [0.1, 0.1, 0.0, 0.0],
        sweep_dir: [0.0; 4],
    }];
    job.format = format_for(&job);
    let text = to_text(&job).expect("the job encodes");
    let value: serde_json::Value = serde_json::from_str(&text).unwrap();
    let tool = &value["scene"]["tools"][0];
    assert_eq!(tool["_pad"], serde_json::json!([0, 0]), "{tool}");
    assert!(tool.get("pad").is_none(), "{tool}");
    assert_eq!(from_text(&text).expect("the job decodes"), job);
}

/// the newest format is 10, the rung of a Ray-Traced job with color zones.
#[test]
fn the_newest_job_format_is_ten() {
    assert_eq!(JOB_FORMAT_VERSION, 10);
}

/// effects, a camera roll, tools, frosted planes and a second axis change the picture,
/// so each takes format 9, and nothing else does.
#[test]
fn content_an_older_reader_would_draw_without_takes_format_nine() {
    let mut jobs = rung_nine_jobs();
    jobs.push(with_tools());
    for job in &jobs {
        assert_eq!(format_for(job), 9);
        assert!(floor(job) < 9, "rung 9 is not part of the floor");
    }
    assert_eq!(format_for(&still_job()), 1);
    assert_eq!(format_for(&video_job()), 1);
    assert_eq!(format_for(&posed_still_job()), 8);
}

/// A job written at its own format 9 reads back, and the file says 9.
#[test]
fn a_rung_nine_job_is_written_as_format_nine_and_reads_back() {
    for mut job in rung_nine_jobs() {
        job.format = format_for(&job);
        let text = to_text(&job).expect("the job encodes");
        let value: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(value["format"], 9);
        assert_eq!(from_text(&text).expect("the job decodes"), job);
    }
}

/// Files written before rung 9 hold this content at a lower format and must keep loading. The
/// text is made by hand: a writer of this version does not write such a file.
#[test]
fn a_legacy_file_with_rung_nine_content_and_a_lower_format_still_loads() {
    for job in rung_nine_jobs() {
        assert_eq!(job.format, 1, "the test job says its legacy format");
        let text = serde_json::to_string(&job).expect("the legacy file is made");
        assert_eq!(from_text(&text).expect("it loads"), job);
    }
}

/// a writer stamps exactly the format of the content. A job that holds content with a
/// rung of its own and says a lower format would be drawn without that content by a reader
/// older than the rung, so `to_text` refuses it, naming both formats.
#[test]
fn a_job_that_says_less_than_its_content_needs_is_not_written() {
    for job in rung_nine_jobs() {
        assert_eq!(job.format, 1);
        let error = to_text(&job).unwrap_err();
        assert_eq!(
            error,
            crate::codec::JobFileError::Invalid(
                "The job says format 1, but a job with its content is written in format 9."
                    .to_string()
            )
        );
    }
    let mut stamped = frosted();
    stamped.format = format_for(&stamped);
    assert!(to_text(&stamped).is_ok());
}

/// A material with one emitter, which the scene validator accepts.
fn with_emitter() -> RenderJobFile {
    let mut job = still_job();
    job.scene.fluorescence = Fluorescence::new(vec![FluorescentEmitter {
        excitation: vec![AbsorptionBand::new(365.0, 40.0, 0.1)],
        emission: vec![EmissionBand::new(612.0, 10.0, 1.0)],
        quantum_yield: 0.5,
    }]);
    job
}

/// material emitters change what is drawn, so they take the picture-content rung. They
/// are not part of the floor: a file that holds them at a lower format keeps loading.
#[test]
fn material_emitters_take_format_nine_and_a_file_below_it_still_loads() {
    let job = with_emitter();
    assert_eq!(job.validate(), Ok(()));
    assert_eq!(format_for(&job), 9);
    assert!(floor(&job) < 9, "rung 9 is not part of the floor");
    assert_eq!(format_for(&still_job()), 1, "no emitter, no rung");
    let text = serde_json::to_string(&job).expect("the legacy file is made");
    assert_eq!(job.format, 1);
    assert_eq!(from_text(&text).expect("it loads"), job);
}

/// A format under the floor of the content is refused with the sentence naming the floor; a
/// format above it (an overstated one, in range) loads.
#[test]
fn a_format_below_the_floor_is_refused_and_an_overstated_one_loads() {
    let mut posed = posed_still_job();
    posed.format = 7;
    assert_eq!(
        posed.validate().unwrap_err().to_string(),
        "This job file says format 7, but its content needs at least format 8."
    );
    let mut plain = still_job();
    for format in [2, 5, 8, JOB_FORMAT_VERSION] {
        plain.format = format;
        assert_eq!(plain.validate(), Ok(()), "format {format}");
        let text = serde_json::to_string(&plain).expect("the file is made");
        assert_eq!(from_text(&text).expect("and read back"), plain);
        assert!(
            to_text(&plain).is_err(),
            "a writer stamps the content's format"
        );
    }
    plain.format = JOB_FORMAT_VERSION + 1;
    assert!(plain.validate().is_err());
}

/// for every feature combination of the ladder, a file one format
/// under the combination's floor is refused with the sentence naming the floor, a file at the
/// floor reads, and a file at the floor whose picture content raises it to 9 reads and is
/// written again at 9 (the migration), as `docs/export.md` of the desktop app says.
///
/// Fails when a floor moves, when a lower format stops being refused, or when an old file of
/// picture content stops reading.
#[test]
fn each_combination_is_read_at_its_floor_refused_under_it_and_migrated_upward() {
    use crate::job::test_support::{
        panned_still_job, ray_zoned_still_job, turned_hdr_still_job, zoned_still_job,
    };
    let mut ray = still_job();
    ray.engine.engine = pleochroma::renderer::engine::RenderEngine::RayTraced;
    ray.scene.engine = ray.engine;
    // A Ray-Traced file's samples equal its tap count (`validate`), so the
    // job that is read back at its floor carries them, as `ray_zoned_still_job` does.
    let taps = u32::from(ray.engine.ray.aa_taps);
    crate::job::test_support::still_mut(&mut ray).samples_per_pixel = taps;
    let mut shadow = still_job();
    shadow.scene.stone_shadow = true;
    // The scene validator refuses a shadow (and a tray reflection) without a
    // studio light that has a backdrop, so the file read back at its floor carries one.
    shadow.scene.backdrop = 1.0;
    shadow.scene.lighting_preset = pleochroma::optics::raytracer::LightingPreset::LightTent;
    let mut reflection = shadow.clone();
    reflection.scene.tray_reflection = 0.5;
    let table: [(&str, RenderJobFile, u32); 8] = [
        ("Ray-Traced", ray, 2),
        ("shadow", shadow, 3),
        ("reflection", reflection, 4),
        ("zones", zoned_still_job(), 5),
        ("turned HDR", turned_hdr_still_job(), 6),
        ("pan", panned_still_job(), 7),
        ("pose", posed_still_job(), 8),
        ("Ray-Traced zones", ray_zoned_still_job(), 10),
    ];
    for (name, mut job, expected) in table {
        assert_eq!(floor(&job), expected, "{name}");
        job.format = expected;
        let text = serde_json::to_string(&job).expect("the file is made");
        assert_eq!(from_text(&text).expect("read at its floor"), job, "{name}");
        job.format = expected - 1;
        assert_eq!(
            job.validate().unwrap_err().to_string(),
            format!(
                "This job file says format {}, but its content needs at least format {expected}.",
                expected - 1
            ),
            "{name}"
        );
        let under = serde_json::to_string(&job).expect("the file is made");
        assert!(from_text(&under).is_err(), "{name}");
    }
    let mut posed_rolled = posed_still_job();
    posed_rolled.scene.camera_roll = 0.3;
    assert_eq!((floor(&posed_rolled), format_for(&posed_rolled)), (8, 9));
    posed_rolled.format = 8;
    let old = serde_json::to_string(&posed_rolled).expect("the old file is made");
    let read = from_text(&old).expect("an older file with picture content reads");
    assert_eq!(format_for(&read), 9);
}

/// each feature set of the job ladder gives its format, and a reader
/// that knows one format less refuses it with the sentence the docs quote. The matrix follows
/// the precedence of `docs/export.md` of the desktop app: the highest rule wins, picture content raises to 9,
/// Ray-Traced zones are 10. (The docs' own sentences are compared in the desktop app's
/// `tests/manual_guidance_facts.rs`.)
///
/// Fails when a rung moves, or a combination stops following "the highest rule wins".
#[test]
fn every_feature_combination_gets_its_format_and_an_older_reader_refuses_it() {
    use crate::{
        codec::JobFileError,
        job::test_support::{
            panned_still_job, posed_still_job, ray_zoned_still_job, turned_hdr_still_job,
            zoned_still_job,
        },
    };
    let mut ray = still_job();
    ray.engine.engine = pleochroma::renderer::engine::RenderEngine::RayTraced;
    ray.scene.engine = ray.engine;
    let mut shadow = still_job();
    shadow.scene.stone_shadow = true;
    let mut reflection = shadow.clone();
    reflection.scene.tray_reflection = 0.5;
    let mut zoned_reflection = zoned_still_job();
    zoned_reflection.scene.tray_reflection = 0.5;
    let mut posed_panned = posed_still_job();
    posed_panned.scene.camera_pan = [0.25, -0.4];
    let mut turned_zoned = turned_hdr_still_job();
    turned_zoned.zoning = Some(pleochroma::optics::materials::ametrine_zoning());
    let mut ray_zoned_posed = ray_zoned_still_job();
    ray_zoned_posed.scene.stone_pose = [90.0, 30.0, 0.0];
    let mut posed_rolled = posed_still_job();
    posed_rolled.scene.camera_roll = 0.3;
    let matrix: Vec<(&str, RenderJobFile, u32)> = vec![
        ("plain", still_job(), 1),
        ("Ray-Traced", ray, 2),
        ("shadow", shadow, 3),
        ("shadow and reflection", reflection, 4),
        ("zones", zoned_still_job(), 5),
        ("zones and reflection", zoned_reflection, 5),
        ("turned HDR", turned_hdr_still_job(), 6),
        ("turned HDR and zones", turned_zoned, 6),
        ("pan", panned_still_job(), 7),
        ("pose", posed_still_job(), 8),
        ("pose and pan", posed_panned, 8),
        ("pose and a camera roll", posed_rolled, 9),
        ("Ray-Traced zones", ray_zoned_still_job(), 10),
        ("Ray-Traced zones and pose", ray_zoned_posed, 10),
    ];
    for (name, mut job, format) in matrix {
        assert_eq!(format_for(&job), format, "{name}");
        // The file a writer stamps for this content says exactly that format ...
        job.format = format;
        let mut file = serde_json::to_value(&job).expect("the job is made");
        assert_eq!(file["format"], serde_json::json!(format), "{name}");
        // ... and the public reader refuses the same content one format newer than it knows,
        // with the sentence of the docs.
        let newer = JOB_FORMAT_VERSION + 1;
        file["format"] = serde_json::json!(newer);
        let refused = from_text(&file.to_string()).unwrap_err();
        assert_eq!(
            refused,
            JobFileError::NewerFormat {
                found: newer,
                supported: JOB_FORMAT_VERSION,
            },
            "{name}"
        );
        assert_eq!(
            refused.to_string(),
            format!(
                "This job file was made by a newer version of Pleochroma (format {newer}); this version reads format {JOB_FORMAT_VERSION}."
            ),
            "{name}"
        );
    }
}
