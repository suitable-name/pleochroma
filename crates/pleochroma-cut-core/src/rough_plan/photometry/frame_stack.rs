//! The calibration of a view, built from one frame at a time.
//!
//! No frame is kept: the mean of a stack is a running sum, the noise model is a pair of numbers
//! per block ([`NoiseSamples`]), the compression estimate of the first white frame is a few sums
//! ([`CompressionSums`]) and "clipped in any white frame" is a bit per channel and pixel. The
//! memory while the frames are read does not grow with their number.

use pleochroma::cast::f64_to_f32;

use super::{
    calibrate::{ViewCalibration, count_mean_frame_build},
    linear::{FrameFacts, LinearImage, PhotometryError, SourceKind},
    noise::{NoiseModel, NoiseOptions, NoiseSamples},
    srgb::CompressionSums,
};

/// Settings of a [`CalibrationBuilder`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CalibrationOptions {
    /// The settings of the noise estimate.
    pub noise: NoiseOptions,
    /// Saturation limit as a fraction of each frame's full scale (default 0.98).
    pub saturation_fraction: f32,
}

impl Default for CalibrationOptions {
    fn default() -> Self {
        Self {
            noise: NoiseOptions::default(),
            saturation_fraction: 0.98,
        }
    }
}

/// The frames of one kind: the first one as it came, and a sum from the second one on.
#[derive(Debug, Default)]
struct Stack {
    /// The first frame; its pixels are freed once the sum holds them.
    first: Option<LinearImage>,
    /// The sum of the pixels; empty while there is one frame only.
    sum: Vec<[f64; 3]>,
    /// One entry per frame.
    facts: Vec<FrameFacts>,
}

impl Stack {
    /// Whether `frame` has the size of the frames before it.
    fn require_fit(&self, frame: &LinearImage) -> Result<(), PhotometryError> {
        self.first
            .as_ref()
            .map_or(Ok(()), |first| first.require_same_size(frame))
    }

    /// Takes a frame that [`require_fit`](Self::require_fit) accepted.
    fn push(&mut self, mut frame: LinearImage) {
        self.facts.push(frame.facts());
        let Some(first) = &mut self.first else {
            frame.variance = None;
            self.first = Some(frame);
            return;
        };
        if self.sum.is_empty() {
            self.sum = first.pixels.iter().map(|p| p.map(f64::from)).collect();
            first.pixels = Vec::new();
        }
        for (acc, pixel) in self.sum.iter_mut().zip(&frame.pixels) {
            for c in 0..3 {
                acc[c] += f64::from(pixel[c]);
            }
        }
    }

    /// The mean frame with the number of frames averaged, and the facts of the frames; `None`
    /// without a frame. The mean of one frame is that frame.
    fn into_mean(self) -> Option<((LinearImage, usize), Vec<FrameFacts>)> {
        let mut mean = self.first?;
        count_mean_frame_build();
        let count = self.facts.len();
        if !self.sum.is_empty() {
            let n = count as f64;
            mean.pixels = self
                .sum
                .iter()
                .map(|s| s.map(|v| f64_to_f32(v / n)))
                .collect();
        }
        Some(((mean, count), self.facts))
    }

    /// The entries of the full-size buffers.
    #[cfg(test)]
    fn held_pixels(&self) -> usize {
        self.first.as_ref().map_or(0, |first| first.pixels.len()) + self.sum.len()
    }
}

/// Where the noise model of a calibration comes from.
#[derive(Debug)]
enum Noise {
    /// Estimated from the frames as they come.
    Estimate(NoiseSamples),
    /// Known before the first frame.
    Known(NoiseModel),
}

/// Builds a [`ViewCalibration`] from one frame at a time.
#[derive(Debug)]
pub struct CalibrationBuilder {
    white: Stack,
    dark: Stack,
    noise: Noise,
    /// Of the first white frame.
    compression: Option<CompressionSums>,
    /// A bit per channel of every pixel clipped in any white frame.
    clipped: Vec<u8>,
    saturation_fraction: f32,
}

impl CalibrationBuilder {
    /// A builder that estimates the noise model from the frames.
    ///
    /// # Errors
    ///
    /// [`PhotometryError::Invalid`] for noise options that cannot be used.
    pub fn new(options: CalibrationOptions) -> Result<Self, PhotometryError> {
        let samples = NoiseSamples::new(options.noise)?;
        Ok(Self::with_source(
            Noise::Estimate(samples),
            options.saturation_fraction,
        ))
    }

    /// A builder for a noise model that is known already.
    #[must_use]
    pub(super) fn with_noise(noise: NoiseModel, saturation_fraction: f32) -> Self {
        Self::with_source(Noise::Known(noise), saturation_fraction)
    }

    fn with_source(noise: Noise, saturation_fraction: f32) -> Self {
        Self {
            white: Stack::default(),
            dark: Stack::default(),
            noise,
            compression: None,
            clipped: Vec::new(),
            saturation_fraction,
        }
    }

    /// Takes a white frame (empty rig, backlight on).
    ///
    /// # Errors
    ///
    /// [`PhotometryError::SizeMismatch`] for a frame of another size than the white frames
    /// before it; the builder is then as before.
    pub fn add_white(&mut self, frame: LinearImage) -> Result<(), PhotometryError> {
        self.white.require_fit(&frame)?;
        if let Noise::Estimate(samples) = &mut self.noise {
            samples.add(&frame);
        }
        if self.white.first.is_none() {
            self.compression = CompressionSums::of(&frame, self.saturation_fraction);
            self.clipped = vec![0; frame.pixels.len()];
        }
        let limit = frame.full_scale * self.saturation_fraction;
        for (bits, pixel) in self.clipped.iter_mut().zip(&frame.pixels) {
            for (channel, value) in pixel.iter().enumerate() {
                if *value >= limit {
                    *bits |= 1 << channel;
                }
            }
        }
        self.white.push(frame);
        Ok(())
    }

    /// Takes a dark frame (backlight off).
    ///
    /// # Errors
    ///
    /// [`PhotometryError::SizeMismatch`] for a frame of another size than the dark frames
    /// before it; the builder is then as before.
    pub fn add_dark(&mut self, frame: LinearImage) -> Result<(), PhotometryError> {
        self.dark.require_fit(&frame)?;
        if let Noise::Estimate(samples) = &mut self.noise {
            samples.add(&frame);
        }
        self.dark.push(frame);
        Ok(())
    }

    /// The calibration of the frames taken. Without a dark frame the dark level is zero, since
    /// RAW black levels are already removed.
    ///
    /// # Errors
    ///
    /// [`PhotometryError::NoFrames`] without a white frame, and the errors of the noise
    /// estimate.
    pub fn finish(self) -> Result<ViewCalibration, PhotometryError> {
        let Self {
            white,
            dark,
            noise,
            compression,
            clipped,
            saturation_fraction,
        } = self;
        if white.first.is_none() {
            return Err(PhotometryError::NoFrames);
        }
        let noise = match noise {
            Noise::Estimate(samples) => samples.model()?,
            Noise::Known(model) => model,
        };
        // One stack after the other: the first sum is free before the second mean is made.
        let (white, white_facts) = white.into_mean().ok_or(PhotometryError::NoFrames)?;
        let (dark, dark_facts) = if let Some(mean) = dark.into_mean() {
            mean
        } else {
            let (width, height) = (white.0.width, white.0.height);
            let zero = LinearImage::filled(width, height, [0.0; 3], SourceKind::Raw)?;
            ((zero, 1), Vec::new())
        };
        Ok(ViewCalibration {
            noise,
            white,
            dark,
            white_facts,
            dark_facts,
            clipped,
            compression,
            saturation_fraction,
        })
    }

    /// The entries of all full-size buffers.
    #[cfg(test)]
    fn held_pixels(&self) -> usize {
        self.white.held_pixels() + self.dark.held_pixels() + self.clipped.len()
    }
}

#[cfg(test)]
mod tests {
    use super::{CalibrationBuilder, CalibrationOptions};
    use crate::rough_plan::photometry::{
        CalibrationFrames, LinearImage, NoiseModel, NoiseOptions, PhotometryError,
        TransmittanceOptions, ViewCalibration, estimate_noise, flag,
        tests::{Lcg, image_from, to_f32},
    };
    use pleochroma::cast::f64_to_f32;

    const NOISE: NoiseModel = NoiseModel {
        a: [1e-6; 3],
        b: [1e-5; 3],
    };

    fn flat_frame(width: usize, height: usize) -> LinearImage {
        image_from(width, height, |_, _, _| 0.5)
    }

    #[test]
    fn the_calibration_holds_the_same_memory_for_two_frames_and_for_eight() {
        let mut builder =
            CalibrationBuilder::new(CalibrationOptions::default()).expect("good options");
        let mut white = Vec::new();
        for count in 1..=8 {
            builder.add_white(flat_frame(32, 32)).expect("one size");
            if [1, 2, 8].contains(&count) {
                white.push(builder.held_pixels());
            }
        }
        assert_eq!(white[1], white[2], "{white:?}");
        let mut dark = Vec::new();
        for count in 1..=8 {
            builder.add_dark(flat_frame(32, 32)).expect("one size");
            if [2, 8].contains(&count) {
                dark.push(builder.held_pixels());
            }
        }
        assert_eq!(dark[0], dark[1], "{dark:?}");
    }

    /// A 32 by 32 frame: a gradient from `level` with noise.
    fn noisy_frame(level: f64, rng: &mut Lcg) -> LinearImage {
        let mut frame = flat_frame(32, 32);
        for (i, pixel) in frame.pixels.iter_mut().enumerate() {
            let slope = 0.002 * (i % 32) as f64;
            for value in pixel {
                *value = to_f32(0.005_f64.mul_add(rng.gauss(), level + slope));
            }
        }
        frame
    }

    /// The mean of `frames`, summed in `f64`.
    fn mean_of(frames: &[LinearImage]) -> Vec<[f32; 3]> {
        let n = frames.len() as f64;
        (0..frames[0].pixels.len())
            .map(|i| {
                [0, 1, 2].map(|c| {
                    let sum: f64 = frames.iter().map(|f| f64::from(f.pixels[i][c])).sum();
                    f64_to_f32(sum / n)
                })
            })
            .collect()
    }

    #[test]
    fn frames_added_one_by_one_give_the_calibration_of_the_whole_stack() {
        let mut rng = Lcg(0x00C4_0403);
        let mut white: Vec<LinearImage> = [0.5, 0.55, 0.6]
            .into_iter()
            .map(|level| noisy_frame(level, &mut rng))
            .collect();
        let dark: Vec<LinearImage> = [0.02, 0.03]
            .into_iter()
            .map(|level| noisy_frame(level, &mut rng))
            .collect();
        white[1].pixels[2 * 32 + 3][1] = 1.0;
        let mut builder =
            CalibrationBuilder::new(CalibrationOptions::default()).expect("good options");
        for frame in &white {
            builder.add_white(frame.clone()).expect("one size");
        }
        for frame in &dark {
            builder.add_dark(frame.clone()).expect("one size");
        }
        let calibration = builder.finish().expect("enough blocks");

        let (mean_white, n_white) = calibration.mean_white();
        let (mean_dark, n_dark) = calibration.mean_dark();
        assert_eq!((n_white, n_dark), (3, 2));
        assert_eq!(mean_white.pixels, mean_of(&white));
        assert_eq!(mean_dark.pixels, mean_of(&dark));
        let all: Vec<&LinearImage> = white.iter().chain(&dark).collect();
        let noise = estimate_noise(&all, &NoiseOptions::default()).expect("enough blocks");
        assert_eq!(calibration.noise(), &noise);
        assert_eq!(calibration.white_frames().len(), 3);
        assert!(calibration.white_frames().iter().all(|f| f.size == [32, 32]));
        let stone = image_from(32, 32, |_, _, _| 0.3);
        let t = calibration
            .transmittance(&stone, &TransmittanceOptions::default())
            .expect("one size");
        assert!(t.mask.has(3, 2, flag::SATURATED));
        assert!(!t.mask.has(4, 2, flag::SATURATED));
        let in_memory =
            ViewCalibration::new(CalibrationFrames { white, dark }, &NoiseOptions::default())
                .expect("the same frames");
        assert_eq!(in_memory, calibration);
    }

    #[test]
    fn one_frame_is_its_own_mean_and_no_dark_frame_is_zero() {
        let mut frame = image_from(8, 8, |x, y, _| 0.01_f32.mul_add((x + y) as f32, 0.2));
        frame.variance = Some(vec![[0.1; 3]; 64]);
        let mut builder = CalibrationBuilder::with_noise(NOISE, 0.98);
        builder.add_white(frame.clone()).expect("the first frame");
        let calibration = builder.finish().expect("a white frame");
        let (white, n_white) = calibration.mean_white();
        assert_eq!(white.pixels, frame.pixels);
        assert!(white.variance.is_none());
        assert_eq!(n_white, 1);
        let (dark, n_dark) = calibration.mean_dark();
        assert_eq!((dark.dims(), n_dark), ([8, 8], 1));
        assert!(dark.pixels.iter().all(|p| *p == [0.0; 3]));
        assert_eq!(calibration.noise(), &NOISE);
    }

    #[test]
    fn a_calibration_that_cannot_be_made_says_why() {
        let bad = [
            NoiseOptions {
                block: 2,
                ..NoiseOptions::default()
            },
            NoiseOptions {
                bins: 0,
                ..NoiseOptions::default()
            },
        ];
        for noise in bad {
            let options = CalibrationOptions {
                noise,
                ..CalibrationOptions::default()
            };
            assert!(matches!(
                CalibrationBuilder::new(options),
                Err(PhotometryError::Invalid(_))
            ));
        }
        let builder = || CalibrationBuilder::new(CalibrationOptions::default()).expect("good");
        let mismatch = Err(PhotometryError::SizeMismatch {
            expected: [32, 32],
            found: [16, 32],
        });
        let mut white = builder();
        white.add_white(flat_frame(32, 32)).expect("the first");
        assert_eq!(white.add_white(flat_frame(16, 32)), mismatch);
        let mut dark = builder();
        dark.add_dark(flat_frame(32, 32)).expect("the first");
        assert_eq!(dark.add_dark(flat_frame(16, 32)), mismatch);
        assert_eq!(builder().finish(), Err(PhotometryError::NoFrames));
        let mut small = builder();
        small.add_white(flat_frame(8, 8)).expect("the first");
        assert!(matches!(
            small.finish(),
            Err(PhotometryError::InsufficientData(_))
        ));
    }
}
