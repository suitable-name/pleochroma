//! What an ended [`Accumulator`] lends to the next one: its decoder and, when it holds zeros
//! only, its sum buffer.

use super::Accumulator;
use crate::radiance::{PayloadDecoder, RadianceError};
use glam::Vec3;

/// What an ended accumulator lends to the next one. A lent sum buffer holds zeros only.
#[derive(Debug, Default)]
pub struct LentBuffers {
    pub(super) decoder: PayloadDecoder,
    pub(super) sum: Vec<Vec3>,
}

impl Accumulator {
    /// An accumulator for a `width * height` render that reuses what an ended one lent: the
    /// decoder with its scratch buffer and decompression context, and the sum buffer when it
    /// has the length of this frame. Without such a buffer
    /// [`buffer`](Self::buffer) stays empty until the first request starts.
    ///
    /// # Errors
    ///
    /// As [`Self::try_new`].
    pub fn with_lent(width: u32, height: u32, lent: LentBuffers) -> Result<Self, RadianceError> {
        let pixels = Self::pixel_len(width, height)?;
        let LentBuffers { decoder, sum } = lent;
        let sum = if sum.len() == pixels {
            sum
        } else {
            Vec::new()
        };
        Ok(Self::build(width, height, decoder, sum))
    }

    /// Takes what the next accumulator can reuse ([`Self::with_lent`]) from an ended one,
    /// which may stay shared behind a mutex a reader thread still holds. The decoder leaves
    /// an empty one behind. The buffer goes only when it holds zeros; one that holds samples
    /// stays where it is. A `FRAME` that arrives after the buffer left is dropped as stale.
    #[must_use]
    pub fn lend(&mut self) -> LentBuffers {
        LentBuffers {
            decoder: std::mem::take(&mut self.decoder),
            sum: if self.clean {
                std::mem::take(&mut self.buffer)
            } else {
                Vec::new()
            },
        }
    }
}
