//! Named thread start that reports a refusal as an error.
//!
//! `std::thread::spawn` panics when the system refuses a thread. [`spawn_named`] goes through
//! `std::thread::Builder` instead: the thread carries a name and a refused start comes back as an
//! `io::Error` the caller handles in its own way (an accept loop refuses that one connection, a
//! dialog shows the error, and so on).
//!
//! The start step is the [`ThreadStarter`] trait: [`SystemThreads`] really starts the thread,
//! [`RefusingThreads`] refuses the first starts, so a test can reach the error path of any caller
//! that takes a starter.

use std::{
    io,
    sync::atomic::{AtomicUsize, Ordering},
    thread::{Builder, JoinHandle, Scope, ScopedJoinHandle},
};

/// The step that starts a named thread.
pub trait ThreadStarter {
    /// Starts a thread called `name` that runs `body`.
    ///
    /// # Errors
    ///
    /// The error of the system when it refuses the thread. `body` is dropped unrun then.
    fn start<T, F>(&self, name: &str, body: F) -> io::Result<JoinHandle<T>>
    where
        F: FnOnce() -> T + Send + 'static,
        T: Send + 'static;
}

/// Starts real threads through `std::thread::Builder`.
#[derive(Clone, Copy, Debug, Default)]
pub struct SystemThreads;

impl ThreadStarter for SystemThreads {
    fn start<T, F>(&self, name: &str, body: F) -> io::Result<JoinHandle<T>>
    where
        F: FnOnce() -> T + Send + 'static,
        T: Send + 'static,
    {
        Builder::new().name(name.to_owned()).spawn(body)
    }
}

/// A starter that refuses the first `n` starts and starts real threads after that.
///
/// For tests of the error path of a caller: the refusal looks like the one of a system that is
/// out of threads and runs `body` never.
#[derive(Debug)]
pub struct RefusingThreads {
    refuse: AtomicUsize,
}

impl RefusingThreads {
    /// Refuses the next `n` starts.
    #[must_use]
    pub const fn first(n: usize) -> Self {
        Self {
            refuse: AtomicUsize::new(n),
        }
    }

    /// Refuses every start.
    #[must_use]
    pub const fn always() -> Self {
        Self::first(usize::MAX)
    }

    fn check_start(&self, name: &str) -> io::Result<()> {
        let refused = self
            .refuse
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |left| {
                (left > 0).then(|| left.saturating_sub(1))
            })
            .is_ok();
        if refused {
            return Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                format!("the system refused to start thread `{name}`"),
            ));
        }
        Ok(())
    }
}

impl ThreadStarter for RefusingThreads {
    fn start<T, F>(&self, name: &str, body: F) -> io::Result<JoinHandle<T>>
    where
        F: FnOnce() -> T + Send + 'static,
        T: Send + 'static,
    {
        self.check_start(name)?;
        SystemThreads.start(name, body)
    }
}

/// A starter that runs `body` right here, before `start` returns, and hands back a finished
/// thread that holds its result.
///
/// For tests of code that starts a background job: the job has ended when the call returns, so
/// the test needs no wait, no poll and no clock. A `body` that panics unwinds through `start`.
#[cfg(test)]
#[derive(Clone, Copy, Debug, Default)]
pub struct InlineThreads;

#[cfg(test)]
impl ThreadStarter for InlineThreads {
    fn start<T, F>(&self, name: &str, body: F) -> io::Result<JoinHandle<T>>
    where
        F: FnOnce() -> T + Send + 'static,
        T: Send + 'static,
    {
        let result = body();
        Builder::new().name(name.to_owned()).spawn(move || result)
    }
}

/// Starts a thread called `name` that runs `body`.
///
/// # Errors
///
/// The error of the system when it refuses the thread.
pub fn spawn_named<T, F>(name: &str, body: F) -> io::Result<JoinHandle<T>>
where
    F: FnOnce() -> T + Send + 'static,
    T: Send + 'static,
{
    SystemThreads.start(name, body)
}

/// A named start for work borrowing its inputs from a thread scope.
pub trait ScopedThreadStarter {
    /// Start a worker inside `scope`. The scope joins it before returning.
    ///
    /// # Errors
    ///
    /// A refused start discards `body` unrun and returns the system error.
    fn start_scoped<'scope, 'env>(
        &self,
        scope: &'scope Scope<'scope, 'env>,
        name: &str,
        body: impl FnOnce() + Send + 'scope,
    ) -> io::Result<()>;
}

impl ScopedThreadStarter for SystemThreads {
    fn start_scoped<'scope, 'env>(
        &self,
        scope: &'scope Scope<'scope, 'env>,
        name: &str,
        body: impl FnOnce() + Send + 'scope,
    ) -> io::Result<()> {
        spawn_scoped_named(scope, name, body).map(drop)
    }
}

impl ScopedThreadStarter for RefusingThreads {
    fn start_scoped<'scope, 'env>(
        &self,
        scope: &'scope Scope<'scope, 'env>,
        name: &str,
        body: impl FnOnce() + Send + 'scope,
    ) -> io::Result<()> {
        self.check_start(name)?;
        SystemThreads.start_scoped(scope, name, body)
    }
}

/// Starts a thread called `name` inside `scope` that runs `body`, which may borrow from the
/// scope's environment. The scope joins the thread when it ends.
///
/// # Errors
///
/// The error of the system when it refuses the thread.
pub fn spawn_scoped_named<'scope, 'env, T, F>(
    scope: &'scope Scope<'scope, 'env>,
    name: &str,
    body: F,
) -> io::Result<ScopedJoinHandle<'scope, T>>
where
    F: FnOnce() -> T + Send + 'scope,
    T: Send + 'scope,
{
    Builder::new()
        .name(name.to_owned())
        .spawn_scoped(scope, body)
}

#[cfg(test)]
mod tests {
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };

    use super::{InlineThreads, RefusingThreads, ThreadStarter, spawn_named, spawn_scoped_named};

    #[test]
    fn a_scoped_thread_carries_its_name_and_borrows_the_environment() {
        let local = [1, 2, 3];
        let (name, sum) = std::thread::scope(|scope| {
            spawn_scoped_named(scope, "scoped-test-name", || {
                (
                    std::thread::current().name().map(str::to_owned),
                    local.iter().sum::<i32>(),
                )
            })
            .expect("the system starts the thread")
            .join()
            .expect("the thread ends")
        });
        assert_eq!(name.as_deref(), Some("scoped-test-name"));
        assert_eq!(sum, 6);
    }

    #[test]
    fn the_inline_starter_has_run_the_body_when_start_returns() {
        let ran = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&ran);
        let handle = InlineThreads
            .start("inline", move || {
                flag.store(true, Ordering::SeqCst);
                7
            })
            .expect("the result thread starts");
        assert!(
            ran.load(Ordering::SeqCst),
            "the body ran before start returned"
        );
        assert_eq!(handle.join().expect("the thread ends"), 7);
    }

    #[test]
    fn the_thread_carries_the_given_name() {
        let handle = spawn_named("worker-test-name", || {
            std::thread::current().name().map(str::to_owned)
        })
        .expect("the system starts the thread");
        assert_eq!(
            handle.join().expect("the thread ends"),
            Some("worker-test-name".to_owned())
        );
    }

    #[test]
    fn a_refused_start_is_an_error_and_never_runs_the_body() {
        let ran = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&ran);
        let starter = RefusingThreads::always();
        let result = starter.start("refused", move || flag.store(true, Ordering::SeqCst));
        let error = result.expect_err("the start is refused");
        assert_eq!(error.kind(), std::io::ErrorKind::WouldBlock);
        assert!(error.to_string().contains("refused"));
        assert!(!ran.load(Ordering::SeqCst));
    }

    #[test]
    fn the_refusing_starter_starts_for_real_after_its_refusals() {
        let starter = RefusingThreads::first(2);
        assert!(starter.start("one", || 1).is_err());
        assert!(starter.start("two", || 2).is_err());
        let handle = starter.start("three", || 3).expect("the third start works");
        assert_eq!(handle.join().expect("the thread ends"), 3);
    }
}
