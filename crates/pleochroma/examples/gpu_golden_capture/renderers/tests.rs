//! The capture's renderer is bound to the capture's own device.

use pleochroma::renderer::gpu::GpuContext;

use super::Renderers;
use crate::Pipeline;

/// Two devices of the machine's adapter, or `None` without a GPU (a failure under
/// `PLEOCHROMA_REQUIRE_GPU=1`).
fn two_devices() -> Option<(GpuContext, GpuContext)> {
    match (GpuContext::acquire(), GpuContext::acquire()) {
        (Ok(first), Ok(second)) => Some((first, second)),
        (Err(error), _) | (_, Err(error)) => {
            assert!(
                std::env::var_os("PLEOCHROMA_REQUIRE_GPU").is_none_or(|value| value != "1"),
                "PLEOCHROMA_REQUIRE_GPU=1 but no GPU: {error}"
            );
            eprintln!("SKIP: no GPU: {error}");
            None
        }
    }
}

/// A renderer built on another device of the same adapter, whose label reads
/// the same, is refused for every pipeline; built on the capture's device it is accepted. Fails
/// when the check compares adapter labels: the foreign device is then accepted.
#[test]
fn a_renderer_on_a_second_device_with_the_same_label_is_refused() {
    let Some((capture, other)) = two_devices() else {
        return;
    };
    assert_eq!(
        capture.adapter.get_info().name,
        other.adapter.get_info().name
    );
    for pipeline in [Pipeline::Megakernel, Pipeline::Staged, Pipeline::Event] {
        let foreign = Renderers::build(&other, pipeline).expect("the renderer builds");
        let own_label = foreign
            .bound_adapter(&other)
            .expect("the renderer's own device is accepted");
        let reason = foreign
            .bound_adapter(&capture)
            .expect_err("another device with the same label");
        assert!(reason.contains(&own_label), "{reason}");
    }
}

/// Without a renderer there is no observed device, so nothing can be
/// published for one.
#[test]
fn a_run_without_a_renderer_observes_no_device() {
    let Some((capture, _)) = two_devices() else {
        return;
    };
    let renderers = Renderers {
        megakernel: None,
        event: None,
        pipeline: "megakernel",
        submitted: Vec::new(),
    };
    assert!(renderers.bound_adapter(&capture).is_err());
}
