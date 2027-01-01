//! The color stored with the saved plan: what was read of it, what the window takes from it and
//! where the offer to read it stands.

use super::{ShownFit, State};
use crate::gui::rough_colour::wizard::{
    fitwork::FitOutput,
    steps::{self, Step},
    work::PreparedView,
};
use pleochroma::optics::zoning::ZonedAbsorption;
use pleochroma_cut_core::rough_plan::{colour_fit::solve::ColourFit, photometry::ResampledImage};
use pleochroma_vault::model::zoning::ColourRevision;
use std::{fmt::Write as _, sync::Arc};

/// The stored color of a saved plan, read from the vault on a worker thread.
#[derive(Debug, Clone)]
pub struct RestoredColour {
    /// The stored zones (rough frame, mm).
    pub zoned: ZonedAbsorption,
    /// The stored fit report, `None` when it could not be read (see `problems`).
    pub fit: Option<ColourFit>,
    /// The cached working-resolution photos `(rig view, image)`.
    pub views: Vec<(u32, ResampledImage)>,
    /// Sentences about stored parts that could not be used.
    pub problems: Vec<String>,
    /// What the plan held when this was read.
    pub revision: ColourRevision,
}

/// The stored color and photos this window loaded or wrote last: Accept replaces only these.
#[derive(Debug, Clone)]
pub struct LoadedColour {
    /// What the plan held then.
    pub revision: ColourRevision,
    /// The planner saved the plan since: its plan row differs, the color and the photos were
    /// carried over.
    pub plan_saved: bool,
}

/// What [`State::adopt_restored`] did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RestoreSummary {
    /// The names of the views now showing their cached photo.
    pub views: Vec<String>,
    /// Whether the stored fit is in the window.
    pub fit: bool,
    /// Parts of the stored color that could not be used.
    pub problems: Vec<String>,
}

impl RestoreSummary {
    /// The status sentence for the window: what came back and from where.
    #[must_use]
    pub fn sentence(&self) -> String {
        let mut text = String::from("Restored the rough color stored with this plan");
        match self.views.as_slice() {
            [] => text.push_str(" (no cached photos)."),
            [view] => {
                let _ = write!(
                    text,
                    ". {view} comes from the cached photo of the plan, not from your original file; load the original and prepare again to change it."
                );
            }
            views => {
                let _ = write!(
                    text,
                    ". {} come from the cached photos of the plan, not from your original files; load the originals and prepare again to change them.",
                    views.join(", ")
                );
            }
        }
        if self.fit {
            text.push_str(" The fit report and the zones are shown; the render is not stored, so run the fit again to compare it with the photos.");
        }
        for problem in &self.problems {
            text.push(' ');
            text.push_str(problem);
        }
        text
    }
}

/// Where the offer of the color stored with the shown plan stands.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum StoredOffer {
    /// Not read yet: it is read when the window is free.
    #[default]
    Due,
    /// Read, or not needed: this window has work of its own.
    Settled,
    /// Not in the window; "Reload Stored Color" reads it.
    OnRequest,
}

impl State {
    /// Puts the stored color of a saved plan into the window: the cached working-resolution
    /// photos become prepared views (a view that already has its original prepared keeps it), the
    /// zones become the geometry and a stored fit report becomes the fit, shown in the Compare
    /// step. Nothing already worked on is replaced: the zones and the fit are taken only into an
    /// empty window.
    pub fn adopt_restored(&mut self, restored: RestoredColour) -> RestoreSummary {
        self.loaded_colour = Some(LoadedColour {
            revision: restored.revision,
            plan_saved: false,
        });
        self.colour_conflict = false;
        let mut summary = RestoreSummary {
            problems: restored.problems,
            ..RestoreSummary::default()
        };
        let places = self.prepared.len();
        for (view, image) in restored.views {
            let index = usize::try_from(view).unwrap_or(usize::MAX);
            let name = self.view_name(index);
            match self.prepared.get_mut(index) {
                Some(slot) if slot.is_none() => {
                    *slot = Some(Arc::new(PreparedView::from_cache(index, &name, image)));
                    summary.views.push(name);
                }
                Some(_) => {}
                None => summary.problems.push(format!(
                    "The cached photo of view {} has no place in this rig ({places} views).",
                    index.saturating_add(1)
                )),
            }
        }
        if self.fit.is_none() && self.geometry.is_none() {
            self.forget_zones();
            self.geometry = Some(restored.zoned.clone());
            self.forget_compare();
            if let Some(fit) = restored.fit {
                self.show_fit(ShownFit {
                    output: Arc::new(FitOutput::from_stored(restored.zoned, fit)),
                    accepted: true,
                });
                self.step = Step::Compare;
                summary.fit = true;
            }
        }
        summary
    }

    /// The saved plan whose stored color is to be read now.
    ///
    /// `None` without a saved plan, while a step runs, or when the offer is not due. A window that
    /// holds a fit or a prepared view has work of its own: the offer is then settled.
    pub fn restore_due(&mut self) -> Option<i64> {
        let plan_id = self.context.as_ref().and_then(|c| c.plan_id)?;
        if self.job.is_some() || self.stored_offer != StoredOffer::Due {
            return None;
        }
        if self.fit.is_some() || self.prepared.iter().any(Option::is_some) {
            self.stored_offer = StoredOffer::Settled;
            return None;
        }
        Some(plan_id)
    }

    /// Whether "Reload Stored Color" is offered.
    #[must_use]
    pub fn reload_offered(&self) -> bool {
        self.colour_conflict || self.stored_offer == StoredOffer::OnRequest
    }

    /// The saved plan a reload reads, when it is offered and the window is free.
    #[must_use]
    pub fn reload_due(&self) -> Option<i64> {
        if !self.reload_offered() || self.job.is_some() {
            return None;
        }
        self.context.as_ref()?.plan_id
    }

    /// Takes the answer of a reload. Only a color that arrived replaces what the window holds.
    ///
    /// # Errors
    ///
    /// The sentence of the read that failed; nothing is dropped then.
    pub fn take_reload(
        &mut self,
        answer: Result<Option<RestoredColour>, String>,
    ) -> Result<Option<RestoreSummary>, String> {
        match answer {
            Ok(Some(restored)) => {
                self.forget_for_reload();
                let summary = self.adopt_restored(restored);
                self.stored_offer = StoredOffer::Settled;
                let settled = steps::settle(self.step, &self.facts());
                self.step = settled;
                Ok(Some(summary))
            }
            Ok(None) => {
                self.forget_loaded_colour();
                self.stored_offer = StoredOffer::Settled;
                Ok(None)
            }
            Err(message) => {
                self.stored_offer = StoredOffer::OnRequest;
                Err(message)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::rough_colour::wizard::{
        state::Job,
        test_fixtures::{context, fitted_state, image, one_zone, ready_state, two_view_rig},
    };
    use std::sync::{Arc, atomic::AtomicBool};

    fn busy(state: &mut State) {
        state.job = Some(Job {
            ticket: 1,
            cancel: Arc::new(AtomicBool::new(false)),
            epoch: state.input_epoch,
        });
    }

    fn on_plan(mut state: State, plan_id: Option<i64>) -> State {
        state.context = Some(context(1, plan_id));
        state
    }

    fn color(fit: bool) -> RestoredColour {
        RestoredColour {
            zoned: one_zone(),
            fit: fit.then(crate::gui::rough_colour::wizard::compare::fixtures::sample_fit),
            views: vec![(0, image(4, 3))],
            problems: Vec::new(),
            revision: ColourRevision::default(),
        }
    }

    /// A loaded color whose plan was saved since.
    fn saved_since() -> LoadedColour {
        LoadedColour {
            revision: ColourRevision::default(),
            plan_saved: true,
        }
    }

    #[test]
    fn the_loaded_color_starts_unsaved() {
        let unsaved = |state: &State| {
            state
                .loaded_colour
                .as_ref()
                .is_some_and(|loaded| !loaded.plan_saved)
        };
        let mut state = on_plan(State::new(), Some(7));
        state.loaded_colour = Some(saved_since());
        state.adopt_restored(color(false));
        assert!(unsaved(&state));

        state.loaded_colour = Some(saved_since());
        state.note_stored(7, ColourRevision::default());
        assert!(unsaved(&state));
    }

    #[test]
    fn a_restore_that_did_not_deliver_stays_offered() {
        let mut state = on_plan(State::new(), Some(7));
        assert_eq!(state.restore_due(), Some(7));
        assert_eq!(state.restore_due(), Some(7));
        assert_eq!(state.stored_offer, StoredOffer::Due);

        busy(&mut state);
        assert_eq!(state.restore_due(), None);
        assert_eq!(state.stored_offer, StoredOffer::Due);
        state.job = None;
        assert_eq!(state.restore_due(), Some(7));

        state.stored_offer = StoredOffer::OnRequest;
        assert_eq!(state.restore_due(), None);
        assert!(state.reload_offered());

        state.stored_offer = StoredOffer::Settled;
        assert_eq!(state.restore_due(), None);
        assert!(!state.reload_offered());
        state.colour_conflict = true;
        assert!(state.reload_offered());

        state.adopt_plan_id(&context(1, Some(8)));
        assert_eq!(state.restore_due(), Some(8));

        let mut unsaved = on_plan(State::new(), None);
        assert_eq!(unsaved.restore_due(), None);
        assert_eq!(unsaved.stored_offer, StoredOffer::Due);

        for worked_on in [ready_state(), fitted_state()] {
            let mut state = on_plan(worked_on, Some(7));
            assert_eq!(state.restore_due(), None);
            assert_eq!(state.stored_offer, StoredOffer::Settled);
        }
    }

    #[test]
    fn a_reload_needs_an_offer_a_plan_and_an_idle_window() {
        let mut state = on_plan(State::new(), Some(7));
        state.stored_offer = StoredOffer::OnRequest;
        assert_eq!(state.reload_due(), Some(7));
        busy(&mut state);
        assert_eq!(state.reload_due(), None);
        state.job = None;
        state.context = Some(context(1, None));
        assert_eq!(state.reload_due(), None);
        state.context = Some(context(1, Some(7)));
        state.stored_offer = StoredOffer::Settled;
        assert_eq!(state.reload_due(), None);
        state.colour_conflict = true;
        assert_eq!(state.reload_due(), Some(7));
    }

    #[test]
    fn a_rig_change_offers_the_stored_color_again() {
        let with_two_rigs = || {
            let mut state = on_plan(State::new(), Some(7));
            let mut cube = two_view_rig();
            cube.name = "Cube".to_owned();
            state.rigs = vec![two_view_rig(), cube];
            state.rig_index = Some(0);
            state.sync_views();
            state
        };
        let mut state = with_two_rigs();
        state.adopt_restored(color(true));
        state.stored_offer = StoredOffer::Settled;
        state.pick_rig("Cube");
        assert!(state.reload_offered());
        assert_eq!(state.restore_due(), None);

        let mut untouched = with_two_rigs();
        untouched.pick_rig("Cube");
        assert_eq!(untouched.stored_offer, StoredOffer::Due);

        state.note_stored(7, ColourRevision::default());
        assert_eq!(state.stored_offer, StoredOffer::Settled);
        assert!(!state.reload_offered());
    }

    #[test]
    fn a_failed_reload_keeps_the_work_of_the_window() {
        let worked_on = || {
            let mut state = on_plan(fitted_state(), Some(7));
            state.geometry = Some(one_zone());
            state.colour_conflict = true;
            state.loaded_colour = Some(saved_since());
            state
        };
        let kept = |state: &State| {
            state.fit.is_some()
                && state.geometry.as_ref().map(|g| g.zones.len()) == Some(1)
                && state.prepared[0].is_some()
        };

        let mut state = worked_on();
        assert_eq!(state.take_reload(Err("x".to_owned())), Err("x".to_owned()));
        assert!(kept(&state) && state.colour_conflict);
        assert_eq!(state.stored_offer, StoredOffer::OnRequest);

        let mut state = worked_on();
        assert_eq!(state.take_reload(Ok(None)), Ok(None));
        assert!(kept(&state) && !state.colour_conflict);
        assert!(state.loaded_colour.is_none());
        assert_eq!(state.stored_offer, StoredOffer::Settled);

        let mut two_zones = one_zone();
        two_zones.zones.push(two_zones.zones[0].clone());
        let arrived = RestoredColour {
            zoned: two_zones,
            views: vec![(1, image(4, 3))],
            ..color(false)
        };
        let mut state = worked_on();
        let summary = state
            .take_reload(Ok(Some(arrived)))
            .expect("read")
            .expect("a color");
        assert_eq!(summary.views, ["View 2"]);
        assert_eq!(state.geometry.as_ref().map(|g| g.zones.len()), Some(2));
        assert!(state.fit.is_none() && state.prepared[0].is_none());
        assert!(
            state.prepared[1]
                .as_ref()
                .is_some_and(|view| view.is_cached())
        );
        assert!(!state.colour_conflict);
        assert_eq!(state.stored_offer, StoredOffer::Settled);
    }
}
