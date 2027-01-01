//! The spectral path tracer.
//!
//! Camera/ray generation, polyhedron intersection, Fresnel/TIR refraction,
//! Henyey-Greenstein scattering, pleochroic absorption, environment sampling,
//! low-discrepancy sampling, and spectral-to-tristimulus color conversion.
//!
//! This file is a pure re-export hub. Each submodule's own doc comment says what it owns.
//! Every path `pleochroma::optics::raytracer::X` resolves here through the `pub use` and
//! `pub(crate) use` lines below, and submodules reach each other's `pub(super)` items directly.

// `pub` modules: a `pub(crate)` item in a private module would be flagged by clippy's
// `redundant_pub_crate` (nursery). Making the module `pub` keeps every item's own visibility.
pub mod absorption;
#[cfg(test)]
mod audit_doc_pins_tests;
pub mod camera;
#[cfg(test)]
mod camera_admission_tests;
#[cfg(test)]
mod camera_pan_tests;
pub mod color;
pub mod environment;
mod estimator;
#[cfg(test)]
mod fma_twin_tests;
#[cfg(test)]
mod hash_quotients_scan_tests;
pub mod intersect;
pub mod intersect_stone;
pub mod refraction;
pub mod sampling;
pub mod scattering;
mod solve_report;
pub mod surface;
pub mod transport;
pub mod uniaxial_fresnel;
pub(crate) mod zoned;
#[cfg(test)]
mod zoned_tests;

/// Number of spectral channels `trace_spectral_ray` traces per ray (8-channel stratified
/// hero-wavelength sampling). Module-level so the per-bounce helpers can share it.
pub(crate) const NUM_CHANNELS: usize = 8;

/// The bounce cap every front end starts a fresh session with.
///
/// The desktop's settings and live viewport, its batch and compare engines and the web
/// app all seed their `max_bounces` from it.
pub const DEFAULT_MAX_BOUNCES: u32 = 12;

/// The most bounces the tracer runs for one path, whatever `max_bounces` a caller asks for.
///
/// The loss-free total internal reflection trains of a stone never end by roulette. Both the
/// CPU bounce loop and the packed GPU parameters clamp to it.
pub const MAX_TRACER_BOUNCES: u32 = 256;

// Re-exports keep the `raytracer::X` paths stable. A `pub(crate)` re-export carries the `cfg` of
// the consumers that name it through this hub (the feature = "gpu" self-test harnesses), so no
// build compiles an unused import; submodules never go through this hub.

// camera.rs
pub(crate) use camera::view_frame;
pub use camera::{
    Camera, CameraError, DEFAULT_FOV_DEG, DEFAULT_POSE, FacetFinish, HitRecord, MAX_CAMERA_PAN,
    OrbitPose, Ray,
};

// estimator.rs
pub use estimator::{Estimator, default_estimator, set_default_estimator};
pub use solve_report::{FieldSolveFailures, FrameSolveReport, PixelSolveFailures};

// intersect.rs
pub use intersect::intersect_polyhedron;
// `pub`: a batch caller (e.g. `examples/pgo_train/`) builds the `PlanesSoA32` arena once and
// drives `trace_spectral_ray_with_finish_soa` with it instead of rebuilding it per sample.
pub use intersect::build_plane_soa;
pub(crate) use intersect::{restart_before_crossed_facet, shading_normal_near_edge};

// intersect_stone.rs
pub use intersect_stone::intersect_stone;

// sampling.rs
pub(crate) use sampling::{FRESNEL_BRANCH_STREAM, FROSTED_DIR_U_STREAM, FROSTED_DIR_V_STREAM};
// The Phase 0 RNG self-test of `renderer::gpu::rng_check` names these through the hub.
#[cfg(all(feature = "gpu", any(test, feature = "gpu-self-test")))]
pub(crate) use sampling::{
    BIREFRINGENT_SPLIT_STREAM, MODE_COUPLING_STREAM, RUSSIAN_ROULETTE_STREAM,
};
pub use sampling::{
    HERO_WAVELENGTH_ROTATION_STREAM, PIXEL_JITTER_X_ROTATION_STREAM,
    PIXEL_JITTER_Y_ROTATION_STREAM, PixelRotations, SampleDraws, add_finite_sample,
    cranley_patterson_rotate, hash_u32, low_discrepancy_base2, pixel_rotations,
    radical_inverse_base, sample_draws, unit_from_u32,
};

pub use environment::{
    BACKDROP_GREY, DEFAULT_HEAD_SHADOW_COSINES, DEFAULT_HEAD_SHADOW_DEG, EnvironmentSource,
    LightingModel, LightingPreset, LightingRigParams, METERED_PAPER_RADIANCE, ShadowTray,
    StudioLights, TRAY_ALBEDO_BLACK, TRAY_ALBEDO_GREY, TRAY_ALBEDO_WHITE, TRAY_MODEL_VERSION,
    TentParams, blackbody_spectrum, hdr_rgb_at_exposure, head_shadow_cosines, metered_exposure,
    rig_irradiance_over_pi, sample_studio_environment, sample_studio_environment_observed,
    sample_studio_environment_with_rig, sample_studio_environment_with_rig_shadow,
    sample_studio_environment_with_rig_shadow_tray, sample_studio_environment_with_rig_spec_power,
    sample_studio_environment_with_rig_spec_power_tray, studio_spec_power, tray_radiance,
};
#[cfg(all(feature = "gpu", any(test, feature = "gpu-self-test")))]
pub(crate) use environment::{
    sun_nee_reference_effective_mis, sun_nee_reference_factor, sun_nee_reference_pdf,
    sun_nee_reference_sample,
};

// color.rs
#[cfg(feature = "gpu")]
pub(crate) use color::illuminant_temperature_k;
#[cfg(all(feature = "gpu", any(test, feature = "gpu-self-test")))]
pub(crate) use color::integrate_channels_to_xyz_families;
pub use color::{aces_tonemap, cie_1931_cmf, xyz_to_rgb_in_space, xyz_to_srgb_gamma};
pub(crate) use color::{
    apply_von_kries_white_balance, compute_illuminant_white_balance, integrate_channels_to_xyz,
};

// absorption.rs
pub(crate) use absorption::signed_frame_rotation_psi;
pub use absorption::spectral_absorption;

// refraction.rs
pub(crate) use refraction::tir_phase_delta;
#[cfg(all(feature = "gpu", any(test, feature = "gpu-self-test")))]
pub(crate) use refraction::{RayMaterialContext, theta_c_for_bounce};

// scattering.rs
#[cfg(all(feature = "gpu", any(test, feature = "gpu-self-test")))]
pub(crate) use scattering::{
    HazeScatterParams, henyey_greenstein_phase, maybe_scatter_or_extinguish,
    sample_henyey_greenstein_direction,
};

// Re-export of `scattering::balance_heuristic`, used by `renderer::gpu::transport_check`'s
// Tier 2 harness (`nee.rs`), which needs `feature = "gpu-self-test"` outside the unit tests.
#[cfg(all(feature = "gpu", any(test, feature = "gpu-self-test")))]
#[inline]
#[must_use]
pub(crate) fn balance_heuristic(pdf_a: f32, pdf_b: f32) -> f32 {
    scattering::balance_heuristic(pdf_a, pdf_b)
}

// transport.rs
#[cfg(all(feature = "gpu", test))]
pub(crate) use transport::nearest_facing_plane_exit;
pub use transport::{
    ExitEvent, PathEvents, PathTermination, StoneStay, TraceRay, TraceRequest, trace_spectral_ray,
    trace_spectral_ray_attributed_soa_geom, trace_spectral_ray_attributed_soa_geom_surface,
    trace_spectral_ray_geom, trace_spectral_ray_with_finish,
    trace_spectral_ray_with_finish_instrumented, trace_spectral_ray_with_finish_soa,
    trace_spectral_ray_with_finish_soa_geom, trace_spectral_ray_with_finish_soa_geom_reported,
    wrapped_hero_wavelengths,
};
// The fault seam of the frame paths' tests in other crates.
#[cfg(feature = "field-solve-injection")]
pub use refraction::InjectedFieldSolveFailure;
