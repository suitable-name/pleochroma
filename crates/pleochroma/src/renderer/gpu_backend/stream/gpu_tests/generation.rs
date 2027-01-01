//! Native coverage of re-entering with a prepared picture's selected GPU generation.

use super::{Spec, acquire_or_skip, alone, bits, stream_item};
use crate::{
    geometry::cuts::StandardGemCuts,
    optics::materials::GemMaterial,
    renderer::{
        gpu::frame::{ChunkCursor, GpuPipelineKind, TimingKeyMode},
        gpu_backend::{
            recovery::COOL_DOWN,
            stream::{
                StreamItem,
                engine::{GpuStepper, StreamParams},
                feeder::{Fault, Stepper},
            },
        },
    },
};
use glam::Vec3;

fn trace_remaining(
    step: &mut GpuStepper<'_>,
    item: &StreamItem,
    cursor: &mut ChunkCursor,
    mut index: usize,
    kind: GpuPipelineKind,
    pixels: &mut [Vec3],
) {
    step.with_bound(item, |step, bound| {
        assert_eq!(bound.effective_pipeline(), kind);
        loop {
            let from = cursor.first_pixel;
            let (chunk, last) = step
                .dispatch(bound, cursor, index)
                .expect("dispatch under the pinned generation");
            step.drain(&chunk, item.samples, Some(pixels))
                .expect("drain the tested chunk");
            if last {
                assert!(from < pixels.len());
                break;
            }
            assert!(from < cursor.first_pixel && cursor.first_pixel < pixels.len());
            index += 1;
        }
    })
    .expect("bind the same generation on re-entry");
}

#[test]
fn pipeline_setters_before_dispatch_and_after_yield_preserve_a_picture_generation() {
    let name = "pipeline_setters_before_dispatch_and_after_yield_preserve_a_picture_generation";
    let Some(backend) = acquire_or_skip(name) else {
        return;
    };
    let planes = StandardGemCuts::standard_round_brilliant();
    let spec = Spec::new(GemMaterial::diamond(), 0.35, (8, 8), 3, 1);
    let item = stream_item(0, &spec, &planes);
    let mutex = backend.renderer.as_ref().expect("renderer");
    backend.set_pipeline_kind(GpuPipelineKind::Wavefront);
    let wavefront_available = backend
        .lock_renderer(mutex)
        .expect("renderer")
        .pipeline_kind()
        == GpuPipelineKind::Wavefront;
    if !crate::renderer::gpu::test_support::able_or_skip(
        name,
        wavefront_available,
        "cannot run the legacy wavefront pipeline",
    ) {
        return;
    }
    let wavefront = alone(&backend, &spec, &planes);
    backend.set_pipeline_kind(GpuPipelineKind::Megakernel);
    let megakernel = alone(&backend, &spec, &planes);
    assert!(megakernel.iter().any(|pixel| *pixel != Vec3::ZERO));
    backend
        .lock_renderer(mutex)
        .expect("renderer")
        .set_chunk_budget_bytes(1);

    let mut step = GpuStepper::new(
        &backend,
        mutex,
        StreamParams {
            ring: 2,
            timing: TimingKeyMode::Fine,
            hint: None,
        },
    );
    let mut pixels = vec![Vec3::ZERO; spec.pixels()];
    let mut cursor = ChunkCursor::default();
    step.acquire().expect("first turn");
    step.admit(&item).expect("choose the megakernel");
    step.with_bound(&item, |step, bound| {
        assert_eq!(bound.effective_pipeline(), GpuPipelineKind::Megakernel);
        backend.set_pipeline_kind(GpuPipelineKind::Wavefront);
        let (chunk, last) = step
            .dispatch(bound, &mut cursor, 0)
            .expect("setter precedes dispatch");
        assert!(!last && cursor.first_pixel > 0 && cursor.first_pixel < pixels.len());
        step.drain(&chunk, item.samples, Some(&mut pixels))
            .expect("drain first chunk");
    })
    .expect("bind before the setter");
    assert!(step.configuration_changed());

    step.release();
    // A real foreign request applies the new kernel and reuses the scene storage.
    assert_eq!(bits(&alone(&backend, &spec, &planes)), bits(&wavefront));
    step.acquire().expect("turn after the foreign request");
    trace_remaining(
        &mut step,
        &item,
        &mut cursor,
        1,
        GpuPipelineKind::Megakernel,
        &mut pixels,
    );
    step.end_picture();
    step.release();
    assert_eq!(bits(&pixels), bits(&megakernel));

    step.acquire().expect("next picture turn");
    step.admit(&item).expect("choose the new pipeline");
    pixels.fill(Vec3::ZERO);
    trace_remaining(
        &mut step,
        &item,
        &mut cursor,
        0,
        GpuPipelineKind::Wavefront,
        &mut pixels,
    );
    step.end_picture();
    step.release();
    assert_eq!(bits(&pixels), bits(&wavefront));
}

#[test]
fn recovering_between_stream_turns_refuses_the_old_picture_before_dispatch() {
    let name = "recovering_between_stream_turns_refuses_the_old_picture_before_dispatch";
    let Some(backend) = acquire_or_skip(name) else {
        return;
    };
    let planes = StandardGemCuts::standard_round_brilliant();
    let spec = Spec::new(GemMaterial::diamond(), 0.35, (8, 8), 3, 1);
    let item = stream_item(0, &spec, &planes);
    let expected = alone(&backend, &spec, &planes);
    let mutex = backend.renderer.as_ref().expect("renderer");
    backend
        .lock_renderer(mutex)
        .expect("renderer")
        .set_chunk_budget_bytes(1);
    let mut step = GpuStepper::new(
        &backend,
        mutex,
        StreamParams {
            ring: 2,
            timing: TimingKeyMode::Fine,
            hint: None,
        },
    );
    let mut cursor = ChunkCursor::default();
    step.acquire().expect("first turn");
    step.admit(&item).expect("old device admits the picture");
    step.with_bound(&item, |step, bound| {
        let (chunk, last) = step
            .dispatch(bound, &mut cursor, 0)
            .expect("first old-device chunk");
        assert!(!last);
        step.drain(&chunk, item.samples, None)
            .expect("no chunk in flight");
    })
    .expect("bind on the original device");
    let partial = (cursor.first_pixel, cursor.chunk_index);
    step.release();

    backend.mark_lost_for_test();
    backend.clock.advance(COOL_DOWN * 2);
    assert!(backend.try_recover());
    step.acquire().expect("turn on a replacement renderer");
    assert!(matches!(
        step.with_bound(&item, |_, _| panic!(
            "the old picture must never bind on a new device"
        )),
        Err(Fault::Picture(_))
    ));
    assert_eq!((cursor.first_pixel, cursor.chunk_index), partial);
    step.end_picture();
    step.admit(&item)
        .expect("next eligible picture selects replacement generation");
    let mut pixels = vec![Vec3::ZERO; spec.pixels()];
    trace_remaining(
        &mut step,
        &item,
        &mut ChunkCursor::default(),
        0,
        GpuPipelineKind::Megakernel,
        &mut pixels,
    );
    step.end_picture();
    step.release();
    assert_eq!(bits(&pixels), bits(&expected));
}
