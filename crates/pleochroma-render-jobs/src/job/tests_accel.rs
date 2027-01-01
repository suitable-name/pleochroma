//! The acceleration settings of a job (adaptive sampling, path cache) and the scene effects it
//! carries.

use super::{
    JobKind, RenderJobFile,
    test_support::{message, still_job, still_mut, video_job, video_mut, written},
};
use pleochroma::renderer::{accel::RenderAccel, adaptive::AdaptiveSettings};

fn adaptive_on(spp: u32) -> RenderAccel {
    RenderAccel {
        adaptive: Some(AdaptiveSettings::provisional(spp)),
        path_cache: None,
    }
}

/// A job without an `accel` key reads with acceleration off, and a job with everything off
/// writes no key.
#[test]
fn old_jobs_read_with_acceleration_off_and_an_off_job_writes_no_key() {
    for job in [still_job(), video_job()] {
        let mut value = serde_json::to_value(&job).unwrap();
        let kind = value.get_mut("kind").unwrap().as_object_mut().unwrap();
        assert_eq!(kind.remove("accel"), None, "an off job writes no key");
        assert_eq!(kind.remove("keep_path_cache"), None);
        let old: RenderJobFile = serde_json::from_value(value).unwrap();
        assert_eq!(old, job);
        let kind = &written(&job)["kind"];
        assert!(kind.get("accel").is_none(), "{kind}");
        assert!(kind.get("keep_path_cache").is_none(), "{kind}");
    }
}

#[test]
fn a_still_with_adaptive_sampling_round_trips_through_the_codec() {
    let mut job = still_job();
    let mut accel = adaptive_on(64);
    if let Some(adaptive) = accel.adaptive.as_mut() {
        adaptive.target_noise = 0.02;
    }
    still_mut(&mut job).accel = accel.clone();
    let text = crate::codec::to_text(&job).unwrap();
    assert!(written(&job)["kind"].get("accel").is_some());
    let back = crate::codec::from_text(&text).unwrap();
    assert_eq!(back, job);
    let JobKind::Still(still) = &back.kind else {
        unreachable!("a still stays a still")
    };
    assert_eq!(still.accel, accel);
}

#[test]
fn a_video_with_adaptive_sampling_and_a_kept_cache_round_trips_through_the_codec() {
    let mut job = video_job();
    let video = video_mut(&mut job);
    video.accel = adaptive_on(video.samples_per_pixel);
    video.keep_path_cache = true;
    let text = crate::codec::to_text(&job).unwrap();
    assert_eq!(written(&job)["kind"]["keep_path_cache"], true);
    let back = crate::codec::from_text(&text).unwrap();
    assert_eq!(back, job);
}

#[test]
fn adaptive_settings_are_checked_against_the_jobs_own_sample_count() {
    let mut job = still_job();
    still_mut(&mut job).accel = adaptive_on(64);
    assert_eq!(job.validate(), Ok(()));
    // The stored cap is replaced by the job's samples, so a stale cap is harmless.
    if let Some(adaptive) = still_mut(&mut job).accel.adaptive.as_mut() {
        adaptive.max_spp = 9999;
    }
    assert_eq!(job.validate(), Ok(()));
    // A target outside its range is refused with a sentence.
    if let Some(adaptive) = still_mut(&mut job).accel.adaptive.as_mut() {
        adaptive.target_noise = 3.0;
    }
    assert!(
        message(&job).starts_with("Adaptive sampling: "),
        "{}",
        message(&job)
    );
    // A minimum above the job's samples is refused.
    let mut job = still_job();
    still_mut(&mut job).accel = adaptive_on(512);
    assert!(
        message(&job).starts_with("Adaptive sampling: "),
        "{}",
        message(&job)
    );
    let mut video = video_job();
    let spp = video_mut(&mut video).samples_per_pixel;
    video_mut(&mut video).accel = adaptive_on(spp);
    assert_eq!(video.validate(), Ok(()));
    video_mut(&mut video).accel = adaptive_on(512);
    assert!(message(&video).starts_with("Adaptive sampling: "));
}

#[test]
fn adaptive_sampling_is_refused_in_a_ray_traced_job() {
    use pleochroma::renderer::engine::{EngineSpec, RayOptions, RenderEngine};
    let mut job = still_job();
    job.engine = EngineSpec {
        engine: RenderEngine::RayTraced,
        ray: RayOptions {
            aa_taps: 4,
            fire: false,
        },
    };
    job.scene.engine = job.engine;
    job.format = 2;
    let still = still_mut(&mut job);
    still.samples_per_pixel = 4;
    assert_eq!(job.validate(), Ok(()));
    still_mut(&mut job).accel = adaptive_on(4);
    assert_eq!(
        message(&job),
        "Adaptive sampling requires Path-Traced rendering."
    );
}

/// An `accel` record with none of its keys reads with acceleration off, since every
/// `RenderAccel` field defaults.
#[test]
fn an_accel_record_without_its_inner_keys_reads_as_off() {
    let mut value = serde_json::to_value(still_job()).unwrap();
    value["kind"]["accel"] = serde_json::json!({});
    let back: RenderJobFile = serde_json::from_value(value).unwrap();
    assert_eq!(back, still_job());
}

/// A job carries the scene's render effects (inclusions, facet surfaces, the faceting
/// machine). They survive the codec, a job without the key reads as no effects, and a record
/// no sender could produce is refused.
#[test]
fn the_scene_effects_round_trip_old_jobs_read_none_and_bad_records_are_refused() {
    use pleochroma::optics::{
        inclusions::spec::InclusionSpec,
        raytracer::surface::{FacetSurface, PolishPreset},
    };

    let job = still_job();
    assert!(job.scene.effects.is_none());
    let mut value = serde_json::to_value(&job).unwrap();
    let scene = value
        .get_mut("scene")
        .and_then(serde_json::Value::as_object_mut)
        .expect("the job has a scene object");
    assert!(
        scene.remove("effects").is_none(),
        "a scene without effects writes no record to the job file"
    );
    let old: RenderJobFile = serde_json::from_value(value).unwrap();
    assert!(old.scene.effects.is_none(), "an old job has no effects");
    assert_eq!(old, job, "and is otherwise the same job");

    let mut busy = still_job();
    busy.scene.effects.inclusions = Some(InclusionSpec {
        preset: "Fine Silk".to_owned(),
        density: 0.35,
        turn_deg: None,
        sheen: None,
        color: None,
    });
    busy.scene.effects.facet_surfaces =
        vec![FacetSurface::from_preset(PolishPreset::Fine, 0.3).packed(); 4];
    busy.scene.effects.machine.arm_offset_deg = 15.0;
    busy.format = crate::job::format_for(&busy);
    let text = crate::codec::to_text(&busy).unwrap();
    assert!(
        written(&busy)["scene"].get("effects").is_some(),
        "a busy scene writes its record"
    );
    let back = crate::codec::from_text(&text).unwrap();
    assert_eq!(back.scene.effects, busy.scene.effects);
    assert_eq!(back, busy);

    let mut bad = busy;
    bad.scene.effects.inclusions.as_mut().unwrap().density = f32::NAN;
    // The scene validator's own sentence, not a second wording from the job.
    assert!(
        message(&bad).starts_with("effects.inclusions.density must be finite in 0..=1"),
        "{}",
        message(&bad)
    );
}
