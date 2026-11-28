//! HDR merge of several exposures of one view.
//!
//! Each exposure `i` gives an estimate of the radiance per unit exposure, `r_i = x_i / e_i`,
//! with variance `var(x_i) / e_i^2` from the noise model. The merge is the inverse-variance
//! weighted mean of the unsaturated estimates (weights `e_i^2 / var(x_i)`, so long exposures
//! win where they are not clipped and short ones fill the highlights). The variance in a weight
//! is the model's variance at the signal the radiance estimate predicts for that exposure
//! (`r * e_i`), not at the exposure's own noisy sample: a sample at or below zero must not claim
//! a vanishing variance. The estimate starts from the longest unsaturated exposure and is
//! refined once.
//!
//! The result is scaled to the units of a REFERENCE exposure, which must be the exposure the
//! white frames were shot at: the transmittance divides by the white frame and never looks at
//! exposure. [`merge_hdr`] takes the longest exposure as the reference, [`merge_hdr_to`] the one
//! the caller names.
//!
//! Where every exposure is saturated the shortest one is used and the pixel is flagged
//! [`flag::SATURATED`].

use super::{
    linear::{LinearImage, PhotometryError},
    mask::{PixelMask, flag},
    noise::NoiseModel,
};

/// One exposure of the merge.
#[derive(Debug, Clone, Copy)]
pub struct HdrInput<'a> {
    /// The exposure's linear image.
    pub image: &'a LinearImage,
    /// The relative exposure (any consistent unit). `None` takes it from the EXIF data: the
    /// exposure time, times the ISO and divided by the square of the f-number when every input
    /// without a given exposure has them. Inputs with a given exposure and inputs without one
    /// cannot be mixed: their units are unrelated.
    pub exposure: Option<f64>,
}

/// Settings of [`merge_hdr`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HdrOptions {
    /// An exposure's value is excluded at or above this fraction of its full scale (default
    /// 0.98).
    pub saturation_fraction: f32,
}

impl Default for HdrOptions {
    fn default() -> Self {
        Self {
            saturation_fraction: 0.98,
        }
    }
}

/// The merged image and its flags.
#[derive(Debug, Clone, PartialEq)]
pub struct HdrMerged {
    /// The merge, in the units of the reference exposure, with its variance and the reference
    /// input's metadata. Its `full_scale` is the reference's times the ratio of the reference
    /// to the shortest exposure.
    pub image: LinearImage,
    /// [`flag::SATURATED`] where some channel was clipped in every exposure.
    pub mask: PixelMask,
    /// The exposures used, in input order.
    pub exposures: Vec<f64>,
}

/// The exposure of each input.
fn exposures_of(inputs: &[HdrInput<'_>]) -> Result<Vec<f64>, PhotometryError> {
    let given = inputs.iter().filter(|i| i.exposure.is_some()).count();
    if given != 0 && given != inputs.len() {
        return Err(PhotometryError::Invalid(
            "some exposures are given and some are read from the EXIF data; their units are unrelated"
                .to_owned(),
        ));
    }
    let derived = || inputs.iter().filter(|i| i.exposure.is_none());
    let use_iso = derived().all(|i| i.image.meta.iso.is_some());
    let use_aperture = derived().all(|i| i.image.meta.f_number.is_some_and(|f| f > 0.0));
    inputs
        .iter()
        .map(|input| {
            if let Some(given) = input.exposure {
                return Ok(given);
            }
            let time = input
                .image
                .meta
                .exposure_time_s
                .ok_or(PhotometryError::MissingExposure)?;
            let gain = if use_iso {
                f64::from(input.image.meta.iso.unwrap_or(1))
            } else {
                1.0
            };
            let aperture = match input.image.meta.f_number {
                Some(f) if use_aperture => f * f,
                _ => 1.0,
            };
            Ok(time * gain / aperture)
        })
        .collect::<Result<Vec<f64>, PhotometryError>>()
        .and_then(|list| {
            if list.iter().all(|e| e.is_finite() && *e > 0.0) {
                Ok(list)
            } else {
                Err(PhotometryError::MissingExposure)
            }
        })
}

/// The inverse-variance weighted mean of the radiance estimates `x_i / e_i` of the unsaturated
/// exposures `used` (indices into `values` and `exposures`), the weights taken at the signal that
/// the radiance `at` predicts for each exposure. Returns the mean and the sum of the weights.
fn weighted_radiance(
    noise: &NoiseModel,
    channel: usize,
    used: &[usize],
    values: &[f32],
    exposures: &[f64],
    at: f64,
) -> (f64, f64) {
    let (mut weight_sum, mut weighted) = (0.0_f64, 0.0_f64);
    for &i in used {
        let e = exposures[i];
        #[expect(
            clippy::cast_possible_truncation,
            reason = "the model variance is evaluated in f32, the precision the noise model is stored in"
        )]
        let var_x = f64::from(noise.variance(channel, (at * e) as f32));
        // A model without any noise weights the exposures by their length only.
        let weight = if var_x > 0.0 { e * e / var_x } else { e * e };
        weight_sum += weight;
        weighted += weight * f64::from(values[i]) / e;
    }
    (weighted / weight_sum, weight_sum)
}

/// Merges two or more exposures of the same view, in the units of the longest exposure.
///
/// The transmittance divides by the white frames, so the merge must be in the units of the
/// exposure the white frames were shot at: use [`merge_hdr_to`] unless that is the longest one.
///
/// # Errors
///
/// [`PhotometryError::NoFrames`] for fewer than two inputs; [`PhotometryError::SizeMismatch`]
/// for mixed sizes; [`PhotometryError::MissingExposure`] when an exposure is unknown;
/// [`PhotometryError::Invalid`] when given and EXIF exposures are mixed.
pub fn merge_hdr(
    inputs: &[HdrInput<'_>],
    noise: &NoiseModel,
    options: &HdrOptions,
) -> Result<HdrMerged, PhotometryError> {
    merge(inputs, noise, *options, None)
}

/// [`merge_hdr`] in the units of the exposure of `inputs[reference]`: the exposure the white
/// frames were shot at.
///
/// # Errors
///
/// As [`merge_hdr`], and [`PhotometryError::Invalid`] when `reference` is not an index of
/// `inputs`.
pub fn merge_hdr_to(
    inputs: &[HdrInput<'_>],
    noise: &NoiseModel,
    options: &HdrOptions,
    reference: usize,
) -> Result<HdrMerged, PhotometryError> {
    if reference >= inputs.len() {
        return Err(PhotometryError::Invalid(format!(
            "reference exposure {reference} of {} inputs",
            inputs.len()
        )));
    }
    merge(inputs, noise, *options, Some(reference))
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "f32 is the pixel/variance storage precision; the merged values are normal-range floats"
)]
fn merge(
    inputs: &[HdrInput<'_>],
    noise: &NoiseModel,
    options: HdrOptions,
    reference_input: Option<usize>,
) -> Result<HdrMerged, PhotometryError> {
    if inputs.len() < 2 {
        return Err(PhotometryError::NoFrames);
    }
    let first = inputs[0].image;
    for input in inputs {
        first.require_same_size(input.image)?;
    }
    let exposures = exposures_of(inputs)?;
    let (longest, shortest) = exposures
        .iter()
        .enumerate()
        .fold((0, 0), |(hi, lo), (i, e)| {
            (
                if *e > exposures[hi] { i } else { hi },
                if *e < exposures[lo] { i } else { lo },
            )
        });
    let reference_index = reference_input.unwrap_or(longest);
    let reference = exposures[reference_index];
    let count = first.pixels.len();
    let mut pixels = Vec::with_capacity(count);
    let mut variance = Vec::with_capacity(count);
    let mut mask = PixelMask::new(first.width, first.height);
    let mut values = vec![0.0_f32; inputs.len()];
    let mut used: Vec<usize> = Vec::with_capacity(inputs.len());
    for index in 0..count {
        let mut merged = [0.0_f32; 3];
        let mut var = [0.0_f32; 3];
        let mut clipped = false;
        for c in 0..3 {
            used.clear();
            for (i, input) in inputs.iter().enumerate() {
                let x = input.image.pixels[index][c];
                values[i] = x;
                if x < input.image.full_scale * options.saturation_fraction {
                    used.push(i);
                }
            }
            // The first estimate comes from the longest unsaturated exposure; one refinement
            // re-weights at the merged radiance.
            let longest_used = used.iter().copied().reduce(|best, i| {
                if exposures[i] > exposures[best] {
                    i
                } else {
                    best
                }
            });
            if let Some(best) = longest_used {
                let start = (f64::from(values[best]) / exposures[best]).max(0.0);
                let (first_pass, _) =
                    weighted_radiance(noise, c, &used, &values, &exposures, start);
                let (radiance, weight_sum) =
                    weighted_radiance(noise, c, &used, &values, &exposures, first_pass.max(0.0));
                merged[c] = (radiance * reference) as f32;
                var[c] = (reference * reference / weight_sum) as f32;
            } else {
                clipped = true;
                let x = inputs[shortest].image.pixels[index][c];
                let e = exposures[shortest];
                merged[c] = (f64::from(x) / e * reference) as f32;
                var[c] = (f64::from(noise.variance(c, x)) * (reference / e).powi(2)) as f32;
            }
        }
        if clipped {
            mask.set(index % first.width, index / first.width, flag::SATURATED);
        }
        pixels.push(merged);
        variance.push(var);
    }
    let base = inputs[reference_index].image;
    let image = LinearImage {
        width: base.width,
        height: base.height,
        pixels,
        variance: Some(variance),
        full_scale: base.full_scale * (reference / exposures[shortest]) as f32,
        source: base.source,
        non_linear_source: inputs.iter().any(|i| i.image.non_linear_source),
        meta: base.meta.clone(),
        colour: base.colour.clone(),
        demosaiced: inputs.iter().any(|i| i.image.demosaiced),
        non_srgb_profile: inputs.iter().any(|i| i.image.non_srgb_profile),
    };
    Ok(HdrMerged {
        image,
        mask,
        exposures,
    })
}
