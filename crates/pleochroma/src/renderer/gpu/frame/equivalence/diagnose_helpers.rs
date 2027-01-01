//! Helpers of [`super::diagnose_event_wavefront`].

use glam::Vec3;

/// The three pixels that differ most between `mega` and `ew`, one report line each with the
/// pixel's value in all three frames, for [`super::diagnose_event_wavefront`].
pub(super) fn worst_pixel_lines(
    width: usize,
    mega: &[Vec3],
    ew: &[Vec3],
    generic: &[Vec3],
) -> Vec<String> {
    let mut worst: Vec<usize> = (0..mega.len()).collect();
    worst.sort_by(|&i, &j| {
        let di = (mega[i] - ew[i]).abs().max_element();
        let dj = (mega[j] - ew[j]).abs().max_element();
        dj.total_cmp(&di)
    });
    worst
        .iter()
        .take(3)
        .map(|&i| {
            format!(
                "  pixel ({}, {}): megakernel {:?}, event wavefront {:?}, GENERIC {:?}",
                i % width,
                i / width,
                mega[i].to_array(),
                ew[i].to_array(),
                generic[i].to_array()
            )
        })
        .collect()
}
