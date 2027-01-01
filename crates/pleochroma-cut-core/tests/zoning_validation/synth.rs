//! Synthetic ground truth for the zoning validation.
//!
//! Everything here goes through the public API of `pleochroma-cut-core`, so the tests and the
//! timing tool exercise what the application calls. The one consumer is the `zoning_validation`
//! test target (`main.rs` declares this file as a module), so nothing here needs a lint
//! exception: an item no test or the timing tool uses is deleted.
//!
//! # What is generated
//!
//! * **Six roughs** ([`RoughKind`]): a cube, an irregular scanned-like mesh (a deterministic,
//!   noise-displaced icosphere), the same frosted, the same frosted with polished windows towards
//!   two cameras, a cube with a holder in the rig, and the irregular mesh in immersion
//!   (`surround_n` equal to the stone index).
//! * **Five color cases** ([`ColourCase`]): uniform pale, uniform saturated, bicolor, a
//!   "watermelon" prism core, a sector. The spectra are sums of Gaussian bands of physical
//!   width: crystal-field absorptions have a FWHM of 2000 to 4000 cm^-1 (a wavelength sigma of
//!   25 to 50 nm), which the fit basis ([`FIT_BASIS_NM`], 25 nm spacing) can represent. The
//!   truths are still not exactly in the basis, so a recovery test also checks the model error:
//!   every failure report prints the projection of the truth onto the basis
//!   ([`projection_errors`]). [`ColourCase::NarrowLineBicolour`] (700 cm^-1 lines, the width of
//!   spin-forbidden lines, which carry little color) is kept as a model-class test, judged
//!   against its own projection. [`ColourCase::Banded`] (base, half space, prism and sector
//!   together) exists for the benchmark only.
//! * **Rig photos**, two independent ways:
//!   * from the forward model's own records ([`photos_forward`], with the noise of
//!     [`NoiseSpec`]) and a JPEG round trip ([`photos_jpeg`], decoded through the photometry
//!     module);
//!   * from the main CPU tracer ([`render_main`]) for the scenes it can express (a convex cube
//!     in a uniform white furnace), the independent cross-check of the forward model.
//!
//!   The forward-model photos are made from the very records the fit evaluates, so they share
//!   with it the mesh intersection, refraction and Fresnel terms, the zone kernels and
//!   per-zone lengths, the path clustering, the spectral quadrature, the camera response and
//!   the backlight; only the truth spectra (not in the fit basis), the per-view gains and the
//!   sensor noise are independent. A forward-model error cannot fail those tests: the independent
//!   test of the transport is `cross_check.rs`, which compares the forward model with the main CPU
//!   tracer in the white furnace, per image quadrant (`furnace_agreement_blocks`) as well as
//!   in the mean, so a zone on the wrong side of its plane or a mirrored view fails it. The JPEG
//!   tier adds the application's own decoder, calibration and resampling and the crate's
//!   `linear_to_srgb`, whose inverse is the decoder's, so a wrong transfer curve would cancel.
//!
//! # Conventions
//!
//! Mesh frame equals rig frame (identity alignment), millimetres. The main tracer works in model
//! units: one model unit is [`MM_PER_MODEL_UNIT`] millimetres, set through
//! `GemMaterial::with_absorption_path_scale`.

use std::f64::consts::TAU;

use pleochroma::{
    color::body_color::Illuminant,
    render_setup::{MODEL_UNIT_FACE_UP_PATH, REFERENCE_MODEL_WIDTH},
};

// ---------------------------------------------------------------------------------------------
// Constants
// ---------------------------------------------------------------------------------------------

/// The stone's refractive index in the rig (no dispersion in the validation scenes).
pub const STONE_N: f64 = 1.6;
/// Millimetres per model unit of the main tracer's cube.
pub const MM_PER_MODEL_UNIT: f32 = 2.0;
/// The level of the white (empty backlight) frame in the photos, linear, 0 to 1.
pub const WHITE_LEVEL: f64 = 0.7;
/// Camera positions around a 10 mm cube at the origin (up is +Z; none looks along it). The same
/// four as the solver's own tests.
pub const POSITIONS: [(f64, f64, f64); 4] = [
    (0.0, -100.0, 0.0),
    (-70.0, -70.0, 30.0),
    (70.0, -70.0, -30.0),
    (0.0, -80.0, 60.0),
];
/// Per-view gain (exposure drift) of the synthetic photos.
pub const GAINS: [f64; 8] = [1.0, 0.98, 1.02, 1.0, 0.99, 1.01, 1.0, 0.98];
/// The stone widths the face-up color is checked at, mm.
pub const SIZES_MM: [f64; 2] = [7.0, 12.0];

/// The mean face-up light path of a stone `size_mm` wide, mm: `MODEL_UNIT_FACE_UP_PATH` model
/// units of a stone `REFERENCE_MODEL_WIDTH` units wide. Stated here from the renderer's two
/// constants, not taken from the solver, so the validation checks the solver's path too.
#[must_use]
pub fn face_up_path_mm(size_mm: f64) -> f64 {
    f64::from(MODEL_UNIT_FACE_UP_PATH) * size_mm / REFERENCE_MODEL_WIDTH
}

/// The two illuminants of the recovery criteria: D65 and A.
#[must_use]
pub const fn illuminants() -> [Illuminant; 2] {
    [Illuminant::D65, Illuminant::Planckian(2856.0)]
}

/// A short label of an illuminant for failure messages.
#[must_use]
pub const fn illuminant_label(illuminant: Illuminant) -> &'static str {
    match illuminant {
        Illuminant::D65 => "D65",
        _ => "A",
    }
}

// ---------------------------------------------------------------------------------------------
// Deterministic random numbers
// ---------------------------------------------------------------------------------------------

/// `SplitMix64` with Box-Muller normals: the seeded noise of the synthetic photos.
pub struct SplitMix(pub u64);

impl SplitMix {
    #[must_use]
    pub const fn new(seed: u64) -> Self {
        Self(seed)
    }

    pub const fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// A uniform number in the open interval (0, 1).
    pub fn uniform(&mut self) -> f64 {
        ((self.next_u64() >> 11) as f64 + 0.5) / (1_u64 << 53) as f64
    }

    /// A standard normal number.
    pub fn gauss(&mut self) -> f64 {
        let (u, v) = (self.uniform(), self.uniform());
        (-2.0 * u.ln()).sqrt() * (TAU * v).cos()
    }
}

/// A fixture size or index as `u32`; the fixture meshes and pictures are far below `u32::MAX`.
fn u32_of(n: usize) -> u32 {
    u32::try_from(n).expect("a fixture size fits u32")
}

/// An f64 value narrowed to the f32 the rig and tracer APIs take.
fn f32_of(v: f64) -> f32 {
    pleochroma::cast::f64_to_f32(v)
}

#[cfg(feature = "photo-decode")]
mod jpeg;
mod main_tracer;
mod metrics;
mod photos;
mod rig;
mod rough;
mod truth;

#[cfg(feature = "photo-decode")]
pub use jpeg::{jpeg_round_trip, photos_jpeg, photos_jpeg_of};
// The larger parts are re-exported whole.
pub use main_tracer::*;
pub use metrics::{plane_error_mm, prism_error_mm};
pub use photos::photos_forward;
pub use rig::*;
pub use rough::*;
pub use truth::*;

#[cfg(test)]
mod tests {
    use pleochroma::optics::materials::{AbsorptionUnit, variants::face_up_swatch_path};

    use super::{SIZES_MM, face_up_path_mm};

    /// The face-up path of the validation is not the solver's `model_width_units`
    /// copied: it is `MODEL_UNIT_FACE_UP_PATH * W / REFERENCE_MODEL_WIDTH` from the renderer's two
    /// constants alone (no design width enters), which is the path the renderer gives a
    /// per-millimetre absorption at the same stone width. The solver's own function has the same
    /// formula and is pinned against the same swatch path by
    /// `the_predictions_use_the_face_up_path_of_their_stone_width`.
    #[test]
    fn the_validation_face_up_path_is_the_renderers_swatch_path_of_the_stone_width() {
        for size_mm in SIZES_MM {
            let swatch =
                face_up_swatch_path(AbsorptionUnit::PerMm, pleochroma::cast::f64_to_f32(size_mm));
            assert!(
                (face_up_path_mm(size_mm) - swatch).abs() < 1e-9,
                "{size_mm} mm: {} against the swatch path {swatch}",
                face_up_path_mm(size_mm)
            );
        }
        // 9.905 mm at 7 mm, and linear in the width.
        assert!((face_up_path_mm(7.0) - 9.905).abs() < 5e-3);
        assert!(
            2.0_f64
                .mul_add(-face_up_path_mm(7.0), face_up_path_mm(14.0))
                .abs()
                < 1e-12
        );
    }
}
