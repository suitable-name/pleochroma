use super::*;
use crate::harness_support::refuse_next_thread;
use pleochroma::{
    geometry::{cuts::StandardGemCuts, plane::GpuFacetPlane, tool::ToolPrimitive},
    optics::materials::GemMaterial,
    render_setup::Backdrop,
};
use std::{
    panic::{self, AssertUnwindSafe},
    sync::{Condvar, Mutex, PoisonError, atomic::AtomicUsize},
    thread::{self, ThreadId},
    time::Duration,
};

/// The round brilliant in diamond, with `tools` cut into it.
fn stone<'a>(
    planes: &'a [GpuFacetPlane],
    material: &'a GemMaterial,
    tools: &'a [ToolPrimitive],
) -> PoseScene<'a> {
    PoseScene {
        planes,
        tools,
        frosted: &[],
        girdle_frosted: false,
        material,
        effects: None,
        physics_color: None,
    }
}

/// A 64 x 48 picture of `stone` (3072 pixels, so three slices) on `threads` threads.
fn picture(
    stone: &PoseScene<'_>,
    threads: usize,
    stop: StopCheck<'_>,
) -> Result<Vec<u8>, RayPoseError> {
    render_rgba_at_pose_ray(
        stone,
        (0.6, 1.2, 4.0, 0.0),
        (64, 48),
        (RayOptions::default(), 8),
        PreviewOptics::of(Backdrop::Grey),
        (threads, stop),
    )
}

#[test]
fn a_ray_traced_picture_is_the_same_on_one_and_on_many_threads() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let tool = [ToolPrimitive::ball(Vec3::new(0.0, 0.4, 0.0), 0.4)];
    let pictures = [stone(&planes, &material, &[]), stone(&planes, &material, &tool)].map(|stone| {
        let one = picture(&stone, 1, &|| false).expect("the engine draws the stone");
        assert_eq!(one.len(), 64 * 48 * 4);
        for threads in [0, 2, 7] {
            let other = picture(&stone, threads, &|| false).expect("the engine draws the stone");
            assert!(other == one, "{threads} threads change a byte");
        }
        one
    });
    assert!(pictures[0] != pictures[1], "the tool is drawn");
}

#[test]
fn every_slice_is_traced_once_and_by_more_than_one_thread() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let asked: (Mutex<Vec<ThreadId>>, Condvar) = (Mutex::new(Vec::new()), Condvar::new());
    let stop = || {
        let own = thread::current().id();
        let (ids, told) = &asked;
        let mut ids = ids.lock().unwrap_or_else(PoisonError::into_inner);
        ids.push(own);
        told.notify_all();
        if ids.len() == 1 {
            // The first caller waits for another thread, so one thread cannot take every
            // slice. The time limit only turns a hang into a failure.
            drop(
                told.wait_timeout_while(ids, Duration::from_secs(60), |ids| {
                    ids.iter().all(|id| *id == own)
                })
                .unwrap_or_else(PoisonError::into_inner),
            );
        }
        false
    };
    picture(&stone(&planes, &material, &[]), 3, &stop).expect("the engine draws the stone");
    let ids = asked.0.into_inner().unwrap_or_else(PoisonError::into_inner);
    assert_eq!(ids.len(), 3, "one question for each slice");
    assert!(ids.iter().any(|id| *id != ids[0]), "{ids:?}");
}

#[test]
fn a_stop_after_the_first_slice_gives_no_picture() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let plain = stone(&planes, &material, &[]);
    for threads in [1, 4] {
        for allowed in [0, 1] {
            let asked = AtomicUsize::new(0);
            let stop = || asked.fetch_add(1, Ordering::SeqCst) >= allowed;
            assert_eq!(
                picture(&plain, threads, &stop),
                Err(RayPoseError::Cancelled),
                "{threads} threads, {allowed} slices allowed"
            );
        }
        let asked = AtomicUsize::new(0);
        let stop = || asked.fetch_add(1, Ordering::SeqCst) >= 3;
        assert!(picture(&plain, threads, &stop).is_ok(), "all slices were taken");
    }
}

#[test]
fn a_refused_slice_thread_costs_no_pixel() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let plain = stone(&planes, &material, &[]);
    let one = picture(&plain, 1, &|| false);
    let fault = refuse_next_thread("preview-ray-slices");
    let drawn = picture(&plain, 3, &|| false);
    assert!(fault.reached());
    assert!(drawn.is_ok());
    assert!(drawn == one, "the calling thread draws the whole picture");
}

#[test]
fn a_panic_in_a_slice_goes_on_to_the_callers_guard() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let plain = stone(&planes, &material, &[]);
    let caught = panic::catch_unwind(AssertUnwindSafe(|| {
        picture(&plain, 2, &|| panic!("the slice died"))
    }));
    let payload = caught.expect_err("a panic is not turned into an answer");
    assert!(
        payload
            .downcast_ref::<String>()
            .is_some_and(|text| text.contains("the slice died"))
    );
}
