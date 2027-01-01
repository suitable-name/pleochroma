//! Web overlays of the optimizing lessons: sweeps, Design Paths and Tune by Hand.

use super::overlay::{GuideOverlay, StepOverlay, toast_is_message};

/// The overlays of this file.
pub(super) fn overlays() -> Vec<GuideOverlay> {
    vec![sweep_two_tiers(), tune_by_hand(), explore_paths()]
}

/// The Tune by Hand lesson: the browser has the Tune view of its Optimize tab, and messages
/// where the desktop has toasts.
fn tune_by_hand() -> GuideOverlay {
    GuideOverlay::new("optimizing-tune-by-hand")
        .edit(toast_is_message())
}

/// The Two Tiers sweep: the browser has the dialog, and messages where the desktop has toasts.
fn sweep_two_tiers() -> GuideOverlay {
    GuideOverlay::new("optimizing-sweep-two-tiers").edit(toast_is_message())
}

/// The Explore Paths lesson: the browser's tier table takes the place of the desktop's Tiers
/// tab.
fn explore_paths() -> GuideOverlay {
    GuideOverlay::new("optimizing-explore-paths").step(
        StepOverlay::of("Apply it, or leave it").line(
            "what the path changed in the Tiers tab, for example a new tier.",
            "what the path changed in the tier table, for example a new tier.",
        ),
    )
}
