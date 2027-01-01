//! The format ladder as the job gate sees it: which format each content needs, and what a
//! job that says less is told. `format_tests` holds the ladder's own tests.

use super::{
    format_for,
    test_support::{
        hdr_scene, message, panned_still_job, posed_still_job, ray_zoned_still_job, still_job,
        turned_hdr_still_job, video_job, written, zoned_still_job,
    },
};
use pleochroma::optics::raytracer::LightingPreset;

/// Format 3 prevents an old reader from silently losing the shadow option.
#[test]
fn a_shadowed_job_requires_format_three_and_a_supported_scene() {
    let mut job = still_job();
    job.scene.stone_shadow = true;
    job.scene.backdrop = 1.0;
    job.scene.lighting_preset = LightingPreset::LightTent;
    assert_eq!(format_for(&job), 3);
    assert!(job.validate().is_err());
    job.format = format_for(&job);
    assert_eq!(job.validate(), Ok(()));
    job.scene.backdrop = 0.0;
    assert!(message(&job).contains("Stone shadow needs a studio light with a backdrop."));
    // A tilt video may draw the shadow too (its own switch): it takes format 3 like a still, and
    // the studio-light rule applies to it. `video_job` is lit by an HDR map, so it gets the studio
    // scene.
    let mut video = video_job();
    video.scene = still_job().scene;
    video.hdr = None;
    video.scene.stone_shadow = true;
    video.scene.backdrop = 1.0;
    video.scene.lighting_preset = LightingPreset::LightTent;
    video.format = format_for(&video);
    assert_eq!(video.format, 3);
    assert_eq!(video.validate(), Ok(()));
    let text = crate::codec::to_text(&video).unwrap();
    assert_eq!(crate::codec::from_text(&text).unwrap(), video);
    video.scene.backdrop = 0.0;
    assert!(message(&video).contains("Stone shadow needs a studio light with a backdrop."));
}

/// The HDR and ASET lights have no tray to shadow, so a shadowed job on either is refused.
#[test]
fn a_shadowed_job_is_refused_under_an_hdr_map_or_the_aset_light() {
    let (scene, source) = hdr_scene();
    let mut job = still_job();
    job.scene = scene;
    job.hdr = Some(source);
    job.scene.stone_shadow = true;
    job.scene.backdrop = 1.0;
    job.format = format_for(&job);
    assert!(message(&job).contains("Stone shadow needs a studio light with a backdrop."));

    let mut aset = still_job();
    aset.scene.stone_shadow = true;
    aset.scene.backdrop = 1.0;
    aset.scene.lighting_preset = LightingPreset::Aset;
    aset.format = format_for(&aset);
    assert!(message(&aset).contains("Stone shadow needs a studio light with a backdrop."));
}

/// Format 4 prevents an old reader from silently losing the tray reflection; it wins over the
/// shadow's format 3 when both are set.
#[test]
fn a_reflective_job_requires_format_four_and_a_supported_scene() {
    let mut job = still_job();
    job.scene.tray_reflection = 0.04;
    job.scene.backdrop = 1.0;
    job.scene.lighting_preset = LightingPreset::LightTent;
    assert_eq!(format_for(&job), 4);
    assert!(job.validate().is_err());
    job.format = format_for(&job);
    assert_eq!(job.validate(), Ok(()));
    job.scene.stone_shadow = true;
    assert_eq!(format_for(&job), 4, "the reflection's format wins");
    job.scene.stone_shadow = false;
    job.scene.backdrop = 0.0;
    assert!(message(&job).contains("Tray reflection needs a studio light with a backdrop."));
    job.scene.backdrop = 1.0;
    job.scene.tray_reflection = 1.5;
    assert!(message(&job).contains("Tray reflection must be between 0 and 100 %."));
    job.scene.tray_reflection = f32::NAN;
    job.format = format_for(&job);
    assert!(message(&job).contains("Tray reflection must be between 0 and 100 %."));
    // As for the shadow, a tilt video may carry the reflection (its own switch) in format 4.
    let mut video = video_job();
    video.scene = still_job().scene;
    video.hdr = None;
    video.scene.tray_reflection = 0.04;
    video.scene.backdrop = 1.0;
    video.scene.lighting_preset = LightingPreset::LightTent;
    video.format = format_for(&video);
    assert_eq!(video.format, 4);
    assert_eq!(video.validate(), Ok(()));
    let text = crate::codec::to_text(&video).unwrap();
    assert_eq!(crate::codec::from_text(&text).unwrap(), video);
}

/// A hand-edited format 4 file with a negative reflectance is told its reflectance is out of
/// range, not that its format does not match (`format_for` reads a negative reflectance as none).
#[test]
fn a_hand_edited_negative_reflectance_is_refused_for_the_reflectance() {
    let mut job = still_job();
    job.scene.tray_reflection = 0.04;
    job.scene.backdrop = 1.0;
    job.scene.lighting_preset = LightingPreset::LightTent;
    job.format = format_for(&job);
    assert_eq!(job.format, 4);
    assert_eq!(job.validate(), Ok(()));
    job.scene.tray_reflection = -0.5;
    assert_eq!(job.format, 4, "the file still says format 4");
    assert!(message(&job).contains("Tray reflection must be between 0 and 100 %."));
}

/// A job without the reflection writes no `tray_reflection` key: the key of the written scene
/// is read, not the text searched.
#[test]
fn a_reflection_free_job_writes_no_tray_reflection_key() {
    let job = still_job();
    assert!(written(&job)["scene"].get("tray_reflection").is_none());
    let mut reflective = still_job();
    reflective.scene.tray_reflection = 0.04;
    reflective.scene.backdrop = 1.0;
    reflective.scene.lighting_preset = LightingPreset::LightTent;
    reflective.format = format_for(&reflective);
    assert!(
        written(&reflective)["scene"]
            .get("tray_reflection")
            .is_some()
    );
}

/// Zones need format 5 whatever else the job holds; it wins over the reflection's format 4.
#[test]
fn a_zoned_job_requires_format_five_and_usable_zones() {
    let mut job = still_job();
    assert_eq!(format_for(&job), 1, "no zones, no format 5");
    job.zoning = Some(pleochroma::optics::materials::ametrine_zoning());
    job.scene.material.absorption_unit = pleochroma::optics::materials::AbsorptionUnit::PerMm;
    assert_eq!(format_for(&job), 5);
    assert!(job.validate().is_err(), "the file still says format 1");
    job.format = format_for(&job);
    assert_eq!(job.validate(), Ok(()));
    job.scene.tray_reflection = 0.04;
    job.scene.backdrop = 1.0;
    job.scene.lighting_preset = LightingPreset::LightTent;
    assert_eq!(format_for(&job), 5, "the zones' format wins");
    job.scene.tray_reflection = 0.0;
    job.scene.backdrop = 0.0;
    job.scene.material.absorption_unit = pleochroma::optics::materials::AbsorptionUnit::ModelUnit;
    assert!(message(&job).contains("per-millimeter"));
    job.scene.material.absorption_unit = pleochroma::optics::materials::AbsorptionUnit::PerMm;
    if let Some(zoning) = &mut job.zoning {
        zoning.boundary_softness_mm = -1.0;
    }
    assert!(message(&job).contains("The color zones are not usable"));
}

/// A turned HDR map needs format 6 whatever else the job holds: it wins over the zones' format 5,
/// and a file that still says an older format is refused.
#[test]
fn a_turned_hdr_job_requires_format_six() {
    let mut job = turned_hdr_still_job();
    assert_eq!(format_for(&job), 6);
    assert_eq!(job.format, 6);
    assert_eq!(job.validate(), Ok(()));
    job.format = 1;
    assert!(message(&job).contains("format 1"));
    job.format = 5;
    assert!(message(&job).contains("format 5"));

    job.zoning = Some(pleochroma::optics::materials::ametrine_zoning());
    job.scene.material.absorption_unit = pleochroma::optics::materials::AbsorptionUnit::PerMm;
    assert_eq!(
        format_for(&job),
        6,
        "the turned map's format wins over the zones"
    );
    job.format = 6;
    assert_eq!(job.validate(), Ok(()));
    job.scene.hdr_orientation = pleochroma::renderer::env_map::HdrOrientation::default();
    assert_eq!(
        format_for(&job),
        5,
        "unturned, the zones' format shows again"
    );
}

/// A camera pan needs format 7 whatever else the job holds, since an older reader would render
/// the stone centred: it wins over a turned map's format 6, and a file that still says an older
/// format is refused.
#[test]
fn a_panned_job_requires_format_seven() {
    let mut job = panned_still_job();
    assert_eq!(format_for(&job), 7);
    assert_eq!(job.format, 7);
    assert_eq!(job.validate(), Ok(()));
    job.format = 6;
    assert!(message(&job).contains("format 6"));

    let mut turned = turned_hdr_still_job();
    turned.scene.camera_pan = [0.1, 0.0];
    assert_eq!(
        format_for(&turned),
        7,
        "the pan's format wins over the turned map"
    );
    turned.scene.camera_pan = [0.0, 0.0];
    assert_eq!(
        format_for(&turned),
        6,
        "centred, the map's format shows again"
    );
}

/// A stone pose needs format 8 whatever else the job holds: it wins over a pan's format 7, an
/// identity pose leaves the lower formats alone, and a file that still says format 7 is refused.
#[test]
fn a_posed_job_requires_format_eight() {
    let mut job = posed_still_job();
    assert_eq!(format_for(&job), 8);
    assert_eq!(job.format, 8);
    assert_eq!(job.validate(), Ok(()));
    job.format = 7;
    assert!(message(&job).contains("format 7"));

    let mut panned = panned_still_job();
    assert_eq!(format_for(&panned), 7);
    panned.scene.stone_pose = [0.0, 0.0, 10.0];
    assert_eq!(
        format_for(&panned),
        8,
        "the pose's format wins over the pan"
    );
    panned.scene.stone_pose = [0.0, 0.0, 0.0];
    assert_eq!(
        format_for(&panned),
        7,
        "unposed, the pan's format shows again"
    );

    let mut plain = still_job();
    assert_eq!(format_for(&plain), 1, "the identity pose keeps format 1");
    plain.scene.stone_pose = [0.0, 45.0, 0.0];
    assert_eq!(format_for(&plain), 8, "a turn alone is a pose");
    assert!(
        written(&still_job())["scene"].get("stone_pose").is_none(),
        "an unposed job writes no stone_pose key"
    );
}

/// Only a turned map in an HDR scene makes format 6: a yaw or the camera flag alone does. An
/// unturned map, or a studio scene with a stray orientation, does not, and an unturned job
/// writes no `hdr_orientation` key.
#[test]
fn an_unturned_or_studio_job_keeps_its_format_and_writes_no_orientation_key() {
    use pleochroma::renderer::env_map::HdrOrientation;

    let (scene, source) = hdr_scene();
    let mut job = still_job();
    job.scene = scene;
    job.hdr = Some(source);
    assert_eq!(format_for(&job), 1);
    assert_eq!(job.validate(), Ok(()));
    assert!(written(&job)["scene"].get("hdr_orientation").is_none());

    job.scene.hdr_orientation = HdrOrientation {
        yaw: 0.5,
        follows_camera: false,
    };
    assert_eq!(format_for(&job), 6, "a yaw alone turns the map");
    job.scene.hdr_orientation = HdrOrientation {
        yaw: 0.0,
        follows_camera: true,
    };
    assert_eq!(
        format_for(&job),
        6,
        "following the camera alone turns the map"
    );
    job.format = 6;
    assert_eq!(job.validate(), Ok(()));
    assert!(written(&job)["scene"].get("hdr_orientation").is_some());

    let mut studio = still_job();
    studio.scene.hdr_orientation = HdrOrientation {
        yaw: 0.5,
        follows_camera: true,
    };
    assert_eq!(
        format_for(&studio),
        1,
        "a studio scene ignores the map's turn"
    );
    assert_eq!(studio.validate(), Ok(()));
}

/// a Ray-Traced job with zones needs format 10, and the other zone rules hold for
/// both engines.
#[test]
fn a_ray_traced_zoned_job_requires_format_ten() {
    use pleochroma::optics::materials::AbsorptionUnit;
    let mut job = ray_zoned_still_job();
    assert_eq!(format_for(&job), 10);
    assert_eq!(job.format, 10);
    assert_eq!(job.validate(), Ok(()));
    job.format = 9;
    assert!(message(&job).contains("needs at least format 10"));
    job.format = 10;
    job.scene.material.absorption_unit = AbsorptionUnit::ModelUnit;
    assert!(message(&job).contains("per-millimeter"));
    job.scene.material.absorption_unit = AbsorptionUnit::PerMm;
    if let Some(zoning) = &mut job.zoning {
        zoning.boundary_softness_mm = -1.0;
    }
    assert!(message(&job).contains("The color zones are not usable"));

    let mut rolled = ray_zoned_still_job();
    rolled.scene.camera_roll = 0.3;
    assert_eq!(format_for(&rolled), 10, "the picture rung never lowers it");

    assert_eq!(
        format_for(&zoned_still_job()),
        5,
        "a Path-Traced job stays 5"
    );
    let mut unzoned = ray_zoned_still_job();
    unzoned.zoning = None;
    assert_eq!(format_for(&unzoned), 2, "an unzoned Ray-Traced job stays 2");
}

/// The scene's own zones move into the file's field for either engine.
#[test]
fn moving_the_scene_zoning_into_the_file_clears_the_material() {
    let zoning = pleochroma::optics::materials::ametrine_zoning();
    let mut job = still_job();
    job.scene.material.zoning = Some(zoning.clone());
    job.scene.material.absorption_unit = pleochroma::optics::materials::AbsorptionUnit::PerMm;
    job.move_scene_zoning_to_file();
    assert_eq!(job.zoning, Some(zoning.clone()));
    assert!(job.scene.material.zoning.is_none());

    let mut ray = ray_zoned_still_job();
    ray.zoning = None;
    ray.scene.material.zoning = Some(zoning.clone());
    ray.move_scene_zoning_to_file();
    assert_eq!(ray.zoning, Some(zoning), "the Ray-Traced engine keeps them");
    assert!(ray.scene.material.zoning.is_none());
    assert_eq!(format_for(&ray), 10);
    ray.format = format_for(&ray);
    assert_eq!(ray.validate(), Ok(()));
}

/// A job without the shadow writes no `stone_shadow` key.
#[test]
fn a_shadow_free_job_writes_no_stone_shadow_key() {
    let job = still_job();
    assert!(written(&job)["scene"].get("stone_shadow").is_none());

    let mut shadowed = still_job();
    shadowed.scene.stone_shadow = true;
    shadowed.scene.backdrop = 1.0;
    shadowed.scene.lighting_preset = LightingPreset::LightTent;
    shadowed.format = format_for(&shadowed);
    assert!(written(&shadowed)["scene"].get("stone_shadow").is_some());
}
