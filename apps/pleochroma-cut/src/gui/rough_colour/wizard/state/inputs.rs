//! What the wizard takes from the planner and the Locate window.

use super::{
    super::{context::AlignmentSnapshot, steps},
    PlannerContext, State, StoredOffer,
};
use crate::gui::rough_colour::accept_guard::accept_refusal;
use pleochroma_cut_core::rough_plan::{locate::RigProfile, shape::hull};

/// What the rig editor and the Locate window hold now.
#[derive(Debug, Clone)]
pub struct LocateFacts {
    /// The stored rigs.
    pub rigs: Vec<RigProfile>,
    /// The alignment of the Locate window.
    pub alignment: Option<AlignmentSnapshot>,
}

/// What [`State::offer_locate`] did with a change of the rigs or the alignment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LocateOffer {
    /// Nothing the window made is touched.
    Unchanged,
    /// The change was taken at once.
    Taken,
    /// Taking it would lose work that is stored nowhere: the cutter is asked.
    Ask,
}

/// What taking the planner's saved-plan facts did ([`State::adopt_plan_id`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlanSync {
    /// Nothing differed, or the planner holds another rough.
    Unchanged,
    /// A plan id or name was taken; nothing was lost.
    Adopted,
    /// Another plan (or none) is shown for the same rough: the earlier plan's work was forgotten.
    Replaced,
}

/// Whether the planner's `(mesh id, plan id)` `after` is another binding than `before`.
///
/// That is, in a way that makes work done for `before` unusable: another rough, or another plan
/// (or no plan) than a plan that was known. A plan id appearing (`None` to `Some`) is the plan being saved, not a
/// replacement.
#[must_use]
pub fn plan_binding_replaced(
    before: Option<(u64, Option<i64>)>,
    after: Option<(u64, Option<i64>)>,
) -> bool {
    match (before, after) {
        (Some((before_mesh, before_plan)), Some((after_mesh, after_plan))) => {
            before_mesh != after_mesh || (before_plan.is_some() && before_plan != after_plan)
        }
        (None, None) => false,
        _ => true,
    }
}

impl State {
    /// Why the fit of this window must not be stored for the plan the planner shows (`live`),
    /// or `None`.
    #[must_use]
    pub fn accept_mismatch(&self, live: Option<&PlannerContext>) -> Option<&'static str> {
        let identity = |context: &PlannerContext| (context.mesh_id, context.plan_id);
        accept_refusal(self.context.as_ref().map(identity), live.map(identity))
    }

    /// Whether a change of the rig or the alignment would lose work that is stored nowhere: a fit
    /// that is not accepted, or brush marks that no accepted fit covers.
    #[must_use]
    pub fn rig_work_at_risk(&self) -> bool {
        if self.fit.is_some() {
            !self.fit_accepted()
        } else {
            self.has_brush_marks()
        }
    }

    /// The index in `facts.rigs` of the profile that is picked afterwards: the one with the name
    /// of the present rig, else the one the alignment names, else the first.
    fn picked_in(&self, facts: &LocateFacts) -> Option<usize> {
        let position = crate::locate_io::rig_store::position;
        self.rig()
            .and_then(|rig| position(&facts.rigs, &rig.name))
            .or_else(|| {
                let alignment = facts.alignment.as_ref()?;
                position(&facts.rigs, &alignment.rig_name)
            })
            .or_else(|| (!facts.rigs.is_empty()).then_some(0))
    }

    /// Offers a change of the rigs or the alignment. Work made with the present alignment stays
    /// while the Locate window has none, or one for another rough; a change that would lose work
    /// stored nowhere is not taken.
    pub fn offer_locate(&mut self, facts: &LocateFacts) -> LocateOffer {
        let index = self.picked_in(facts);
        if index.and_then(|i| facts.rigs.get(i)) == self.rig() {
            let has_work = self
                .prepared
                .iter()
                .flatten()
                .any(|view| !view.is_cached())
                || self.fit_output().is_some_and(|fit| fit.has_render());
            let none_for_this_rough = facts.alignment.as_ref().is_none_or(|alignment| {
                self.context.as_ref().is_none_or(|context| {
                    !alignment
                        .scan
                        .same_surface(hull::scan_of(context.mesh_id))
                })
            });
            if has_work && none_for_this_rough {
                self.rigs.clone_from(&facts.rigs);
                self.rig_index = index;
                return LocateOffer::Unchanged;
            }
            let equal = match (&self.alignment, &facts.alignment) {
                (None, None) => true,
                (Some(a), Some(b)) => {
                    a.rig_name == b.rig_name && a.scan == b.scan && a.transform == b.transform
                }
                _ => false,
            };
            if equal {
                self.rigs.clone_from(&facts.rigs);
                self.rig_index = index;
                self.alignment.clone_from(&facts.alignment);
                return LocateOffer::Unchanged;
            }
        }
        if self.rig_work_at_risk() {
            return LocateOffer::Ask;
        }
        self.take_locate(facts.clone());
        LocateOffer::Taken
    }

    /// Takes the rigs and the alignment: what was made with the earlier ones goes.
    pub fn take_locate(&mut self, facts: LocateFacts) {
        self.rig_index = self.picked_in(&facts);
        self.rigs = facts.rigs;
        self.alignment = facts.alignment;
        self.sync_views();
        self.forget_computed();
        self.step = steps::settle(self.step, &self.facts());
    }

    /// Picks the rig `name`: what was made with the earlier rig goes. A name that is not in the
    /// list changes nothing.
    pub fn pick_rig(&mut self, name: &str) {
        let Some(index) = crate::locate_io::rig_store::position(&self.rigs, name) else {
            return;
        };
        self.rig_index = Some(index);
        self.forget_computed();
        self.sync_views();
        self.step = steps::settle(self.step, &self.facts());
    }

    /// Takes the saved-plan facts of the planner's live context: the plan was saved while the
    /// window was open (Accept needs the id), or saved under another name. Only for the same
    /// rough (`mesh_id`); another rough is handled by
    /// [`refresh_from_planner`](super::super::actions::refresh_from_planner). Returns whether
    /// anything changed.
    ///
    /// A plan id may appear (`None` to `Some`: the plan was saved while the window was open) or
    /// the name may change without losing anything. A different plan, or no plan, for the same
    /// rough ([`plan_binding_replaced`]) is another plan's data: the fit, the prepared views, the
    /// zones and the acceptance of the earlier plan are forgotten, so they can never be
    /// saved against the new plan.
    pub fn adopt_plan_id(&mut self, live: &PlannerContext) -> PlanSync {
        let Some(known) = self.context.as_mut() else {
            return PlanSync::Unchanged;
        };
        if known.mesh_id != live.mesh_id
            || (known.plan_id == live.plan_id && known.rough_name == live.rough_name)
        {
            return PlanSync::Unchanged;
        }
        let replaced = plan_binding_replaced(
            Some((known.mesh_id, known.plan_id)),
            Some((live.mesh_id, live.plan_id)),
        );
        known.plan_id = live.plan_id;
        known.rough_name.clone_from(&live.rough_name);
        if !replaced {
            return PlanSync::Adopted;
        }
        self.forget_computed();
        self.forget_zones();
        self.forget_loaded_colour();
        self.stored_offer = StoredOffer::Due;
        PlanSync::Replaced
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::rough_colour::wizard::{
        brush::BrushMode,
        steps::Step,
        test_fixtures::{context, cylinder_state, fitted_state, ready_state, two_view_rig},
    };
    use std::path::Path;

    #[test]
    fn a_fit_is_stored_only_for_the_plan_and_rough_it_was_made_for() {
        const CHANGED: &str =
            "The rough in the Rough Planner changed since the fit. Fit the new rough, then accept.";
        const OTHER_PLAN: &str = "The saved plan in the Rough Planner is not the plan this fit was made for. Open the wizard again.";
        const GONE: &str = "The Rough Planner no longer holds this rough. Open the wizard again.";
        type Pair = Option<(u64, Option<i64>)>;
        let rows: [(Pair, Pair, Option<&str>); 7] = [
            (Some((1, Some(7))), Some((1, Some(7))), None),
            (Some((1, Some(7))), Some((2, Some(7))), Some(CHANGED)),
            (Some((1, Some(7))), Some((1, Some(8))), Some(OTHER_PLAN)),
            (Some((1, Some(7))), Some((1, None)), Some(OTHER_PLAN)),
            (Some((1, Some(7))), None, Some(GONE)),
            (Some((1, None)), Some((1, Some(7))), None),
            (None, Some((1, Some(7))), None),
        ];
        for (fitted, live, expected) in rows {
            let mut state = State::new();
            state.context = fitted.map(|(mesh, plan)| context(mesh, plan));
            let live_context = live.map(|(mesh, plan)| context(mesh, plan));
            assert_eq!(
                state.accept_mismatch(live_context.as_ref()),
                expected,
                "{fitted:?} and {live:?}"
            );
        }
    }

    #[test]
    fn only_work_that_is_stored_nowhere_is_at_risk() {
        assert!(!State::new().rig_work_at_risk());
        let mut state = ready_state();
        assert!(!state.rig_work_at_risk(), "prepared photos alone");
        let view = state.prepared[0]
            .as_mut()
            .map(std::sync::Arc::make_mut)
            .expect("view 0");
        assert!(view.paint([1.5, 1.5], 1.0, BrushMode::Exclude) > 0);
        assert!(state.rig_work_at_risk(), "a brush mark");
        state.fit = fitted_state().fit;
        state.mark_accepted();
        assert!(!state.rig_work_at_risk(), "an accepted fit covers the mark");
        let mut fitted = fitted_state();
        assert!(fitted.rig_work_at_risk(), "a fit that was not accepted");
        fitted.mark_accepted();
        assert!(!fitted.rig_work_at_risk());
        let zones = cylinder_state();
        assert!(!zones.rig_work_at_risk(), "zones survive a rig change");
        assert!(zones.unaccepted_edits());
    }

    #[test]
    fn picking_another_rig_drops_what_was_made_with_the_first() {
        let with_two_rigs = || {
            let mut state = ready_state();
            let mut second = two_view_rig();
            second.name = "Cube".to_owned();
            state.rigs.push(second);
            state.geometry = cylinder_state().geometry;
            state.files[0].stone = Some("a.png".into());
            state.step = Step::Fit;
            state.sync_views();
            state
        };
        let mut state = with_two_rigs();
        let epoch = state.input_epoch;
        state.pick_rig("Cube");
        assert_eq!(state.rig_index, Some(1));
        assert!(state.prepared.iter().all(Option::is_none));
        assert!(state.calibration.is_none() && state.fit.is_none());
        assert_eq!(state.geometry.as_ref().map(|g| g.zones.len()), Some(1));
        assert_eq!(state.files[0].stone.as_deref(), Some(Path::new("a.png")));
        assert!(state.input_epoch > epoch);
        assert_eq!(state.step, Step::Checklist, "the alignment names \"test\"");

        let mut state = with_two_rigs();
        let epoch = state.input_epoch;
        state.pick_rig("Gone");
        assert_eq!(state.rig_index, Some(0));
        assert_eq!(state.prepared.iter().flatten().count(), 2);
        assert_eq!(state.input_epoch, epoch);
    }

    fn rig_named(name: &str) -> RigProfile {
        RigProfile {
            name: name.into(),
            ..two_view_rig()
        }
    }

    fn same(state: &State) -> LocateFacts {
        LocateFacts {
            rigs: state.rigs.clone(),
            alignment: state.alignment.clone(),
        }
    }

    fn moved(state: &State) -> LocateFacts {
        let mut facts = same(state);
        if let Some(alignment) = facts.alignment.as_mut() {
            alignment.transform.translation = [1.0, 0.0, 0.0];
        }
        facts
    }

    fn marked() -> State {
        let mut state = ready_state();
        let view = state.prepared[0]
            .as_mut()
            .map(std::sync::Arc::make_mut)
            .expect("view 0");
        assert!(view.paint([1.5, 1.5], 1.0, BrushMode::Exclude) > 0);
        state
    }

    fn without_alignment(state: &State) -> LocateFacts {
        LocateFacts {
            alignment: None,
            ..same(state)
        }
    }

    #[test]
    fn a_new_alignment_is_taken_and_never_drops_work_without_a_question() {
        let mut state = State::new();
        state.context = Some(context(1, None));
        let facts = LocateFacts {
            rigs: vec![two_view_rig()],
            alignment: None,
        };
        assert_eq!(state.offer_locate(&facts), LocateOffer::Taken);
        assert_eq!(state.rig_index, Some(0));
        assert!(!state.aligned());
        let epoch = state.input_epoch;
        assert_eq!(state.offer_locate(&facts), LocateOffer::Unchanged);
        assert_eq!(state.input_epoch, epoch);

        let mut empty = State::new();
        let nothing = LocateFacts {
            rigs: Vec::new(),
            alignment: None,
        };
        assert_eq!(empty.offer_locate(&nothing), LocateOffer::Unchanged);
        assert_eq!(empty.rig_index, None);

        let mut state = marked();
        let facts = moved(&state);
        assert_eq!(state.offer_locate(&facts), LocateOffer::Ask);
        assert_eq!(
            state.alignment.as_ref().map(|a| a.transform.translation),
            Some([0.0; 3])
        );
        assert_eq!(state.rigs.len(), 1);
        assert!(state.prepared[0].is_some());

        let mut state = ready_state();
        let facts = moved(&state);
        assert_eq!(state.offer_locate(&facts), LocateOffer::Taken);
        assert_eq!(
            state.alignment.as_ref().map(|a| a.transform.translation),
            Some([1.0, 0.0, 0.0])
        );
        assert!(state.prepared.iter().all(Option::is_none));

        let mut state = ready_state();
        let facts = without_alignment(&state);
        assert_eq!(state.offer_locate(&facts), LocateOffer::Unchanged);
        assert!(state.aligned());

        let mut state = ready_state();
        let mut facts = same(&state);
        facts.alignment.as_mut().expect("aligned").scan = hull::scan_of(2);
        assert_eq!(state.offer_locate(&facts), LocateOffer::Unchanged);
        assert!(state.aligned());

        let mut state = ready_state();
        let mut facts = same(&state);
        facts.rigs[0].stone_n = 1.80;
        assert_eq!(state.offer_locate(&facts), LocateOffer::Taken);
        assert!((state.rigs[0].stone_n - 1.80).abs() < 1e-12);
        assert!(state.prepared.iter().all(Option::is_none));

        let mut state = ready_state();
        let mut facts = same(&state);
        facts.alignment.as_mut().expect("aligned").photos = vec![Some("b.png".into())];
        assert_eq!(state.offer_locate(&facts), LocateOffer::Unchanged);
        assert_eq!(
            state.alignment.as_ref().map(|a| a.photos.len()),
            Some(1)
        );
        assert!(state.prepared[0].is_some());
    }

    #[test]
    fn another_list_of_rigs_picks_the_alignments_rig_or_the_first() {
        let rigs_without_test = || vec![rig_named("A"), rig_named("B")];
        let mut state = ready_state();
        let mut facts = same(&state);
        facts.rigs = rigs_without_test();
        facts.alignment.as_mut().expect("aligned").rig_name = "B".to_owned();
        assert_eq!(state.offer_locate(&facts), LocateOffer::Taken);
        assert_eq!(state.rig_index, Some(1));

        let mut state = ready_state();
        let mut facts = without_alignment(&state);
        facts.rigs = rigs_without_test();
        assert_eq!(state.offer_locate(&facts), LocateOffer::Taken);
        assert_eq!(state.rig_index, Some(0));

        let mut state = ready_state();
        let mut facts = same(&state);
        facts.rigs = vec![rig_named("A"), two_view_rig()];
        assert_eq!(state.offer_locate(&facts), LocateOffer::Unchanged);
        assert_eq!(state.rig_index, Some(1));
        assert!(state.prepared[0].is_some());

        // A fit with its render keeps the alignment too.
        let mut state = ready_state();
        state.prepared.fill(None);
        state.fit = fitted_state().fit;
        state.mark_accepted();
        let facts = without_alignment(&state);
        assert_eq!(state.offer_locate(&facts), LocateOffer::Unchanged);
        assert!(state.aligned());
        assert!(state.fit.is_some());

        let mut state = ready_state();
        state.prepared.fill(None);
        let facts = without_alignment(&state);
        assert_eq!(state.offer_locate(&facts), LocateOffer::Taken);
        assert!(state.alignment.is_none());
    }
}
