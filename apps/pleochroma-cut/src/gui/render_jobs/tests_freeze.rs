//! What the job builders freeze so that the file holds the job: the dialog's Ray options in a
//! Path-Traced job, the inclusions a custom material carries, and the paths and axes a job
//! can name.

use super::convert::{self, StillJobInputs};
use crate::{
    bridge::{
        export_thread::{ExportParams, RemoteSelection, SceneSnapshot},
        render_thread::RenderContext,
    },
    gui::tilt::video_export::{metrics, run::VideoExportRequest},
    settings::LocalComputeTarget,
};
use glam::Vec3;
use pleochroma::{
    color::ColorSpace,
    optics::{
        inclusions::{
            CrystalDir, CrystalFrame, Family, FamilyKind,
            bragg::{StructureKind, StructureSpec},
        },
        materials::GemMaterial,
    },
    renderer::{
        accel::{PathCacheSettings, RenderAccel},
        adaptive::AdaptiveSettings,
        engine::{EngineSpec, RayOptions, RenderEngine},
    },
};
use pleochroma_render_jobs::{
    JobKind, RenderJobFile, codec,
    job::DesignInfo,
    paths::{NOT_UNICODE_SENTENCE, path_text},
};
use std::{
    path::{Path, PathBuf},
    sync::Mutex,
};

/// The engine the export dialog freezes by default: Path-Traced with 16 taps and fire in the
/// Ray options, which a Path-Traced job does not use.
fn dialog_engine() -> EngineSpec {
    EngineSpec {
        engine: RenderEngine::PathTraced,
        ray: RayOptions {
            aa_taps: 16,
            fire: true,
        },
    }
}

/// A custom material with silk along its c axis and a labradorite-like structure: the
/// inclusions its serde bytes leave out.
fn silky_custom() -> GemMaterial {
    let families = [Family {
        kind: FamilyKind::Needle,
        dir: CrystalDir::AlongC,
        sigma: 0.2,
        p: 2,
        lobe: 0.05,
        rho: 0.0,
    }];
    GemMaterial::new_custom("My Schiller", 1.56, 0.012, 0.008, [0.0; 3])
        .with_inclusions(CrystalFrame::new(Vec3::Y, Some(Vec3::X)).resolve(&families))
        .with_structure_spec_as(
            StructureKind::Labradorite,
            &StructureSpec::default_for("Labradorite").expect("labradorite has a default"),
        )
}

fn capture(material: Option<GemMaterial>) -> SceneSnapshot {
    let ctx = RenderContext {
        material_override: material,
        ..RenderContext::default()
    };
    SceneSnapshot::capture(&Mutex::new(ctx)).expect("the material resolves")
}

fn params(engine: EngineSpec) -> ExportParams {
    ExportParams {
        engine,
        width: 16,
        height: 16,
        samples_per_pixel: 2,
        max_bounces: 4,
    }
}

fn still(
    scene: &SceneSnapshot,
    engine: EngineSpec,
    output: &Path,
) -> Result<RenderJobFile, String> {
    let remote = RemoteSelection::local_only();
    convert::build_still_job(
        &StillJobInputs {
            scene,
            params: params(engine),
            color_space: ColorSpace::Srgb,
            remote: &remote,
            output,
            label: "Test job".to_string(),
            design: DesignInfo::default(),
            preset_label: String::new(),
            adaptive: None,
            path_cache: None,
        },
        1_791_302_580,
    )
}

pub(super) fn video_request(
    scene: SceneSnapshot,
    axes: Vec<usize>,
    out_dir: PathBuf,
) -> VideoExportRequest {
    VideoExportRequest {
        scene,
        axes,
        start_deg: -2.0,
        end_deg: 2.0,
        step_deg: 2.0,
        total_frames: 3,
        fps: 30,
        width: 16,
        height: 16,
        samples_per_pixel: 1,
        color_space: ColorSpace::Srgb,
        out_dir,
        out_name: "clip".to_string(),
        selection: metrics::MetricSelection::default(),
        curves: Vec::new(),
        keep_frames: false,
        remote: RemoteSelection::local_only(),
        local_compute: LocalComputeTarget::Cpu,
        adaptive: None,
        path_cache: None,
    }
}

fn video(request: &VideoExportRequest) -> Result<RenderJobFile, String> {
    convert::build_video_job(
        request,
        "Test video".to_string(),
        DesignInfo::default(),
        "clip".to_string(),
        1_791_302_580,
    )
}

/// A path that is not valid Unicode, whatever the platform.
pub(super) fn not_unicode() -> PathBuf {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        PathBuf::from(std::ffi::OsStr::from_bytes(b"renders/gem\xff.png"))
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStringExt;
        PathBuf::from(std::ffi::OsString::from_wide(&[0x67, 0xD800, 0x2E, 0x70]))
    }
}

/// The export dialog's default job (Path-Traced, 16 taps) is written and read
/// back as it is, not refused as a job that would not read back.
#[test]
fn a_still_with_the_dialogs_ray_options_is_written_and_read_back() {
    let job = still(&capture(None), dialog_engine(), Path::new("gem.png")).expect("builds");
    assert_eq!(job.engine.ray, RayOptions::default());
    assert_eq!(job.scene.engine, job.engine);
    let text = codec::to_text(&job).expect("the job is written");
    assert_eq!(codec::from_text(&text).expect("and read back"), job);
}

/// The same for a video, whose engine comes from its scene.
#[test]
fn a_video_with_the_dialogs_ray_options_is_written_and_read_back() {
    let mut scene = capture(None);
    scene.engine = dialog_engine();
    let job = video(&video_request(scene, vec![0], PathBuf::from("clip"))).expect("builds");
    assert_eq!(job.engine, job.scene.engine);
    let text = codec::to_text(&job).expect("the job is written");
    assert_eq!(codec::from_text(&text).expect("and read back"), job);
}

/// A custom material's own inclusions are carried by the effects record, so the job is
/// written, reads back as it is, and the worker's material has the same scatterers. Fails
/// when "Add to Render Jobs" refuses the job.
#[test]
fn a_still_of_a_custom_material_with_silk_is_written_and_traces_the_silk() {
    let custom = silky_custom();
    let job = still(
        &capture(Some(custom.clone())),
        dialog_engine(),
        Path::new("gem.png"),
    )
    .expect("builds");
    assert!(job.scene.material.inclusions.is_none());
    let text = codec::to_text(&job).expect("the job is written");
    let back = codec::from_text(&text).expect("and read back");
    assert_eq!(back, job);
    let snapshot = convert::snapshot_from_job(&back, None);
    let traced = snapshot.traced_material();
    let rebuilt = traced.inclusions.expect("the silk survives the file");
    let local = custom.inclusions.expect("the custom material has silk");
    assert_eq!(rebuilt.families().len(), local.families().len());
    for (a, b) in rebuilt.families().iter().zip(local.families()) {
        assert_eq!(
            (a.kind, a.sigma, a.p, a.lobe),
            (b.kind, b.sigma, b.p, b.lobe)
        );
        assert!(
            (a.dir - b.dir).length() < 1e-6,
            "{:?} vs {:?}",
            a.dir,
            b.dir
        );
    }
    assert_eq!(rebuilt.structure(), local.structure());
}

/// The same for a video.
#[test]
fn a_video_of_a_custom_material_with_silk_is_written() {
    let scene = capture(Some(silky_custom()));
    let job = video(&video_request(scene, vec![0], PathBuf::from("clip"))).expect("builds");
    assert!(job.scene.material.inclusions.is_none());
    let text = codec::to_text(&job).expect("the job is written");
    assert_eq!(codec::from_text(&text).expect("and read back"), job);
}

/// A job path that is not valid Unicode is refused with the sentence, not stored
/// with its unreadable part replaced (which names another file).
#[test]
fn a_path_that_is_not_unicode_is_refused_by_the_builders() {
    assert_eq!(
        still(&capture(None), dialog_engine(), &not_unicode()),
        Err(NOT_UNICODE_SENTENCE.to_string())
    );
    let request = video_request(capture(None), vec![0], not_unicode());
    assert_eq!(video(&request), Err(NOT_UNICODE_SENTENCE.to_string()));
    assert_eq!(
        path_text(&not_unicode()),
        Err(NOT_UNICODE_SENTENCE.to_string())
    );
    assert_eq!(
        path_text(Path::new("renders/gem.png")),
        Ok("renders/gem.png".to_string())
    );
}

/// For a still and for a video, the executor's adaptive settings are what the crate's
/// accessors give. Its path cache settings keep a still's own `persist`, and give a video the
/// job's `keep_path_cache`.
#[test]
fn the_executors_settings_are_the_crates_accessors_for_a_still_and_a_video() {
    use super::execute::{job_adaptive_settings, job_path_cache_settings};
    let accel = || RenderAccel {
        adaptive: Some(AdaptiveSettings::provisional(2)),
        path_cache: None,
    };
    let mut still_job =
        still(&capture(None), EngineSpec::default(), Path::new("gem.png")).expect("builds");
    let mut video_job = video(&video_request(
        capture(None),
        vec![0],
        PathBuf::from("clip"),
    ))
    .expect("builds");
    for job in [&mut still_job, &mut video_job] {
        match &mut job.kind {
            JobKind::Still(still) => still.accel = accel(),
            JobKind::TiltVideo(video) => video.accel = accel(),
        }
    }
    assert_ne!(
        still_job.samples_per_pixel(),
        video_job.samples_per_pixel(),
        "the two kinds hold different samples"
    );
    for job in [&still_job, &video_job] {
        assert_eq!(
            job_adaptive_settings(job).map(|settings| settings.max_spp),
            Some(job.samples_per_pixel())
        );
    }
    for persist in [true, false] {
        let cache = PathCacheSettings {
            persist,
            ..PathCacheSettings::default()
        };
        if let JobKind::Still(still) = &mut still_job.kind {
            still.accel.path_cache = Some(cache);
        }
        assert_eq!(job_path_cache_settings(&still_job), Some(cache));
        for keep_path_cache in [true, false] {
            if let JobKind::TiltVideo(video) = &mut video_job.kind {
                video.accel.path_cache = Some(cache);
                video.keep_path_cache = keep_path_cache;
            }
            let expected = PathCacheSettings {
                persist: keep_path_cache,
                ..cache
            };
            assert_eq!(job_path_cache_settings(&video_job), Some(expected));
        }
    }
    for job in [&mut still_job, &mut video_job] {
        match &mut job.kind {
            JobKind::Still(still) => still.accel.path_cache = None,
            JobKind::TiltVideo(video) => video.accel.path_cache = None,
        }
        assert_eq!(job_path_cache_settings(job), None);
    }
}

/// Freezing a job leaves out both tray options where its lighting cannot apply them, and
/// its format is then the one of the job without them; under the Light Tent both stay. Freezing
/// again changes nothing. Fails when the freeze keeps an option or drops it under the tent.
#[test]
fn a_frozen_job_carries_no_tray_option_out_of_scope() {
    use pleochroma::optics::raytracer::LightingPreset;
    let mut plain = still(&capture(None), EngineSpec::default(), Path::new("a.png")).expect("job");
    plain.scene.backdrop = 0.9;
    for preset in [LightingPreset::IsoHemisphere, LightingPreset::LightTent] {
        let mut without = plain.clone();
        without.scene.lighting_preset = preset;
        let mut job = without.clone();
        job.scene.stone_shadow = true;
        job.scene.tray_reflection = 0.04;
        let asked = job.clone();
        convert::freeze_scene_for_file(&mut job).expect("freezes");
        job.format = pleochroma_render_jobs::format_for(&job);
        if preset == LightingPreset::LightTent {
            assert_eq!(job.scene, asked.scene);
            assert_eq!(job.format, 4);
        } else {
            assert!(!job.scene.stone_shadow);
            assert_eq!(job.scene.tray_reflection.to_bits(), 0.0_f32.to_bits());
            assert_eq!(job.format, pleochroma_render_jobs::format_for(&without));
        }
        assert_eq!(job.validate(), Ok(()), "{preset:?}");
        let once = job.clone();
        convert::freeze_scene_for_file(&mut job).expect("freezes again");
        assert_eq!(job, once);
    }
}

/// Freezing, writing and reading a job twice keeps the bits of its camera pitch: 1.48
/// and its neighbors, both poles and an ordinary view. Fails when a writer of a
/// job takes one of them for another angle.
#[test]
fn a_frozen_job_keeps_its_camera_pitch_bit_for_bit() {
    let stop = 1.48_f32;
    let pole = std::f32::consts::FRAC_PI_2;
    let plain = still(&capture(None), EngineSpec::default(), Path::new("a.png")).expect("job");
    for pitch in [
        stop,
        -stop,
        stop.next_up(),
        stop.next_down(),
        (-stop).next_up(),
        (-stop).next_down(),
        0.0,
        0.7,
        pole,
        -pole,
    ] {
        let mut job = plain.clone();
        job.scene.pitch = pitch;
        for reload in 0..2 {
            convert::freeze_scene_for_file(&mut job).expect("freezes");
            job.format = pleochroma_render_jobs::format_for(&job);
            let text = codec::to_text(&job).expect("written");
            job = codec::from_text(&text).expect("read");
            assert_eq!(
                job.scene.pitch.to_bits(),
                pitch.to_bits(),
                "{pitch} {reload}"
            );
        }
        let snapshot = convert::snapshot_from_job(&job, None);
        assert_eq!(snapshot.pitch.to_bits(), pitch.to_bits(), "{pitch}");
    }
}

/// An axis that does not fit the job's number is an error, not axis 0.
#[test]
fn an_axis_that_does_not_fit_is_refused_not_turned_into_axis_zero() {
    if usize::BITS <= u32::BITS {
        return;
    }
    let request = video_request(capture(None), vec![1, usize::MAX], PathBuf::from("clip"));
    let error = video(&request).unwrap_err();
    assert_eq!(
        error,
        format!("The tilt axis {} does not exist.", usize::MAX)
    );
    let first = video_request(capture(None), vec![usize::MAX], PathBuf::from("clip"));
    assert!(video(&first).is_err());
}
