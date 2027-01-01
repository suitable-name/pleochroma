//! The animated GIF that stands in for the MP4.
//!
//! It shows at most 50 pictures a second, has the length of the video, and repeats without end.
//! Its pictures are sRGB, whatever the color space of the frames.

use std::{
    fs::File,
    io::{self, Write},
};

use pleochroma::color::{ColorSpace, reencode_rgba8};

use super::EncodeJob;
use crate::publish::StagedFile;

/// One shown picture of the GIF: which frame, and for how many hundredths of a second.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct GifShot {
    /// The index of the frame.
    pub(super) frame: usize,
    /// How long it is shown.
    pub(super) hundredths: u32,
}

/// The pictures of the GIF of `total` frames at `fps`, in order.
///
/// Every `frame` of the list is below `total`, and the frames never go down. An `fps` of 0 counts
/// as 1. Above 50 frames a second, frames are left out, and the last picture is the last frame.
pub(super) fn gif_shots(total: usize, fps: u32) -> Vec<GifShot> {
    let fps = u64::from(fps.max(1));
    let frames = u64::try_from(total).unwrap_or(u64::MAX);
    if frames == 0 {
        return Vec::new();
    }
    // The end of frame `n - 1` in hundredths of a second, rounded to the nearest.
    let at = |n: u64| (n * 100 + fps / 2) / fps;
    let shot = |frame: u64, hundredths: u64| GifShot {
        frame: usize::try_from(frame).unwrap_or(usize::MAX),
        hundredths: u32::try_from(hundredths).unwrap_or(u32::MAX),
    };
    if fps <= 50 {
        return (0..frames).map(|n| shot(n, at(n + 1) - at(n))).collect();
    }
    let length = at(frames);
    let count = (length / 2).max(1);
    (0..count)
        .map(|k| {
            if k + 1 < count {
                shot(2 * k * fps / 100, 2)
            } else {
                shot(frames - 1, length.saturating_sub(2 * (count - 1)).max(2))
            }
        })
        .collect()
}

/// The image crate finalizes its GIF when the encoder drops. Capture errors from that write
/// through this adapter. In particular, a failed trailer never reaches a public filename.
struct GifWriter<'a> {
    file: io::BufWriter<&'a mut File>,
    error: Option<io::Error>,
}

impl Write for GifWriter<'_> {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.file.write_all(data).map_or_else(
            |error| {
                self.error = Some(error);
                // The encoder's drop must finish without panicking on a trailer write.
                Ok(data.len())
            },
            |()| Ok(data.len()),
        )
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

/// Writes the frames of `job` as a GIF into `stage`.
///
/// `progress` gets the share of the frames that are encoded, after each one.
pub(super) fn mux_gif(
    job: &EncodeJob<'_>,
    stage: &mut StagedFile,
    mut is_cancelled: impl FnMut() -> bool,
    progress: &mut dyn FnMut(f32),
) -> Result<(), String> {
    use image::{
        Delay, Frame,
        codecs::gif::{GifEncoder, Repeat},
    };
    let total = job.frame_paths.len();
    if total == 0 {
        return Err("There are no frames to encode".into());
    }
    let mut output = GifWriter {
        file: io::BufWriter::with_capacity(
            64 * 1024,
            stage.file().map_err(|error| error.to_string())?,
        ),
        error: None,
    };
    {
        let mut encoder = GifEncoder::new_with_speed(&mut output, 10);
        // Before the first frame this only notes the wish and cannot fail.
        encoder
            .set_repeat(Repeat::Infinite)
            .map_err(|error| error.to_string())?;
        for shot in gif_shots(total, job.fps) {
            if is_cancelled() {
                return Err("Video encoding was cancelled".into());
            }
            let path = &job.frame_paths[shot.frame];
            let mut decoded = image::open(path)
                .map_err(|error| format!("{}: {error}", path.display()))?
                .to_rgba8();
            reencode_rgba8(&mut decoded, job.color_space, ColorSpace::Srgb);
            // A whole multiple of 10 ms: the encoder divides the milliseconds by 10 and drops
            // the rest.
            let delay = Delay::from_numer_denom_ms(shot.hundredths * 10, 1);
            encoder
                .encode_frame(Frame::from_parts(decoded, 0, 0, delay))
                .map_err(|error| error.to_string())?;
            progress((shot.frame + 1) as f32 / total as f32);
        }
    }
    if let Some(error) = output.error.take() {
        return Err(error.to_string());
    }
    output.flush().map_err(|error| error.to_string())?;
    drop(output);
    stage.finish().map_err(|error| error.to_string())
}
