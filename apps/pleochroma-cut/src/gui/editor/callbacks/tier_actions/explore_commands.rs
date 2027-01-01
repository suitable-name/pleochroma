//! The four manual Design Paths commands: Add Culet Facets, Add Break Facets, Split Tier and
//! Merge with.
//!
//! Each command is one builder of `pleochroma_cut_core::explore::moves` followed by the whole gate
//! (`check_stone`), so a manual command refuses exactly where the search would drop the candidate. The
//! popover (`ui/components/tier_builder_popover.slint`) only offers what the builders can emit: the
//! index sets come from `index_candidates` and `split_index_sets`, the corners under "Meet At" from
//! building once per corner rank, the merge partners from the tiers `merge::build` accepts.
//!
//! # Threads
//!
//! Reading the stone, building and gating are solves, so none of them runs on the UI thread. A
//! request bumps `window::SERIAL` and starts a worker; the worker's result comes back through
//! `upgrade_in_event_loop` and is dropped when a newer request has superseded it. The base analysis
//! of the open design is kept per document, generation and material (`window::BaseKey`), so a
//! second command on the same design does not read the stone again. The ghost on the stone is drawn
//! by the preview service (`gui::editor::stone_preview`).
//!
//! # The window's state
//!
//! The inputs live in `EditorModel`'s `builder_*` properties. `window::Session` holds what the
//! window was opened for and the stone of the inputs last built. "Add" applies that stone as one
//! undo step (`replacement_edit`, `try_apply_mapped`); when the inputs changed after the last
//! build, the click waits for the new build and applies it only if it was built for the inputs the
//! click was made on.
//!
//! # Modules
//!
//! - `types`: commands, inputs, outcomes and the words they share.
//! - `facts`: facts about the stone and the typed numbers.
//! - `evaluate`: the builders and the gate.
//! - `opening`: what opening finds, and the worker bodies.
//! - `window`: the UI thread's state and the writes into `EditorModel`.
//! - `open`, `update`, `probe`: the three request flows.
//! - `worker`: the window's one latest-only build thread.
//! - `setup`: the callbacks.

mod evaluate;
mod facts;
mod open;
mod opening;
mod probe;
mod setup;
#[cfg(test)]
mod tests;
mod types;
mod update;
mod window;
mod worker;

pub(in crate::gui::editor) use setup::setup_explore_command_callbacks;
pub(in crate::gui::editor) use window::{design_moved, preview_changed, release_window_state};
