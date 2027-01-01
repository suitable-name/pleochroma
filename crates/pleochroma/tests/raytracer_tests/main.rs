//! Integration tests for `pleochroma`'s spectral raytracer, color pipeline and optical metrics.
//!
//! Each topic is a sibling module below; `fixtures` holds helpers shared between them.

mod absorption_bands;
mod backdrop_tray;
mod colorimetry;
mod crystal_frame;
mod dispersion_fire;
mod fixtures;
mod fluorescence;
mod furnace_noise_floor;
mod geometry_optics_basics;
mod golden_regression;
mod illuminant_color_shift;
mod material_defaults_birefringence;
mod material_equivalence_finish;
mod optical_metrics;
mod oriented_furnace;
mod pleochroic_biaxial_wiring;
mod pleochroic_orientation;
mod studio_rendering_basics;
mod white_furnace_energy_conservation;
mod white_furnace_stone_anchors;
