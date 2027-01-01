//! What the Compare step shows besides the pictures.
//!
//! That is the per-pixel color difference, the
//! leave-one-view-out table, the model comparison, the predicted color chips with their
//! uncertainty, the fit's warnings and the "This looks zoned" prompt. All of it is derived from
//! the fit result and is free of window types.

use pleochroma::color::body_color::{Illuminant, delta_e_2000, srgb_to_lab};
use pleochroma_cut_core::rough_plan::{
    colour_fit::solve::{
        ChoiceReason, ColourFit, LovoReport, ModelComparison, ModelKind, PredictionConfig,
        WarningKind,
    },
    photometry::linear_to_srgb,
};

/// One line of a list in the window; `warn` shows it in amber.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextRow {
    /// The words.
    pub text: String,
    /// Whether to draw it as a warning.
    pub warn: bool,
}

impl TextRow {
    const fn plain(text: String) -> Self {
        Self { text, warn: false }
    }
}

/// A color difference above this many CIEDE2000 units is shown as a warning.
pub const WARN_DELTA_E: f64 = 3.0;

// --- Colors ---------------------------------------------------------------------------------

/// The CIE L*a*b* color (D65) as sRGB bytes, clipped to the gamut.
#[must_use]
pub fn lab_to_srgb8(lab: [f64; 3]) -> [u8; 3] {
    const WHITE: [f64; 3] = [0.950_47, 1.0, 1.088_83];
    let fy = (lab[0] + 16.0) / 116.0;
    let fx = fy + lab[1] / 500.0;
    let fz = fy - lab[2] / 200.0;
    let inverse = |t: f64| {
        let cube = t * t * t;
        if cube > 216.0 / 24389.0 {
            cube
        } else {
            116.0_f64.mul_add(t, -16.0) / (24389.0 / 27.0)
        }
    };
    let (x, y, z) = (
        WHITE[0] * inverse(fx),
        WHITE[1] * inverse(fy),
        WHITE[2] * inverse(fz),
    );
    let linear = [
        f64::mul_add(
            -0.498_531_4,
            z,
            f64::mul_add(-1.537_138_5, y, 3.240_454_2 * x),
        ),
        f64::mul_add(
            0.041_556_0,
            z,
            f64::mul_add(1.876_010_8, y, -0.969_266_0 * x),
        ),
        f64::mul_add(
            1.057_225_2,
            z,
            f64::mul_add(-0.204_025_9, y, 0.055_643_4 * x),
        ),
    ];
    let encode = |channel: f64| {
        let channel = channel.clamp(0.0, 1.0);
        let encoded = if channel <= 0.003_130_8 {
            12.92 * channel
        } else {
            f64::mul_add(1.055, channel.powf(1.0 / 2.4), -0.055)
        };
        u8::try_from(pleochroma::cast::f64_to_u32(
            (encoded * 255.0).round().clamp(0.0, 255.0),
        ))
        .unwrap_or(u8::MAX)
    };
    [encode(linear[0]), encode(linear[1]), encode(linear[2])]
}

/// A camera's native values (relative to the white backlight) as linear sRGB.
///
/// It is the 3x3 that takes them to XYZ, scaled per XYZ axis so that the white backlight, the
/// value `(1, 1, 1)`, lands on the D65 white, then to linear sRGB.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CameraSpace(pub [[f32; 3]; 3]);

impl CameraSpace {
    /// The space of a RAW file's camera matrix (three rows of four channels; the fourth
    /// channel is not used). `None` when the matrix is zero or has no usable white.
    #[must_use]
    pub fn from_camera_to_xyz(matrix: &[[f32; 4]; 3]) -> Option<Self> {
        const D65: [f32; 3] = [0.950_47, 1.0, 1.088_83];
        const XYZ_TO_SRGB: [[f32; 3]; 3] = [
            [3.240_454_2, -1.537_138_5, -0.498_531_4],
            [-0.969_266, 1.876_010_8, 0.041_556_0],
            [0.055_643_4, -0.204_025_9, 1.057_225_2],
        ];
        let m: [[f32; 3]; 3] = std::array::from_fn(|r| std::array::from_fn(|c| matrix[r][c]));
        let white: [f32; 3] = std::array::from_fn(|r| m[r].iter().sum());
        if white.iter().any(|w| !w.is_finite() || *w <= 0.0) {
            return None;
        }
        let scaled: [[f32; 3]; 3] =
            std::array::from_fn(|r| std::array::from_fn(|c| m[r][c] * D65[r] / white[r]));
        Some(Self(std::array::from_fn(|r| {
            std::array::from_fn(|c| (0..3).map(|k| XYZ_TO_SRGB[r][k] * scaled[k][c]).sum())
        })))
    }

    fn to_linear_srgb(self, v: [f32; 3]) -> [f32; 3] {
        std::array::from_fn(|r| (0..3).map(|c| self.0[r][c] * v[c]).sum())
    }
}

/// The Lab color of a linear camera value relative to the white backlight.
///
/// With a camera space the value is first taken through that camera's matrix to XYZ; without one
/// it is read as linear sRGB (an approximation for a camera whose matrix is not known).
#[must_use]
pub fn linear_to_lab_in(rgb: [f32; 3], space: Option<&CameraSpace>) -> [f64; 3] {
    let rgb = space.map_or(rgb, |s| s.to_linear_srgb(rgb));
    linear_to_lab(rgb)
}

/// The Lab color of a linear camera value, read as linear sRGB relative to the white backlight.
#[must_use]
pub fn linear_to_lab(rgb: [f32; 3]) -> [f64; 3] {
    let encode = |v: f32| {
        if v.is_finite() {
            f64::from(linear_to_srgb(v.clamp(0.0, 1.0)))
        } else {
            0.0
        }
    };
    srgb_to_lab([encode(rgb[0]), encode(rgb[1]), encode(rgb[2])])
}

/// Where a click in a pane lands in a picture drawn contained in it, as fractions of the
/// picture; `None` on the padding around it or in an empty pane.
#[must_use]
pub fn contained_fraction(click: [f32; 2], pane: [f32; 2], image: [f32; 2]) -> Option<[f32; 2]> {
    if pane
        .iter()
        .chain(image.iter())
        .any(|v| !v.is_finite() || *v <= 0.0)
    {
        return None;
    }
    let scale = (pane[0] / image[0]).min(pane[1] / image[1]);
    let shown = [image[0] * scale, image[1] * scale];
    let origin = [(pane[0] - shown[0]) / 2.0, (pane[1] - shown[1]) / 2.0];
    let fx = (click[0] - origin[0]) / shown[0];
    let fy = (click[1] - origin[1]) / shown[1];
    ((0.0..=1.0).contains(&fx) && (0.0..=1.0).contains(&fy)).then_some([fx, fy])
}

/// The new center of the zoomed pictures after a click, as fractions of the picture: the point
/// under the pointer. `None` for a click beside the picture, in an empty pane, or without a
/// picture.
#[must_use]
pub fn centre_after_click(
    centre: [f64; 2],
    zoom: i32,
    click: [f32; 2],
    pane: [f32; 2],
    image: Option<[f32; 2]>,
) -> Option<[f64; 2]> {
    let [fx, fy] = image.and_then(|image| contained_fraction(click, pane, image))?;
    let zoom = f64::from(zoom.max(1));
    let origin = |c: f64| (c - 0.5 / zoom).clamp(0.0, 1.0 - 1.0 / zoom);
    Some([
        origin(centre[0]) + f64::from(fx.clamp(0.0, 1.0)) / zoom,
        origin(centre[1]) + f64::from(fy.clamp(0.0, 1.0)) / zoom,
    ])
}

/// The CIEDE2000 difference between an observed and a predicted linear value, each side taken
/// through its own camera space (`None`: read as linear sRGB).
#[must_use]
pub fn delta_e_pixel_in(
    observed: [f32; 3],
    observed_space: Option<&CameraSpace>,
    predicted: [f32; 3],
    predicted_space: Option<&CameraSpace>,
) -> f32 {
    pleochroma::cast::f64_to_f32(delta_e_2000(
        linear_to_lab_in(observed, observed_space),
        linear_to_lab_in(predicted, predicted_space),
    ))
}

/// Summary of a difference map.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct DeltaStats {
    /// Compared pixels.
    pub count: usize,
    /// Mean difference.
    pub mean: f32,
    /// Median difference.
    pub median: f32,
    /// 95th percentile.
    pub p95: f32,
    /// Largest difference.
    pub max: f32,
}

/// The per-pixel CIEDE2000 difference between `observed` and `gain * predicted` where `valid`
/// is true and both are finite. Other pixels get 0 and are not counted.
///
/// The observed photo is read in the camera space of the camera that took it and the prediction
/// in the space of the calibrated camera (`None`: read as linear sRGB).
///
/// Returns the differences, which pixels were used, and their statistics.
#[must_use]
pub fn delta_e_map_in(
    observed: &[[f32; 3]],
    observed_space: Option<&CameraSpace>,
    predicted: &[[f32; 3]],
    predicted_space: Option<&CameraSpace>,
    valid: &[bool],
    gain: f32,
) -> (Vec<f32>, Vec<bool>, DeltaStats) {
    let count = observed.len().min(predicted.len());
    let mut delta = vec![0.0_f32; observed.len()];
    let mut used = vec![false; observed.len()];
    let mut values = Vec::new();
    for i in 0..count {
        if !valid.get(i).copied().unwrap_or(false) {
            continue;
        }
        let o = observed[i];
        let p = predicted[i].map(|v| v * gain);
        if o.iter().chain(p.iter()).any(|v| !v.is_finite()) {
            continue;
        }
        let d = delta_e_pixel_in(o, observed_space, p, predicted_space);
        delta[i] = d;
        used[i] = true;
        values.push(d);
    }
    (delta, used, stats(values))
}

/// The statistics of a list of differences.
#[must_use]
pub fn stats(mut values: Vec<f32>) -> DeltaStats {
    if values.is_empty() {
        return DeltaStats::default();
    }
    values.sort_by(f32::total_cmp);
    let n = values.len();
    // The median of an even count is the mean of the two middle values.
    let median = if n % 2 == 0 {
        values[n / 2 - 1].midpoint(values[n / 2])
    } else {
        values[n / 2]
    };
    let at = |q: f64| values[pleochroma::cast::f64_to_usize((((n - 1) as f64) * q).round())];
    DeltaStats {
        count: n,
        mean: values.iter().sum::<f32>() / n as f32,
        median,
        p95: at(0.95),
        max: values[n - 1],
    }
}

/// The line under a view's pictures: the median, the 95th percentile and the worst difference,
/// with the number of compared pixels.
#[must_use]
pub fn stats_text(stats: &DeltaStats) -> String {
    if stats.count == 0 {
        return "Nothing to compare in this view.".to_owned();
    }
    format!(
        "Color difference (CIEDE2000): median {:.1}, 95 % under {:.1}, worst {:.1} ({} pixels).",
        stats.median, stats.p95, stats.max, stats.count
    )
}

// --- Tables ----------------------------------------------------------------------------------

/// The name of rig view `view`, by its number when `names` has none for it.
#[must_use]
pub fn view_name(names: &[String], view: usize) -> String {
    names
        .get(view)
        .cloned()
        .unwrap_or_else(|| format!("View {}", view + 1))
}

/// The leave-one-view-out table: one line per held-out view and a summary line.
#[must_use]
pub fn lovo_rows(report: &LovoReport, view_names: &[String]) -> Vec<TextRow> {
    let mut rows = Vec::with_capacity(report.entries.len() + 1);
    for entry in &report.entries {
        let name = view_name(view_names, entry.view);
        rows.push(TextRow {
            text: format!(
                "{name}: predicted from the other views, off by {:.1} dE ({} pixels)",
                entry.delta_e, entry.pixels
            ),
            warn: entry.delta_e > WARN_DELTA_E,
        });
    }
    rows.push(TextRow {
        text: format!(
            "Median {:.1} dE, worst {:.1} dE. This is the honest accuracy of the color.",
            report.median_delta_e, report.max_delta_e
        ),
        warn: report.max_delta_e > 2.0 * WARN_DELTA_E,
    });
    rows
}

/// Why the model was chosen, in words.
#[must_use]
pub const fn reason_text(reason: ChoiceReason) -> &'static str {
    match reason {
        ChoiceReason::UserPreference => "chosen by you",
        ChoiceReason::OnlyOneModel => "the only model fitted",
        ChoiceReason::ChromophoreAcceptable => {
            "the chromophore model explains the photos about as well"
        }
        ChoiceReason::ChromophoreSignificantlyWorse => {
            "the chromophore model explains the photos significantly worse"
        }
    }
}

/// The name of a spectral model for the window.
#[must_use]
pub const fn model_name(kind: ModelKind) -> &'static str {
    match kind {
        ModelKind::Chromophore => "Chromophore Model (A)",
        ModelKind::SmoothBasis => "Smooth Spectrum Model (B)",
    }
}

/// The model comparison: one line per model fitted and the choice.
#[must_use]
pub fn model_rows(comparison: &ModelComparison) -> Vec<TextRow> {
    let mut rows: Vec<TextRow> = comparison
        .scores
        .iter()
        .map(|score| {
            TextRow::plain(format!(
                "{}: misfit {:.0}, {:.1} free parameters, AIC {:.0}",
                model_name(score.kind),
                score.chi2,
                score.effective_params,
                score.aic
            ))
        })
        .collect();
    rows.push(TextRow::plain(format!(
        "Shown: {} ({}).",
        model_name(comparison.chosen),
        reason_text(comparison.reason)
    )));
    rows
}

/// A predicted color with its uncertainty.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChipRow {
    /// What it is: `"Zone 1, 7 mm, D65"`.
    pub label: String,
    /// The color.
    pub srgb: [u8; 3],
    /// The numbers: `"Lab 62.1, 41.0, 55.2 ± 1.8 dE (metamer spread 3.2 dE)"`.
    pub text: String,
}

/// The name of an illuminant for a chip; `None` for a lamp that sends no visible light, under
/// which there is no color to show.
#[must_use]
pub fn illuminant_name(illuminant: Illuminant) -> Option<String> {
    match illuminant {
        Illuminant::D65 => Some("D65".to_owned()),
        Illuminant::Planckian(t) if (t - 2856.0).abs() < 1.0 => Some("A".to_owned()),
        Illuminant::Planckian(t) => Some(format!("{t:.0} K")),
        Illuminant::Led(kind) => Some(kind.name().to_owned()),
        Illuminant::UvLongWave365 | Illuminant::UvShortWave254 => None,
    }
}

/// The name of a zone: the base zone or `"Zone k"`.
#[must_use]
pub fn zone_name(zone: usize) -> String {
    if zone == 0 {
        "Base Zone".to_owned()
    } else {
        format!("Zone {zone}")
    }
}

/// A stone width as the fit used it, in the shortest form that reads back as the same number:
/// "7 mm", "6.5 mm".
#[must_use]
pub fn fit_width_text(mm: f64) -> String {
    format!("{mm} mm")
}

/// The heading of the predicted colors: the reference width and every other width the fit
/// predicted for.
#[must_use]
pub fn predicted_heading(fit: &ColourFit) -> String {
    let reference = fit_width_text(PredictionConfig::default().reference_mm);
    let mut widths: Vec<f64> = fit
        .chosen_fit()
        .predictions
        .iter()
        .map(|p| p.size_mm)
        .collect();
    widths.sort_by(f64::total_cmp);
    let mut others: Vec<String> = widths
        .into_iter()
        .map(fit_width_text)
        .filter(|text| *text != reference)
        .collect();
    others.dedup();
    let mut heading = format!("Predicted Colors (Reference {reference}");
    for other in others {
        heading.push_str(" and ");
        heading.push_str(&other);
    }
    heading.push(')');
    heading
}

/// The predicted colors of the shown model: every zone, at the reference size and the planned
/// size, under D65 and A, with the ± CIEDE2000 radius of the fit's uncertainty.
#[must_use]
pub fn chip_rows(fit: &ColourFit) -> Vec<ChipRow> {
    let mut predictions: Vec<_> = fit
        .chosen_fit()
        .predictions
        .iter()
        .filter_map(|p| illuminant_name(p.illuminant).map(|light| (p, light)))
        .collect();
    predictions.sort_by(|(a, a_light), (b, b_light)| {
        a.zone
            .cmp(&b.zone)
            .then(a.size_mm.total_cmp(&b.size_mm))
            .then_with(|| a_light.cmp(b_light))
    });
    predictions
        .into_iter()
        .map(|(p, light)| ChipRow {
            label: format!(
                "{}, {}, {light}",
                zone_name(p.zone),
                fit_width_text(p.size_mm)
            ),
            srgb: lab_to_srgb8(p.lab),
            text: format!(
                "Lab {:.1}, {:.1}, {:.1}  \u{b1} {:.1} dE (metamer spread {:.1} dE)",
                p.lab[0], p.lab[1], p.lab[2], p.delta_e_radius, p.metamer_spread
            ),
        })
        .collect()
}

/// The fit's warnings as rows (all but the preference notice drawn amber), plus one row naming the
/// amounts that ran into their limits.
#[must_use]
pub fn warning_rows(fit: &ColourFit) -> Vec<TextRow> {
    let mut rows: Vec<TextRow> = fit
        .warnings
        .iter()
        .map(|w| TextRow {
            text: w.message.clone(),
            warn: !matches!(w.kind, WarningKind::PreferenceIgnored),
        })
        .collect();
    let chosen = fit.chosen_fit();
    if !chosen.at_bound.is_empty() {
        rows.push(TextRow {
            text: format!(
                "These amounts ran into their limits: {}.",
                chosen.at_bound.join(", ")
            ),
            warn: true,
        });
    }
    rows
}

/// The prompt shown when the residual is spatially structured: the stone is probably zoned.
#[must_use]
pub fn zoned_prompt(fit: &ColourFit) -> Option<String> {
    fit.suggest_zoning.then(|| {
        format!(
            "This looks zoned. The difference between photos and render is not random noise (structure score {:.2}). Add Zones?",
            fit.structured_score
        )
    })
}

#[cfg(test)]
pub(super) mod fixtures {
    use super::*;
    use pleochroma_cut_core::rough_plan::colour_fit::solve::{
        FIT_VERSION, FitWarning, LikelihoodRatio, LovoEntry, ModelFit, ModelScore, ZonePrediction,
    };

    fn prediction(zone: usize, size: f64, illuminant: Illuminant) -> ZonePrediction {
        ZonePrediction {
            zone,
            size_mm: size,
            path_mm: size,
            illuminant,
            lab: [60.0, 30.0, 40.0],
            lab_sigma: [1.0; 3],
            delta_e_radius: 1.8,
            metamer_spread: 3.2,
            metamer_spread_unverified: 3.5,
        }
    }

    pub fn sample_fit() -> ColourFit {
        let model_fit = ModelFit {
            kind: ModelKind::SmoothBasis,
            host_id: None,
            param_names: vec![],
            params: vec![],
            view_ids: vec![0, 1],
            log_gains: vec![0.0, 0.0],
            covariance: vec![],
            zone_tensors: vec![],
            cost: 1.0,
            data_cost: 0.8,
            prior_terms: vec![],
            birge_ratio: 1.0,
            chi2: 10.0,
            n_data: 100,
            effective_params: 7.0,
            aic: 24.0,
            iterations: 5,
            iterations_per_stage: vec![2, 2, 1],
            converged: true,
            seed_costs: vec![],
            at_bound: vec!["Zone 1 amplitude 3".to_owned()],
            predictions: vec![
                prediction(1, 12.0, Illuminant::Planckian(2856.0)),
                prediction(0, 7.0, Illuminant::D65),
                prediction(1, 7.0, Illuminant::D65),
                prediction(0, 7.0, Illuminant::Planckian(2856.0)),
            ],
        };
        ColourFit {
            version: FIT_VERSION,
            n_zones: 2,
            fits: vec![model_fit],
            chosen_index: 0,
            comparison: ModelComparison {
                scores: vec![ModelScore {
                    kind: ModelKind::SmoothBasis,
                    chi2: 10.0,
                    effective_params: 7.0,
                    aic: 24.0,
                }],
                noise_scale2: 1.0,
                likelihood_ratio: None::<LikelihoodRatio>,
                chosen: ModelKind::SmoothBasis,
                reason: ChoiceReason::OnlyOneModel,
            },
            roughness: None,
            alignment: None,
            lovo: Some(LovoReport {
                entries: vec![
                    LovoEntry {
                        view: 0,
                        pixels: 1000,
                        delta_e: 1.2,
                        delta_e_full_fit_gain: 1.0,
                        gain: 1.0,
                    },
                    LovoEntry {
                        view: 1,
                        pixels: 900,
                        delta_e: 4.5,
                        delta_e_full_fit_gain: 3.0,
                        gain: 1.0,
                    },
                ],
                median_delta_e: 2.85,
                max_delta_e: 4.5,
            }),
            residuals: vec![],
            structured_score: 0.4,
            residual_rms: 1.5,
            suggest_zoning: true,
            warnings: vec![FitWarning {
                kind: WarningKind::NotConverged,
                message: "The fit did not converge.".to_owned(),
            }],
            setup: None,
        }
    }
}

#[cfg(test)]
mod tests;
