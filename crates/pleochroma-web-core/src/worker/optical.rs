//! The optical diagnostics jobs of a render Worker: one row tile of the analytical pass and the
//! rock-layer pattern stack.

use std::sync::{Arc, atomic::Ordering};

use pleochroma::{
    color::metrics::{OpticalImageRequest, evaluate_optical_image, pattern_figures},
    geometry::tool::StoneGeometry,
    optics::raytracer::{Camera, DEFAULT_FOV_DEG},
};
use pleochroma_editor::optical_view::{
    export::error_text,
    patterns::{NOTE_FAILED, PatternStone, flags_of, trace},
};

use super::{FromWorker, WorkerHandler, WorkerRole};
use crate::protocol::{OpticalImageData, ToWorker};

fn failed(serial: u64, error: &str) -> FromWorker {
    FromWorker::OpticalFailed {
        serial,
        error: error.to_owned(),
    }
}

/// One tile of the analytical pass as the job reads it.
struct OpticalTileJob {
    serial: u64,
    camera: [f32; 6],
    projection: [u32; 2],
    tile: [u32; 4],
    samples: u32,
    want_fire: bool,
    want_scintillation: bool,
}

impl WorkerHandler {
    /// Handles one optical diagnostics message ([`ToWorker::OpticalTile`] or
    /// [`ToWorker::PatternStack`]), or returns `None` for any other message.
    ///
    /// Both jobs belong to render Workers. Before a job starts, its serial is recorded in the
    /// newest-serial cell a [`ToWorker::Cancel`] also raises, so a job cancelled while queued
    /// fails at once with "cancelled".
    pub(super) fn optical_message(&self, message: &ToWorker) -> Option<FromWorker> {
        match *message {
            ToWorker::OpticalTile {
                serial,
                camera,
                projection,
                tile,
                samples,
                want_fire,
                want_scintillation,
            } => Some(
                self.require(WorkerRole::Render, "OpticalTile")
                    .err()
                    .map_or_else(
                        || {
                            self.optical_serial.fetch_max(serial, Ordering::Relaxed);
                            self.optical_tile(&OpticalTileJob {
                                serial,
                                camera,
                                projection,
                                tile,
                                samples,
                                want_fire,
                                want_scintillation,
                            })
                        },
                        |reply| *reply,
                    ),
            ),
            ToWorker::PatternStack { serial } => Some(
                self.require(WorkerRole::Render, "PatternStack")
                    .err()
                    .map_or_else(
                        || {
                            self.optical_serial.fetch_max(serial, Ordering::Relaxed);
                            self.pattern_stack(serial)
                        },
                        |reply| *reply,
                    ),
            ),
            _ => None,
        }
    }

    /// Answers an optical tile job on the cached scene.
    ///
    /// The job carries the tile's camera, its place in the projection frame, its sample
    /// count and channels; the scene lends the planes, tools, finishes and material, and the
    /// environment is the scene's at unit exposure with its head-shadow cone, as the desktop
    /// snapshot builds it. A cancelled tile or a failed evaluation answers
    /// [`FromWorker::OpticalFailed`].
    fn optical_tile(&self, job: &OpticalTileJob) -> FromWorker {
        let Some(cached) = self.scene.as_ref() else {
            return failed(job.serial, "this worker holds no scene");
        };
        let scene = &cached.scene;
        if scene.engine().is_ray() {
            return failed(job.serial, "Optical Diagnostics need the Path-Traced view.");
        }
        let [yaw, pitch, distance, roll, pan_x, pan_y] = job.camera;
        let camera = match Camera::new(yaw, pitch, distance, DEFAULT_FOV_DEG) {
            Ok(valid) => valid.with_roll(roll).with_pan([pan_x, pan_y]),
            Err(error) => {
                return failed(job.serial, &format!("the camera is not valid: {error}"));
            }
        };
        let request = OpticalImageRequest {
            camera: &camera,
            width: job.tile[2],
            height: job.tile[3],
            samples: job.samples,
            projection_size: Some(job.projection),
            tile_origin: Some([job.tile[0], job.tile[1]]),
            geometry: StoneGeometry {
                planes: scene.planes(),
                tools: scene.tools(),
            },
            finishes: scene.finishes(),
            material: scene.material(),
            environment: scene.optical_environment(yaw),
            want_fire: job.want_fire,
            want_scintillation: job.want_scintillation,
            pose: Some([yaw, pitch, distance]),
        };
        let serial = job.serial;
        let latest = Arc::clone(&self.optical_serial);
        match evaluate_optical_image(&request, || latest.load(Ordering::Acquire) != serial) {
            Ok(image) => FromWorker::OpticalTile {
                serial,
                image: OpticalImageData::from(&image),
            },
            Err(error) => failed(serial, error_text(error)),
        }
    }

    /// Answers a pattern-stack job on the cached scene.
    ///
    /// The stack of the scene's stone is traced under the grading tray and the reply carries
    /// the cells' layer flags, the stack, its grid extent and the center figures. A scene in
    /// the Ray-Traced view, a cancelled trace or a stone that does not measure answers
    /// [`FromWorker::OpticalFailed`].
    fn pattern_stack(&self, serial: u64) -> FromWorker {
        let Some(cached) = self.scene.as_ref() else {
            return failed(serial, "this worker holds no scene");
        };
        let scene = &cached.scene;
        if scene.engine().is_ray() {
            return failed(serial, "Optical Diagnostics need the Path-Traced view.");
        }
        let stone = PatternStone {
            planes: scene.planes(),
            tools: scene.tools(),
            finishes: scene.finishes(),
            material: scene.material(),
        };
        let latest = Arc::clone(&self.optical_serial);
        let cancelled = || latest.load(Ordering::Acquire) != serial;
        match trace(&stone, cancelled) {
            Ok(traced) => FromWorker::PatternStack {
                serial,
                flags: flags_of(&traced.stack),
                center: pattern_figures(&traced.stack).center,
                stack: traced.stack,
                half_extent: traced.half_extent,
                half_cell_shift: traced.half_cell_shift,
            },
            Err(_) if cancelled() => failed(serial, "cancelled"),
            Err(_) => failed(serial, NOTE_FAILED),
        }
    }
}
