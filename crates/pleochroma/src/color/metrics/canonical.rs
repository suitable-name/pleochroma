//! The grading standard: the one lighting every tilt curve and every pattern figure is scored
//! under, whatever lighting the viewport or a request's scene carries.
//!
//! Defined here, below every crate that scores, so the desktop (`pleochroma-cut-core` re-exports
//! these as `optimize::CANONICAL_*`) and a render server (`pleochroma-worker`'s tilt-curves and
//! pattern-score handlers) read one set of numbers instead of keeping a copy each.

use crate::optics::raytracer::{EnvironmentSource, LightingPreset};

/// The canonical camera-independent light yaw every fixed-pose measurement uses (radians).
///
/// The same `(light_yaw, light_pitch)` value the catalogue thumbnails' preview pose uses. It only
/// matters for the pose-dependent presets (the tent and the Studio rigs); the canonical
/// [`CANONICAL_LIGHTING_PRESET`] ignores it.
pub const CANONICAL_LIGHT_YAW: f32 = 0.85;

/// The pitch half of [`CANONICAL_LIGHT_YAW`]'s pose (radians).
pub const CANONICAL_LIGHT_PITCH: f32 = 0.95;

/// The grading standard's lighting preset: the ISO hemisphere (D65, head shadow included).
///
/// It is pose- and azimuth-free (a symmetric design scores the same at any rotation, and
/// [`CANONICAL_LIGHT_YAW`]/[`CANONICAL_LIGHT_PITCH`] do not matter to it). It is not the
/// illumination the live preview shows.
pub const CANONICAL_LIGHTING_PRESET: LightingPreset = LightingPreset::IsoHemisphere;

/// The exposure of [`canonical_environment`].
pub const CANONICAL_EXPOSURE: f32 = 1.0;

/// The standard every tilt curve and every pattern figure is scored under.
///
/// It is [`CANONICAL_LIGHTING_PRESET`] at [`CANONICAL_EXPOSURE`] and
/// [`CANONICAL_LIGHT_YAW`]/[`CANONICAL_LIGHT_PITCH`] with the default 16-degree observer head
/// shadow.
///
/// The Tilt Performance chart, the tilt video's curves, the Compare window's tilt run, the
/// library's stored curves, the browser app's chart and a render server's `TILT_CURVES` and
/// `PATTERN_SCORE` answers all use it, whatever lighting, light pose, exposure, head-shadow size or
/// HDR map the viewport or the request's scene shows, so the curves of two designs, or of one
/// design in two sessions, compare.
///
/// A figure reads it as the standard sky with a head of
/// [`STANDARD_HEAD_DEG`](super::STANDARD_HEAD_DEG) and the picture's soft edge
/// ([`metric_sky`](super::metric_sky)), at the wavelength
/// [`FIGURE_WAVELENGTH_NM`](super::FIGURE_WAVELENGTH_NM), for a clear stone, one eye
/// direction per pose. The head shadow is part of the figures, not of the view.
#[must_use]
pub const fn canonical_environment() -> EnvironmentSource<'static> {
    CANONICAL_LIGHTING_PRESET.studio(
        CANONICAL_EXPOSURE,
        CANONICAL_LIGHT_YAW,
        CANONICAL_LIGHT_PITCH,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        color::metrics::{Head, STANDARD_HEAD_DEG, Sky, metric_sky},
        optics::raytracer::DEFAULT_HEAD_SHADOW_DEG,
    };
    use glam::Vec3;

    /// The numbers the stored curves and the pattern figures of every client were measured
    /// under: changing one changes what a stored curve means.
    ///
    /// The head is 16 degrees with the picture's edge: nothing passes within 14 degrees of
    /// the eye, everything beyond 18, and at 16 degrees the share is `1 - t^2 (3 - 2t)` with
    /// `t = (cos 16 - cos 18) / (cos 14 - cos 18) = 0.5304`, which is 0.4544. A hard cone
    /// gives 0 or 1 there.
    #[test]
    fn the_grading_standard_keeps_its_published_numbers() {
        assert_eq!(CANONICAL_LIGHT_YAW.to_bits(), 0.85_f32.to_bits());
        assert_eq!(CANONICAL_LIGHT_PITCH.to_bits(), 0.95_f32.to_bits());
        assert_eq!(CANONICAL_EXPOSURE.to_bits(), 1.0_f32.to_bits());
        assert_eq!(CANONICAL_LIGHTING_PRESET, LightingPreset::IsoHemisphere);
        assert_eq!(DEFAULT_HEAD_SHADOW_DEG.to_bits(), 16.0_f32.to_bits());
        assert_eq!(STANDARD_HEAD_DEG.to_bits(), 16.0_f32.to_bits());
        let (sky, head) = metric_sky(&canonical_environment()).expect("white paper is lit");
        assert_eq!(sky, Sky::standard());
        assert_eq!(head, Head::soft(16.0));
        let at = |deg: f32| {
            let (sin, cos) = deg.to_radians().sin_cos();
            head.visibility(Vec3::new(sin, cos, 0.0), Vec3::Y)
        };
        assert_eq!(at(13.9).to_bits(), 0.0_f32.to_bits());
        assert_eq!(at(18.1).to_bits(), 1.0_f32.to_bits());
        assert!((at(16.0) - 0.4544).abs() < 1e-3, "{}", at(16.0));
    }

    /// The environment is the grading preset at the canonical pose, with the default head
    /// shadow, built from the same constants.
    #[test]
    fn the_environment_is_built_from_the_constants() {
        let EnvironmentSource::Studio {
            preset,
            exposure,
            light_yaw,
            light_pitch,
            head_shadow_deg,
            ..
        } = canonical_environment()
        else {
            panic!("the grading standard is a studio preset, not an HDR map");
        };
        assert_eq!(preset, CANONICAL_LIGHTING_PRESET);
        assert_eq!(exposure.to_bits(), CANONICAL_EXPOSURE.to_bits());
        assert_eq!(light_yaw.to_bits(), CANONICAL_LIGHT_YAW.to_bits());
        assert_eq!(light_pitch.to_bits(), CANONICAL_LIGHT_PITCH.to_bits());
        assert_eq!(head_shadow_deg.to_bits(), DEFAULT_HEAD_SHADOW_DEG.to_bits());
    }
}
