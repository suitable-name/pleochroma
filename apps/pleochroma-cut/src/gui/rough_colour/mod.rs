//! Rough color and color zoning, application side.
//!
//! How the wizard is used: `docs/alpha/rough-color-from-photos.md`.
//!
//! * [`store`]: THE storage API. Every function the Rough color UI calls to save, load and
//!   delete a plan's rough color, its cached photos, its pose choices, a material's zones and a
//!   render job's zones lives there, with typed arguments and one `anyhow::Result` each. The
//!   vault tables underneath are opaque text and bytes
//!   (`pleochroma_vault::db::sqlite::Database::replace_rough_colour_if_unchanged` and friends); the formats are
//!   `pleochroma_cut_core::rough_plan::zoned_plan`'s.
//!
//! * [`preview`], [`adopt_link`]: what the Rough Planner shows and does with a plan's color (the
//!   colored previews, the "Stone Orientation" option, "Use Color");
//! * [`handles`], [`mesh_paint`], [`zone_link`]: the 3D zone handles and the polished-window brush
//!   in the planner's rough view, and the wizard's side of them;
//! * [`material_zones`]: the zone swatches of the Color Pattern section and what a save of the
//!   material editor asks of the zones (the editor's own transaction writes them).
//!
//! # Flows
//!
//! **Planner.** A plan with a rough color ([`store::load_rough_colour`]) previews each stone
//! with [`preview::stone_colours`]: its face-up color, from the rough's own zones. The pose of a
//! stone is the planner's own unless the cutter chose "Best Color": [`preview::score_poses`]
//! scores the box-symmetric poses and [`preview::commit_poses`] stores the non-canonical
//! choices. They are read with [`store::load_pose_choices`], and
//! `pleochroma_editor`'s `rough_planner::hand_off::effective_layout` turns the stones. The saved
//! plan's `PlacedStone` is not changed.
//!
//! **Adopt.** [`store::stage_adoption`] writes nothing. The [`store::StagedAdoption`] it returns
//! is written when the editor has the design on the bench, and taken back when the editor
//! refuses. It creates the custom material "<plan> - <design> color": its row holds the BASE
//! zone, so a build that ignores zones still renders it, and its `material_zoning` row holds the
//! zones in the stone frame, in mm. The stone's width comes from the design; the stone is
//! rendered at that size, and no slider is involved. The planner's "Use Color" and "Open in
//! Editor" both hand the adoption to the design it was computed for
//! (`gui::editor::callbacks::tier_actions::planned_stone`), loading it first.
//!
//! **Material resolution.** [`store::attach_zoning_reporting`] / [`store::with_stored_zoning`] put the
//! stored zones back on a material resolved from a custom row. They are called wherever the
//! application builds its list of custom materials (startup and the material editor's save), so
//! every `find_material` afterwards returns a zoned material.
//!
//! **Render jobs.** A job freezes its scene as the wire's `SceneState`, which carries no zones.
//! The zones therefore travel in the job file itself (`RenderJobFile::zoning`). Older queued
//! rows keep theirs in a side table; [`store::complete_job_zoning`] moves them into the job when
//! it runs or is exported. A tilt-curve request sends the zones ahead of itself; only a
//! coordinator without zoning support leaves the sweep to this computer
//! (`gui::batch::tilt::engine`).

mod accept_guard;
pub mod adopt_link;
mod adopt_store;
pub mod handles;
pub mod material_zones;
pub mod mesh_paint;
pub mod preview;
mod rescale;
pub mod store;
#[cfg(test)]
mod store_tests;
#[cfg(test)]
pub mod test_store;
pub mod wizard;
pub mod zone_link;
#[cfg(test)]
mod zoning_reads_tests;
