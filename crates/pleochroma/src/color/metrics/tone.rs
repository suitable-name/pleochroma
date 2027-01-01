//! The face-up tone: the CIELAB color of the light a stone returns to the observer at one
//! pose.
//!
//! Each visibly returned ray carries a Fresnel weight `w_i` and an internal path `L_i`
//! (model units). The mean transmittance spectrum of the returned light is the mixture
//! `T(lambda) = sum_i w_i exp(-alpha(lambda) s L_i) / sum_i w_i`, not Beer-Lambert of the
//! mean path (the mixture is lighter and less saturated, which is physically right: short
//! paths dominate the brightness). `s` is [`GemMaterial::absorption_path_scale`], the same
//! size rule the renderer uses.
//!
//! The mixture is linear in the rays, so [`ToneAccumulator`] only keeps a fixed
//! [`PATH_BINS`]-bin histogram of the weights over `0 ..= MAX_PATH_HALF_WIDTHS` girdle
//! half-widths (a longer path lands in the last bin); the spectrum is then summed over the
//! bin centres, independent of the ray count. The colorimetry runs under the lighting
//! preset's own light ([`ToneIlluminant`]).
//!
//! A pleochroic material (see `color::principal_axes`) cannot use one path per ray: the
//! absorption depends on how the path splits over the crystal's principal axes. Its
//! accumulator ([`ToneAccumulator::with_principal_paths`]) keeps the per-ray list
//! ([`PrincipalRay`]: weight, path, per-axis path) instead of the histogram, and the mixture is
//! `T(lambda) = sum_i w_i exp(-s sum_p alpha_p(lambda) D_ip) / sum_i w_i`
//! ([`principal_transmittance`]).
//!
//! An accumulator is fed leaf by leaf from a pose's ledger ([`ToneAccumulator::offer_leaf`],
//! through [`sink::ToneSink`]).

use glam::Vec3;

use super::{
    ledger::{Leaf, LeafPaths},
    pattern::narrow,
    zone_path::{ZonePath, zoned_transmittance},
};
use crate::{
    color::{
        body_color::{BodyColor, try_body_color_from_spectra},
        principal_axes::principal_alphas,
    },
    observation::{Observation, ObservationCoverage, ObservationReason, ObservationStatus},
    optics::{
        absorption::{AbsorptionBand, AbsorptionTensor, body_transmittance},
        materials::GemMaterial,
        raytracer::{
            EnvironmentSource, LightingPreset,
            environment::{d65_relative_spectral_power, environment_white_balance},
        },
    },
};

pub(super) mod sink;

/// Number of path-length bins of the tone histogram.
pub(super) const PATH_BINS: usize = 128;

/// The histogram spans `0 ..= MAX_PATH_HALF_WIDTHS` girdle half-widths of internal path;
/// a ray that travels further lands in the last bin.
pub(super) const MAX_PATH_HALF_WIDTHS: f32 = 12.0;

/// The face-up color of the light a stone returns to the eye at one pose.
///
/// Lab values are relative to the illuminant's own white, so a colorless stone is
/// neutral (`l_star` 100, `chroma` 0) under every lighting preset; the `srgb` swatch is
/// adapted to the screen's D65 the way the live render white-balances that preset.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FaceUpTone {
    /// CIELAB lightness: 100 = colorless, 0 = black (no returned light at all).
    pub l_star: f32,
    /// CIELAB chroma `C*ab = sqrt(a*^2 + b*^2)`: the color strength.
    pub chroma: f32,
    /// CIELAB hue angle in degrees, `0 ..= 360`; for display only (0 when `chroma < 0.5`).
    pub hue_deg: f32,
    /// The swatch: display sRGB of the returned light.
    pub srgb: [u8; 3],
    /// `sum w_i L_i / sum w_i`, in model units: how far the returned light travels
    /// through the stone on average (independent of the material and the size scale).
    pub mean_path_units: f32,
    /// The returned share of the light, as the caller of the tone gives it: the
    /// `brilliance_pct / 100` of the same call.
    pub returned_fraction: f32,
}

impl FaceUpTone {
    /// No returned ray at all: black, every field zero.
    pub const NONE: Self = Self {
        l_star: 0.0,
        chroma: 0.0,
        hue_deg: 0.0,
        srgb: [0, 0, 0],
        mean_path_units: 0.0,
        returned_fraction: 0.0,
    };
}

/// The light the tone's colorimetry is taken under.
///
/// A lighting preset's own spectrum and white point, with a documented fall-back to D65
/// where the preset has no visible white point (the UV lamps) or no preset at all (an HDR
/// map).
///
/// Everything here is a pure function of the preset, so the same preset always gives the
/// same bits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ToneIlluminant {
    /// The preset whose light the tone is measured under.
    pub preset: LightingPreset,
    /// The tone is measured under D65 instead of the preset's own light (UV lamps, HDR
    /// maps: no visible white point).
    pub fallback_to_d65: bool,
}

impl ToneIlluminant {
    /// The illuminant of an environment: a studio preset is used as it is (UV lamps fall
    /// back to D65); an HDR map has no single white point and falls back to D65.
    #[must_use]
    pub const fn for_environment(environment: EnvironmentSource<'_>) -> Self {
        match environment {
            EnvironmentSource::Studio { preset, .. } => Self {
                preset,
                fallback_to_d65: preset.is_uv_lamp(),
            },
            EnvironmentSource::HdrMap { .. } => Self {
                preset: LightingPreset::Daylight,
                fallback_to_d65: true,
            },
        }
    }

    /// Whether the tone is under the preset's own light (`false` when it fell back to
    /// D65); for the UI note.
    #[must_use]
    pub const fn uses_preset_light(&self) -> bool {
        !self.fallback_to_d65
    }

    /// Relative spectral power at `lambda_nm`: the D65 table when falling back or when the
    /// preset itself is a D65 one, else the preset's own Planckian fit.
    #[must_use]
    pub fn spectral_power(&self, lambda_nm: f64) -> f64 {
        if self.fallback_to_d65 || self.preset.uses_d65() {
            f64::from(d65_relative_spectral_power(narrow(lambda_nm)))
        } else {
            f64::from(self.preset.spectral_power(narrow(lambda_nm)))
        }
    }

    /// The per-cone von Kries scale that adapts the preset's white to the screen's D65, the
    /// renderer's own cached Bradford scale; `None` where the renderer applies none (the
    /// D65 presets) or the tone fell back to D65.
    #[must_use]
    pub fn display_adaptation(&self) -> Option<Vec3> {
        if !self.fallback_to_d65 && self.preset.uses_white_balance() {
            Some(environment_white_balance(self.preset.studio(1.0, 0.0, 0.0)))
        } else {
            None
        }
    }
}

/// One visibly returned ray as a pleochroic tone keeps it: its Fresnel weight, its total
/// internal path and that path split over the absorption tensor's three principal axes
/// (`color::principal_axes` slot order; the split sums to `path_len`).
///
/// This is the per-ray record the doubling tracer builds on: an ordinary-only ray has
/// `principal_path[2] == 0` by construction, an extraordinary one carries `(e_e . c)^2` of its
/// path along `c`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct PrincipalRay {
    /// Fresnel entry-times-exit transmittance of the ray.
    pub(super) weight: f32,
    /// Total internal path, model units.
    pub(super) path_len: f32,
    /// Internal path per principal axis, model units.
    pub(super) principal_path: [f32; 3],
}

/// Collects the returned light of one pose: into the path histogram, or,
/// for a pleochroic material ([`Self::with_principal_paths`]), into the per-ray list.
pub(super) struct ToneAccumulator {
    /// Fresnel weight summed per path-length bin (unused while `rays` is `Some`).
    bins: [f32; PATH_BINS],
    /// The returned rays with their per-axis paths; `Some` only for a pleochroic material.
    rays: Option<Vec<PrincipalRay>>,
    /// The per-zone path of every ray of `rays`, in the same order, for a zoned stone (see
    /// [`Self::offer_zoned`]); empty for a stone without color zones.
    zone_paths: Vec<ZonePath>,
    /// Whether the rays' zone paths are kept ([`Self::with_zone_paths`]).
    keeps_zone_paths: bool,
    /// An entry was offered without the paths its mode needs: a leaf without its side record,
    /// or a ray without its zone path in a zone accumulator. The tone is then unavailable
    /// rather than a silent fall back to the histogram or the base tensor.
    missing_paths: bool,
    /// Every cell on the stone of a ledger was left out as not finite: there is no tone.
    without_sample: bool,
    /// `sum w_i L_i`.
    weighted_path: f32,
    /// `sum w_i`.
    weight_sum: f32,
    /// Path length per bin, model units.
    bin_width: f32,
}

impl ToneAccumulator {
    /// An empty accumulator for a stone with the given girdle half-width (model units).
    pub(super) fn new(half_width: f32) -> Self {
        Self {
            bins: [0.0; PATH_BINS],
            rays: None,
            zone_paths: Vec::new(),
            keeps_zone_paths: false,
            missing_paths: false,
            without_sample: false,
            weighted_path: 0.0,
            weight_sum: 0.0,
            bin_width: MAX_PATH_HALF_WIDTHS * half_width / PATH_BINS as f32,
        }
    }

    /// An empty accumulator for a pleochroic material: it keeps every entry with its per-axis
    /// path instead of the histogram (one entry per lit `Refracted` leaf of the pose), and its
    /// tone is that of `T(lambda) =
    /// sum_i w_i exp(-s sum_p alpha_p(lambda) D_ip) / sum_i w_i`. Feed it with
    /// [`Self::offer_leaf`] or [`Self::offer_zoned`].
    pub(super) fn with_principal_paths(half_width: f32) -> Self {
        Self {
            rays: Some(Vec::new()),
            ..Self::new(half_width)
        }
    }

    /// [`Self::with_principal_paths`] that also keeps every ray's path per color zone, for a
    /// zoned stone: [`Self::offer_zoned`] then feeds the zone-by-zone evaluation.
    pub(super) fn with_zone_paths(half_width: f32) -> Self {
        Self {
            keeps_zone_paths: true,
            ..Self::with_principal_paths(half_width)
        }
    }

    /// Whether this accumulator wants the per-axis path of every returned ray (it was built by
    /// [`Self::with_principal_paths`]); the tracer only computes the split when it does.
    pub(super) const fn wants_principal_paths(&self) -> bool {
        self.rays.is_some()
    }

    /// The returned rays kept so far with their per-axis paths, in the order offered; empty for
    /// a histogram accumulator.
    #[cfg(test)]
    pub(super) fn principal_rays(&self) -> &[PrincipalRay] {
        self.rays.as_deref().unwrap_or_default()
    }

    /// Adds one returned ray: [`Self::offer`] for a histogram accumulator (`principal_path`
    /// ignored), else the ray joins the per-axis list.
    ///
    /// A zone accumulator ([`Self::with_zone_paths`]) must be fed by [`Self::offer_zoned`]; a ray
    /// offered here has no zone path, and the tone of that accumulator is then unavailable.
    #[cfg(test)]
    pub(super) fn offer_principal(
        &mut self,
        transmittance: f32,
        path_len: f32,
        principal_path: [f32; 3],
    ) {
        self.missing_paths |= self.keeps_zone_paths;
        self.push_ray(transmittance, path_len, principal_path);
    }

    /// The ray joins the per-axis list (or the histogram).
    fn push_ray(&mut self, transmittance: f32, path_len: f32, principal_path: [f32; 3]) {
        let Some(rays) = self.rays.as_mut() else {
            self.offer(transmittance, path_len);
            return;
        };
        rays.push(PrincipalRay {
            weight: transmittance,
            path_len,
            principal_path,
        });
        let weighted = path_len * transmittance;
        self.weighted_path += weighted;
        self.weight_sum += transmittance;
    }

    /// `offer_principal` for a ray of a zoned stone: it also keeps the ray's path per color
    /// zone and principal axis, which [`Self::observe_returning`] then evaluates zone by zone. Only an
    /// accumulator built by [`Self::with_principal_paths`] keeps it (a histogram one cannot).
    pub(super) fn offer_zoned(
        &mut self,
        transmittance: f32,
        path_len: f32,
        principal_path: [f32; 3],
        zone_path: ZonePath,
    ) {
        self.push_ray(transmittance, path_len, principal_path);
        if self.keeps_zone_paths {
            self.zone_paths.push(zone_path);
        }
    }

    /// Adds one `Refracted` leaf of a ledger that lights the eye with `weight`: by its length
    /// in the histogram mode, by the paths of its side record in the two others.
    ///
    /// A leaf without its record in one of those two modes makes the tone unavailable, at any
    /// weight. A leaf the eye gets nothing from, or whose weight or length is not finite, is no
    /// entry. The returned fraction of the tone is the caller's ([`Self::observe_returning`]).
    pub(super) fn offer_leaf(&mut self, weight: f32, leaf: &Leaf, paths: Option<&LeafPaths>) {
        let usable = weight > 0.0 && weight.is_finite() && leaf.len.is_finite();
        if !self.wants_principal_paths() {
            if usable {
                self.offer(weight, leaf.len);
            }
            return;
        }
        match paths {
            None => self.missing_paths = true,
            Some(paths) if usable => {
                self.offer_zoned(weight, leaf.len, paths.principal, paths.zones);
            }
            Some(_) => {}
        }
    }

    /// Adds one returned ray with Fresnel weight `transmittance` and internal path
    /// `path_len` (model units).
    pub(super) fn offer(&mut self, transmittance: f32, path_len: f32) {
        // A non-negative path over the bin width; the cast saturates (NaN gives 0) and the bin is
        // clamped below.
        let bin = crate::cast::f32_to_usize(path_len / self.bin_width).min(PATH_BINS - 1);
        self.bins[bin] += transmittance;
        let weighted = path_len * transmittance;
        self.weighted_path += weighted;
        self.weight_sum += transmittance;
    }

    /// Turns the histogram (or, for a pleochroic material, the per-ray list) into the tone of
    /// `material` under `illuminant`, with a returned fraction of 1.
    ///
    /// A tone that cannot be taken (the illuminant's spectrum is NaN, infinite or negative) is
    /// [`FaceUpTone::NONE`] here; [`Self::observe_returning`] tells the two apart. Test-only: no
    /// production caller may read a tone without its status.
    #[cfg(test)]
    pub(super) fn finish(&self, material: &GemMaterial, illuminant: ToneIlluminant) -> FaceUpTone {
        self.observe_returning(material, illuminant, 1.0)
            .value
            .unwrap_or(FaceUpTone::NONE)
    }

    /// The `l_star` of the tone, for a caller that reads nothing else; `None` where the tone is
    /// unavailable. The lightness does not depend on the returned fraction, so none is asked
    /// for.
    pub(super) fn l_star(&self, material: &GemMaterial, illuminant: ToneIlluminant) -> Option<f32> {
        let tone = self.observe_returning(material, illuminant, 0.0).value?;
        Some(tone.l_star)
    }

    /// The tone with its status: a measured tone, or an unavailable observation
    /// ([`ObservationReason::NonFinite`]) where the illuminant's spectrum is invalid, so no NaN
    /// reaches `l_star`, `chroma` or `hue_deg`. `returned_fraction` is the caller's: the
    /// Brilliance of the same call divided by 100.
    pub(super) fn observe_returning(
        &self,
        material: &GemMaterial,
        illuminant: ToneIlluminant,
        returned_fraction: f32,
    ) -> Observation<FaceUpTone> {
        self.observe_returning_with(material, illuminant, returned_fraction, |lambda| {
            illuminant.spectral_power(lambda)
        })
    }

    /// [`Self::observe_returning`] under the explicit illuminant curve `spd(lambda)`; the one
    /// body of the tone's colorimetry. Missing paths and an invalid spectrum make the tone
    /// unavailable also where no light returns.
    pub(super) fn observe_returning_with(
        &self,
        material: &GemMaterial,
        illuminant: ToneIlluminant,
        returned_fraction: f32,
        spd: impl Fn(f64) -> f64,
    ) -> Observation<FaceUpTone> {
        let measured = |tone| Observation {
            value: Some(tone),
            coverage: ObservationCoverage::new(ObservationStatus::Measured, 1, 1),
        };
        let color = match self.spectral_color(material, illuminant, &spd) {
            Ok(color) => color,
            Err(reason) => return Observation::unavailable(reason, 1),
        };
        if self.weight_sum <= 0.0 {
            return measured(FaceUpTone {
                returned_fraction,
                ..FaceUpTone::NONE
            });
        }

        let [l, a, b] = color.lab;
        let chroma = a.hypot(b);
        let hue_deg = if chroma < 0.5 {
            0.0
        } else {
            let deg = b.atan2(a).to_degrees();
            if deg < 0.0 { deg + 360.0 } else { deg }
        };

        let (l_star, chroma_f32, hue_f32) = (narrow(l), narrow(chroma), narrow(hue_deg));
        measured(FaceUpTone {
            l_star,
            chroma: chroma_f32,
            hue_deg: hue_f32,
            srgb: color.srgb,
            mean_path_units: self.weighted_path / self.weight_sum,
            returned_fraction,
        })
    }

    /// The color of the returned light under `spd`: from the histogram, the per-ray axis list or,
    /// for a zone accumulator, the per-ray zone paths.
    ///
    /// Missing paths, and a zone accumulator on a material without zones, are an
    /// [`ObservationReason::InvalidInput`], never a silent fall back to the base tensor. A
    /// ledger without a finite cell is [`ObservationReason::NonFinite`].
    fn spectral_color(
        &self,
        material: &GemMaterial,
        illuminant: ToneIlluminant,
        spd: &impl Fn(f64) -> f64,
    ) -> Result<BodyColor, ObservationReason> {
        if self.missing_paths {
            return Err(ObservationReason::InvalidInput);
        }
        if self.without_sample {
            return Err(ObservationReason::NonFinite);
        }
        let scale = non_negative_keeping_nan(f64::from(material.absorption_path_scale));
        if self.keeps_zone_paths {
            let rays = self.rays.as_deref().unwrap_or_default();
            let complete = self.zone_paths.len() == rays.len();
            let Some(zoned) = material.zoning.as_ref().filter(|_| complete) else {
                return Err(ObservationReason::InvalidInput);
            };
            return try_body_color_from_spectra(
                |lambda| zoned_transmittance(rays, &self.zone_paths, zoned, scale, lambda),
                spd,
                illuminant.display_adaptation(),
            )
            .map_err(|_| ObservationReason::NonFinite);
        }
        let tensor = &material.absorption;
        let color = self.rays.as_deref().map_or_else(
            || {
                try_body_color_from_spectra(
                    self.histogram_transmittance(tensor, scale),
                    spd,
                    illuminant.display_adaptation(),
                )
            },
            |rays| {
                try_body_color_from_spectra(
                    |lambda| principal_transmittance(rays, tensor, scale, lambda),
                    spd,
                    illuminant.display_adaptation(),
                )
            },
        );
        color.map_err(|_| ObservationReason::NonFinite)
    }

    /// The transmittance spectrum of the histogram: the unpolarised rule of
    /// `body_color::body_colors` over the occupied bins.
    fn histogram_transmittance<'a>(
        &'a self,
        tensor: &'a AbsorptionTensor,
        scale: f64,
    ) -> impl Fn(f64) -> f64 + 'a {
        // Occupied bins only: (normalised weight, bin-centre path scaled to absorption units).
        let weight_sum = f64::from(self.weight_sum);
        let occupied: Vec<(f64, f64)> = self
            .bins
            .iter()
            .enumerate()
            .filter(|&(_, &w)| w > 0.0)
            .map(|(b, &w)| {
                let centre = (b as f32 + 0.5) * self.bin_width;
                (f64::from(w) / weight_sum, f64::from(centre) * scale)
            })
            .collect();

        move |lambda: f64| -> f64 {
            // A negative coefficient is clear; an unknown (NaN) one stays unknown and reaches the
            // colorimetry as opaque, as in `body_color`.
            let alpha_of = |bands: &[AbsorptionBand]| -> f64 {
                non_negative_keeping_nan(f64::from(
                    bands
                        .iter()
                        .map(|band| band.evaluate(narrow(lambda)))
                        .sum::<f32>(),
                ))
            };
            let mixture = |alpha: f64| -> f64 {
                occupied.iter().fold(0.0, |acc, &(w, path)| {
                    let term = w * body_transmittance(alpha, path);
                    acc + term
                })
            };
            // The unpolarised rule of `body_color::body_colors`.
            let t_o = mixture(alpha_of(&tensor.o_ray));
            tensor.beta_ray.as_ref().map_or_else(
                || {
                    if tensor.pleochroic() {
                        let t_e = mixture(alpha_of(&tensor.e_ray));
                        let two_t_o = 2.0 * t_o;
                        (two_t_o + t_e) / 3.0
                    } else {
                        t_o
                    }
                },
                |beta_bands| {
                    let t_b = mixture(alpha_of(beta_bands));
                    let t_e = mixture(alpha_of(&tensor.e_ray));
                    (t_o + t_b + t_e) / 3.0
                },
            )
        }
    }
}

/// `x` with a negative value made 0 by an explicit test, so an unknown (NaN) value stays NaN
/// (`f64::max` would turn it into 0, a clear stone).
fn non_negative_keeping_nan(x: f64) -> f64 {
    if x < 0.0 { 0.0 } else { x }
}

/// The optical depth one principal axis adds: the coefficient times the path along it, 0 where
/// the ray has no path along that axis (an infinite coefficient times a zero path is no
/// absorption, not NaN). An unknown coefficient stays NaN.
pub(super) fn axis_depth(alpha: f64, path: f32) -> f64 {
    if path == 0.0 {
        0.0
    } else {
        alpha * f64::from(path)
    }
}

/// The mean transmittance spectrum of a pleochroic material's returned rays at `lambda_nm`:
/// `sum_i w_i exp(-s sum_p alpha_p(lambda) D_ip) / sum_i w_i`, with `s` the absorption path
/// scale (`scale`), `alpha_p` the tensor's principal coefficients
/// ([`principal_alphas`]) and `D_ip` each ray's path along principal axis `p`. Zero when the
/// rays carry no weight. The one place the per-ray principal paths turn into a spectrum, so the
/// doubling tracer can reuse it per mode.
pub(super) fn principal_transmittance(
    rays: &[PrincipalRay],
    tensor: &AbsorptionTensor,
    scale: f64,
    lambda_nm: f64,
) -> f64 {
    let alpha = principal_alphas(tensor, lambda_nm);
    let (sum, weight_sum) = rays.iter().fold((0.0f64, 0.0f64), |(sum, weights), ray| {
        let w = f64::from(ray.weight);
        let term_c = axis_depth(alpha[2], ray.principal_path[2]);
        let term_b = axis_depth(alpha[1], ray.principal_path[1]);
        let term_a = axis_depth(alpha[0], ray.principal_path[0]);
        let weighted = w * body_transmittance(term_c + (term_b + term_a), scale);
        (sum + weighted, weights + w)
    });
    if weight_sum > 0.0 {
        sum / weight_sum
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests;
