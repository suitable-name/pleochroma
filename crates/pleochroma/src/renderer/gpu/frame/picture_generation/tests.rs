//! A picture's configuration is swapped out again on every exit of the call, a panic included.

use std::panic::{AssertUnwindSafe, catch_unwind};

use crate::{
    optics::raytracer::Estimator,
    renderer::gpu::{
        frame::{GpuFrameRenderer, GpuPipelineKind, SortedSwitch},
        merge_tests::renderer_or_skip,
    },
};

/// The configuration a picture generation swaps, as a comparable value.
fn configuration(
    renderer: &GpuFrameRenderer,
) -> (
    SortedSwitch,
    Vec<u32>,
    GpuPipelineKind,
    usize,
    Option<Estimator>,
) {
    (
        renderer.sorted.switch,
        renderer.stage_ends().to_vec(),
        renderer.pipeline_kind(),
        renderer.chunk_budget_bytes,
        renderer.estimator,
    )
}

/// A call that panics inside `with_picture_generation` leaves the
/// renderer on the configuration it had before the call, not on the picture's.
#[test]
fn a_panicking_call_leaves_the_renderers_configuration_as_it_was() {
    let name = "a_panicking_call_leaves_the_renderers_configuration_as_it_was";
    let Some(mut renderer) = renderer_or_skip(name) else {
        return;
    };
    renderer.set_sorted(SortedSwitch::Off);
    renderer.set_stage_ends(Some(vec![2]));
    renderer.set_chunk_budget_bytes(111_111);
    renderer.set_estimator(Some(Estimator::Branching));
    let generation = renderer.picture_generation(None);

    // The renderer moves on to another configuration before the picture's call.
    renderer.set_stage_ends(Some(vec![3]));
    renderer.set_chunk_budget_bytes(222_222);
    renderer.set_estimator(Some(Estimator::ExitCollection));
    let before = configuration(&renderer);
    assert_ne!(before.1, vec![2], "the two configurations differ");

    // The in-call state is recorded, not asserted inside the call: a failed assert there would
    // panic into `catch_unwind` and pass for the deliberate panic.
    let in_call = std::cell::RefCell::new(None);
    let outcome = catch_unwind(AssertUnwindSafe(|| {
        renderer.with_picture_generation(&generation, |renderer| -> Result<(), _> {
            *in_call.borrow_mut() = Some(renderer.stage_ends().to_vec());
            panic!("the call fails");
        })
    }));
    assert!(outcome.is_err(), "the panic reaches the caller");
    assert_eq!(
        in_call.into_inner(),
        Some(vec![2]),
        "the picture's configuration was in force inside the call"
    );
    assert_eq!(configuration(&renderer), before);
}
