//! The ledger of the optical figures: for every sample of the face, the directions in which
//! its light leaves the stone and the share of energy each direction carries.
//!
//! The ledger depends on the stone and on the eye direction, not on the lighting; the figures
//! are sums over it under a named sky. [`record`] holds what a trace writes and reads back,
//! [`frame`] what is measured of the stone for it, [`chain`] follows the light of one cell
//! through the facets ([`interface`] at each of them), `dispersion` follows the path of a leaf
//! again at the two wavelengths of Fire, [`pose`] runs the chain over every cell
//! of one view, [`sky`] holds the skies and the head shadow a leaf is read under,
//! [`budget`] sums the energy figures under them and [`appearance`] counts the classes of the
//! cells. [`rock`] traces the turned views of a rocking stone and reads the change between
//! them, and `fire` sums the light that comes back able to show a color. `image_sample`
//! traces one camera ray of the diagnostic image and reads its cell.
//!
//! Determinism: on one platform the result is the same in every run and does not depend on the
//! number of threads; cells are split statically and merged in row order. The files of this
//! folder are plain files in the sense of `tests/rules/arithmetic_rules.rs` (no `mul_add` call
//! of their own; a product that feeds a sum is bound to a `let` first, the idiom of
//! `aset.rs`); the crate functions the chain calls are fused and use the platform's `sin`,
//! `cos`, `atan` and `atan2`, so the leaves are deterministic per platform and not promised
//! equal across platforms.
//!
//! No lighting: the kernel files of the ledger do not name an environment type; the skies are
//! the files of this module that do. `tests/ledger_rules.rs` reads the sources for both.

mod appearance;
mod budget;
mod chain;
mod convergence;
mod crystal;
mod dispersion;
mod fire;
mod frame;
mod image_sample;
mod interface;
mod pose;
mod record;
mod rig_sky;
mod rock;
mod sky;

#[cfg(test)]
mod analytic_tests;
#[cfg(test)]
mod kernel_parity_tests;
#[cfg(test)]
mod picture_tests;
#[cfg(test)]
pub(super) mod test_stones;

#[cfg(test)]
pub(super) use appearance::cell_budget;
pub(super) use appearance::{
    AppearanceSink, CellClass, LightnessReading, LightnessSink, ZoneSink, sample_budget,
    zone_shares_of,
};
pub use appearance::{FaceAppearance, LightnessGrid, LightnessGridError};
pub(super) use budget::{
    BudgetSink, EnergyReading, EnergyRecord, LeafSource, comparison_head, ladder_pairs,
};
pub use budget::{HeadLadder, LightBudget};
pub(super) use convergence::trace_pose_shifted;
pub(super) use crystal::crystal_at;
pub(super) use fire::{LeafSpreads, color_fill, fire_figures, leaf_spreads, leaf_spreads_while};
#[cfg(test)]
pub(super) use frame::extent_measurements_on_this_thread;
pub(super) use frame::separation_deg;
pub use frame::{
    CellSquare, PoseFrame, StoneOutline, anchored_cell_ray, silhouette_half_extent, view_cell_ray,
};
pub(super) use image_sample::{ImageLight, ImageSample, SampleBuffers, SampleClass};
#[cfg(test)]
pub(super) use pose::trace_anchored_ledger;
#[cfg(test)]
pub(super) use pose::{PosePhase, PoseProbe, poses_on_this_thread};
pub(super) use pose::{
    PoseTraceError, trace_pose, trace_pose_ledger, trace_pose_ledger_cancellable,
    trace_square_cancellable,
};
pub use record::{
    CellRecord, FACET_PASSES, Leaf, LeafKind, LeafPaths, Ledger, LedgerSink, PathEvent,
    facet_entry, path_events, path_facet, path_passes, surfaces_fit,
};
pub(super) use record::{cell_is_finite, main_leaf_of};
pub use rig_sky::RigSky;
pub(super) use rig_sky::picture_has_head;
pub(super) use rock::{
    RockStack, RockTurns, rock_difference, rock_lightness, scintillation_pct,
    trace_rock_stack_shifted, trace_rock_turns_while,
};
pub use sky::{Head, LeafLight, Sky, figure_head_deg, metric_sky};
