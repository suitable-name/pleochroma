//! The [`Accumulator`]'s picture events and the light the epoch's picture lost to failed field
//! solves.

use super::{Accumulator, ApplyOutcome, PictureSnapshot};
use crate::{
    messages::{DisplayEncoding, DisplayFrameHeader, FinalImageHeader, LostLight},
    radiance::RadianceError,
};

impl Accumulator {
    /// What the current epoch's picture lost to failed field solves: the sum of the losses of
    /// every `FRAME` in [`Self::buffer`], or what the latest `DISPLAY_FRAME` or `FINAL_IMAGE`
    /// says about itself. Reset by [`Self::begin_request`].
    #[must_use]
    pub const fn lost_light(&self) -> LostLight {
        self.lost
    }

    /// The pixels of the accumulator's frame.
    pub(super) fn frame_pixels(&self) -> u64 {
        u64::from(self.width) * u64::from(self.height)
    }

    /// Refuses counts that a picture of `pixels` pixels cannot have lost.
    pub(super) fn check_lost(lost: LostLight, pixels: u64) -> Result<(), RadianceError> {
        if lost.fits(pixels) {
            return Ok(());
        }
        tracing::warn!(
            solves = lost.solves,
            pixels = lost.pixels,
            frame_pixels = pixels,
            "rejecting a header whose lost light does not fit its picture"
        );
        Err(RadianceError::LostLightMismatch {
            solves: lost.solves,
            pixels: lost.pixels,
            frame_pixels: pixels,
        })
    }

    /// A `DISPLAY_FRAME` of the current epoch: it replaces the previous one, with its losses.
    pub(super) fn apply_display(
        &mut self,
        header: &DisplayFrameHeader,
        bytes: Vec<u8>,
    ) -> Result<ApplyOutcome, RadianceError> {
        let size = (header.width, header.height);
        let snapshot = picture(size, header.samples_done, header.encoding, bytes)?;
        Self::check_lost(header.lost, u64::from(size.0) * u64::from(size.1))?;
        self.last_display_frame = Some(snapshot);
        self.lost = header.lost;
        Ok(ApplyOutcome::DisplayFrameReplaced)
    }

    /// The `FINAL_IMAGE` of the current epoch, with its losses.
    pub(super) fn apply_final(
        &mut self,
        header: &FinalImageHeader,
        bytes: Vec<u8>,
    ) -> Result<ApplyOutcome, RadianceError> {
        let size = (header.width, header.height);
        let snapshot = picture(size, header.samples_done, header.encoding, bytes)?;
        Self::check_lost(header.lost, u64::from(size.0) * u64::from(size.1))?;
        self.final_image = Some(snapshot);
        self.lost = header.lost;
        Ok(ApplyOutcome::FinalImageReceived)
    }
}

/// Builds a [`PictureSnapshot`], checking what can be checked without decoding: the
/// dimensions stay under the frame cap, and a raw RGBA8 payload is exactly
/// `width * height * 4` bytes. A PNG is validated when it is decoded.
fn picture(
    (width, height): (u32, u32),
    samples_done: u32,
    encoding: DisplayEncoding,
    bytes: Vec<u8>,
) -> Result<PictureSnapshot, RadianceError> {
    let expected = crate::display::rgba8_len(width, height)
        .map_err(|_| RadianceError::PictureTooLarge { width, height })?;
    if encoding == DisplayEncoding::Rgba8 && bytes.len() != expected {
        return Err(RadianceError::PictureLengthMismatch {
            width,
            height,
            expected_bytes: expected,
            got_bytes: bytes.len(),
        });
    }
    Ok(PictureSnapshot {
        width,
        height,
        samples_done,
        encoding,
        bytes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        messages::{FrameHeader, StreamEvent},
        radiance,
    };
    use glam::Vec3;

    fn frame(request_id: u32, first: u32, lost: LostLight) -> (StreamEvent, Vec<u8>) {
        let bytes = radiance::encode(&[Vec3::ONE; 4]);
        let header =
            FrameHeader::for_payload_sized(request_id, first, 1, (2, 2), &bytes).with_lost(lost);
        (StreamEvent::Frame(header), bytes)
    }

    fn of(solves: u64, pixels: u32) -> LostLight {
        LostLight { solves, pixels }
    }

    /// Fails when the losses of the frames are not added up beside their radiance, survive
    /// into the next request, or when a frame naming more pixels than it has is summed.
    #[test]
    fn the_frames_losses_add_up_and_an_impossible_count_refuses_the_frame() {
        let mut accumulator = Accumulator::new(2, 2);
        accumulator.begin_request(1);
        assert_eq!(accumulator.lost_light(), LostLight::NONE);
        for (first, lost) in [(0, of(3, 2)), (1, LostLight::NONE), (2, of(5, 3))] {
            let (event, bytes) = frame(1, first, lost);
            accumulator.apply(&event, Some(&bytes)).unwrap();
        }
        assert_eq!(
            accumulator.lost_light(),
            of(8, 4),
            "solves add up, pixels are capped at the frame"
        );

        let (event, bytes) = frame(1, 3, of(9, 5));
        assert!(matches!(
            accumulator.apply(&event, Some(&bytes)),
            Err(RadianceError::LostLightMismatch {
                solves: 9,
                pixels: 5,
                frame_pixels: 4
            })
        ));
        assert_eq!(accumulator.samples_done(), 3, "nothing of it was summed");
        assert_eq!(accumulator.lost_light(), of(8, 4));

        accumulator.begin_request(2);
        assert_eq!(accumulator.lost_light(), LostLight::NONE);
    }

    /// Fails when a picture event's loss is dropped, adds to the previous picture's, or an
    /// impossible one replaces the picture.
    #[test]
    fn a_picture_events_loss_is_that_of_the_latest_picture() {
        let mut accumulator = Accumulator::new(2, 2);
        accumulator.begin_request(1);
        let display = |lost| {
            StreamEvent::DisplayFrame(DisplayFrameHeader {
                request_id: 1,
                samples_done: 4,
                width: 2,
                height: 2,
                encoding: DisplayEncoding::Rgba8,
                payload_len: 16,
                lost,
            })
        };
        accumulator
            .apply(&display(of(2, 1)), Some(&[0; 16]))
            .unwrap();
        accumulator
            .apply(&display(of(7, 2)), Some(&[0; 16]))
            .unwrap();
        assert_eq!(
            accumulator.lost_light(),
            of(7, 2),
            "cumulative, so replaced"
        );
        assert!(
            accumulator
                .apply(&display(of(1, 0)), Some(&[1; 16]))
                .is_err()
        );
        assert_eq!(accumulator.lost_light(), of(7, 2));
        assert_eq!(accumulator.last_display_frame().unwrap().bytes, [0; 16]);

        let last = StreamEvent::FinalImage(FinalImageHeader {
            request_id: 1,
            width: 2,
            height: 2,
            samples_done: 4,
            encoding: DisplayEncoding::Rgba8,
            payload_len: 16,
            lost: of(4, 4),
        });
        accumulator.apply_owned(&last, Some(vec![0; 16])).unwrap();
        assert_eq!(accumulator.lost_light(), of(4, 4));
    }
}
