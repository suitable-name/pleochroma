//! What ffmpeg's status file says about the frames it has encoded.

use std::{
    fs::File,
    io::{self, Read, Seek, SeekFrom},
    path::Path,
    time::{Duration, Instant},
};

/// The end of the file at `path`, at most 16 KiB.
pub(super) fn read_tail(path: &Path) -> io::Result<Vec<u8>> {
    const LIMIT: u64 = 16 * 1024;
    let mut file = File::open(path)?;
    let len = file.metadata()?.len();
    file.seek(SeekFrom::Start(len.saturating_sub(LIMIT)))?;
    let mut bytes = Vec::new();
    file.take(LIMIT).read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// The number of the last `frame=` line of ffmpeg's status.
pub(super) fn latest_frame(status: &[u8]) -> Option<usize> {
    String::from_utf8_lossy(status)
        .lines()
        .rev()
        .find_map(|line| line.strip_prefix("frame=")?.trim().parse().ok())
}

/// The encoded frames of a status that ffmpeg has finished, `None` while it has not.
pub(super) fn encoded_frames(status: &[u8]) -> Option<usize> {
    let finished = String::from_utf8_lossy(status)
        .lines()
        .any(|line| line.trim() == "progress=end");
    if finished { latest_frame(status) } else { None }
}

/// Reads the share of encoded frames from ffmpeg's status, at most every 250 ms.
pub(super) struct TailShare {
    /// The frames that ffmpeg has to encode.
    pub(super) total: usize,
    /// No read before this instant.
    pub(super) next: Option<Instant>,
}

impl TailShare {
    /// The share of encoded frames at `now`, at most 1.
    ///
    /// `None` before the next read is due, when `read` fails and when its text names no frame.
    pub(super) fn poll(
        &mut self,
        now: Instant,
        read: impl FnOnce() -> io::Result<Vec<u8>>,
    ) -> Option<f32> {
        if self.next.is_some_and(|next| now < next) {
            return None;
        }
        self.next = Some(now + Duration::from_millis(250));
        let frame = latest_frame(&read().ok()?)?;
        Some((frame as f32 / self.total.max(1) as f32).min(1.0))
    }
}
