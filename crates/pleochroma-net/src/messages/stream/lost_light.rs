//! [`LostLight`]: what a traced picture lost to failed crystal boundary solves, as a reply
//! header carries it.
//!
//! The count travels in the header of the payload that holds the samples (`FRAME`, `PREVIEW`,
//! `DISPLAY_FRAME`, `FINAL_IMAGE`, `BATCH_ITEM_DONE`, `LIVE_PASS`), never apart from them, so
//! a cancel, a lost lane or a dropped connection cannot separate a loss from the light it
//! belongs to. A `FRAME` counts the losses of its own delta; the other headers count those of
//! the whole picture they carry. No pixel positions go over the wire.

use serde::{Deserialize, Serialize};

/// Failed solves and pixels touched. The pixel count is an upper bound once several parts were
/// added up, because a pixel lost in two parts is counted twice (capped at the picture).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LostLight {
    /// Failed solves: a lower bound where a graphics card's counter saturated, so a note
    /// names pixels and never this number.
    pub solves: u64,
    /// Pixels that lost light to them.
    pub pixels: u32,
}

impl LostLight {
    /// Nothing was lost.
    pub const NONE: Self = Self {
        solves: 0,
        pixels: 0,
    };

    /// Whether nothing was lost.
    #[must_use]
    pub const fn is_none(self) -> bool {
        self.solves == 0 && self.pixels == 0
    }

    /// Whether a picture of `frame_pixels` pixels can have lost this: no more pixels than it
    /// has, at least one failed solve for each of them, and no solve without a pixel. A
    /// receiver refuses a header that does not fit, like a payload of the wrong size.
    #[must_use]
    pub const fn fits(self, frame_pixels: u64) -> bool {
        let pixels = self.pixels as u64;
        (pixels == 0) == (self.solves == 0) && pixels <= frame_pixels && self.solves >= pixels
    }

    /// The losses of two parts of one picture of `frame_pixels` pixels.
    #[must_use]
    pub fn add(self, other: Self, frame_pixels: u64) -> Self {
        let cap = u32::try_from(frame_pixels).unwrap_or(u32::MAX);
        Self {
            solves: self.solves.saturating_add(other.solves),
            pixels: self.pixels.saturating_add(other.pixels).min(cap),
        }
    }

    /// The counts of `report` for a picture of `frame_pixels` pixels: the one way an engine's
    /// report becomes a header's field. A saturated solve count is raised to the pixel count,
    /// which every engine has exactly.
    #[cfg(feature = "render")]
    #[must_use]
    pub fn of_report(
        report: &pleochroma::optics::raytracer::FrameSolveReport,
        frame_pixels: u64,
    ) -> Self {
        let cap = u32::try_from(frame_pixels).unwrap_or(u32::MAX);
        let pixels = u32::try_from(report.pixel_count())
            .unwrap_or(u32::MAX)
            .min(cap);
        Self {
            solves: report.solve_count().max(u64::from(pixels)),
            pixels,
        }
    }

    /// Adds these counts to `report`.
    #[cfg(feature = "render")]
    pub fn add_to(self, report: &mut pleochroma::optics::raytracer::FrameSolveReport) {
        report.add_counts(self.solves, u64::from(self.pixels));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Fails when a header that names more pixels than its picture, a pixel without a
    /// solve or a solve without a pixel is accepted.
    #[test]
    fn only_counts_a_picture_can_have_lost_fit_it() {
        let of = |solves, pixels| LostLight { solves, pixels };
        assert!(LostLight::NONE.fits(0));
        assert!(of(16, 16).fits(16));
        assert!(of(40, 3).fits(16));
        assert!(!of(17, 17).fits(16), "more pixels than the picture");
        assert!(!of(1, 2).fits(16), "a pixel without a failed solve");
        assert!(!of(1, 0).fits(16), "a solve without a pixel");
        assert!(!of(0, 1).fits(16), "a pixel without a solve");
    }

    /// Fails when adding two parts loses a count or names more pixels than the picture.
    #[test]
    fn adding_parts_keeps_every_solve_and_caps_the_pixels() {
        let part = LostLight {
            solves: 12,
            pixels: 10,
        };
        let sum = part.add(part, 16);
        assert_eq!(
            sum,
            LostLight {
                solves: 24,
                pixels: 16
            }
        );
        assert_eq!(part.add(LostLight::NONE, 16), part);
        assert!(!sum.is_none() && LostLight::NONE.is_none());
    }
}
