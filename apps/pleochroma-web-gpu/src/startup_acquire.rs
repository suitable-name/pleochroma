//! Browser startup tries the spectral device first and the small Ray-Traced device if it
//! cannot use the first one. The failure categories carry browser guidance without backend details.

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AcquireFailure {
    NoAdapter,
    RequestDevice,
}

impl AcquireFailure {
    /// A browser-facing reason to put before the page's reload instruction.
    pub const fn reason(self) -> &'static str {
        match self {
            Self::NoAdapter => {
                "the browser found no WebGPU adapter. Check browser hardware acceleration"
            }
            Self::RequestDevice => {
                "the browser could not start a WebGPU device. Check browser and graphics updates"
            }
        }
    }
}

#[cfg(target_arch = "wasm32")]
impl From<pleochroma::renderer::gpu::GpuAcquireError> for AcquireFailure {
    fn from(error: pleochroma::renderer::gpu::GpuAcquireError) -> Self {
        use pleochroma::renderer::gpu::GpuAcquireError;

        match error {
            GpuAcquireError::NoAdapter(_) => Self::NoAdapter,
            GpuAcquireError::RequestDevice(_) => Self::RequestDevice,
        }
    }
}

/// The Ray-Traced future only runs if the spectral attempt fails. A device request failure
/// from either attempt means the browser provided an adapter at least once.
pub async fn acquire<T>(
    spectral: impl Future<Output = Result<T, AcquireFailure>>,
    ray: impl Future<Output = Result<T, AcquireFailure>>,
) -> Result<T, AcquireFailure> {
    use AcquireFailure::{NoAdapter, RequestDevice};

    match spectral.await {
        Ok(context) => Ok(context),
        Err(spectral) => ray.await.map_err(|ray| match (spectral, ray) {
            (NoAdapter, NoAdapter) => NoAdapter,
            (RequestDevice, _) | (_, RequestDevice) => RequestDevice,
        }),
    }
}

#[cfg(test)]
mod tests {
    use std::{
        cell::Cell,
        future::ready,
        pin::pin,
        task::{Context, Poll, Waker},
    };

    use super::{
        AcquireFailure,
        AcquireFailure::{NoAdapter, RequestDevice},
        acquire,
    };

    fn complete<T>(future: impl Future<Output = T>) -> T {
        let Poll::Ready(value) = pin!(future).poll(&mut Context::from_waker(Waker::noop())) else {
            panic!("test futures must complete on their first poll");
        };
        value
    }

    #[test]
    fn a_spectral_device_skips_the_small_ray_request() {
        let ray_attempts = Cell::new(0);
        let result = complete(acquire(ready(Ok("spectral")), async {
            ray_attempts.set(ray_attempts.get() + 1);
            Ok("ray")
        }));
        assert_eq!(result, Ok("spectral"));
        assert_eq!(ray_attempts.get(), 0);
    }

    #[test]
    fn the_small_ray_device_can_succeed_after_either_failure() {
        for failure in [NoAdapter, RequestDevice] {
            let attempts = Cell::new(0);
            let result = complete(acquire(
                async {
                    attempts.set(attempts.get() + 1);
                    Err(failure)
                },
                async {
                    assert_eq!(attempts.get(), 1, "spectral request goes first");
                    attempts.set(attempts.get() + 1);
                    Ok("ray")
                },
            ));
            assert_eq!(result, Ok("ray"));
            assert_eq!(attempts.get(), 2);
        }
    }

    #[test]
    fn both_failed_requests_give_one_browser_reason() {
        let adapter = "the browser found no WebGPU adapter. Check browser hardware acceleration";
        let device =
            "the browser could not start a WebGPU device. Check browser and graphics updates";
        for (spectral, ray, wanted, reason) in [
            (NoAdapter, NoAdapter, NoAdapter, adapter),
            (NoAdapter, RequestDevice, RequestDevice, device),
            (RequestDevice, NoAdapter, RequestDevice, device),
            (RequestDevice, RequestDevice, RequestDevice, device),
        ] {
            let result = complete(acquire::<()>(ready(Err(spectral)), ready(Err(ray))));
            assert_eq!(result, Err(wanted));
            assert_eq!(result.map_err(AcquireFailure::reason), Err(reason));
        }
    }
}
