//! GIA/AGSL-style optical gemological metrics (brilliance, fire,
//! scintillation, windowing, extinction, doubling).
//!
//! Evaluated by following the light of every cell of a view through a stone's facet geometry,
//! from the observer's point of view.
//!
//! # What is measured
//!
//! A pose entry point lays a grid of 48 x 48 cells over the silhouette of the stone and follows
//! the ray of every cell on it along every branch, each with its share of the energy, at the
//! d-line. The directions the light leaves in are read against the sky and head of the
//! environment ([`metric_sky`]). Every figure is a sum over the cells on the stone:
//!
//! - **Brilliance** (percent of the white of the model, 0 or more): the light the eye gets
//!   back through the stone. The reflection off the surface is Glare and not part of it.
//! - **Windowing** (percent of the face, 0 to 100): the cells that read as see-through, with
//!   much of their light leaving through the back.
//! - **Extinction** (percent of the face, 0 to 100): the cells that are no window and give the
//!   eye less than middle gray.
//! - **Fire** (percent of the white of the model, at most Brilliance): the returned light whose
//!   blue and red are spread far enough apart to show a color.
//! - **Scintillation** (0 to 100): the mean swing in lightness of the cells while the stone is
//!   rocked a few degrees four ways. The rock difference (0 to 100) compares opposite views.
//!
//! Full-axis tilt profiles and tilt sweeps rate their poses under the standard sky and head.
//! The compact [`evaluate_angular_profile`] family uses the given environment.
//!
//! # Zones (ASET-style) and Contrast
//!
//! [`GemOpticalMetrics::aset`] ([`AsetAreaShares`]) holds the share of the face that shows
//! each zone of the renderer's Contrast View (ASET-Style) rig. The zones of a spot are those of
//! its main leaf, the light path through the stone that carries the most, weighed with the
//! rig's amplitudes
//! ([`aset_zone_amplitudes`](crate::optics::raytracer::environment::aset_zone_amplitudes)
//! about the line of sight), whether or not the observer's head shadows it, so the shares do
//! not depend on the lighting. A spot whose main leaf leaves through the back, or below the
//! horizon of the viewer, is **Leak**; a spot without such a leaf, or with more unfollowed
//! light than it carries, is **Lost**, which is not an ASET zone. The five shares add up to 100.
//! Leak is decided by the main leaf, the Windowing figure by the leak share of the spot, so
//! they are two figures, and Extinction is a share of spots, not a sum of zone shares.
//!
//! **Contrast** is this program's own measure, not an AGS or GIA figure: 100 times the mean
//! step in lightness between neighboring cells ([`LightnessGrid::contrast`]).
//! [`evaluate_aset_spot_grid_finished`] returns the lightness grid it is computed from. ASET is
//! a registered trademark of the Gemological Institute of America, Inc. (GIA).
//!
//! # Birefringent stones and Doubling
//!
//! The figures follow both eigenmodes of every ray that enters a birefringent stone. They use
//! the renderer's anisotropy rule, selecting this path for noncubic materials with a nonzero
//! principal-index offset or independent dispersion curves, and solve every surface with the
//! renderer's crystal optics: the flux of each outgoing mode, mode conversion included. The
//! cost is twice the traces on an anisotropic material, nothing on an isotropic one.
//!
//! [`GemOpticalMetrics::doubling_arcmin`] is the mean angular separation, in arc-minutes, of
//! the two modes' exit directions over the ray pairs that leave through the same facet. It is
//! `0.0` for an isotropic stone. The image metrics
//! ([`evaluate_optical_image`], the image scintillation) still trace the ordinary mode only.
//! The crystal axis is the material's own `c_axis`, which the callers set from the stone's
//! orientation (`render_setup::apply_material_overrides`).
//!
//! # Face-up tone
//!
//! [`evaluate_gem_optical_metrics_with_tone`] adds the color of the light the stone returns
//! to the observer ([`FaceUpTone`]), from the same trace. The light each returned branch gives
//! the eye is binned by internal path length (128 bins over 12 girdle half-widths), and the
//! transmittance is the Beer-Lambert *mixture* over those paths, not Beer-Lambert of the mean
//! path; the pose is meant to be table-up. The colorimetry runs under the lighting preset's
//! own spectrum and white point ([`ToneIlluminant`]): Lab is relative to that white, so a
//! colorless stone is neutral under every preset, and the sRGB swatch is adapted to the
//! screen's D65 the way the live render white-balances that preset. UV lamps and HDR maps
//! have no usable white point and fall back to D65. The stone's size enters only through
//! `GemMaterial::absorption_path_scale` in the exponent. The head shadow enters only the
//! weights, never the tone's colorimetry.
//!
//! # Lighting model
//!
//! The metrics take the same [`EnvironmentSource`](crate::optics::raytracer::EnvironmentSource)
//! the tracer renders with. A pose entry point turns it into a sky and a head ([`metric_sky`]):
//! the Grading tray and the Contrast view give the standard sky with the scene's head, every
//! other environment its own light against white paper, and one that gives white paper no light
//! has no figures.
//!
//! # Facet finishes
//!
//! Every face-up entry point has a `_finished` twin that takes a [`FinishedStone`]: the planes
//! and tools plus a per-facet finish list. The twins are the pose metrics
//! ([`evaluate_gem_optical_metrics_finished`], its `_core` and `_with_tone` forms), the cache
//! ([`compute_or_reuse_pose_metrics_finished`], [`MetricsCacheKey::new_finished`]), the compact
//! profile ([`evaluate_angular_profile_finished`]), the tilt sweeps
//! ([`evaluate_all_axes_profiles_finished_threaded`],
//! [`evaluate_full_axis_profile_at_azimuth_finished_threaded`] and the stepped variants) and the
//! diagnostic image ([`OpticalImageRequest::finishes`]).
//!
//! A frosted facet scatters the way the render tracer's frosted bounce does (a broadband Fresnel
//! reflect/transmit split and a cosine-weighted direction, see the private `frosted` module), so
//! a frosted design's figures differ from its polished ones. An empty list, or one with no
//! frosted facet, is the polished stone: the plain-geometry entry points are exactly the twins
//! called with [`FinishedStone::polished`], bit for bit. The cache key carries the finishes
//! ([`finishes_hash`], `0` when nothing is frosted), so a frosting edit recomputes the pose
//! while a polished stone keys as it always did.
//!
//! A frosted figure is a Monte Carlo estimate over the rays of the cells. It is reproducible
//! (each draw is seeded from its ray, independent of thread count) but not smooth: a tiny
//! change of a facet angle re-rolls the draws. Every view of the rock draws from its own rays,
//! so Scintillation carries that noise too. Only the frosted finish is traced; the
//! Ground Fine and Coarse surface grades stay polished here (the metrics tracer has a single
//! roughness).
//!
//! # Grid scale
//!
//! The cells of a pose entry point cover the square around the silhouette of the stone as that
//! view sees it.
//!
//! # Layout
//!
//! Split by responsibility: [`camera`] (the shared observer-PoV basis, read off the render
//! camera), [`types`] (the [`GemOpticalMetrics`] result and the elevation grid),
//! `stone_arena` (the stone the rays are traced against and the refraction at a facet),
//! [`evaluate`] (the pose entry points, [`evaluate_gem_optical_metrics`]), [`profile`] (the
//! tilt profile of one axis), [`sweep`] (the four-axis tilt sweep) and [`cache`] (reuse of the
//! results while their inputs, lighting included, do not change).
//!
//! `model` holds the constants of the figure model and `ledger` the record of which way the
//! light of every sample of the face leaves the stone ([`Ledger`]). The figures of a pose are
//! summed from that record ([`evaluate_pose_figures`]); a kept trace ([`trace_pose_set`]) is
//! summed again under another light without a new one ([`sum_pose_figures`]).

mod aset;
#[cfg(test)]
mod aset_tests;
mod attribution;
mod cache;
mod camera;
mod canonical;
mod doubling;
mod evaluate;
mod finished;
#[cfg(test)]
mod finished_api_tests;
mod frosted;
#[cfg(test)]
mod frosted_tests;
mod image;
mod image_scint;
#[cfg(test)]
mod image_threaded_tests;
mod image_types;
mod ledger;
pub use ledger::{
    CellRecord, CellSquare, FACET_PASSES, FaceAppearance, Head, HeadLadder, Leaf, LeafKind,
    LeafLight, LeafPaths, Ledger, LedgerSink, LightBudget, LightnessGrid, LightnessGridError,
    PathEvent, PoseFrame, RigSky, Sky, StoneOutline, anchored_cell_ray, facet_entry,
    figure_head_deg, metric_sky, path_events, path_facet, path_passes, silhouette_half_extent,
    surfaces_fit, view_cell_ray,
};
mod model;
pub use attribution::{
    AttributionLighting, SPECTRAL_ATTRIBUTION_VERSION, SpectralClass, classify_path,
};
pub use image::{evaluate_optical_image, evaluate_optical_image_threaded};
pub use image_scint::scintillation_index_at;
pub use image_types::*;
pub use model::{
    Anchor, CHAIN_CUTOFF, CHAIN_MAX_SEGMENTS, CHAIN_MAX_SURFACE_EVENTS, CONTRAST_GRID,
    DARK_LUMINANCE_FACTOR, DOWN_FACING_Y, FACE_GRID, FIGURE_MODEL_VERSION, FIGURE_WAVELENGTH_NM,
    FIRE_BLUE_NM, FIRE_LEAF_MIN, FIRE_RED_NM, FIRE_SPREAD_HI_MM, FIRE_SPREAD_LO_MM, GRID_MARGIN,
    HEAD_LADDER_DEG, REFERENCE_DISTANCE_MM, REFERENCE_WIDTH_MM, RESTART_SHARE, RIG_ACCEPTANCE_DEG,
    ROCK_DEG, SCREEN_GRID, STANDARD_ANCHOR, STANDARD_HEAD_DEG, WINDOW_LEAK_SHARE,
    WORKLIST_CAPACITY,
};
mod pattern;
mod pattern_figures;
#[cfg(test)]
mod pattern_tests;
mod pattern_tone;
#[cfg(test)]
mod pleochroic_tone_tests;
mod pose_batch;
pub use pose_batch::WorkerSpawnError;
mod pose_figures;
pub use pose_figures::{
    CellOverlap, PoseTrace, evaluate_pose_figures, evaluate_pose_list, pose_lightness_grid,
    sum_pose_figures, sum_pose_figures_while, trace_pose_set, trace_pose_set_cancellable,
    trace_pose_set_shifted,
};
#[cfg(feature = "figure-cell-probe")]
pub use pose_figures::{FigurePoseProbe, evaluate_pose_list_with_probe};
mod prepared;
mod profile;
#[cfg(test)]
mod separation_tests;
pub mod small_tilt;
mod stone_arena;
mod sweep;
mod tone;
#[cfg(test)]
mod tone_unknown_tests;
mod types;
mod zone_path;

pub use aset::{AsetAreaShares, AsetZoneWeights};
pub use cache::{
    MetricsCache, MetricsCacheKey, compute_or_reuse_pose_metrics,
    compute_or_reuse_pose_metrics_finished, compute_or_reuse_pose_metrics_geom, finishes_hash,
};
pub use camera::camera_view_basis;
pub use canonical::{
    CANONICAL_EXPOSURE, CANONICAL_LIGHT_PITCH, CANONICAL_LIGHT_YAW, CANONICAL_LIGHTING_PRESET,
    canonical_environment,
};
pub use evaluate::{
    MetricsWanted, evaluate_aset_spot_grid_finished, evaluate_gem_optical_metrics,
    evaluate_gem_optical_metrics_core_observed, evaluate_gem_optical_metrics_finished,
    evaluate_gem_optical_metrics_finished_core, evaluate_gem_optical_metrics_finished_core_while,
    evaluate_gem_optical_metrics_finished_while,
    evaluate_gem_optical_metrics_geom,
    evaluate_gem_optical_metrics_geom_core, evaluate_gem_optical_metrics_observed,
    evaluate_gem_optical_metrics_observed_while,
    evaluate_gem_optical_metrics_with_tone, evaluate_gem_optical_metrics_with_tone_finished,
    evaluate_gem_optical_metrics_with_tone_finished_core,
    evaluate_gem_optical_metrics_with_tone_geom, evaluate_gem_optical_metrics_with_tone_geom_core,
    evaluate_screening_metrics_core_observed, evaluate_screening_metrics_finished,
    evaluate_screening_metrics_observed, evaluate_screening_metrics_with_tone_finished,
};
pub use finished::FinishedStone;
pub use pattern::{
    CellState, MAX_PATTERN_GRID, PATTERN_MODEL_VERSION, PatternCell, PatternPose, PatternRequest,
    PatternStack, REGION_CENTER, REGION_MID, REGION_OFF_STONE, REGION_RIM,
    evaluate_pattern_stack_finished, pattern_cell_point, pattern_grid_half_extent,
};
pub use pattern_figures::{PatternFigures, RegionFigures, dark_pocket_pct, pattern_figures};
pub use pattern_tone::{
    REGION_LIGHTNESS_GRID, evaluate_region_lightness_finished,
    evaluate_region_lightness_shifted_finished,
};
pub use profile::{
    EVALUATIONS_PER_AXIS, PROFILE_AZIMUTHS_DEG, TILT_ANGLES_DEG, evaluate_angular_profile,
    evaluate_angular_profile_at_azimuth, evaluate_angular_profile_at_azimuth_finished,
    evaluate_angular_profile_at_azimuth_finished_stepped, evaluate_angular_profile_at_azimuth_geom,
    evaluate_angular_profile_at_azimuth_geom_stepped, evaluate_angular_profile_finished,
    evaluate_angular_profile_finished_stepped, evaluate_angular_profile_geom,
    evaluate_angular_profile_geom_stepped, evaluate_full_axis_profile_at_azimuth,
    evaluate_full_axis_profile_at_azimuth_finished_threaded,
    evaluate_full_axis_profile_at_azimuth_geom,
    evaluate_full_axis_profile_at_azimuth_geom_threaded,
    evaluate_full_axis_profile_at_azimuth_stepped,
    evaluate_full_axis_profile_at_azimuth_stepped_finished_threaded,
    evaluate_full_axis_profile_at_azimuth_stepped_geom,
    evaluate_full_axis_profile_at_azimuth_stepped_geom_threaded, profile_is_measured,
};
pub use sweep::{
    AxisExtras, AxisProfile, NO_EXTRA_READING, ObservedTiltWindow, PATHS_TILT_RATING_DEFAULT_DEG,
    SweepProgress, TiltAxisSelectionError, TiltMeans, TiltToWindow, TiltWindow, WINDOW_ONSET_PCT,
    evaluate_all_axes_profiles, evaluate_all_axes_profiles_finished_threaded,
    evaluate_all_axes_profiles_geom, evaluate_all_axes_profiles_geom_threaded,
    evaluate_all_axes_profiles_stepped, evaluate_all_axes_profiles_stepped_finished_threaded,
    evaluate_all_axes_profiles_stepped_geom, evaluate_all_axes_profiles_stepped_geom_threaded,
    evaluate_selected_axes_profiles_stepped_finished_threaded, evaluate_tilt_window_finished_threaded,
    evaluate_tilt_window_observed, evaluate_tilt_window_observed_while,
    observe_tilt_window_means, small_tilt_windowing, tilt_to_window, tilt_window_means,
    tilt_window_means_within, total_evaluations,
};
pub use tone::{FaceUpTone, ToneIlluminant};
pub use types::{
    ActiveEnergy, DLineMetrics, FireAndScintillation, GemOpticalMetrics, ObservedOpticalMetrics,
    PROFILE_ANGLES_DEG,
};
