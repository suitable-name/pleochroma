//! The guided walkthrough's tab-session state.
//!
//! The walkthrough itself (its ten steps, the control groups each step leaves usable and
//! the goals that complete a step) is `pleochroma_editor::guide`, shared with the
//! desktop. What the browser adds is that a reload of the tab must not lose the reader's
//! place: [`GuideProgress`] is the little that survives -- whether the panel is open,
//! which step it is on, whether it is collapsed and where the floating panel was dragged
//! to -- stored as JSON under `sessionStorage["pleochroma.guide.v1"]`.
//!
//! Only the position is stored, never a "done" moment: a step is judged from the design
//! (`pleochroma_editor::guide::goal_met`), and the restored design decides
//! again whether the restored step is already complete.

use pleochroma_editor::guide::STEPS;
use serde::{Deserialize, Serialize};

/// The `sessionStorage` key the page stores [`GuideProgress`] under.
pub const GUIDE_KEY: &str = "pleochroma.guide.v1";

/// Where the reader is in the walkthrough.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GuideProgress {
    /// The panel is showing (and its locks are in force).
    pub open: bool,
    /// The current step, 0-based into `pleochroma_editor::guide::STEPS`.
    pub step: usize,
    /// The panel is collapsed to its "Guide - Step N of M" pill.
    pub collapsed: bool,
    /// The floating panel was dragged; [`Self::float_x`] and [`Self::float_y`] hold the spot.
    pub float_placed: bool,
    /// The dragged panel's left edge, logical pixels.
    pub float_x: f32,
    /// The dragged panel's top edge, logical pixels.
    pub float_y: f32,
}

impl GuideProgress {
    /// Parses a stored value and repairs it: a step past the end is the last step, and a
    /// position that is not a finite, non-negative pair counts as never dragged.
    ///
    /// # Errors
    ///
    /// The JSON parser's message (the caller discards the stored entry).
    pub fn from_json(text: &str) -> Result<Self, String> {
        serde_json::from_str::<Self>(text)
            .map(Self::sanitized)
            .map_err(|e| e.to_string())
    }

    /// The JSON to store.
    ///
    /// # Errors
    ///
    /// The serializer's message (in practice unreachable for these types).
    pub fn to_json(&self) -> Result<String, String> {
        serde_json::to_string(self).map_err(|e| e.to_string())
    }

    /// `self` with every field in range.
    #[must_use]
    pub fn sanitized(mut self) -> Self {
        self.step = self.step.min(STEPS.len().saturating_sub(1));
        let sane = |v: f32| v.is_finite() && v >= 0.0;
        if !(sane(self.float_x) && sane(self.float_y)) {
            self.float_placed = false;
            self.float_x = 0.0;
            self.float_y = 0.0;
        }
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma_editor::guide::{
        GuideCatalog, WEB_LESSONS, WORKED_EXAMPLE_ID, WebLibrary, web_text_problems,
    };

    #[test]
    fn no_offered_lesson_names_a_desktop_only_place_on_the_web() {
        let catalogue = GuideCatalog::new();
        let mut checked = 0;
        for lesson in WEB_LESSONS {
            let guide = catalogue
                .web_guide(lesson.id, WebLibrary::Available)
                .unwrap_or_else(|| panic!("{} is offered but not in the catalog", lesson.id));
            let problems = web_text_problems(&guide, lesson.needs_library);
            assert!(problems.is_empty(), "{problems:#?}");
            checked += 1;
        }
        assert_eq!(
            checked,
            WEB_LESSONS.len(),
            "every lesson of the offer table is checked"
        );
    }

    #[test]
    fn the_web_walkthrough_text_is_clean_even_before_the_old_pin_looks() {
        let catalogue = GuideCatalog::new();
        let web = catalogue
            .web_guide(WORKED_EXAMPLE_ID, WebLibrary::Unavailable)
            .expect("the walkthrough is offered without any feature");
        assert_eq!(web_text_problems(&web, false), [] as [String; 0]);
    }

    #[test]
    fn a_fresh_guide_is_closed_at_the_first_step() {
        let fresh = GuideProgress::default();
        assert!(!fresh.open && !fresh.collapsed && !fresh.float_placed);
        assert_eq!(fresh.step, 0);
        assert_eq!(GuideProgress::from_json("{}"), Ok(fresh));
    }

    #[test]
    fn progress_round_trips_through_json() {
        let progress = GuideProgress {
            open: true,
            step: 4,
            collapsed: true,
            float_placed: true,
            float_x: 512.5,
            float_y: 96.0,
        };
        let json = progress.to_json().expect("writes");
        assert_eq!(GuideProgress::from_json(&json), Ok(progress));
    }

    #[test]
    fn a_stored_step_past_the_end_or_a_bad_position_is_repaired() {
        let far = GuideProgress::from_json(r#"{"open":true,"step":999}"#).expect("parses");
        assert_eq!(far.step, STEPS.len() - 1);
        assert!(far.open);
        let lost =
            GuideProgress::from_json(r#"{"float_placed":true,"float_x":-5.0,"float_y":10.0}"#)
                .expect("parses");
        assert!(!lost.float_placed);
        assert_eq!((lost.float_x, lost.float_y), (0.0, 0.0));
        assert!(GuideProgress::from_json("not json").is_err());
        assert!(GuideProgress::from_json(r#"{"step":-1}"#).is_err());
    }
}
