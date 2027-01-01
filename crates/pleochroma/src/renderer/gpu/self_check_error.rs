//! The failure of a GPU self-check that could not produce a measurement.
//!
//! A self-check dispatches a kernel and reads its output back. When the queue refuses the
//! submission, the poll times out, the mapping fails or the device recorded a failure, the output
//! is not a measurement. The check returns a [`SelfCheckError`] naming itself and the cause, and
//! the entry point that runs the checks (the `gpu_equivalence_harness` example, the unit tests)
//! reports it as a failed check instead of unwinding.

use super::compute::ComputeWaitError;

/// Why a self-check could not produce a measurement; the text names the check and the cause.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelfCheckError {
    message: String,
}

impl SelfCheckError {
    /// An error with the given text, which names the failing check.
    #[must_use]
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }

    /// The text: the failing check and the cause.
    #[must_use]
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl std::fmt::Display for SelfCheckError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for SelfCheckError {}

impl From<ComputeWaitError> for SelfCheckError {
    fn from(error: ComputeWaitError) -> Self {
        Self::new(format!("the dispatch failed: {error}"))
    }
}

impl From<super::compute::UploadError> for SelfCheckError {
    fn from(error: super::compute::UploadError) -> Self {
        Self::new(format!("the upload failed: {error}"))
    }
}

/// The outcome of a step of a self-check: the value, or the failure that names the check.
pub type SelfCheck<T> = Result<T, SelfCheckError>;

/// Names the check on a failed step of a self-check.
pub trait InCheck<T> {
    /// The same result, with the text of an error prefixed by `check`.
    ///
    /// # Errors
    ///
    /// The error of `self`, as a [`SelfCheckError`] whose text starts with `check`.
    fn in_check(self, check: &str) -> SelfCheck<T>;
}

impl<T, E: Into<SelfCheckError>> InCheck<T> for Result<T, E> {
    fn in_check(self, check: &str) -> SelfCheck<T> {
        self.map_err(|error| {
            let error: SelfCheckError = error.into();
            SelfCheckError::new(format!("{check}: {}", error.message))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn in_check_prefixes_the_name_of_the_failing_check() {
        let failed: Result<(), ComputeWaitError> = Err(ComputeWaitError::NotSubmitted);
        let error = failed.in_check("dispersion::run").unwrap_err();
        assert_eq!(
            error.message(),
            "dispersion::run: the dispatch failed: the GPU did not accept the submission"
        );
        assert_eq!(error.to_string(), error.message());
    }

    /// A dimension beyond `u32` is a typed upload error that a self-check
    /// reports as a failed check, and that a frame declines, instead of an `expect` panic.
    #[cfg(target_pointer_width = "64")]
    #[test]
    fn an_oversized_upload_dimension_is_a_typed_error_not_a_panic() {
        use super::super::compute::gpu_size;

        let oversized = usize::try_from(u64::from(u32::MAX) + 1).expect("64-bit usize");
        assert_eq!(
            gpu_size(oversized - 1, "hdr env dims", "the env-map width").ok(),
            Some(u32::MAX)
        );
        let error = gpu_size(oversized, "hdr env dims", "the env-map width").unwrap_err();
        let failed: Result<u32, _> = Err(error);
        let check = failed.in_check("hdr_env_radiance").unwrap_err();
        assert_eq!(
            check.message(),
            "hdr_env_radiance: the upload failed: upload of hdr env dims: the env-map width does not fit a 32-bit GPU size"
        );
    }

    #[test]
    fn in_check_keeps_a_value() {
        let kept: Result<u32, SelfCheckError> = Ok(7);
        assert_eq!(kept.in_check("x").ok(), Some(7));
    }
}
