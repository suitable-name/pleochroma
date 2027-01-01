//! Which window a pointer action went to, and what sits under its point.

use super::Sink;
use crate::{popup_geometry::PopupSpots, targets::Spot};
use pleochroma_cut::harness_support;

impl Sink {
    /// The name the harness inventory gives the window a pointer action went to.
    pub(super) fn window_name(&self, window: &slint::Window, origin: (f32, f32)) -> &'static str {
        let shown = self
            .ui
            .upgrade()
            .map_or_default(|ui| harness_support::shown_windows(&ui));
        harness_support::window_name(&shown, window, origin == (0.0, 0.0))
    }

    /// The smallest elements that hold `at` in `window`, with their bounds.
    pub(super) fn describe(&self, window: &str, at: (f32, f32)) -> String {
        let shown = self.ui.upgrade().and_then(|ui| {
            harness_support::shown_windows(&ui)
                .into_iter()
                .find(|shown| shown.name == window)
        });
        let Some(shown) = shown else {
            return String::new();
        };
        let popups = PopupSpots::of(shown.window());
        let mut hits: Vec<(f32, String)> = shown.view
            .elements()
            .into_iter()
            .filter_map(|element| {
                let spot = popups.map(Spot::of(&element));
                (spot.w > 0.0
                    && spot.h > 0.0
                    && at.0 >= spot.x
                    && at.0 <= spot.x + spot.w
                    && at.1 >= spot.y
                    && at.1 <= spot.y + spot.h)
                    .then(|| {
                        (
                            spot.w * spot.h,
                            format!(
                                "{:?}/{:?}/{:?} [{:.0}, {:.0}, {:.0} x {:.0}]",
                                element.type_name(),
                                element.accessible_role(),
                                element.accessible_label(),
                                spot.x,
                                spot.y,
                                spot.w,
                                spot.h
                            ),
                        )
                    })
            })
            .collect();
        hits.sort_by(|a, b| a.0.total_cmp(&b.0));
        let text = hits
            .into_iter()
            .take(4)
            .map(|(_, text)| text)
            .collect::<Vec<_>>()
            .join(" | ");
        self.mask(&text)
    }
}
