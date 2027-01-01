//! Typed record of the crystal boundary solves that lost light.
//!
//! A failed field solve, and a non-finite incident wave, lose that channel's light: the result
//! is invalid there, not a measured black. The two are counted apart.
//! The path carries the failures by channel ([`FieldSolveFailures`]) and a frame pass keeps the
//! pixels they hit ([`FrameSolveReport`]). Both are plain values handed up the call chain; a
//! clean frame allocates nothing.

use std::collections::BTreeMap;

use super::NUM_CHANNELS;

/// Lost boundary solves counted per spectral channel: failed field solves, and apart from them
/// the solves whose incident wave was not finite.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FieldSolveFailures {
    by_channel: [u32; NUM_CHANNELS],
    non_finite_by_channel: [u32; NUM_CHANNELS],
}

impl FieldSolveFailures {
    /// No solve failed.
    pub const NONE: Self = Self {
        by_channel: [0; NUM_CHANNELS],
        non_finite_by_channel: [0; NUM_CHANNELS],
    };

    /// Counts one failed solve of `channel`.
    ///
    /// # Panics
    ///
    /// Panics if `channel` is not a spectral channel index.
    pub const fn record(&mut self, channel: usize) {
        self.by_channel[channel] = self.by_channel[channel].saturating_add(1);
    }

    /// Counts one solve of `channel` whose incident wave was not finite.
    ///
    /// # Panics
    ///
    /// Panics if `channel` is not a spectral channel index.
    pub const fn record_non_finite_incident(&mut self, channel: usize) {
        self.non_finite_by_channel[channel] = self.non_finite_by_channel[channel].saturating_add(1);
    }

    /// The failed field solves of `channel`.
    ///
    /// # Panics
    ///
    /// Panics if `channel` is not a spectral channel index.
    #[must_use]
    pub const fn channel(&self, channel: usize) -> u32 {
        self.by_channel[channel]
    }

    /// The solves of `channel` whose incident wave was not finite.
    ///
    /// # Panics
    ///
    /// Panics if `channel` is not a spectral channel index.
    #[must_use]
    pub const fn non_finite_incident_channel(&self, channel: usize) -> u32 {
        self.non_finite_by_channel[channel]
    }

    /// The solves of all channels that lost light, of both kinds.
    #[must_use]
    pub fn total(&self) -> u32 {
        self.by_channel
            .iter()
            .chain(&self.non_finite_by_channel)
            .fold(0, |sum, &count| sum.saturating_add(count))
    }

    /// Whether no solve failed.
    #[must_use]
    pub fn is_clean(&self) -> bool {
        *self == Self::NONE
    }

    /// Adds the failures of `other`.
    pub fn merge(&mut self, other: Self) {
        for (count, more) in self.by_channel.iter_mut().zip(other.by_channel) {
            *count = count.saturating_add(more);
        }
        for (count, more) in self
            .non_finite_by_channel
            .iter_mut()
            .zip(other.non_finite_by_channel)
        {
            *count = count.saturating_add(more);
        }
    }
}

/// What one pixel of a frame pass lost to failed field solves.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PixelSolveFailures {
    /// Samples of the pixel with at least one failed solve.
    pub samples: u32,
    /// The failed solves of those samples, per channel.
    pub channels: FieldSolveFailures,
}

/// The pixels of a frame pass that lost light to failed field solves.
///
/// The sums of a listed pixel hold its valid contributions only, so they are not a measurement
/// of that pixel. A report also carries the losses another computer told as two counts, without
/// pixel positions ([`Self::add_counts`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FrameSolveReport {
    pixels: BTreeMap<u32, PixelSolveFailures>,
    /// Failed solves told as a count.
    counted_solves: u64,
    /// Pixels touched, told as a count; one pixel may be counted more than once.
    counted_pixels: u64,
}

impl FrameSolveReport {
    /// Records one sample of `pixel`; a sample without a failure adds nothing.
    pub fn record(&mut self, pixel: u32, failures: FieldSolveFailures) {
        if failures.is_clean() {
            return;
        }
        let entry = self.pixels.entry(pixel).or_default();
        entry.samples = entry.samples.saturating_add(1);
        entry.channels.merge(failures);
    }

    /// Takes the losses of pixels whose positions are not known: `solves` failed solves in
    /// `pixels` pixels. No solve adds nothing.
    pub const fn add_counts(&mut self, solves: u64, pixels: u64) {
        if solves == 0 {
            return;
        }
        self.counted_solves = self.counted_solves.saturating_add(solves);
        self.counted_pixels = self.counted_pixels.saturating_add(pixels);
    }

    /// Adds what `pixel` lost over several samples, told as one sum (the GPU readback).
    pub(crate) fn add_pixel(&mut self, pixel: u32, lost: PixelSolveFailures) {
        let entry = self.pixels.entry(pixel).or_default();
        entry.samples = entry.samples.saturating_add(lost.samples);
        entry.channels.merge(lost.channels);
    }

    /// Adds the report of another partition or pass.
    pub fn merge(&mut self, other: Self) {
        self.add_counts(other.counted_solves, other.counted_pixels);
        for (pixel, more) in other.pixels {
            self.add_pixel(pixel, more);
        }
    }

    /// Whether every sample's solves succeeded.
    #[must_use]
    pub fn is_clean(&self) -> bool {
        self.pixels.is_empty() && self.counted_solves == 0
    }

    /// The number of affected pixels. An upper bound once counts were added: they name no
    /// positions, so a pixel told twice counts twice.
    #[must_use]
    pub fn pixel_count(&self) -> usize {
        let counted = usize::try_from(self.counted_pixels).unwrap_or(usize::MAX);
        self.pixels.len().saturating_add(counted)
    }

    /// The failed solves of the whole pass.
    #[must_use]
    pub fn solve_count(&self) -> u64 {
        self.pixels
            .values()
            .map(|pixel| u64::from(pixel.channels.total()))
            .fold(self.counted_solves, u64::saturating_add)
    }

    /// The failures of `pixel`, if it has any. Losses added as counts name no pixel.
    #[must_use]
    pub fn pixel(&self, pixel: u32) -> Option<&PixelSolveFailures> {
        self.pixels.get(&pixel)
    }

    /// Every affected pixel with its failures, in pixel order.
    pub fn pixels(&self) -> impl Iterator<Item = (u32, &PixelSolveFailures)> {
        self.pixels
            .iter()
            .map(|(&pixel, failures)| (pixel, failures))
    }
}

#[cfg(test)]
mod counted_tests {
    use super::*;

    /// Fails when counts told without positions leave a report clean, are lost in a merge
    /// or are not added to the positions' own.
    #[test]
    fn counts_without_positions_are_part_of_the_report() {
        let mut report = FrameSolveReport::default();
        report.add_counts(0, 0);
        assert!(report.is_clean(), "no solve adds nothing");
        report.add_counts(5, 2);
        assert!(!report.is_clean());
        assert_eq!((report.pixel_count(), report.solve_count()), (2, 5));

        let mut failures = FieldSolveFailures::NONE;
        failures.record(3);
        let mut own = FrameSolveReport::default();
        own.record(7, failures);
        own.merge(report);
        assert_eq!((own.pixel_count(), own.solve_count()), (3, 6));
        assert!(own.pixel(7).is_some());
    }
}
