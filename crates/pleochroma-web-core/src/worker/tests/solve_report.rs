//! A failed field solve in a render Worker's chunk.

use super::{init, spec, ticking_clock};
use crate::{
    protocol::{FromWorker, ToWorker, WorkerRole},
    render::{ChunkRange, ChunkTrace, trace_chunk_in_slices},
    scene::{MaterialSpec, OwnedScene},
};
use pleochroma::{
    optics::raytracer::InjectedFieldSolveFailure,
    renderer::{
        cpu_frame::trace_pixels_interleaved_surface_reported,
        frame_scene::{PixelPartition, SampleRange, StoneExtras},
    },
};

/// Fails if the Worker refuses the whole chunk (a `SceneError`) or drops the count of failed
/// field solves.
#[test]
fn a_failed_solve_keeps_the_chunk_and_is_counted_in_the_reply() {
    let mut stone = spec(None);
    stone.material = MaterialSpec::catalogue("Zircon");
    stone.max_bounces = 1;
    let clock = ticking_clock();
    let mut handler = init(WorkerRole::Render);
    let set = ToWorker::SetScene {
        scene_id: 1,
        spec: stone.clone(),
    };
    assert_eq!(handler.handle(set, &clock), None);
    let chunk = || ToWorker::TraceChunk {
        scene_id: 1,
        first_pixel: 0,
        stride: 1,
        sample_offset: 0,
        spp: 2,
    };
    let Some(FromWorker::ChunkResult { sums: clean, .. }) = handler.handle(chunk(), &clock) else {
        panic!("control: a chunk without a failure is a plain result");
    };

    let _injected = InjectedFieldSolveFailure::channel(3);
    let Some(FromWorker::ChunkResultIncomplete {
        sums,
        pixels_failed,
        solves_failed,
        ..
    }) = handler.handle(chunk(), &clock)
    else {
        panic!("the chunk keeps its sums and counts what it lost");
    };
    // The library's frame entry is the reference for which pixels lost light.
    let scene = OwnedScene::build(&stone, None).expect("builds");
    let report = trace_pixels_interleaved_surface_reported(
        &scene.frame_scene(),
        StoneExtras {
            tools: scene.tools(),
            fluorescence: scene.fluorescence(),
            surface: scene.surface_scene(),
        },
        scene.plane_soa(),
        PixelPartition {
            first_pixel: 0,
            stride: 1,
        },
        SampleRange::new(0, 2),
    )
    .expect("a valid frame")
    .solve_report;
    assert!(report.pixel_count() > 0 && report.pixel_count() < 24);
    assert_eq!(pixels_failed as usize, report.pixel_count());
    assert_eq!(solves_failed, report.solve_count());
    for (pixel, (now, before)) in (0u32..).zip(sums.iter().zip(&clean)) {
        if report.pixel(pixel).is_none() {
            assert_eq!(
                now.map(f32::to_bits),
                before.map(f32::to_bits),
                "pixel {pixel}"
            );
        }
    }
    // Row groups merge to the same report.
    let range = ChunkRange {
        first_pixel: 0,
        stride: 1,
        sample_offset: 0,
        spp: 2,
    };
    let ChunkTrace::Incomplete(_, grouped) = trace_chunk_in_slices(&scene, range, 4, &|| false)
    else {
        panic!("the grouped chunk is incomplete too");
    };
    assert_eq!(grouped, report);
}
