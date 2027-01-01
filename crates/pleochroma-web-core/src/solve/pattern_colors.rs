//! The Color Pattern editor's color solve as a Worker job (`SolveRequest::PatternColors`).
//!
//! The editor's pattern colors are picked `[L*, C*, h]` values with no band rows yet; each is
//! solved with the body-color solver at the stone's light path
//! (`pleochroma_editor::color_pattern::solve_pattern_colors`). The whole solve can take a
//! moment, so it runs on the figures lane's Worker. The request carries only the pattern and
//! the light path (no design), and the answer is the pattern with every unsolved color's band
//! rows filled in.

use std::sync::atomic::{AtomicBool, Ordering};

use pleochroma_cut_core::material::pattern::ColorPattern;
use pleochroma_editor::color_pattern::solve_pattern_colors;

use super::SolveResponse;

/// Solves every unsolved color of `pattern` at `path_mm`.
///
/// The answer is [`SolveResponse::PatternColors`] with the pattern solved, or `None` in it
/// when a color could not be solved (an unusable path does the same without running the
/// solver). A set `cancel` answers [`SolveResponse::Cancelled`].
#[must_use]
pub fn run_pattern_colors(
    pattern: &ColorPattern,
    path_mm: f64,
    cancel: &AtomicBool,
) -> SolveResponse {
    if cancel.load(Ordering::Relaxed) {
        return SolveResponse::Cancelled;
    }
    if !path_mm.is_finite() || path_mm <= 0.0 {
        return SolveResponse::PatternColors(None);
    }
    match solve_pattern_colors(pattern.clone(), path_mm, cancel) {
        Some(solved) => SolveResponse::PatternColors(Some(solved)),
        None if cancel.load(Ordering::Relaxed) => SolveResponse::Cancelled,
        None => SolveResponse::PatternColors(None),
    }
}
