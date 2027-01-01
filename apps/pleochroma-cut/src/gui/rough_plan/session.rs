//! UI-thread session state for the rough planner window: the model history from the editor
//! crate beside the window's own state.

use super::{
    axis::AxisState,
    counts::CountWatch,
    mesh_task::MeshJobs,
    run::{RunState, Screen},
    saved::SavedState,
    settle::FieldTexts,
    shape_worker::Measured,
    view::ViewState,
};
use crate::gui::background::Question;
use pleochroma::geometry::stone_metrics::SolidMesh;
use pleochroma_editor::rough_planner::{
    base::ImpossibleModel,
    history::{HistoryEffect, ModelHistory},
    inputs::MaterialChoice,
};
use std::{
    collections::BTreeMap,
    sync::{Arc, atomic::AtomicBool},
};

/// The message shown when the active library is a remote one.
pub const REMOTE_MESSAGE: &str = "Switch to the local library to plan a rough.";

/// What the callbacks share on the UI thread (they all run there).
#[derive(Default)]
pub(super) struct Session {
    /// The model, its settings and its undo and redo history.
    pub(super) history: ModelHistory,
    /// The materials behind `RoughPlanModel.materials`, index for index.
    pub(super) choices: Vec<MaterialChoice>,
    /// The library's materials that arrived while a plan ran; taken in when it ends.
    pub(super) waiting_choices: Option<Vec<MaterialChoice>>,
    /// The running plan's cancel flag, if a plan was ever started.
    pub(super) cancel: Option<Arc<AtomicBool>>,
    /// The harness action of the running plan, under the same ownership as its cancel flag.
    #[cfg(feature = "ui-harness")]
    pub(super) plan_action: Option<u64>,
    /// Asked anew for every count query; a slower, older one sees it and drops its answer.
    pub(super) count_question: Question,
    /// The designs excluded from the planner, as last read from the library; the "Excluded
    /// Designs" list mirrors it.
    pub(super) excluded: BTreeMap<i64, String>,
    /// The latest shape worker mesh, in the centred frame (bounding-box centre at the
    /// origin, mm).
    pub(super) model_mesh: Option<Arc<SolidMesh>>,
    /// The inclusion shells of the latest shape worker mesh, in the same frame (empty
    /// without inclusions): the view draws them as their own see-through layer.
    pub(super) model_inclusions: Arc<SolidMesh>,
    /// The latest shape worker measurement, with the request it answers.
    pub(super) model_measure: Option<Measured>,
    /// The last model the shape worker could make no solid of.
    pub(super) impossible: Option<ImpossibleModel>,
    /// What the window last wrote into the fields of the axis and the rules, and the Reasons
    /// being typed.
    pub(super) texts: FieldTexts,
    /// Fit to Weight was pressed before the model's measurement arrived: it runs when the
    /// measurement of the current model is applied.
    pub(super) fit_pending: bool,
    /// The carat text the window last wrote into the carat field itself (the model's own
    /// weight for the picked material). While the field still holds it, nobody has typed
    /// a weighed carat over it.
    pub(super) carat_shown: Option<String>,
    /// Current refusal for each cut field (row, field number) whose text cannot apply.
    pub(super) bad_fields: BTreeMap<(usize, i32), String>,
    /// The azimuth typed for a face cut, by cut index. A vertical face cannot tell its
    /// azimuth, so the window keeps the typed one to show it and to turn back to when
    /// the elevation leaves the pole. Cleared whenever the rows are rebuilt from the
    /// model (undo, redo, load, adding or removing a cut), which may renumber the cuts.
    pub(super) face_azimuths: BTreeMap<usize, f64>,
    /// Which library filter the design counts in the window were asked for, and whether
    /// they have to be asked for again.
    pub(super) count_watch: CountWatch,
    /// The view's state.
    pub(super) view: ViewState,
    /// The plan run's state.
    pub(super) run: RunState,
    /// The Crystal Axis state of the window that is not undoable (the pick under way, the stone
    /// turned by hand, the materials looked up).
    pub(super) axis: AxisState,
    /// The saved plans' state.
    pub(super) saved: SavedState,
    /// The background mesh job (an OBJ import or a mesh scaling) the window waits for.
    pub(super) mesh_jobs: MeshJobs,
    /// The Reasons of the stones a running plan keeps (the locked stones of the selected result),
    /// in order: the results it publishes hand them back to the same stones.
    pub(super) kept_reasons: Vec<String>,
}

impl Session {
    /// The first current field refusal for a row in display order.
    pub(super) fn cut_field_error(&self, row: usize) -> Option<&str> {
        self.bad_fields
            .range((row, i32::MIN)..=(row, i32::MAX))
            .next()
            .map(|(_, reason)| reason.as_str())
    }

    /// An open must still be the current request when its rows are ready to publish.
    pub(super) const fn retire_open(&mut self) {
        self.saved.open_seq += 1;
    }

    pub(super) const fn result_content_edited(&mut self) {
        self.retire_open();
        self.run.edit_revision();
    }

    /// The library's materials arrived. Returns the list to show now; while a plan runs it is
    /// kept, because the window must keep showing what is being planned.
    pub(super) fn materials_arrived(
        &mut self,
        running: bool,
        choices: Vec<MaterialChoice>,
    ) -> Option<Vec<MaterialChoice>> {
        // Whatever waited before is out of date.
        self.waiting_choices = None;
        if choices == self.choices {
            return None;
        }
        if running {
            self.waiting_choices = Some(choices);
            return None;
        }
        Some(choices)
    }

    /// The run ended: the list that waited for it, if any.
    pub(super) const fn take_waiting_choices(&mut self) -> Option<Vec<MaterialChoice>> {
        self.waiting_choices.take()
    }

    /// Put aside the current results and retire asynchronous work that could replace them. The
    /// whole list goes aside, with its base and what its rows were worked out with, so nothing can
    /// be refreshed until the run ends.
    pub(super) fn begin_result_run(&mut self, screen: Screen) {
        self.retire_open();
        self.axis.reset_edit();
        // The stones the Reasons were typed for are gone.
        self.texts.reasons.clear();
        self.run.begin_run(screen);
    }

    /// Applies the result effect the model history recorded: an edit that only changed the
    /// model retires an open in flight, and a settings or layout edit marks the results' content
    /// edited as well.
    pub(super) fn after_history(&mut self) {
        match self.history.take_effect() {
            HistoryEffect::None => {}
            HistoryEffect::OpenRetired => self.retire_open(),
            HistoryEffect::ResultsEdited => {
                self.lay_committed_layouts();
                self.axis.stone_notes.forget_outcomes();
                self.result_content_edited();
            }
        }
    }

    /// Every shown layout is the one the history holds: the changed one, else the planned one.
    fn lay_committed_layouts(&mut self) {
        let plan = &mut self.run.shown;
        for (index, shown) in plan.layouts.iter_mut().enumerate() {
            let edited = u32::try_from(index)
                .ok()
                .and_then(|key| self.history.edits.get(&key));
            if let Some(committed) = edited.or_else(|| plan.base.get(index))
                && shown != committed
            {
                shown.clone_from(committed);
            }
        }
    }

    /// Clears the window's view state that belonged to the replaced model: the cut fields that held invalid text and the typed azimuths, whose cut
    /// numbers the new model may renumber.
    pub(super) fn reset_model_view(&mut self) {
        self.bad_fields.clear();
        self.face_azimuths.clear();
    }
}

#[cfg(test)]
mod materials_tests {
    use super::*;

    fn list(names: &[&str]) -> Vec<MaterialChoice> {
        names
            .iter()
            .map(|name| MaterialChoice {
                name: (*name).to_string(),
                specific_gravity: 3.0,
            })
            .collect()
    }

    fn quartz_session() -> Session {
        Session {
            choices: list(&["Quartz"]),
            ..Session::default()
        }
    }

    #[test]
    fn materials_that_arrive_during_a_run_wait_for_its_end() {
        let a = list(&["Quartz", "Mine"]);
        let b = list(&["Quartz", "Other"]);

        let mut session = quartz_session();
        assert_eq!(session.materials_arrived(true, a.clone()), None);
        assert_eq!(session.choices, list(&["Quartz"]));
        assert_eq!(session.take_waiting_choices(), Some(a.clone()));
        assert_eq!(session.take_waiting_choices(), None);

        assert_eq!(session.materials_arrived(true, a.clone()), None);
        assert_eq!(session.materials_arrived(true, b.clone()), None);
        assert_eq!(session.take_waiting_choices(), Some(b));

        // A list equal to the shown one also drops the older waiting one.
        assert_eq!(session.materials_arrived(true, a.clone()), None);
        assert_eq!(session.materials_arrived(true, list(&["Quartz"])), None);
        assert_eq!(session.take_waiting_choices(), None);

        assert_eq!(session.materials_arrived(false, a.clone()), Some(a));
        assert_eq!(session.take_waiting_choices(), None);
        assert_eq!(session.materials_arrived(false, list(&["Quartz"])), None);
    }
}

#[cfg(test)]
mod results_history_tests {
    use super::*;
    use crate::gui::rough_plan::saved::fixtures::{plain_block, sample_layout};
    use pleochroma_cut_core::rough_plan::orientation::StoneChoice;
    use pleochroma_editor::rough_planner::axis::notes::StoneKey;

    #[test]
    fn every_stone_choice_marks_a_loaded_result_dirty_and_retires_an_open() {
        let mut session = Session::default();
        for choice in [
            StoneChoice {
                pose: 2,
                ..StoneChoice::default()
            },
            StoneChoice {
                locked: true,
                ..StoneChoice::default()
            },
            StoneChoice {
                reason: "Keep it".into(),
                ..StoneChoice::default()
            },
        ] {
            session.run.shown.layouts = vec![sample_layout()];
            session.run.publish_revision(true, 1);
            let earlier_open = session.saved.open_seq;
            let earlier_save = session.run.revision;
            assert!(
                session
                    .history
                    .edit_overrides(|rules| rules.set_stone_choice(0, 0, choice))
            );
            session.after_history();
            assert!(session.run.results_unsaved);
            assert!(!session.run.checkpoint(earlier_save));
            assert_ne!(session.saved.open_seq, earlier_open);
        }
    }

    #[test]
    fn an_open_started_before_a_run_stays_retired_after_the_run_finishes() {
        let mut session = Session::default();
        session.retire_open();
        let slow_open = session.saved.open_seq;
        session.begin_result_run(Screen::default());
        let published = sample_layout();
        session.run.shown.layouts = vec![published.clone()];
        session.run.publish_revision(false, 1);
        assert_ne!(session.saved.open_seq, slow_open);
        assert_eq!(session.run.shown.layouts, vec![published]);
        assert!(session.run.results_unsaved);
    }

    #[test]
    fn a_new_run_forgets_the_reasons_being_typed() {
        let mut session = Session::default();
        session
            .texts
            .reasons
            .type_into(StoneKey { result: 0, stone: 0 }, "x");
        session.texts.fields.axis[0].accept("10");
        let axis = session.texts.fields.axis.clone();
        session.begin_result_run(Screen::default());
        assert_eq!(session.texts.reasons.take(), [] as [(StoneKey, String); 0]);
        assert_eq!(session.texts.fields.axis, axis);
    }

    #[test]
    fn an_undo_forgets_how_a_refit_ended_and_keeps_a_running_note() {
        let key = |stone| StoneKey { result: 0, stone };
        let mut session = Session::default();
        session.axis.stone_notes.tell(key(0), "x", 1);
        session.axis.stone_notes.start(key(1), "y");
        assert!(session.history.edit_overrides(|rules| rules.set_stone_choice(
            0,
            0,
            StoneChoice {
                locked: true,
                ..StoneChoice::default()
            },
        )));
        session.after_history();
        assert!(session.axis.stone_notes.of(key(0)).is_none());
        assert!(session.axis.stone_notes.is_working(key(1)));

        session.axis.stone_notes.tell(key(0), "x", 1);
        session.history.model = plain_block();
        session.history.commit();
        session.after_history();
        assert!(session.axis.stone_notes.of(key(0)).is_some());
    }

    #[test]
    fn loading_a_result_scrubs_previous_layout_edits_from_undo_and_redo() {
        let mut session = Session::default();
        let original = sample_layout();
        let choice_a = StoneChoice {
            pose: 1,
            locked: true,
            ..StoneChoice::default()
        };
        session.history.edit_stones(|rules, edits| {
            rules.set_stone_choice(0, 0, choice_a);
            edits.insert(0, original);
        });
        session.after_history();
        assert!(session.history.undo_step());
        session.after_history();
        let choices_b = BTreeMap::from([(
            (0, 0),
            StoneChoice {
                pose: 2,
                reason: "B".into(),
                ..StoneChoice::default()
            },
        )]);
        session.history.reset_stone_choices(&choices_b);
        assert!(session.history.redo_step());
        session.after_history();
        assert_eq!(session.history.overrides.stones, choices_b);
        assert!(session.history.edits.is_empty());
        assert!(session.history.undo_step());
        session.after_history();
        assert_eq!(session.history.overrides.stones, choices_b);
        assert!(session.history.edits.is_empty());
    }
}
