//! Optical Diagnostics presentation logic, free of any UI toolkit.
//!
//! The analytical overlay, the rock layers and the diagnostic export follow these rules,
//! independent of the window toolkit that displays them.
//!
//! - [`status`]: the overlay states and the status line text.
//! - [`text`]: the summary line, the hover read-out, the facet names, the limitations and the
//!   refusals.
//! - [`lifecycle`]: when a finished pass may be published.
//! - [`passes`]: the draft and refinement passes, the pass extent and the row tiles of a pass.
//! - [`patterns`]: the two rock layers ("Static When Rocked" and "Viewer's Reflection") -- the
//!   layer flags, the crown-entry cell lookup, the map painting and the trace body of the stack.
//! - [`export`]: the export refusal, the companion text and the tile composition.
//! - [`legend`]: the key drawn into an exported picture that carries the layers.

pub mod export;
pub mod legend;
pub mod lifecycle;
pub mod passes;
pub mod patterns;
pub mod status;
pub mod text;

#[cfg(test)]
mod tests;
