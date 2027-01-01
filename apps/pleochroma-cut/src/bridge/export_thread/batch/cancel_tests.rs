//! The CPU batch of an export asks for the cancel flag before every sample, so
//! a stop costs no further sample of that thread.

use super::*;
use crate::bridge::{export_thread::scene_snapshot::SceneSnapshot, render_thread::RenderContext};
use pleochroma::optics::raytracer::DEFAULT_FOV_DEG;
use std::sync::atomic::{AtomicUsize, Ordering};

/// The batch of the row test: 8 x 6 pixels of 4 samples.
const WIDTH: u32 = 8;
const HEIGHT: u32 = 6;
const SPP: u32 = 4;

/// Fails if the row tracer asks for the cancel flag less often than before every sample: the
/// stopped pixel, its row or the whole batch is then traced to the end.
#[test]
fn a_stopped_batch_traces_no_sample_after_the_stop() {
    let scene =
        SceneSnapshot::capture(&Mutex::new(RenderContext::default())).expect("Diamond resolves");
    let camera = Camera::new(0.3, 0.2, scene.distance, DEFAULT_FOV_DEG)
        .expect("a fixed pose is a valid camera");
    let material = scene.traced_material();
    let prepared = PreparedMaterial::try_new(&material).expect("Diamond prepares");
    let pixels = (WIDTH * HEIGHT) as usize;
    let trace = |stop: StopCheck<'_>| {
        let mut accum = vec![Vec3::ZERO; pixels];
        let (rows, ..) = render_prepared_batch(
            (WIDTH, HEIGHT),
            (SPP, 0),
            &camera,
            (&scene, &prepared),
            &mut accum,
            (1, RowPlan::ALL, stop),
            scene.lighting_for(&camera, scene.yaw),
        );
        (rows, accum)
    };
    let (rows, clean) = trace(&|| false);
    assert_eq!(rows, HEIGHT as usize, "control: every row is finished");
    assert!(clean[3..].iter().any(|pixel| *pixel != Vec3::ZERO));

    // Three whole pixels of four samples, then two samples of the fourth: the 15th question
    // says stop.
    let asked = AtomicUsize::new(0);
    let (rows, cut) = trace(&|| asked.fetch_add(1, Ordering::SeqCst) + 1 >= 15);
    assert_eq!(asked.load(Ordering::SeqCst), 15, "nothing is asked after");
    assert_eq!(rows, 0, "no row was finished");
    assert_eq!(cut[..3], clean[..3], "what was finished is the clean sum");
    assert!(
        cut[3..].iter().all(|pixel| *pixel == Vec3::ZERO),
        "no pixel after the stop was traced"
    );
}
