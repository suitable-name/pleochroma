use super::{EwKernel, Key, PublishedPipelines};

#[test]
fn pipeline_publication_waits_for_validation_and_the_matching_device_generation() {
    use std::{
        cell::Cell,
        task::{Context, Poll, Waker},
    };

    let key = Key::Transport(EwKernel::Generate, 0);
    let sibling_class = Key::Transport(EwKernel::Generate, 1);
    let unrelated = Key::Transport(EwKernel::Finalize, 0);
    let mut cache = PublishedPipelines::new(1);
    let ready = Cell::new(None);
    let mut pending = std::pin::pin!(std::future::poll_fn(|_| ready
        .take()
        .map_or(Poll::Pending, Poll::Ready)));
    let mut cx = Context::from_waker(Waker::noop());
    let publishes = Cell::new(0);
    let publish = |value| {
        publishes.set(publishes.get() + 1);
        value
    };

    assert!(pending.as_mut().poll(&mut cx).is_pending());
    assert_eq!(cache.entries.get(&key), None);
    assert_eq!(
        cache.publish(&1, unrelated, Ok::<_, &str>("finalize"), publish),
        Ok(true)
    );
    assert_eq!(
        cache.publish(&1, sibling_class, Ok::<_, &str>("other class"), publish),
        Ok(true)
    );
    assert_eq!(cache.entries.get(&key), None);

    ready.set(Some(Err("late validation failure")));
    let Poll::Ready(failure) = pending.as_mut().poll(&mut cx) else {
        panic!("failure should be ready");
    };
    assert_eq!(
        cache.publish(&1, key, failure, publish),
        Err("late validation failure")
    );
    assert_eq!(publishes.get(), 2);
    assert_eq!(cache.entries.get(&unrelated), Some(&"finalize"));
    assert_eq!(cache.entries.get(&sibling_class), Some(&"other class"));

    assert_eq!(
        cache.publish(&1, key, Ok::<_, &str>("retried"), publish),
        Ok(true)
    );
    assert_eq!(
        cache.publish(&1, key, Ok::<_, &str>("second completion"), publish),
        Ok(true)
    );
    assert_eq!(cache.entries.get(&key), Some(&"retried"));
    assert_eq!(publishes.get(), 3);

    cache.set_device(2);
    assert_eq!(
        cache.publish(&1, key, Ok::<_, &str>("obsolete"), publish),
        Ok(false)
    );
    assert!(cache.entries.is_empty());
    assert_eq!(
        cache.publish(&2, key, Ok::<_, &str>("replacement device"), publish),
        Ok(true)
    );
    assert_eq!(cache.entries.get(&key), Some(&"replacement device"));
    assert_eq!(publishes.get(), 4);
}

/// Asking for a pipeline or the reduction before `ensure` built it is a typed
/// `EwError::Declined`, not a panic.
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn a_pipeline_asked_for_before_it_was_prepared_is_a_typed_error_not_a_panic() {
    use super::{EwError, EwPipelines};
    use crate::renderer::gpu::test_support::context_or_skip;

    let name = "a_pipeline_asked_for_before_it_was_prepared_is_a_typed_error_not_a_panic";
    let Some(ctx) = context_or_skip(name) else {
        return;
    };
    let cache = EwPipelines::new(&ctx, true);
    let kernel = EwKernel::Generate;
    let missing = cache.get(kernel, 0).expect_err("nothing is prepared yet");
    assert!(
        matches!(&missing, EwError::Declined(text) if text.contains("was not prepared")),
        "{missing:?}"
    );
    let reduce = cache
        .reduce_pipeline()
        .expect_err("the reduction is not prepared yet");
    assert!(matches!(reduce, EwError::Declined(_)), "{reduce:?}");
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn scoped_pipeline_rejection_is_not_cached_and_the_same_key_can_retry() {
    use super::{EwError, EwPipelines, PipelineSource};
    use crate::renderer::gpu::test_support::context_or_skip;

    const VALID: &str = "@compute @workgroup_size(1) fn cs() {}";
    let name = "scoped_pipeline_rejection_is_not_cached_and_the_same_key_can_retry";
    let Some(ctx) = context_or_skip(name) else {
        return;
    };
    let mut cache = EwPipelines::new(&ctx, true);
    let (a, b) = (EwKernel::Generate, EwKernel::Finalize);
    let source = |source| PipelineSource {
        label: name,
        source,
        entry: "cs",
        constants: &[],
    };
    let result = pollster::block_on(cache.ensure_variant(
        &ctx,
        Key::Transport(a, 0),
        source("unexpected token"),
        || {},
    ));
    assert!(matches!(result, Err(EwError::KernelCompile { kernel, class: 0, .. }) if kernel == a));
    assert!(!cache.contains(a, 0));
    assert_eq!(ctx.failure(), None);

    for kernel in [b, a] {
        pollster::block_on(cache.ensure_variant(
            &ctx,
            Key::Transport(kernel, 0),
            source(VALID),
            || {},
        ))
        .expect("valid pipeline is published");
    }
    assert!(cache.contains(a, 0));
    assert!(cache.contains(b, 0));

    let replacement = crate::renderer::gpu::test_support::low_limit_context(
        &ctx,
        ctx.device.limits().max_storage_buffer_binding_size,
    );
    let mut same_callbacks = ctx.clone();
    same_callbacks.device = replacement.device.clone();
    same_callbacks.queue = replacement.queue.clone();
    pollster::block_on(cache.ensure_variant(
        &same_callbacks,
        Key::Transport(a, 0),
        source(VALID),
        || {},
    ))
    .expect("valid pipeline is published on the replacement device");
    assert!(cache.contains(a, 0));
    assert!(
        !cache.contains(b, 0),
        "the same callback identity cannot authorize a different device"
    );

    pollster::block_on(cache.ensure_variant(
        &replacement,
        Key::Transport(b, 0),
        source(VALID),
        || {},
    ))
    .expect("valid pipeline is published for the other generation");
    assert!(cache.contains(b, 0));
    assert!(
        !cache.contains(a, 0),
        "different failure callbacks identify another acquisition"
    );
}
