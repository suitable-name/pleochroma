//! The one place the remote paths build the accumulator a worker's frames fold into.
//!
//! `Accumulator::new` panics when `width * height * 12` bytes cannot travel as one wire
//! message (`framing::MAX_FRAME_LEN`, 512 MiB). The export dialog accepts up to
//! `MAX_EXPORT_DIM` on both sides (8192 x 8192 is 768 MiB of radiance), so a remote lane
//! must take the fallible form and report the size instead of taking the process down.

use pleochroma_net::client::{Accumulator, LentBuffers};
use std::sync::{Arc, Mutex};

/// A shared, empty accumulator for a `width * height` remote render.
///
/// # Errors
///
/// A message naming the size when the frame is too large to travel as one message; the
/// caller turns it into its own failure (a failed lane, a failed probe, a shortfall).
pub fn remote_accumulator(width: u32, height: u32) -> Result<Arc<Mutex<Accumulator>>, String> {
    lent_remote_accumulator(width, height, LentBuffers::default())
        .map(|accumulator| Arc::new(Mutex::new(accumulator)))
}

/// An empty accumulator for a `width * height` remote render that reuses what `lent` holds.
///
/// # Errors
///
/// As [`remote_accumulator`].
pub fn lent_remote_accumulator(
    width: u32,
    height: u32,
    lent: LentBuffers,
) -> Result<Accumulator, String> {
    Accumulator::with_lent(width, height, lent).map_err(|_| {
        format!("A picture of {width}x{height} pixels is too large to render on the coordinator")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An export size the dialog accepts (8192 x 8192, 768 MiB of
    /// radiance) is refused with a message instead of panicking, and a usual size builds.
    #[test]
    fn an_oversized_remote_frame_is_an_error_not_a_panic() {
        let Err(message) = remote_accumulator(8192, 8192) else {
            panic!("768 MiB exceeds the frame cap");
        };
        assert!(message.contains("8192x8192"), "{message}");
        let accumulator = remote_accumulator(1920, 1080).expect("a usual size builds");
        let mut guard = accumulator.lock().unwrap();
        guard.begin_request(1);
        assert_eq!(guard.buffer().len(), 1920 * 1080);
    }

    /// One builder words the refusal for every remote path.
    #[test]
    fn every_remote_path_words_an_oversized_picture_the_same() {
        let expected = "A picture of 8192x8192 pixels is too large to render on the coordinator";
        assert_eq!(
            remote_accumulator(8192, 8192).err().as_deref(),
            Some(expected)
        );
        assert_eq!(
            lent_remote_accumulator(8192, 8192, LentBuffers::default())
                .err()
                .as_deref(),
            Some(expected)
        );
        assert!(remote_accumulator(1920, 1080).is_ok());
    }
}
