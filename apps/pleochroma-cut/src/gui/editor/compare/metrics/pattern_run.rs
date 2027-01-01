//! The pattern rating run of the metrics strip.
//!
//! Slint-free, like `super`. The request, the figures, the maps and the outcome are the editor
//! crate's. The rating traces the rock stack of each side (13 poses, grid 64, about 33 units a
//! side) under the grading tray and returns the figures and the maps in both palettes. `super::host`
//! runs it on a thread of its own as soon as the strip is shown ("Rate the Pattern" only starts
//! it again after a failure); on the UI thread the maps become images.

use pleochroma::color::metrics::{
    FinishedStone, PatternRequest, evaluate_pattern_stack_finished, pattern_figures,
};
use pleochroma_editor::{
    compare_view::strip::{
        PaletteMaps, PatternOutcome, PatternRunRequest, PatternSide, RatedSide,
    },
    trials::NoPattern,
};
use std::sync::atomic::Ordering;

/// One side's figures and maps, or why there are none.
fn rate_side(request: &PatternRunRequest, side: usize) -> Result<RatedSide, NoPattern> {
    let PatternSide {
        stone,
        finishes,
        material,
    } = &request.sides[side];
    let cancelled = || request.cancel.load(Ordering::Relaxed);
    // Under the grading tray, as every pattern figure is, whatever lights the viewport.
    let stack = evaluate_pattern_stack_finished(
        FinishedStone::new(stone.as_geometry(), finishes),
        material,
        &PatternRequest::rock(),
        None,
        &cancelled,
    )
    .ok_or(NoPattern::Cancelled)?;
    Ok(RatedSide {
        figures: pattern_figures(&stack),
        maps: PaletteMaps::of(&stack),
    })
}

/// The rating run: both sides in turn, and how it ended.
pub(in crate::gui::editor::compare) fn run_pattern(request: &PatternRunRequest) -> PatternOutcome {
    let sides = rate_side(request, 0)
        .and_then(|before| rate_side(request, 1).map(|after| Box::new([before, after])));
    match sides {
        Ok(sides) => PatternOutcome::Rated(sides),
        Err(NoPattern::NoStone | NoPattern::Cancelled) => PatternOutcome::Stopped,
    }
}
