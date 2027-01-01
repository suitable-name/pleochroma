//! Material and crystal-optics domain logic, underneath the render, tilt and library UI.
//!
//! Each module says in its first lines what it holds. The Gem Material Editor starts in
//! [`custom_materials`]; its open draft is a [`draft_session::DraftSession`].

pub mod c_axis;
pub mod color_variant_store;
pub mod color_variants_section;
pub mod crystal_optics;
pub mod curve_path;
pub mod custom_materials;
pub mod dialog_color;
pub mod dispersion_editor;
pub mod draft_session;
pub mod element_names;
pub mod offered_lighting;
pub mod physics_solver;
pub mod physics_state;
pub mod physics_ui;
