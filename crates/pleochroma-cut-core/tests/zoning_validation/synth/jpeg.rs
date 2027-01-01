//! The JPEG tier of the synthetic photos: the round trip through the photometry module's decoder
//! and calibration, behind the `photo-decode` feature (the module is declared under it).

use image::{ExtendedColorType, codecs::jpeg::JpegEncoder};
use pleochroma_cut_core::rough_plan::{
    colour_fit::{
        forward::{ForwardRecords, ViewPrediction, evaluate},
        solve::ObservedView,
    },
    photometry::{
        CalibrationFrames, JPEG_BLOCK, LinearImage, NoiseModel, PixelMask, ResampleOptions,
        TransmittanceOptions, ViewCalibration, WorkingGrid, decode_standard_bytes, flag,
        linear_to_srgb,
    },
};

use super::{GAINS, NoiseSpec, SplitMix, Truth, WHITE_LEVEL, f32_of, u32_of};

/// A rounded, in-range channel value as a byte.
fn byte_of(v: f32) -> u8 {
    pleochroma::cast::f32_to_u8(v)
}

/// An 8-bit sRGB JPEG of linear pixels.
#[cfg(feature = "photo-decode")]
fn encode_jpeg(width: usize, height: usize, pixels: &[[f32; 3]], quality: u8) -> Vec<u8> {
    let mut raw = Vec::with_capacity(pixels.len() * 3);
    for pixel in pixels {
        for &channel in pixel {
            raw.push(byte_of(
                (linear_to_srgb(channel.clamp(0.0, 1.0)) * 255.0).round(),
            ));
        }
    }
    let mut bytes = Vec::new();
    JpegEncoder::new_with_quality(&mut bytes, quality)
        .encode(&raw, u32_of(width), u32_of(height), ExtendedColorType::Rgb8)
        .expect("the JPEG encodes");
    bytes
}

/// The JPEG round trip of a linear picture: encoded as an 8-bit sRGB JPEG of `quality` and decoded
/// through the photometry module's [`decode_standard_bytes`].
///
/// A flat field must come back within the 8-bit quantisation (the generator's own check).
///
/// # Panics
///
/// When the codec fails.
#[cfg(feature = "photo-decode")]
#[must_use]
pub fn jpeg_round_trip(
    width: usize,
    height: usize,
    pixels: &[[f32; 3]],
    quality: u8,
) -> LinearImage {
    decode_standard_bytes(&encode_jpeg(width, height, pixels, quality)).expect("the JPEG decodes")
}

/// Fills the pixels with `valid == false` from their valid neighbours (repeated four-neighbour
/// averaging, deterministic). A JPEG block transform spreads a bright background into the
/// stone pixels next to it (ringing, chroma bleeding), which the real photos have too and the
/// edge masks remove. The synthetic frame is extended smoothly instead, so the round trip
/// tests the codec, not the background.
#[cfg(feature = "photo-decode")]
fn extend_into_invalid(width: usize, height: usize, values: &mut [[f64; 3]], valid: &[bool]) {
    let mut known = valid.to_vec();
    for _ in 0..(width + height) {
        if known.iter().all(|k| *k) {
            break;
        }
        let snapshot = known.clone();
        let before = values.to_vec();
        for y in 0..height {
            for x in 0..width {
                let index = y * width + x;
                if snapshot[index] {
                    continue;
                }
                let mut sum = [0.0_f64; 3];
                let mut count = 0.0;
                for (dx, dy) in [(-1_isize, 0_isize), (1, 0), (0, -1), (0, 1)] {
                    let (Some(nx), Some(ny)) = (x.checked_add_signed(dx), y.checked_add_signed(dy))
                    else {
                        continue;
                    };
                    if nx >= width || ny >= height {
                        continue;
                    }
                    let near = ny * width + nx;
                    if snapshot[near] {
                        for (acc, value) in sum.iter_mut().zip(&before[near]) {
                            *acc += value;
                        }
                        count += 1.0;
                    }
                }
                if count > 0.0 {
                    for (value, total) in values[index].iter_mut().zip(&sum) {
                        *value = total / count;
                    }
                    known[index] = true;
                }
            }
        }
    }
    // A view with no valid pixel at all: a neutral frame.
    for (value, k) in values.iter_mut().zip(&known) {
        if !*k {
            *value = [1.0; 3];
        }
    }
}

/// The JPEG variant of [`photos_forward`], run through the photometry module's own pipeline.
///
/// The JPEG block-DC error is a property of the photo's 8 x 8 block grid, so the photo is built
/// at [`JPEG_BLOCK`] times the working resolution. Every working pixel is one aligned block of
/// photo pixels whose cell mean is the prediction (white level times prediction times gain,
/// the pixels outside the stone extended from their neighbours), reconstructed piecewise
/// linearly from the cell-mean slopes so that the photo is smooth like a real one. Each photo
/// pixel carries the sensor noise of `noise` scaled by `JPEG_BLOCK^2`, so a working pixel keeps
/// the stated noise after the average. The stone frame and a white frame at [`WHITE_LEVEL`]
/// with the same sensor noise are encoded as 8-bit sRGB JPEG and decoded through
/// [`decode_standard_bytes`], calibrated with `ViewCalibration::transmittance_masked` (outside
/// pixels masked, the per-pixel and block-DC compression terms estimated from the frames) and
/// area-averaged onto the working grid with `TransmittanceImage::to_working`. The stated
/// variance is the one that pipeline propagates, so it is what the application states for such
/// a photo.
///
/// # Panics
///
/// When the codec fails, the decoded frames differ in size, or the calibration is refused.
#[cfg(feature = "photo-decode")]
#[must_use]
pub fn photos_jpeg(
    records: &ForwardRecords,
    truth: &Truth,
    noise: &NoiseSpec,
    seed: u64,
    quality: u8,
) -> Vec<ObservedView> {
    let alpha = |zone: usize, lambda: f64| truth.alpha(zone, lambda);
    photos_jpeg_of(&evaluate(records, &alpha), noise, seed, quality)
}

/// The JPEG photos of given predictions: [`photos_jpeg`] after the forward evaluation. A test
/// states a prediction of its own (a saturated block, say) and gets the pipeline's photo of it.
///
/// # Panics
///
/// When the codec fails, the decoded frames differ in size, or the calibration is refused.
#[cfg(feature = "photo-decode")]
#[must_use]
pub fn photos_jpeg_of(
    predictions: &[ViewPrediction],
    noise: &NoiseSpec,
    seed: u64,
    quality: u8,
) -> Vec<ObservedView> {
    predictions
        .iter()
        .enumerate()
        .map(|(slot, prediction)| jpeg_view(slot, prediction, noise, seed, quality))
        .collect()
}

/// The photo of one prediction (see [`photos_jpeg`]).
#[cfg(feature = "photo-decode")]
fn jpeg_view(
    slot: usize,
    prediction: &ViewPrediction,
    noise: &NoiseSpec,
    seed: u64,
    quality: u8,
) -> ObservedView {
    let (width, height) = (prediction.grid.width, prediction.grid.height);
    let gain = GAINS[slot % GAINS.len()];
    let mut rng = SplitMix::new(seed.wrapping_mul(0x1000_0001).wrapping_add(slot as u64 + 1));
    let n = prediction.rgb.len();
    let mut transmittance: Vec<[f64; 3]> = prediction
        .rgb
        .iter()
        .map(|r| {
            [
                gain * f64::from(r[0]),
                gain * f64::from(r[1]),
                gain * f64::from(r[2]),
            ]
        })
        .collect();
    extend_into_invalid(width, height, &mut transmittance, &prediction.valid);
    let block = JPEG_BLOCK;
    let (photo_w, photo_h) = (width * block, height * block);
    // The sensor noise of the working pixel spreads over the block: per photo pixel the
    // variance is JPEG_BLOCK^2 times the stated one.
    let photo_gain = (block * block) as f64;
    let stone = stone_frame(&transmittance, (width, height), photo_gain, noise, &mut rng);
    let white = white_frame(photo_w * photo_h, photo_gain, noise, seed, slot);
    let stone_back = jpeg_round_trip(photo_w, photo_h, &stone, quality);
    let white_back = jpeg_round_trip(photo_w, photo_h, &white, quality);
    assert_eq!(
        (stone_back.width, stone_back.height, white_back.width),
        (photo_w, photo_h, photo_w),
        "the round trip keeps the size"
    );
    // The photometry module's pipeline: the sensor noise per photo pixel is JPEG_BLOCK^2
    // times the stated one, the pixels outside the stone are masked for the compression
    // estimate, and the transmittance is area-averaged onto the working grid with the
    // per-pixel variance averaged as independent and the block-DC variance as correlated
    // within a block.
    let sensor = NoiseModel {
        a: [f32_of(photo_gain * noise.a); 3],
        b: [f32_of(photo_gain * noise.b); 3],
    };
    let mut outside = PixelMask::new(photo_w, photo_h).expect("a small mask");
    for y in 0..photo_h {
        for x in 0..photo_w {
            if !prediction.valid[(y / block) * width + x / block] {
                outside.set(x, y, flag::OUTSIDE_OUTLINE);
            }
        }
    }
    let calibration = ViewCalibration::from_parts(
        CalibrationFrames {
            white: vec![white_back],
            dark: Vec::new(),
        },
        sensor,
    )
    .expect("one white frame");
    let photo = calibration
        .transmittance_masked(
            &stone_back,
            &TransmittanceOptions::default(),
            Some(&outside),
        )
        .expect("the stone and white frames agree in size");
    let grid = WorkingGrid {
        width,
        height,
        origin: [0.0, 0.0],
        scale: block as f64,
    };
    let working = photo
        .to_working(&grid, &ResampleOptions::default())
        .expect("the photo covers the working grid");
    let mut values = vec![[0.0_f32; 3]; n];
    let mut variance = vec![[1e-6_f32; 3]; n];
    for p in 0..n {
        for c in 0..3 {
            if working.variance[p][c].is_finite() {
                values[p][c] = working.values[p][c];
                variance[p][c] = working.variance[p][c].max(1e-9);
            } else {
                // Nothing usable under the footprint (a saturated or noise-floor block):
                // the pipeline rejected the pixel, so the photo marks it unused with an
                // infinite variance, as the application's photo does, and does not
                // feed the truth in its place.
                values[p][c] = 0.0;
                variance[p][c] = f32::INFINITY;
            }
        }
    }
    ObservedView {
        view: prediction.view,
        width,
        height,
        values,
        variance,
    }
}

/// The stone frame at `JPEG_BLOCK` times the working resolution, with sensor noise. A photo
/// pixel's cell-mean signal is reconstructed piecewise linearly from the central slope of the
/// working pixels around it (zero slope at the edge of the grid): the offsets inside a cell are
/// symmetric, so the cell mean stays the working pixel's value.
#[cfg(feature = "photo-decode")]
fn stone_frame(
    transmittance: &[[f64; 3]],
    (width, height): (usize, usize),
    photo_gain: f64,
    noise: &NoiseSpec,
    rng: &mut SplitMix,
) -> Vec<[f32; 3]> {
    let block = JPEG_BLOCK;
    let (photo_w, photo_h) = (width * block, height * block);
    let photo_signal = |x: usize, y: usize, c: usize| -> f64 {
        let (px, py) = (x / block, y / block);
        let at = |qx: usize, qy: usize| transmittance[qy * width + qx][c];
        let slope_x = if px == 0 || px + 1 == width {
            0.0
        } else {
            0.5 * (at(px + 1, py) - at(px - 1, py))
        };
        let slope_y = if py == 0 || py + 1 == height {
            0.0
        } else {
            0.5 * (at(px, py + 1) - at(px, py - 1))
        };
        let offset = |i: usize| ((i % block) as f64 + 0.5) / block as f64 - 0.5;
        WHITE_LEVEL * slope_y.mul_add(offset(y), slope_x.mul_add(offset(x), at(px, py)))
    };
    let mut stone = vec![[0.0_f32; 3]; photo_w * photo_h];
    for y in 0..photo_h {
        for x in 0..photo_w {
            let pixel = &mut stone[y * photo_w + x];
            for (c, slot) in pixel.iter_mut().enumerate() {
                let signal = photo_signal(x, y, c);
                let sampled = (photo_gain * noise.signal_variance(signal))
                    .sqrt()
                    .mul_add(rng.gauss(), signal);
                *slot = f32_of(sampled.clamp(0.0, 1.0));
            }
        }
    }
    stone
}

/// The white frame: it carries the sensor noise of `noise` as well (a diffuser frame is nowhere
/// noise-free: shot noise of a 0.7 full-scale frame), and its own stream keeps the stone frame's
/// noise unchanged.
#[cfg(feature = "photo-decode")]
fn white_frame(
    pixels: usize,
    photo_gain: f64,
    noise: &NoiseSpec,
    seed: u64,
    slot: usize,
) -> Vec<[f32; 3]> {
    let mut white_rng = SplitMix::new(
        seed.wrapping_mul(0x2000_0001)
            .wrapping_add(0x5A17_E000 + slot as u64),
    );
    let white_sigma = (photo_gain * noise.signal_variance(WHITE_LEVEL)).sqrt();
    (0..pixels)
        .map(|_| {
            [0; 3].map(|_| {
                f32_of(
                    white_sigma
                        .mul_add(white_rng.gauss(), WHITE_LEVEL)
                        .clamp(0.0, 1.0),
                )
            })
        })
        .collect()
}
