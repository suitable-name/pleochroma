//! What filming adds around the shared routes of the side panel (`harness_routes::stone` and
//! `harness_routes::lighting`): the guide panel is moved off the side panel, the result is held
//! and the step is awaited. Also the Stone tab helpers of the filmed steps that have a recipe or
//! only point at a control.
//!
//! This file is a child of `event_extras.rs`, so it can use the guide-occlusion helper of the
//! Parameters panel routes.

use crate::{
    director::Film,
    pacing,
    support::WindowView,
    targets::{self, Spot},
};
use pleochroma_cut::{
    GuideModel, ParametersModel,
    harness_routes::table::Key,
};
use slint::ComponentHandle;
use std::time::Duration;

/// How many wheel turns the Parameters panel may need to bring a control fully into view.
const SCROLL_TRIES: usize = 16;

impl Film<'_> {
    /// Moves the floating guide panel off the side panel, where it lies over it.
    pub(crate) fn clear_guide_off_side_panel(&mut self) -> Result<(), String> {
        let panel = self
            .view()
            .root
            .query_descendants()
            .match_inherits("ParametersPanel")
            .find_first()
            .map(|panel| Spot::of(&panel));
        panel.map_or(Ok(()), |panel| {
            super::panel_occlusion::ensure_guide_clear_of(self, &panel)
        })
    }

    /// Films the shared route of `key` for step `n` and waits for the step to be done, which
    /// follows the debounced commit that writes the design.
    pub(crate) fn film_shared_step(&mut self, key: Key, n: usize) -> Result<(), String> {
        self.clear_guide_off_side_panel()?;
        self.run_shared(key, n)?;
        self.hold(pacing::RESULT_HOLD)?;
        self.wait_stone_step_done(&key.to_string())
    }

    /// The Stone tab control found by `find`, scrolled fully into the Parameters panel's view.
    pub(crate) fn stone_control(
        &mut self,
        what: &str,
        find: impl Fn(&WindowView) -> Option<Spot>,
    ) -> Result<Spot, String> {
        let panel = self.ui.global::<ParametersModel>();
        if !panel.get_open() || panel.get_panel_tab() != 1 {
            self.extra_click_dock("stone")?;
        }
        if !panel.get_open() || panel.get_panel_tab() != 1 {
            return Err("Stone panel did not open".into());
        }
        let (viewport, wheel_point) = self.stone_scroll_area()?;
        super::panel_occlusion::ensure_guide_clear_of(self, &wheel_point)?;
        self.wheel_over(&wheel_point, 3000.0)?;
        self.hold(Duration::from_millis(140))?;
        for _ in 0..SCROLL_TRIES {
            let view = self.view();
            if let Some(spot) = find(&view)
                && let Some(clipped) = spot.clipped_to(&viewport, view.size)
                && (clipped.h - spot.h).abs() < 0.5
            {
                super::panel_occlusion::ensure_guide_clear_of(self, &spot)?;
                // The guide may have moved: find the control again at its current place.
                let view = self.view();
                return find(&view)
                    .map(|spot| self.clear_of_panel_scroll_bar(spot))
                    .ok_or_else(|| format!("{what} disappeared after the guide moved"));
            }
            self.wheel_over(&wheel_point, -250.0)?;
            self.hold(Duration::from_millis(120))?;
        }
        Err(format!("{what} did not scroll into view in the Stone tab"))
    }

    /// `spot` narrowed to its part left of the Parameters panel's vertical scroll bar, when the
    /// bar lies over its centre.
    ///
    /// The bar is drawn over the right edge of the panel, and the right end of a row (the
    /// Material Menu button of the Stone tab) can reach under it: a click on the centre of such
    /// a control would land on the bar. A control that is not under the bar is returned as it is.
    pub(crate) fn clear_of_panel_scroll_bar(&self, spot: Spot) -> Spot {
        let bar = self
            .view()
            .root
            .query_descendants()
            .match_inherits("ParametersPanel")
            .find_first()
            .and_then(|panel| {
                panel
                    .query_descendants()
                    .match_inherits("ScrollBar")
                    .find_all()
                    .iter()
                    .map(Spot::of)
                    .find(|bar| bar.h > bar.w && bar.w >= 2.0)
            });
        let Some(bar) = bar else {
            return spot;
        };
        let (x, y) = spot.center();
        let under_bar =
            x >= bar.x - 1.0 && x <= bar.x + bar.w + 1.0 && y >= bar.y && y <= bar.y + bar.h;
        let room = bar.x - 2.0 - spot.x;
        if !under_bar || room < 6.0 {
            return spot;
        }
        Spot { w: room, ..spot }
    }

    /// Opens the Stone tab's fold card `label` when it is folded. The cards (Crystal Axis 1,
    /// Girdle & Edges 2, Clarity 4, Play-of-Color or Schiller 8: the bit is its place in
    /// `ParametersModel.stone_folds`) start folded on a fresh install, and the controls inside a
    /// folded card are not on screen, so every route that works one opens its card first, as a
    /// learner does with a click on the card's header.
    pub(crate) fn open_stone_fold(&mut self, label: &str, bit: i32) -> Result<(), String> {
        let panel = self.ui.global::<ParametersModel>();
        if panel.get_stone_folds() & bit != 0 {
            return Ok(());
        }
        let header = self.stone_control(label, |view| {
            targets::role_label(
                view,
                label,
                uiprobe::AccessibleRole::Button,
                Some("ParametersPanel"),
            )
        })?;
        self.click_and_invoke(&header)?;
        if !pacing::wait_real(pacing::STEP_TIMEOUT, || panel.get_stone_folds() & bit != 0) {
            return Err(format!(
                "the {label} card did not open (stone_folds {})",
                panel.get_stone_folds()
            ));
        }
        self.hold(pacing::RESULT_HOLD)
    }

    /// The Parameters panel's scroll area and a small spot in its middle to turn the wheel over.
    fn stone_scroll_area(&self) -> Result<(Spot, Spot), String> {
        let panel = self
            .view()
            .root
            .query_descendants()
            .match_inherits("ParametersPanel")
            .find_first()
            .ok_or("Parameters panel is missing")?;
        let scroll = panel
            .query_descendants()
            .match_inherits("ScrollView")
            .find_first()
            .ok_or("Parameters panel scroll view is missing")?;
        let viewport = Spot::of(&scroll);
        // The right-hand strip beside the rows (where the scroll bar sits), not the middle: a
        // slider that scrolls under the middle would take the wheel turns and stop the scroll.
        let (_, y) = viewport.center();
        let x = viewport.x + viewport.w - 5.0;
        let wheel_point = Spot {
            x,
            y,
            w: 2.0,
            h: 2.0,
            handle: None,
        };
        Ok((viewport, wheel_point))
    }

    /// Waits until the guide sees the committed design and any required event.
    pub(crate) fn wait_stone_step_done(&self, what: &str) -> Result<(), String> {
        let guide = self.ui.global::<GuideModel>();
        if pacing::wait_real(pacing::STEP_TIMEOUT, || guide.get_step_done()) {
            Ok(())
        } else {
            Err(format!(
                "{what} did not reach the design before the timeout"
            ))
        }
    }
}
