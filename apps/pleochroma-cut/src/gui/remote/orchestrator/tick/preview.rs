//! The reduced-resolution `PREVIEW` of a live remote chunk as its own display state.
//!
//! A preview carries radiance for fewer pixels than the frame. The redraw job shows it, scaled
//! up, only while the epoch has no sample-bearing frame yet, and it never counts as committed
//! progress: the samples header and the epoch's sums stay with the full-size frames. A preview
//! that is malformed (wrong buffer length, no samples, larger than the frame) shows nothing and
//! leaves the picture on screen as it is. Making and scaling the picture is work of the redraw
//! worker.

use crate::bridge::{
    pixel_buffer::{Pixels, shared_pixels},
    render_thread::tonemap_running_average,
    sample_cursor::LiveEpoch,
};
use pleochroma_net::client::{Accumulator, PreviewSnapshot};
use std::sync::{Mutex, PoisonError};

/// The chunk's latest `PREVIEW` as a picture of the epoch's size, or `None` when there is none
/// that can be shown ([`preview_rgba`]). Reads only; it never credits a sample. The snapshot is
/// copied under the accumulator's lock and scaled without it.
#[must_use]
pub(super) fn preview_picture(
    epoch: &LiveEpoch,
    accumulator: &Mutex<Accumulator>,
) -> Option<Pixels> {
    let (width, height) = epoch.dimensions();
    let snapshot = accumulator
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .last_preview()
        .cloned()?;
    let rgba = preview_rgba(&snapshot, width, height)?;
    shared_pixels(&rgba, width, height)
}

/// Whether a preview may be shown: only before the epoch holds any accepted sample. After the
/// first sample-bearing frame the full-size picture owns the viewport.
#[must_use]
pub(super) const fn preview_may_show(epoch_samples_done: u32) -> bool {
    epoch_samples_done == 0
}

/// The preview as an RGBA picture of `width` x `height`: tonemapped at its own size and scaled
/// up by nearest neighbour. `None` for a preview that cannot be shown honestly.
#[must_use]
pub(super) fn preview_rgba(snapshot: &PreviewSnapshot, width: u32, height: u32) -> Option<Vec<u8>> {
    let (pw, ph) = (snapshot.width as usize, snapshot.height as usize);
    let (fw, fh) = (width as usize, height as usize);
    let pixels = pw.checked_mul(ph)?;
    if pw == 0 || ph == 0 || pw > fw || ph > fh || snapshot.buffer.len() != pixels {
        return None;
    }
    // No sample behind it: tonemapping would show black as if it were an image.
    if snapshot.samples_done == 0 {
        return None;
    }
    let small = tonemap_running_average(
        snapshot.width,
        snapshot.height,
        snapshot.samples_done,
        &snapshot.buffer,
    );
    if small.len() != pixels.checked_mul(4)? {
        return None;
    }
    let mut out = vec![0u8; fw.checked_mul(fh)?.checked_mul(4)?];
    let row = fw.checked_mul(4)?;
    // The source column of each output column.
    let columns: Vec<usize> = (0..fw).map(|x| x * pw / fw).collect();
    // The source row written last and where its scaled copy starts.
    let mut written: Option<(usize, usize)> = None;
    for y in 0..fh {
        let sy = y * ph / fh;
        let start = y * row;
        match written {
            Some((source, first)) if source == sy => out.copy_within(first..first + row, start),
            _ => {
                let source_row = &small[sy * pw * 4..(sy + 1) * pw * 4];
                let scaled = out[start..start + row].as_chunks_mut::<4>().0;
                for (pixel, &sx) in scaled.iter_mut().zip(&columns) {
                    pixel.copy_from_slice(&source_row[sx * 4..sx * 4 + 4]);
                }
                written = Some((sy, start));
            }
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests;
