//! `run_export` end-to-end tests: a valid PNG for a tiny scene, HDR-environment-map wiring,
//! pre-set cancellation, and the wide-gamut export's byte-identity and ICC-profile output.

use super::*;
use pleochroma::{
    geometry::cuts::StandardGemCuts,
    optics::{materials::GemMaterial, raytracer::LightingPreset},
};

/// The round brilliant in Diamond under the ring lights, with every option off.
fn tiny_scene() -> SceneSnapshot {
    SceneSnapshot {
        camera_roll: 0.0,
        camera_pan: [0.0, 0.0],
        effects: pleochroma_net::scene::effects::SceneEffects::default(),
        engine: pleochroma::renderer::engine::EngineSpec::default(),
        optical_diagnostics: None,
        yaw: 0.60,
        pitch: 0.45,
        distance: 2.4,
        light_yaw: 0.85,
        light_pitch: 0.95,
        material: GemMaterial::diamond(),
        lighting_preset: LightingPreset::RingLights,
        max_bounces: 4,
        exposure: 1.0,
        backdrop: 0.0,
        active_planes: StandardGemCuts::standard_round_brilliant(),
        tools: Vec::new(),
        fluorescence: std::sync::Arc::default(),
        facet_finishes: Vec::new(),
        env_map: None,
        hdr_orientation: pleochroma::renderer::env_map::HdrOrientation::default(),
        stone_pose: pleochroma::render_setup::StonePose::IDENTITY,
        surface_glare: 1.0,
        head_shadow_deg: 16.0,
        tray: TrayOptions::NONE,
    }
}

#[test]
fn each_refusal_of_a_still_carries_its_kind() {
    use crate::bridge::render_thread::RenderContext;
    use pleochroma::renderer::{
        engine::{EngineSpec, RenderEngine},
        optical_overlay::OpticalPresentation,
    };

    let mut scene =
        SceneSnapshot::capture(&std::sync::Mutex::new(RenderContext::default())).expect("scene");
    scene.optical_diagnostics = Some(OpticalPresentation::default());
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("refused.png");
    let export = |scene: &SceneSnapshot, engine| {
        run_export(
            StillExport {
                scene,
                params: ExportParams {
                    engine,
                    width: 8,
                    height: 8,
                    samples_per_pixel: 1,
                    max_bounces: 4,
                },
                color_space: ColorSpace::Srgb,
                output_path: &path,
                remote: &RemoteSelection::local_only(),
                local_compute: LocalComputeTarget::Cpu,
            },
            &AtomicBool::new(false),
            |_| {},
        )
    };

    let ray = EngineSpec {
        engine: RenderEngine::RayTraced,
        ..Default::default()
    };
    let refused = export(&scene, ray);
    assert!(
        matches!(&refused, ExportOutcome::Failed(failure)
            if *failure == ExportFailure::input("Optical Diagnostics require Path-Traced rendering.")),
        "{refused:?}"
    );

    scene.stone_pose.tilt_deg = 30.0;
    let reason = crate::bridge::optical_overlay::export::refusal(&scene)
        .expect("a posed stone is refused");
    let refused = export(&scene, EngineSpec::default());
    assert!(
        matches!(&refused, ExportOutcome::Failed(failure)
            if *failure == ExportFailure::input(reason)),
        "{refused:?}"
    );

    for (failure, kind) in [
        (ExportFailure::input("a"), FailureKind::Input),
        (ExportFailure::output("a"), FailureKind::Output),
        (ExportFailure::render("a"), FailureKind::Render),
    ] {
        assert_eq!(failure.kind, kind);
        assert_eq!(failure.message, "a");
    }
}

#[test]
fn a_panic_of_the_export_worker_is_a_render_failure() {
    let outcome = ended(|| panic!("boom"));
    assert!(
        matches!(&outcome, ExportOutcome::Failed(failure)
            if *failure == ExportFailure::render("Export failed unexpectedly: boom")),
        "{outcome:?}"
    );
    assert!(matches!(
        ended(|| ExportOutcome::Cancelled),
        ExportOutcome::Cancelled
    ));
}

/// Runs in the routine suite on a miniature (8 x 8, one sample) on
/// the CPU lane, with no GPU start-up; the GPU lane has its own tests.
#[test]
fn run_export_produces_a_valid_png_for_a_tiny_scene() {
    let scene = tiny_scene();
    let params = ExportParams {
        engine: pleochroma::renderer::engine::EngineSpec::default(),
        width: 8,
        height: 8,
        samples_per_pixel: 1,
        max_bounces: 4,
    };
    let cancel = AtomicBool::new(false);

    let dir = tempfile::tempdir().unwrap();
    let output_path = dir.path().join("tiny.png");

    let mut progress_calls = 0;
    let outcome = run_export(
        StillExport {
            scene: &scene,
            params,
            color_space: ColorSpace::Srgb,
            output_path: &output_path,
            remote: &RemoteSelection::local_only(),
            local_compute: LocalComputeTarget::Cpu,
        },
        &cancel,
        |_frac| {
            progress_calls += 1;
        },
    );

    match outcome {
        ExportOutcome::Completed(path) => {
            assert_eq!(path, output_path);
            let img = image::open(&path).expect("exported file must be a valid, readable image");
            assert_eq!(img.width(), 8);
            assert_eq!(img.height(), 8);
        }
        other => panic!("expected a completed export, got {other:?}"),
    }
    assert!(
        progress_calls > 0,
        "progress must be reported at least once"
    );
}

/// Desktop: a still with Optical Diagnostics carries the legend of
/// its layers in the bottom left corner, drawn once on the finished picture; a still without
/// them does not. Fails when the still export composes the layers only.
#[test]
fn a_diagnostic_still_carries_the_legend() {
    let dir = tempfile::tempdir().unwrap();
    let mut scene = SceneSnapshot::capture(&std::sync::Mutex::new(
        crate::bridge::render_thread::RenderContext::default(),
    ))
    .unwrap();
    let export = |scene: &SceneSnapshot, name: &str| {
        let output_path = dir.path().join(name);
        let outcome = run_export(
            StillExport {
                scene,
                params: ExportParams {
                    engine: scene.engine,
                    width: 320,
                    height: 200,
                    samples_per_pixel: 1,
                    max_bounces: 4,
                },
                color_space: ColorSpace::Srgb,
                output_path: &output_path,
                remote: &RemoteSelection::local_only(),
                local_compute: LocalComputeTarget::Cpu,
            },
            &AtomicBool::new(false),
            |_| {},
        );
        let ExportOutcome::Completed(path) = outcome else {
            panic!("the export did not finish: {outcome:?}");
        };
        image::open(path).unwrap().into_rgba8()
    };
    let plain = export(&scene, "plain.png");
    scene.optical_diagnostics = Some(pleochroma::renderer::optical_overlay::OpticalPresentation {
        layers: [true, false, true, false],
        opacity: 0.45,
        map_mode: false,
        high_contrast: false,
        scintillation: false,
    });
    let marked = export(&scene, "marked.png");
    // A panel of a title and two rows of 15 pixels with 5 of padding, 5 above the bottom.
    assert_eq!(marked.get_pixel(15, 167).0, [0, 166, 255, 255]);
    assert_eq!(marked.get_pixel(15, 182).0, [51, 217, 115, 255]);
    assert_eq!(marked.get_pixel(6, 141).0, [24, 24, 28, 255]);
    assert_ne!(plain.get_pixel(6, 141).0, [24, 24, 28, 255]);
}

/// A still with Optical Diagnostics reports its samples first, then only the stage of the
/// diagnostics pass in the second half of the bar.
#[test]
fn a_diagnostic_still_reports_no_sample_count_after_the_picture() {
    let dir = tempfile::tempdir().unwrap();
    let mut scene = SceneSnapshot::capture(&std::sync::Mutex::new(
        crate::bridge::render_thread::RenderContext::default(),
    ))
    .unwrap();
    scene.optical_diagnostics = Some(pleochroma::renderer::optical_overlay::OpticalPresentation {
        layers: [true, false, true, false],
        opacity: 0.45,
        map_mode: false,
        high_contrast: false,
        scintillation: false,
    });
    let output_path = dir.path().join("marked.png");
    let mut seen = Vec::new();
    let outcome = run_export(
        StillExport {
            scene: &scene,
            params: ExportParams {
                engine: scene.engine,
                width: 320,
                height: 200,
                samples_per_pixel: 1,
                max_bounces: 4,
            },
            color_space: ColorSpace::Srgb,
            output_path: &output_path,
            remote: &RemoteSelection::local_only(),
            local_compute: LocalComputeTarget::Cpu,
        },
        &AtomicBool::new(false),
        |message| seen.push(message),
    );
    assert!(matches!(outcome, ExportOutcome::Completed(_)));
    let split = seen
        .iter()
        .position(|message| matches!(message, ExportProgress::Diagnostics { .. }))
        .expect("the diagnostics pass reports");
    let (picture, diagnostics) = seen.split_at(split);
    let last_tick = picture
        .iter()
        .rev()
        .find_map(|message| match message {
            ExportProgress::Tracing(tick) => Some(tick),
            _ => None,
        })
        .expect("the picture reports samples");
    assert_eq!(
        (last_tick.samples_done, last_tick.samples_total),
        (1, 1)
    );
    assert_eq!(last_tick.fraction, 0.5);
    let mut previous = 0.5;
    for message in diagnostics {
        let ExportProgress::Diagnostics { fraction } = message else {
            panic!("only the diagnostics stage follows the picture");
        };
        assert!(*fraction > previous, "{fraction} after {previous}");
        previous = *fraction;
    }
    assert_eq!(previous, 1.0);
}

#[test]
fn direct_still_reports_the_name_chosen_after_a_competing_picture_arrives() {
    let dir = tempfile::tempdir().unwrap();
    let wanted = dir.path().join("stone.png");
    let scene = SceneSnapshot::capture(&std::sync::Mutex::new(
        crate::bridge::render_thread::RenderContext::default(),
    ))
    .unwrap();
    let outcome = run_export(
        StillExport {
            scene: &scene,
            params: ExportParams {
                engine: scene.engine,
                width: 8,
                height: 8,
                samples_per_pixel: 1,
                max_bounces: 4,
            },
            color_space: ColorSpace::Srgb,
            output_path: &wanted,
            remote: &RemoteSelection::local_only(),
            local_compute: LocalComputeTarget::Cpu,
        },
        &AtomicBool::new(false),
        |_| {
            if !wanted.exists() {
                std::fs::write(&wanted, b"late producer's picture").unwrap();
            }
        },
    );
    let ExportOutcome::Completed(path) = outcome else {
        panic!("direct export did not finish: {outcome:?}");
    };
    assert_eq!(path, dir.path().join("stone (2).png"));
    assert!(image::open(path).is_ok());
    assert_eq!(std::fs::read(wanted).unwrap(), b"late producer's picture");
}

/// A `SceneSnapshot` with an HDR environment map (`env_map: Some(..)`) must still produce a
/// valid, completed export. A miniature on the CPU lane (no GPU
/// start-up, so it runs in the routine suite).
#[test]
fn run_export_with_an_hdr_environment_map_still_produces_a_valid_png() {
    let scene = SceneSnapshot {
        env_map: Some(std::sync::Arc::new(
            pleochroma::renderer::env_map::EnvironmentMap::uniform(4, 4, [0.5, 0.5, 0.5]),
        )),
        ..tiny_scene()
    };
    let params = ExportParams {
        engine: pleochroma::renderer::engine::EngineSpec::default(),
        width: 8,
        height: 8,
        samples_per_pixel: 1,
        max_bounces: 4,
    };
    let cancel = AtomicBool::new(false);
    let dir = tempfile::tempdir().unwrap();
    let output_path = dir.path().join("hdr.png");

    let outcome = run_export(
        StillExport {
            scene: &scene,
            params,
            color_space: ColorSpace::Srgb,
            output_path: &output_path,
            remote: &RemoteSelection::local_only(),
            local_compute: LocalComputeTarget::Cpu,
        },
        &cancel,
        |_frac| {},
    );

    match outcome {
        ExportOutcome::Completed(path) => {
            let img = image::open(&path).expect("exported file must be a valid, readable image");
            assert_eq!(img.width(), 8);
            assert_eq!(img.height(), 8);
        }
        other => panic!("expected a completed export, got {other:?}"),
    }
}

#[test]
fn run_export_honors_pre_set_cancellation_and_writes_no_file() {
    let scene = tiny_scene();
    let params = ExportParams {
        engine: pleochroma::renderer::engine::EngineSpec::default(),
        width: 8,
        height: 8,
        samples_per_pixel: 64,
        max_bounces: 4,
    };
    let cancel = AtomicBool::new(true); // already cancelled before starting

    let dir = tempfile::tempdir().unwrap();
    let output_path = dir.path().join("never.png");

    let outcome = run_export(
        StillExport {
            scene: &scene,
            params,
            color_space: ColorSpace::Srgb,
            output_path: &output_path,
            remote: &RemoteSelection::local_only(),
            local_compute: LocalComputeTarget::Cpu,
        },
        &cancel,
        |_| panic!("a cancelled export reports nothing"),
    );
    assert!(matches!(outcome, ExportOutcome::Cancelled));
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
}

// ---- Files in the export folder --------------------------------------------------

/// A CPU still of the tiny scene at 8 x 8 pixels to `output_path`, with `report` as its
/// progress sink.
fn tiny_still(
    output_path: &std::path::Path,
    spp: u32,
    report: impl FnMut(ExportProgress),
) -> ExportOutcome {
    run_export(
        StillExport {
            scene: &tiny_scene(),
            params: ExportParams {
                engine: pleochroma::renderer::engine::EngineSpec::default(),
                width: 8,
                height: 8,
                samples_per_pixel: spp,
                max_bounces: 4,
            },
            color_space: ColorSpace::Srgb,
            output_path,
            remote: &RemoteSelection::local_only(),
            local_compute: LocalComputeTarget::Cpu,
        },
        &AtomicBool::new(false),
        report,
    )
}

#[test]
fn an_export_beside_old_leftovers_takes_the_wanted_name() {
    use pleochroma_net::messages::{content_hash, hash_hex};

    let dir = tempfile::tempdir().unwrap();
    let claim = dir.path().join(format!(
        ".pleochroma-still-claim-{}",
        hash_hex(&content_hash(b"ring.optical.txt"))
    ));
    std::fs::write(&claim, b"{}").unwrap();
    let stage = dir.path().join(".pleochroma-still-stage-0");
    std::fs::create_dir(&stage).unwrap();
    let wanted = dir.path().join("ring.png");

    let outcome = tiny_still(&wanted, 1, |_| {});

    let ExportOutcome::Completed(path) = outcome else {
        panic!("expected a completed export, got {outcome:?}");
    };
    assert_eq!(path, wanted);
    let img = image::open(&path).unwrap();
    assert_eq!((img.width(), img.height()), (8, 8));
    assert_eq!(std::fs::read(&claim).unwrap(), b"{}");
    assert!(stage.is_dir());
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 3);
}

#[test]
fn a_running_export_leaves_its_folder_empty_until_the_picture_is_done() {
    let dir = tempfile::tempdir().unwrap();
    let wanted = dir.path().join("stone.png");
    let mut entries = Vec::new();

    let outcome = tiny_still(&wanted, 2, |_| {
        entries.push(std::fs::read_dir(dir.path()).unwrap().count());
    });

    assert!(!entries.is_empty(), "progress was reported");
    assert!(entries.iter().all(|&count| count == 0), "{entries:?}");
    assert!(matches!(outcome, ExportOutcome::Completed(_)), "{outcome:?}");
    assert!(wanted.is_file());
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
}

// ---- Exposure --------------------------------------------------------------------

#[test]
fn the_exposure_scales_the_light_of_an_export() {
    let traced = |exposure: f32| {
        let scene = SceneSnapshot {
            exposure,
            env_map: Some(std::sync::Arc::new(
                pleochroma::renderer::env_map::EnvironmentMap::uniform(4, 4, [0.5, 0.5, 0.5]),
            )),
            ..tiny_scene()
        };
        let camera = pleochroma::optics::raytracer::Camera::new(
            scene.yaw,
            scene.pitch,
            scene.distance,
            pleochroma::optics::raytracer::DEFAULT_FOV_DEG,
        )
        .expect("a fixed pose is a valid camera");
        let mut sums = vec![glam::Vec3::ZERO; 16];
        batch::render_batch(4, 4, 1, 0, &camera, &scene, &mut sums).expect("a traced batch");
        sums
    };
    let plain = traced(1.0);
    let bright = traced(2.0);
    assert!(plain.iter().any(|sum| *sum != glam::Vec3::ZERO));
    for (plain, bright) in plain.iter().zip(&bright) {
        for (plain, bright) in plain.to_array().into_iter().zip(bright.to_array()) {
            assert!(
                2.0f32.mul_add(-plain, bright).abs() <= 1e-4 * bright.abs().max(1e-3),
                "{plain} {bright}"
            );
        }
    }
}

// ---- Wide-gamut export -----------------------------------------------------------

/// A render is deterministic, and an sRGB file carries no profile.
#[test]
fn two_srgb_exports_of_one_scene_are_the_same_file_without_a_profile() {
    let scene = tiny_scene();
    let params = ExportParams {
        engine: pleochroma::renderer::engine::EngineSpec::default(),
        width: 6,
        height: 5,
        samples_per_pixel: 2,
        max_bounces: 4,
    };

    // Two deterministic renders through `run_export` must agree byte for byte.
    let dir = tempfile::tempdir().unwrap();
    let path_a = dir.path().join("a.png");
    let path_b = dir.path().join("b.png");
    let cancel = AtomicBool::new(false);

    let remote = RemoteSelection::local_only();
    let still = StillExport {
        scene: &scene,
        params,
        color_space: ColorSpace::Srgb,
        output_path: &path_a,
        remote: &remote,
        local_compute: LocalComputeTarget::Cpu,
    };
    let outcome_a = run_export(still, &cancel, |_| {});
    let outcome_b = run_export(
        StillExport {
            output_path: &path_b,
            ..still
        },
        &cancel,
        |_| {},
    );
    assert!(matches!(outcome_a, ExportOutcome::Completed(_)));
    assert!(matches!(outcome_b, ExportOutcome::Completed(_)));

    let bytes_a = std::fs::read(&path_a).unwrap();
    let bytes_b = std::fs::read(&path_b).unwrap();
    assert_eq!(
        bytes_a, bytes_b,
        "two Srgb exports of the identical scene must match exactly"
    );
    // No `iCCP` chunk in the file -- an sRGB export must stay untagged.
    let chunks = png_chunks(&bytes_a).expect("a whole PNG");
    assert!(
        chunks.iter().all(|(kind, _)| kind != b"iCCP"),
        "an Srgb export must never carry an ICC profile chunk"
    );
}

/// The bytes of a 6 x 5 export of the tiny scene in `color_space`, through `run_export`.
fn exported_png(color_space: ColorSpace) -> Vec<u8> {
    let scene = tiny_scene();
    let dir = tempfile::tempdir().unwrap();
    let output_path = dir.path().join("wide.png");
    let outcome = run_export(
        StillExport {
            scene: &scene,
            params: ExportParams {
                engine: pleochroma::renderer::engine::EngineSpec::default(),
                width: 6,
                height: 5,
                samples_per_pixel: 2,
                max_bounces: 4,
            },
            color_space,
            output_path: &output_path,
            remote: &RemoteSelection::local_only(),
            local_compute: LocalComputeTarget::Cpu,
        },
        &AtomicBool::new(false),
        |_| {},
    );
    let ExportOutcome::Completed(path) = outcome else {
        panic!("{color_space:?}: expected a completed export, got {outcome:?}");
    };
    std::fs::read(path).unwrap()
}

/// The `(type, data)` chunks of a PNG, walked by their lengths; `None` for bytes that are not
/// a whole PNG.
fn png_chunks(png: &[u8]) -> Option<Vec<([u8; 4], Vec<u8>)>> {
    let mut rest = png.strip_prefix(b"\x89PNG\r\n\x1a\n")?;
    let mut chunks = Vec::new();
    while !rest.is_empty() {
        let (length, tail) = rest.split_first_chunk::<4>()?;
        let (kind, tail) = tail.split_first_chunk::<4>()?;
        let length = usize::try_from(u32::from_be_bytes(*length)).ok()?;
        let data = tail.get(..length)?;
        chunks.push((*kind, data.to_vec()));
        // The data is followed by its CRC.
        rest = tail.get(length.checked_add(4)?..)?;
    }
    Some(chunks)
}

/// A PNG of `chunks`, each with its CRC-32.
fn png_of(chunks: &[([u8; 4], Vec<u8>)]) -> Vec<u8> {
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    for (kind, data) in chunks {
        png.extend_from_slice(&u32::try_from(data.len()).unwrap().to_be_bytes());
        let mut crc = u32::MAX;
        for &byte in kind.iter().chain(data) {
            crc ^= u32::from(byte);
            for _ in 0..8 {
                crc = (crc >> 1) ^ (0xEDB8_8320 * (crc & 1));
            }
        }
        png.extend_from_slice(kind);
        png.extend_from_slice(data);
        png.extend_from_slice(&(!crc).to_be_bytes());
    }
    png
}

/// The inflated ICC profile of a PNG: its one `iCCP` chunk (a name, compression method 0),
/// inflated by the `image` crate's decoder. `None` without such a chunk or when it does not
/// inflate.
fn embedded_profile(png: &[u8]) -> Option<Vec<u8>> {
    use image::{ImageDecoder, codecs::png::PngDecoder};

    let chunks = png_chunks(png)?;
    let mut iccp = chunks.iter().filter(|(kind, _)| kind == b"iCCP");
    let (_, data) = iccp.next()?;
    let name_end = data.iter().position(|&byte| byte == 0)?;
    if iccp.next().is_some() || name_end == 0 || data.get(name_end + 1) != Some(&0) {
        return None;
    }
    PngDecoder::new(std::io::Cursor::new(png))
        .ok()?
        .icc_profile()
        .ok()?
}

/// `png` with its `iCCP` chunk replaced by `with` (`None` removes it).
fn with_iccp(png: &[u8], with: Option<&[u8]>) -> Vec<u8> {
    let mut chunks = png_chunks(png).expect("a whole PNG");
    let at = chunks
        .iter()
        .position(|(kind, _)| kind == b"iCCP")
        .expect("an iCCP chunk");
    if let Some(data) = with {
        chunks[at].1 = data.to_vec();
    } else {
        chunks.remove(at);
    }
    png_of(&chunks)
}

/// The data of the `iCCP` chunk of `png`.
fn iccp_data(png: &[u8]) -> Vec<u8> {
    png_chunks(png)
        .expect("a whole PNG")
        .into_iter()
        .find(|(kind, _)| kind == b"iCCP")
        .expect("an iCCP chunk")
        .1
}

/// A non-`Srgb` export carries the ICC profile of its own color
/// space, inflated from its `iCCP` chunk; without it viewers read a wide-gamut PNG as sRGB.
/// Fails when the Display P3 and Rec.2020 profiles are swapped, or the chunk is missing.
#[test]
fn wide_gamut_export_embeds_an_icc_profile_chunk() {
    use pleochroma::render_setup::icc_profile::build;

    let p3 = exported_png(ColorSpace::DisplayP3);
    let rec2020 = exported_png(ColorSpace::Rec2020);
    for (png, space, description) in [
        (&p3, ColorSpace::DisplayP3, b"Display P3".as_slice()),
        (&rec2020, ColorSpace::Rec2020, ColorSpace::Rec2020.label().as_bytes()),
    ] {
        let profile = embedded_profile(png).expect("an ICC profile");
        assert_eq!(profile, build(space), "{space:?}");
        assert!(
            profile.windows(description.len()).any(|w| w == description),
            "{space:?}: the profile describes itself"
        );
        let img = image::load_from_memory(png)
            .unwrap_or_else(|e| panic!("{space:?}: not a readable PNG: {e}"));
        assert_eq!((img.width(), img.height()), (6, 5));
    }

    // The check itself: the other space's chunk, a missing one and a broken one all fail it.
    let swapped = with_iccp(&p3, Some(&iccp_data(&rec2020)));
    assert_eq!(embedded_profile(&swapped), Some(build(ColorSpace::Rec2020)));
    assert_ne!(
        embedded_profile(&swapped),
        Some(build(ColorSpace::DisplayP3))
    );
    assert_eq!(embedded_profile(&with_iccp(&p3, None)), None);
    let mut broken = iccp_data(&p3);
    let stream = broken.iter().position(|&byte| byte == 0).unwrap() + 2;
    broken[stream] = 0xFF; // not a zlib header
    assert_eq!(embedded_profile(&with_iccp(&p3, Some(&broken))), None);

    // The marker in unrelated metadata is not a profile.
    let mut chunks = png_chunks(&with_iccp(&p3, None)).expect("a whole PNG");
    chunks.insert(1, (*b"tEXt", b"Comment\0iCCP Display P3".to_vec()));
    let named_only = png_of(&chunks);
    assert!(named_only.windows(4).any(|w| w == b"iCCP"));
    assert!(image::load_from_memory(&named_only).is_ok());
    assert_eq!(embedded_profile(&named_only), None);
}
