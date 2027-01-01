//! The ASET-style contrast view (model id 4): its zone bands, gains and edges, and the zone
//! amplitudes about the sky axis.

use super::{LightingBase, height_about, horizon_blend_cos, smoothstep};
use glam::Vec3;

/// Centre wavelengths (nm) of the three ASET zone bands.
pub const ASET_RED_NM: f32 = 610.0;
pub const ASET_GREEN_NM: f32 = 540.0;
pub const ASET_BLUE_NM: f32 = 460.0;
/// Gaussian sigma of an ASET band: 20 nm FWHM, `20 / (2 * sqrt(2 ln 2))`.
pub const ASET_SIGMA_NM: f32 = 8.493_218;
/// Per-zone radiance gains. A 20 nm line carries far less energy than the broad D65 curve,
/// and the eye is less sensitive at 460 nm than at 540 nm, so the gains bring the bands to
/// comparable perceived brightness (estimated from V(lambda) at the band centres, then tuned
/// by eye).
pub const ASET_RED_GAIN: f32 = 8.0;
pub const ASET_GREEN_GAIN: f32 = 5.0;
pub const ASET_BLUE_GAIN: f32 = 16.0;
/// Elevation zone edges as `sin(elevation)`, the height about the sky axis (`d.y` with the
/// axis over the table): 45 and 75 degrees, each blended over +-0.02 so a zone boundary never
/// aliases.
pub const ASET_EDGE_45_LO: f32 = 0.687_106_8;
pub const ASET_EDGE_45_HI: f32 = 0.727_106_8;
pub const ASET_EDGE_75_LO: f32 = 0.945_925_8;
pub const ASET_EDGE_75_HI: f32 = 0.985_925_8;

/// The value the ASET model reads as its `spec_power`: the wavelength itself, so the zone
/// bands can be evaluated where the model runs. Every other preset gets its illuminant's
/// relative power.
pub(super) const fn aset_spec_input(lambda_nm: f32) -> f32 {
    lambda_nm
}

/// Unit-peak Gaussian band at `centre_nm`.
pub(super) fn aset_band(lambda_nm: f32, centre_nm: f32) -> f32 {
    let z = (lambda_nm - centre_nm) / ASET_SIGMA_NM;
    (-0.5 * z * z).exp()
}

/// ASET-style contrast view (model id 4), after the Angular Spectrum Evaluation Tool.
///
/// Zones by elevation above the horizon of the sky axis: green 0-45 degrees, red 45-75 and
/// blue 75-90. Blue is an elevation cap about that axis, so the zones turn with it: the axis
/// is over the table (`Vec3::Y`) unless the lighting description was turned towards the
/// viewer ([`EnvironmentSource::for_viewer`](super::super::EnvironmentSource::for_viewer)).
/// Black below the horizon. Each zone emits one narrow band, so the facets show which zone
/// they return light from. The head shadow is not applied.
pub(super) fn aset_radiance(d: Vec3, sky_axis: Vec3) -> LightingBase {
    let [red, green, blue, below] = aset_zone_amplitudes_about(d, sky_axis);
    LightingBase::Aset {
        red,
        green,
        blue,
        below,
    }
}

/// The ASET rig's zone amplitudes along unit direction `d` with the sky axis over the table:
/// `[red, green, blue, below]`.
///
/// Red, green and blue are blended across 43.4-46.6° and 71.1-80.4° of elevation and sum to the
/// horizon blend; `below` is `1 - horizon_blend(d)`. The blended edges are this program's own
/// smoothing of the published sharp 45° and 75° limits. The Contrast view over the table lights
/// with exactly these (`aset_radiance`), and the metrics' zone shares count with them.
#[must_use]
pub fn aset_zone_amplitudes(d: Vec3) -> [f32; 4] {
    aset_zone_amplitudes_about(d, Vec3::Y)
}

/// [`aset_zone_amplitudes`] with the elevation measured about the unit direction `sky_axis`.
#[must_use]
pub fn aset_zone_amplitudes_about(d: Vec3, sky_axis: Vec3) -> [f32; 4] {
    let c = height_about(d, sky_axis);
    let horizon = horizon_blend_cos(c);
    let s45 = smoothstep(ASET_EDGE_45_LO, ASET_EDGE_45_HI, c);
    let s75 = smoothstep(ASET_EDGE_75_LO, ASET_EDGE_75_HI, c);
    [
        (s45 * (1.0 - s75)) * horizon,
        (1.0 - s45) * horizon,
        s75 * horizon,
        1.0 - horizon,
    ]
}
