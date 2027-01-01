//! Deterministic rows: scheduling changes which thread owns a row, never its sum.
use super::{
    engine,
    gpu_backend::{BackendFrame, FrameOutputs},
    rows::trace_rows,
};
use glam::Vec3;
use pleochroma::{
    geometry::tool::PreparedTools,
    optics::raytracer::add_finite_sample,
    renderer::{
        frame_scene::FrameScene,
        whitted::{WhittedPrep, whitted_tap_xyz},
    },
    simd::PlanesSoA32,
};
use std::sync::atomic::{AtomicBool, Ordering};

/// What the taps of one Ray-Traced frame are traced against.
struct TapScene<'a, 's, 'p> {
    frame: &'a BackendFrame<'s>,
    prep: &'a WhittedPrep<'p>,
    planes: &'a PlanesSoA32,
    scene: &'a FrameScene<'a>,
    tools: &'a PreparedTools,
}

impl TapScene<'_, '_, '_> {
    /// The sum of the frame's taps of pixel `(x, y)`; `None` once `cancel` is raised.
    fn pixel_sum(&self, (x, y): (u32, u32), cancel: &AtomicBool) -> Option<Vec3> {
        let pixel = y * self.frame.width + x;
        let mut sum = Vec3::ZERO;
        for tap in self.frame.sample_offset..self.frame.sample_offset + self.frame.spp {
            if cancel.load(Ordering::Relaxed) {
                return None;
            }
            add_finite_sample(
                &mut sum,
                whitted_tap_xyz(
                    self.scene,
                    self.tools,
                    self.planes,
                    self.prep,
                    pixel,
                    tap,
                    None,
                ),
            );
        }
        Some(sum)
    }
}

/// Hands every row to `draw` on the viewport's tracing threads; `draw` returning `false` ends
/// its thread. `false` when `cancel` was raised, before the start or during the rows.
fn draw_rows<R: Send>(
    frame: &BackendFrame<'_>,
    prep: &WhittedPrep<'_>,
    planes: &PlanesSoA32,
    rows: Vec<R>,
    cancel: &AtomicBool,
    draw: impl Fn(&TapScene<'_, '_, '_>, R) -> bool + Sync,
) -> bool {
    if cancel.load(Ordering::Relaxed) {
        return false;
    }
    let finishes = engine::ray_finishes(frame);
    let scene = engine::ray_scene(frame, &finishes);
    // Each tool's pieces are built once for the frame, not per tap.
    let tools = PreparedTools::new(frame.tools);
    let _lease = pleochroma::renderer::tonemap::live_cpu_budget::single_core_lease();
    let _trace_lease = pleochroma::renderer::tonemap::live_cpu_budget::trace_lease();
    let threads = pleochroma::renderer::tonemap::live_cpu_budget::partition().0;
    let taps = TapScene {
        frame,
        prep,
        planes,
        scene: &scene,
        tools: &tools,
    };
    trace_rows(threads, rows, |row, (): &mut ()| {
        !cancel.load(Ordering::Relaxed) && draw(&taps, row)
    });
    !cancel.load(Ordering::Relaxed)
}

/// A re-shaded stone and the buffer its picture is drawn into, one entry per pixel each.
pub(super) struct RelitPicture<'a> {
    stone: &'a [Option<Vec3>],
    accum: &'a mut [Vec3],
}

impl<'a> RelitPicture<'a> {
    /// `None` when the two do not have the same length.
    pub(super) const fn new(stone: &'a [Option<Vec3>], accum: &'a mut [Vec3]) -> Option<Self> {
        if stone.len() == accum.len() {
            Some(Self { stone, accum })
        } else {
            None
        }
    }
}

/// Draws every pixel of a re-lit picture: the stone's mean times the frame's taps where the
/// cache has one, the sum of the Ray-Traced taps elsewhere. `false` when `cancel` was raised;
/// the buffer then holds a part of the picture.
pub(super) fn draw_relit(
    frame: &BackendFrame<'_>,
    prep: &WhittedPrep<'_>,
    planes: &PlanesSoA32,
    picture: RelitPicture<'_>,
    cancel: &AtomicBool,
) -> bool {
    let width = (frame.width as usize).max(1);
    let RelitPicture { stone, accum } = picture;
    let rows: Vec<_> = (0..frame.height)
        .zip(stone.chunks(width).zip(accum.chunks_mut(width)))
        .collect();
    // A tap count is a handful (the engine's `aa_taps` is a `u8`).
    let taps = f32::from(u16::try_from(frame.spp).unwrap_or(u16::MAX));
    draw_rows(
        frame,
        prep,
        planes,
        rows,
        cancel,
        |scene, (y, (stone, row))| {
            for ((x, value), slot) in (0_u32..).zip(stone).zip(row.iter_mut()) {
                if let Some(mean) = *value {
                    *slot = mean * taps;
                } else {
                    let Some(sum) = scene.pixel_sum((x, y), cancel) else {
                        return false;
                    };
                    *slot = sum;
                }
            }
            true
        },
    )
}

/// Adds the frame's taps of the Ray-Traced engine to `outputs.accum`; the guides are not
/// written. `false` when `cancel` was raised: the buffer then holds a part of the pass.
pub(super) fn render_frame(
    frame: &BackendFrame<'_>,
    prep: &WhittedPrep<'_>,
    planes: &PlanesSoA32,
    outputs: &mut FrameOutputs<'_>,
    cancel: &AtomicBool,
) -> bool {
    // A frame without pixels has no row, whatever the chunk length.
    let width = (frame.width as usize).max(1);
    let rows: Vec<_> = (0..frame.height)
        .zip(outputs.accum.chunks_mut(width))
        .collect();
    draw_rows(frame, prep, planes, rows, cancel, |taps, (y, row)| {
        for (x, slot) in (0_u32..).zip(row.iter_mut()) {
            let Some(sum) = taps.pixel_sum((x, y), cancel) else {
                return false;
            };
            *slot += sum;
        }
        true
    })
}

#[cfg(test)]
mod tests;
