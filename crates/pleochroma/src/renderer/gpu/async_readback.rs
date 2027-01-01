//! Owns one async staging-buffer map through registration and disposal of its mapped range.

struct UnmapOnDrop<F: FnOnce()>(Option<F>);

impl<F: FnOnce()> Drop for UnmapOnDrop<F> {
    fn drop(&mut self) {
        if let Some(release) = self.0.take() {
            release();
        }
    }
}

/// Arms cleanup before registering a map. The registered callback must own only a
/// completion sender for this request. A late callback then reaches its old receiver
/// even if another request on the same buffer has already registered a new callback.
pub(super) async fn with_registered_map<T, E, M: Future<Output = Result<(), E>>>(
    release: impl FnOnce(),
    register: impl FnOnce() -> M,
    read_copy: impl FnOnce() -> Result<T, E>,
) -> Result<T, E> {
    let _unmap = UnmapOnDrop(Some(release));
    register().await?;
    read_copy()
}

#[cfg(test)]
mod tests {
    use super::with_registered_map;
    use std::{
        cell::{Cell, RefCell},
        pin::Pin,
        rc::Rc,
        task::{Context, Poll, Waker},
    };

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Failure {
        Timeout,
        Lost,
        Cancelled,
    }

    #[derive(Default)]
    struct FakeBuffer {
        active: Cell<Option<u32>>,
        released: RefCell<Vec<u32>>,
    }

    type Completion = Rc<Cell<Option<Result<(), Failure>>>>;

    fn start(
        buffer: &FakeBuffer,
        generation: u32,
        result: Completion,
    ) -> Pin<Box<dyn Future<Output = Result<u32, Failure>> + '_>> {
        Box::pin(with_registered_map(
            move || {
                assert_eq!(buffer.active.replace(None), Some(generation));
                buffer.released.borrow_mut().push(generation);
            },
            move || {
                assert_eq!(buffer.active.replace(Some(generation)), None);
                std::future::poll_fn(move |_| result.take().map_or(Poll::Pending, Poll::Ready))
            },
            move || {
                assert_eq!(buffer.active.get(), Some(generation));
                Ok(generation)
            },
        ))
    }

    #[test]
    fn dropping_a_map_before_or_after_its_callback_releases_only_that_generation() {
        for complete_before_drop in [false, true] {
            let buffer = FakeBuffer::default();
            let first_completion = Completion::default();
            let mut first = start(&buffer, 1, Rc::clone(&first_completion));
            let mut cx = Context::from_waker(Waker::noop());
            assert!(first.as_mut().poll(&mut cx).is_pending());
            if complete_before_drop {
                first_completion.set(Some(Ok(())));
            }
            drop(first);
            assert_eq!(buffer.active.get(), None);

            let second_completion = Completion::default();
            let mut second = start(&buffer, 2, Rc::clone(&second_completion));
            assert!(second.as_mut().poll(&mut cx).is_pending());
            if !complete_before_drop {
                first_completion.set(Some(Ok(())));
            }
            assert!(second.as_mut().poll(&mut cx).is_pending());
            second_completion.set(Some(Ok(())));
            assert_eq!(second.as_mut().poll(&mut cx), Poll::Ready(Ok(2)));
            assert_eq!(*buffer.released.borrow(), [1, 2]);
        }
    }

    #[test]
    fn a_map_releases_once_on_timeout_loss_and_live_cancellation() {
        for error in [Failure::Timeout, Failure::Lost, Failure::Cancelled] {
            let buffer = FakeBuffer::default();
            let mut cx = Context::from_waker(Waker::noop());
            let never_polled = start(&buffer, 1, Completion::default());
            drop(never_polled);
            assert!(buffer.released.borrow().is_empty());

            let completion = Completion::default();
            let mut first = start(&buffer, 2, Rc::clone(&completion));
            assert!(first.as_mut().poll(&mut cx).is_pending());
            completion.set(Some(Err(error)));
            assert_eq!(first.as_mut().poll(&mut cx), Poll::Ready(Err(error)));
            drop(first);
            assert_eq!(buffer.active.get(), None);
            let retry = Completion::default();
            retry.set(Some(Ok(())));
            assert_eq!(
                std::pin::pin!(start(&buffer, 3, retry)).poll(&mut cx),
                Poll::Ready(Ok(3))
            );
            assert_eq!(*buffer.released.borrow(), [2, 3]);
        }
    }
}
