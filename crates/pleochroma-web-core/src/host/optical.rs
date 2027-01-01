//! The render pool's optical diagnostics jobs: a tiled analytical pass and the rock-layer
//! pattern stack.

use pleochroma::color::metrics::{OpticalImage, PatternStack, RegionFigures};
use pleochroma_editor::optical_view::{
    export::error_text,
    passes::{merge_tiles, tile_rows},
};

use super::{
    render_callbacks::{Deferred, PatternResult},
    render_pool::{Inner, RenderPool, SlotState},
    slot_u32,
};
use crate::{
    optical_export::TraceRegion,
    protocol::{OpticalImageData, ToWorker},
};

/// One optical diagnostics pass in flight: the tiles posted and the answers collected so far.
pub(super) struct OpticalPass {
    /// The pass's serial; answers of any other serial are dropped.
    serial: u64,
    /// The merged image extent (a region's width and height, or the whole projection's).
    width: u32,
    height: u32,
    /// The merged image's place in the projection frame: the traced region's origin.
    origin: [u32; 2],
    /// Samples per pixel of the pass.
    samples: u32,
    /// How many tiles were sent, one per ready Worker with a row band.
    tiles: usize,
    /// The tiles that came back, in arrival order, with origins rebased to zero.
    collected: Vec<OpticalImage>,
}

impl RenderPool {
    /// Starts one optical diagnostics pass: splits the projection's rows into contiguous
    /// bands over the ready render Workers and posts one [`ToWorker::OpticalTile`] to each.
    ///
    /// `camera` is `[yaw, pitch, distance, roll, pan x, pan y]`, `projection` the
    /// `[width, height]` of the whole pass frame and `channels` `(fire, scintillation)`, the
    /// optional traces to run. The pass reaches [`Self::on_optical`] as `(serial, image)`:
    /// when every tile is in, they are merged in row order into the image the serial pass
    /// gives. A newer request supersedes the pass in flight, whose answers are dropped.
    ///
    /// Give every request a serial strictly greater than every serial already requested or
    /// cancelled: a [`ToWorker::Cancel`] for `job_id` makes the Workers drop jobs with
    /// serials at or below `job_id`, and each request must also carry a serial distinct from
    /// the pattern request's, since a failure names only its serial.
    ///
    /// # Errors
    ///
    /// When the current engine is Ray-Traced (no analytical pass runs there), there is no
    /// scene or no ready render Worker, the projection has no rows, or a post fails.
    pub fn request_optical(
        &self,
        serial: u64,
        camera: [f32; 6],
        projection: [u32; 2],
        samples: u32,
        channels: (bool, bool),
    ) -> Result<(), String> {
        self.request_optical_region(
            serial,
            camera,
            projection,
            TraceRegion {
                origin: [0, 0],
                extent: projection,
            },
            samples,
            channels,
        )
    }

    /// Starts one region of an optical diagnostics pass: the region's rows are split into
    /// contiguous bands over the ready render Workers, each posted as a [`ToWorker::OpticalTile`]
    /// whose `tile_origin` is its place in the whole `projection` frame, and the answers are
    /// merged into the region's image with that region's origin.
    ///
    /// This is the banded export pass (see [`crate::optical_export`]): a picture larger than
    /// the diagnostic pixel limit is traced band by band, each band's region within the limit.
    /// A newer request supersedes the pass in flight, whose answers are dropped.
    ///
    /// # Errors
    ///
    /// When the current engine is Ray-Traced (no analytical pass runs there), there is no
    /// scene or no ready render Worker, the region has no rows or leaves the projection, or a
    /// post fails.
    pub fn request_optical_region(
        &self,
        serial: u64,
        camera: [f32; 6],
        projection: [u32; 2],
        region: TraceRegion,
        samples: u32,
        channels: (bool, bool),
    ) -> Result<(), String> {
        let mut inner = self.inner.borrow_mut();
        if !inner.engine.denoises() {
            return Err("Optical Diagnostics need the Path-Traced view.".to_owned());
        }
        if inner.spec.is_none() {
            return Err("there is no scene to analyze".to_owned());
        }
        let slots: Vec<usize> = inner
            .slots
            .iter()
            .enumerate()
            .filter(|(_, slot)| slot.state == SlotState::Ready)
            .map(|(index, _)| index)
            .collect();
        if slots.is_empty() {
            return Err("no render worker is ready".to_owned());
        }
        let [left, top] = region.origin;
        let [width, height] = region.extent;
        if width == 0
            || height == 0
            || projection.contains(&0)
            || left
                .checked_add(width)
                .is_none_or(|right| right > projection[0])
            || top
                .checked_add(height)
                .is_none_or(|bottom| bottom > projection[1])
        {
            return Err("the optical pass has an empty or out-of-frame region".to_owned());
        }
        let bands = tile_rows(height, slot_u32(slots.len()));
        if bands.is_empty() {
            return Err("the optical pass has an empty frame".to_owned());
        }
        inner.cancel_optical();
        inner.retired.clear();
        let tiles = bands.len();
        for (&slot_index, &(y0, rows)) in slots.iter().zip(&bands) {
            let message = ToWorker::OpticalTile {
                serial,
                camera,
                projection,
                tile: [left, top + y0, width, rows],
                samples,
                want_fire: channels.0,
                want_scintillation: channels.1,
            };
            let slot = &mut inner.slots[slot_index];
            if let Err(error) = slot.handle.post(&message) {
                slot.state = SlotState::Failed;
                inner.optical = None;
                return Err(format!(
                    "could not send an optical tile to render worker {slot_index}: {error}"
                ));
            }
        }
        inner.optical = Some(OpticalPass {
            serial,
            width,
            height,
            origin: region.origin,
            samples,
            tiles,
            collected: Vec::with_capacity(tiles),
        });
        Ok(())
    }

    /// Starts a pattern-stack trace (the rock layers) on one ready render Worker.
    ///
    /// The answer reaches [`Self::on_pattern_stack`] as `(serial, stack)`. A newer request
    /// supersedes the one in flight, whose answer is dropped. Give the pattern request a
    /// serial strictly greater than every serial already requested or cancelled (see
    /// [`Self::request_optical`]: a [`ToWorker::Cancel`] for `job_id` stops jobs with serials
    /// at or below `job_id`) and distinct from an optical pass's, since a failure names only
    /// its serial.
    ///
    /// # Errors
    ///
    /// When the current engine is Ray-Traced (the rock layers are traced in the Path-Traced
    /// view), there is no scene or no ready render Worker, or a post fails.
    pub fn request_pattern_stack(&self, serial: u64) -> Result<(), String> {
        let mut inner = self.inner.borrow_mut();
        if !inner.engine.denoises() {
            return Err("Optical Diagnostics need the Path-Traced view.".to_owned());
        }
        if inner.spec.is_none() {
            return Err("there is no scene to analyze".to_owned());
        }
        let Some(slot_index) = inner
            .slots
            .iter()
            .position(|slot| slot.state == SlotState::Ready)
        else {
            return Err("no render worker is ready".to_owned());
        };
        inner.cancel_pattern();
        inner.retired.clear();
        let slot = &mut inner.slots[slot_index];
        if let Err(error) = slot.handle.post(&ToWorker::PatternStack { serial }) {
            slot.state = SlotState::Failed;
            return Err(format!(
                "could not send the pattern request to render worker {slot_index}: {error}"
            ));
        }
        inner.pattern = Some(serial);
        Ok(())
    }
}

impl Inner {
    /// Tells every ready Worker that the optical pass in flight is cancelled and forgets it.
    pub(super) fn cancel_optical(&mut self) {
        if let Some(old) = self.optical.take() {
            for slot in self.slots.iter().filter(|s| s.state == SlotState::Ready) {
                let _ = slot.handle.post(&ToWorker::Cancel { job_id: old.serial });
            }
        }
    }

    /// Tells the ready Workers that the pattern request in flight is cancelled and forgets it.
    pub(super) fn cancel_pattern(&mut self) {
        if let Some(old) = self.pattern.take() {
            for slot in self.slots.iter().filter(|s| s.state == SlotState::Ready) {
                let _ = slot.handle.post(&ToWorker::Cancel { job_id: old });
            }
        }
    }

    /// Handles one `FromWorker::OpticalTile`: collects the tile and, once every tile of the
    /// pass is in, merges them into the pass image (in the traced region's frame, carrying the
    /// region's origin). An answer of a superseded serial is dropped.
    pub(super) fn optical_tile(&mut self, serial: u64, image: OpticalImageData) -> Deferred {
        let mut deferred = Deferred::default();
        let Some(pass) = self.optical.as_mut().filter(|pass| pass.serial == serial) else {
            return deferred;
        };
        let mut image = OpticalImage::from(image);
        image.origin = [
            image.origin[0].saturating_sub(pass.origin[0]),
            image.origin[1].saturating_sub(pass.origin[1]),
        ];
        pass.collected.push(image);
        if pass.collected.len() < pass.tiles {
            return deferred;
        }
        let Some(pass) = self.optical.take() else {
            return deferred;
        };
        let result = merge_tiles(pass.width, pass.height, pass.samples, pass.collected)
            .map_err(|error| error_text(error).to_owned())
            .map(|mut merged| {
                merged.origin = pass.origin;
                merged
            });
        deferred.opticals.push((pass.serial, result));
        deferred
    }

    /// Handles one `FromWorker::OpticalFailed`: the failure of the optical pass or the
    /// pattern request in flight that carries `serial`.
    pub(super) fn optical_failed(&mut self, serial: u64, error: String) -> Deferred {
        let mut deferred = Deferred::default();
        if self
            .optical
            .as_ref()
            .is_some_and(|pass| pass.serial == serial)
        {
            self.optical = None;
            deferred.opticals.push((serial, Err(error)));
        } else if self.pattern == Some(serial) {
            self.pattern = None;
            deferred.patterns.push((serial, Err(error)));
        }
        deferred
    }

    /// Handles one `FromWorker::PatternStack`: delivers the stack of the request in flight,
    /// or drops an answer of a superseded serial.
    pub(super) fn pattern_stack(
        &mut self,
        serial: u64,
        flags: Vec<u8>,
        stack: PatternStack,
        half_extent: f32,
        half_cell_shift: bool,
        center: RegionFigures,
    ) -> Deferred {
        let mut deferred = Deferred::default();
        if self.pattern != Some(serial) {
            return deferred;
        }
        self.pattern = None;
        deferred.patterns.push((
            serial,
            Ok(PatternResult {
                flags,
                stack,
                half_extent,
                half_cell_shift,
                center,
            }),
        ));
        deferred
    }
}
