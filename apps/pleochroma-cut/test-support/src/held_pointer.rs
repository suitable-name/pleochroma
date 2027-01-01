//! A pointer gesture that always lets go.
//!
//! The release runs whatever the moves between press and release did, so the next action never
//! sees a held button. The release is a guard that runs on drop, so a failed move, an early
//! return and a panic in the body all release the pointer.

/// Runs the release of a gesture when it goes out of scope.
struct Release<'a, S, R: FnOnce(&mut S)> {
    state: &'a mut S,
    release: Option<R>,
}

impl<S, R: FnOnce(&mut S)> Drop for Release<'_, S, R> {
    fn drop(&mut self) {
        if let Some(release) = self.release.take() {
            release(self.state);
        }
    }
}

/// Runs `press`, then `body`, then `release`, and returns the body's result. `release` runs when
/// `body` fails or panics too.
///
/// # Errors
///
/// The body's error, after the release.
pub fn held<S, T>(
    state: &mut S,
    press: impl FnOnce(&mut S),
    body: impl FnOnce(&mut S) -> Result<T, String>,
    release: impl FnOnce(&mut S),
) -> Result<T, String> {
    press(state);
    let guard = Release {
        state,
        release: Some(release),
    };
    body(&mut *guard.state)
}
