//! How a filmed step moves the guide on: waiting for the done moment, the steps with no recipe
//! and the check that the guide advanced.

use super::{Film, snap};
use crate::pacing;
use pleochroma_cut::{GuideModel, harness_routes::table::goal_name};
use pleochroma_editor::guide::Goal;
use slint::ComponentHandle;
use std::time::Duration;

impl Film<'_> {
    /// Lets the guide move on from step `n` by itself (the "Done" moment); where it stays and
    /// the Next button is the way on, presses it.
    pub(crate) fn advance_step(&mut self, n: usize) -> Result<(), String> {
        self.film_completed_step_result(n)?;
        self.film_dismiss_anchor_explainer()?;
        self.ui.global::<GuideModel>().set_presentation_hold(false);
        let result = self.advance_released_step(n);
        self.ui.global::<GuideModel>().set_presentation_hold(true);
        result
    }

    fn advance_released_step(&mut self, n: usize) -> Result<(), String> {
        let mut waited = Duration::ZERO;
        while waited < pacing::ADVANCE_LIMIT {
            if !snap(self.ui).at(n) {
                return Ok(());
            }
            self.hold(pacing::WAIT_STEP)?;
            waited += pacing::WAIT_STEP;
        }
        let s = snap(self.ui);
        if !s.at(n) {
            Ok(())
        } else if s.manual {
            self.press_next()
        } else {
            Err("the step is done but the guide did not move on".to_owned())
        }
    }

    /// A step with no recipe: what it asks for is done by the routes of the shared table, one
    /// for each thing it waits for; a wait without a route abandons the video.
    pub(super) fn without_recipe(
        &mut self,
        n: usize,
        goal: Option<&Goal>,
        label: &str,
    ) -> Result<(), String> {
        let Some(goal) = goal else {
            return Err(format!("{label}: no goal information"));
        };
        self.film_waits(n, goal)
            .map_err(|why| format!("{label}: {why}"))?;
        if !self.wait_done(n, pacing::STEP_TIMEOUT.min(Duration::from_secs(5)))? {
            return Err(format!(
                "{label}: the goal was not met after the step's route; waiting={:?}",
                self.ui.global::<GuideModel>().get_current().waiting
            ));
        }
        self.advance_step(n)
    }

    /// Films the route of `goal`, or of each of its parts, until step `n` is done.
    fn film_waits(&mut self, n: usize, goal: &Goal) -> Result<(), String> {
        match goal {
            Goal::Manual => Ok(()),
            Goal::All(parts) | Goal::Any(parts) => {
                for part in parts {
                    let now = snap(self.ui);
                    if !now.at(n) || now.done {
                        break;
                    }
                    self.film_waits(n, part)?;
                }
                Ok(())
            }
            Goal::Event(name) => self.drive_event(n, name),
            other => self.film_goal(n, goal_name(other)),
        }
    }

    /// Waits in real time, filmed as a time-lapse, until step `n` is done or left; whether it
    /// was.
    pub(crate) fn wait_done(&mut self, n: usize, limit: Duration) -> Result<bool, String> {
        let ui = self.ui;
        self.rec.wait_while_recording(limit, || {
            let s = snap(ui);
            !s.at(n) || s.done
        })
    }

    /// After step `n` was finished: the guide is at step `n + 1`, or closed after the last step.
    pub(super) fn verify_advanced(&mut self, n: usize, total: usize) -> Result<(), String> {
        let ui = self.ui;
        let advanced = self
            .rec
            .wait_while_recording(pacing::ADVANCE_TIMEOUT, || {
                let s = snap(ui);
                if n + 1 < total { s.at(n + 1) } else { !s.open }
            })?;
        if advanced {
            return Ok(());
        }
        let s = snap(self.ui);
        Err(format!(
            "after step {} the guide shows open={} step_index={}; {}",
            n + 1,
            s.open,
            s.index,
            self.guide_state_line()
        ))
    }
}
