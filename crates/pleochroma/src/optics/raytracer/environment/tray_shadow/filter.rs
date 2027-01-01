//! Separable Gaussian filtering with a rolling window of horizontal rows.
use super::{TRAY_SHADOW_BANDS, TrayShadowOff};
use std::sync::atomic::{AtomicBool, Ordering};

const RADIUS: usize = 2;
const TAPS: usize = 2 * RADIUS + 1;

/// Normalized radius-two Gaussian with sigma 0.75 texel.
pub(super) fn gaussian_kernel() -> [f32; TAPS] {
    let raw = [-2.0_f32, -1.0, 0.0, 1.0, 2.0].map(|x| (-x * x / (2.0 * 0.75 * 0.75)).exp());
    let sum: f32 = raw.iter().sum();
    raw.map(|x| x / sum)
}

pub(super) const fn scratch_len(side: usize) -> usize {
    TAPS * side * TRAY_SHADOW_BANDS
}

fn shifted(coordinate: usize, tap: usize, last: usize) -> usize {
    (coordinate + tap).saturating_sub(RADIUS).min(last)
}

fn horizontal_row(source: &[f32], target: &mut [f32], side: usize, kernel: &[f32; TAPS]) {
    target.fill(0.0);
    for (x, output) in target
        .as_chunks_mut::<TRAY_SHADOW_BANDS>()
        .0
        .iter_mut()
        .enumerate()
    {
        for (tap, weight) in kernel.iter().enumerate() {
            let from = shifted(x, tap, side - 1) * TRAY_SHADOW_BANDS;
            for (value, input) in output.iter_mut().zip(&source[from..][..TRAY_SHADOW_BANDS]) {
                *value += input * weight;
            }
        }
    }
}

/// Each source row is horizontally filtered once, before the original row is overwritten.
/// The vertical pass needs only those five horizontal rows, with clamped repeats at the edges.
/// Each scalar keeps the original addition order.
pub(super) fn blur(
    input: &mut [f32],
    side: usize,
    cancel: &AtomicBool,
) -> Result<(), TrayShadowOff> {
    blur_with_poll(input, side, || cancel.load(Ordering::Relaxed)).map(|_| ())
}

pub(super) fn blur_with_poll(
    input: &mut [f32],
    side: usize,
    mut cancelled: impl FnMut() -> bool,
) -> Result<(usize, usize), TrayShadowOff> {
    let kernel = gaussian_kernel();
    let width = side * TRAY_SHADOW_BANDS;
    let mut rows = vec![0.0; scratch_len(side)];
    let mut next = 0;
    for y in 0..side {
        while next < side && next <= y + RADIUS {
            if cancelled() {
                return Err(TrayShadowOff::Cancelled);
            }
            let source = &input[next * width..][..width];
            let row = &mut rows[(next % TAPS) * width..][..width];
            horizontal_row(source, row, side, &kernel);
            next += 1;
        }
        if cancelled() {
            return Err(TrayShadowOff::Cancelled);
        }
        let target = &mut input[y * width..][..width];
        target.fill(0.0);
        for (tap, weight) in kernel.iter().enumerate() {
            let from = (shifted(y, tap, side - 1) % TAPS) * width;
            for (value, source) in target.iter_mut().zip(&rows[from..][..width]) {
                *value += source * weight;
            }
        }
    }
    Ok((rows.len(), rows.capacity()))
}
