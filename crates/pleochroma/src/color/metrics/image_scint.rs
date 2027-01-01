//! Scintillation in the image domain: how much the lightness of each pixel changes when the
//! stone rocks.
//!
//! The pixel's centre ray is read under five cameras: the image's own and its four turns by
//! [`ROCK_DEG`] about its right and its up axis. The leaf directions of a turned camera are
//! turned back before the sky and the head are read, with the eye of the centre ray in the
//! image's own camera. The swing of the pixel is the largest lightness minus the smallest.
//! A birefringent stone has one lightness per camera, from the leaves of both of its rays.
use super::{
    image::offset,
    image_types::{OpticalImage, OpticalImageError, OpticalPixel, SCINTILLATION_POSES},
    ledger::{ImageLight, SampleBuffers},
    model::ROCK_DEG,
    prepared::PreparedEval,
};
use crate::{
    cast::f64_to_f32,
    optics::raytracer::{Camera, Ray},
};
use glam::{DMat3, Vec3};

#[cfg(test)]
thread_local! {
    /// Test probe: chain runs of the scintillation sampler made on this thread.
    pub(super) static TRACES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The axis of its own camera a turn of the rock is about.
#[derive(Clone, Copy)]
enum Axis {
    Right,
    Up,
}

/// The four turned cameras of the rock of `camera`, each with the turn that made it: about the
/// right axis by plus and minus [`ROCK_DEG`], then about the up axis by the same.
pub(super) fn rocked_cameras(camera: &Camera) -> [(Camera, DMat3); 4] {
    let deg = f64::from(ROCK_DEG);
    [
        (Axis::Right, deg),
        (Axis::Right, -deg),
        (Axis::Up, deg),
        (Axis::Up, -deg),
    ]
    .map(|(axis, deg)| rocked(camera, axis, deg))
}

/// `camera` turned by `deg` degrees about its right or its up axis through the orbit centre,
/// and the turn.
///
/// Eye and basis turn together, as the grid turns its view frame, so a rolled or panned camera
/// keeps its roll and framing. The axis vector itself stays as it is; the other three vectors
/// follow.
fn rocked(camera: &Camera, axis: Axis, deg: f64) -> (Camera, DMat3) {
    let about = match axis {
        Axis::Right => camera.right,
        Axis::Up => camera.up,
    };
    let rotation = DMat3::from_axis_angle(about.as_dvec3().normalize(), deg.to_radians());
    let turn = |v: Vec3| (rotation * v.as_dvec3()).as_vec3();
    let (right, up) = match axis {
        Axis::Right => (camera.right, turn(camera.up)),
        Axis::Up => (turn(camera.right), camera.up),
    };
    let turned = Camera {
        origin: turn(camera.origin),
        forward: turn(camera.forward),
        right,
        up,
        fov_tan: camera.fov_tan,
    };
    (turned, rotation)
}

/// What the map's own centre sample hands the scintillation layer: the reading of the image's
/// own camera.
#[derive(Clone, Copy, Debug)]
pub(super) struct CentreReading {
    /// The direction from the stone to the eye along the centre ray.
    pub(super) eye: Vec3,
    /// The lightness of the centre ray's cell.
    pub(super) lightness: f32,
}

/// The largest lightness minus the smallest of the five cameras; `None` unless all five have a
/// finite value.
fn swing_of(values: [Option<f32>; 5]) -> Option<f32> {
    let [first, second, third, fourth, fifth] = values;
    let values = [first?, second?, third?, fourth?, fifth?];
    values.iter().all(|value| value.is_finite()).then(|| {
        let (low, high) = values
            .into_iter()
            .fold((f32::INFINITY, f32::NEG_INFINITY), |(low, high), value| {
                (low.min(value), high.max(value))
            });
        high - low
    })
}

/// Everything the layer reads that is the same for every pixel of one evaluation.
pub(super) struct TemporalSampler<'a> {
    eval: &'a PreparedEval<'a>,
    turns: [(Camera, DMat3); 4],
    projection: [u32; 2],
    origin: [u32; 2],
    scale: [f32; 2],
}

impl<'a> TemporalSampler<'a> {
    /// A sampler for the image of `camera`; `projection`, `origin` and `scale` are the image
    /// sampler's own.
    pub(super) fn new(
        camera: &Camera,
        eval: &'a PreparedEval<'a>,
        projection: [u32; 2],
        origin: [u32; 2],
        scale: [f32; 2],
    ) -> Self {
        Self {
            eval,
            turns: rocked_cameras(camera),
            projection,
            origin,
            scale,
        }
    }

    /// The centre ray of pixel `(x, y)` under `camera`, at the same screen coordinate as
    /// sample 0 of the map.
    fn centre_ray(&self, camera: &Camera, [x, y]: [u32; 2]) -> Ray {
        let (jx, jy) = offset(0);
        let screen_x = (x as f32 + jx) * self.scale[0];
        let screen_y = (y as f32 + jy) * self.scale[1];
        camera.generate_ray(
            screen_x + (self.origin[0] as f32 - 0.5),
            screen_y + (self.origin[1] as f32 - 0.5),
            self.projection[0] as f32,
            self.projection[1] as f32,
            0.0,
            0.0,
        )
    }

    /// Fills `pixel.scint_swing` and `pixel.scint_poses` for the pixel `at`, whose centre ray
    /// reads `centre` in the image's own camera (the map's own centre sample, which is
    /// therefore not traced a second time).
    ///
    /// The pixel stays at zero poses (not computed) when its centre ray misses the stone, or
    /// has no finite lightness, in one of the five cameras. Cancellation is checked before
    /// every turned camera.
    pub(super) fn apply(
        &self,
        at: [u32; 2],
        pixel: &mut OpticalPixel,
        centre: CentreReading,
        light: &ImageLight,
        buffers: &mut SampleBuffers,
        cancelled: &impl Fn() -> bool,
    ) -> Result<(), OpticalImageError> {
        let mut values = [Some(centre.lightness), None, None, None, None];
        for (value, (camera, turn)) in values.iter_mut().skip(1).zip(&self.turns) {
            if cancelled() {
                return Err(OpticalImageError::Cancelled);
            }
            #[cfg(test)]
            TRACES.with(|n| n.set(n.get() + 1));
            let ray = self.centre_ray(camera, at);
            *value = light.turned_lightness(self.eval, ray, *turn, centre.eye, buffers);
        }
        if let Some(swing) = swing_of(values) {
            pixel.scint_swing = swing;
            pixel.scint_poses = SCINTILLATION_POSES;
        }
        Ok(())
    }
}

/// The scintillation index of pixel `i`, 0 to 100: a hundred times the swing of its
/// lightness.
///
/// `None` where the image did not compute the layer, the pixel does not have five poses and a
/// swing from 0 to 1, or there is no such pixel.
#[must_use]
pub fn scintillation_index_at(image: &OpticalImage, i: usize) -> Option<f32> {
    if !image.scint_computed {
        return None;
    }
    let swing = image.pixels.get(i)?.scintillation_swing()?;
    Some(100.0 * swing)
}

/// The image aggregate behind [`OpticalImage::scintillation_pct`]: the mean index of the
/// computed pixels, summed in row order; `None` without one.
pub(super) fn image_scintillation_pct(image: &OpticalImage) -> Option<f32> {
    let (sum, count) = (0..image.pixels.len())
        .filter_map(|i| scintillation_index_at(image, i))
        .fold((0.0_f64, 0_u32), |(sum, count), index| {
            (sum + f64::from(index), count + 1)
        });
    (count > 0).then(|| f64_to_f32(sum / f64::from(count)))
}

#[cfg(test)]
mod tests;
