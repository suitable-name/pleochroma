//! What the results on screen were planned from, kept on the UI thread.

use super::shown::{RowsBasis, ShownPlan};
use crate::{
    RoughPlanModel, RoughPlanResult,
    gui::{
        rough_colour::store::PoseChoices,
        rough_plan::{axis::layouts::effective_layout, host::Host, saved::open::OpenInstall},
    },
    local_time::WallClock,
};
use pleochroma_cut_core::rough_plan::{RoughLayout, orientation::PlanSettingsOverrides};
use pleochroma_editor::rough_planner::saved_texts::banner_text;
use slint::{ComponentHandle, Model};
use std::rc::Rc;

/// Where the results on screen came from.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(in crate::gui::rough_plan) enum ResultsSource {
    /// A plan just run in this window.
    #[default]
    Planned,
    /// A saved plan opened from the library.
    Loaded {
        /// The saved plan's id.
        plan_id: i64,
        /// Its name.
        name: String,
        /// When it was saved, in Unix seconds.
        created_at: i64,
    },
    /// The layouts of a saved plan whose stored copy is gone or holds other layouts now.
    Detached,
}

impl ResultsSource {
    /// Gives a loaded plan `id` the name it has now.
    fn rename(&mut self, id: i64, name: &str) {
        if let Self::Loaded {
            plan_id,
            name: shown,
            ..
        } = self
            && *plan_id == id
        {
            name.clone_into(shown);
        }
    }
}

/// What the window showed about the results when a run pushed them off the screen, so a
/// run that ends without results can put the same rows back. The texts and counts of the list
/// are in the state set aside with it.
#[derive(Default)]
pub(in crate::gui::rough_plan) struct Screen {
    /// The result rows themselves, copied so they survive the window's list being emptied.
    pub rows: Vec<RoughPlanResult>,
    /// The selected result row, `-1` for none.
    pub selected_result: i32,
    /// The selected design row of that result, `-1` for none.
    pub selected_group: i32,
    /// The result whose cut plan was open, `-1` for none.
    pub expanded_index: i32,
}

impl Screen {
    /// What `model` shows of the results right now.
    pub(in crate::gui::rough_plan) fn capture(model: &RoughPlanModel<'_>) -> Self {
        Self {
            rows: model.get_results().iter().collect(),
            selected_result: model.get_selected_result(),
            selected_group: model.get_selected_group(),
            expanded_index: model.get_expanded_index(),
        }
    }

    /// Shows this screen again.
    pub(in crate::gui::rough_plan) fn show(self, host: &Rc<Host>) {
        host.result_rows.set_vec(self.rows);
        let model = host.window.global::<RoughPlanModel>();
        model.set_selected_result(self.selected_result);
        model.set_expanded_index(self.expanded_index);
    }
}

/// The results a run that is still going pushed off the screen, kept whole until that run
/// publishes its own.
pub(in crate::gui::rough_plan) struct Replaced {
    /// The state behind the rows (its own `replaced` and `pending` are empty).
    state: RunState,
    /// The rows and the texts around them.
    screen: Screen,
}

/// Rows that were asked for and are not there yet.
pub(in crate::gui::rough_plan) enum Asked {
    /// The rows of a saved plan being opened, with the number of the opening.
    Opening {
        /// The number of the opening.
        seq: u64,
    },
    /// The rows of the list on screen, worked out with this.
    Refresh(RowsBasis),
}

/// A Plan request waiting for the answer to "replace the results that were not saved?".
pub(in crate::gui::rough_plan) type Proceed = Box<dyn FnOnce(&Rc<Host>)>;

/// A particular published result list and its exact edit generation.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(in crate::gui::rough_plan) struct ResultsRevision {
    identity: u64,
    edits: u64,
}

impl ResultsRevision {
    /// The number of the published list, without the count of its edits. No two lists share it;
    /// an empty list has 0.
    pub(in crate::gui::rough_plan) const fn identity(self) -> u64 {
        self.identity
    }

    /// The published list and its exact edit count, captured by the harness before a write.
    #[cfg(feature = "ui-harness")]
    pub(in crate::gui::rough_plan) const fn snapshot(self) -> (u64, u64) {
        (self.identity, self.edits)
    }
}

/// The results on screen and the plan they came from. Saving uses this snapshot, never
/// the live-edited model.
#[derive(Default)]
pub(in crate::gui::rough_plan) struct RunState {
    /// The result list on screen and everything that is true of it.
    pub(in crate::gui::rough_plan) shown: ShownPlan,
    /// The "keep" tick of every result row.
    pub(in crate::gui::rough_plan) keep: Vec<bool>,
    /// Whether the shown results are a fresh plan that no save has covered yet. Set when
    /// a plan's results are published; cleared when a save covers every result and when a
    /// saved plan is shown. The window mirrors it as `RoughPlanModel.results_unsaved`.
    pub(in crate::gui::rough_plan) results_unsaved: bool,
    pub(in crate::gui::rough_plan) revision: ResultsRevision,
    checkpoint: Option<ResultsRevision>,
    /// The results a running plan pushed off the screen, put back if it ends without
    /// results and dropped when it publishes its own.
    pub(super) replaced: Option<Box<Replaced>>,
    /// The Plan request waiting for the answer to the replace question.
    pub(super) pending: Option<Proceed>,
    /// Bumped by every [`show_layouts`](super::show_layouts) and every new run, so a slower
    /// earlier push notices it was superseded.
    pub(in crate::gui::rough_plan) generation: u64,
    /// The rows last asked for and the generation of that request.
    asked: Option<(u64, Asked)>,
}

impl RunState {
    /// Notes that `what` was asked for with the present generation.
    pub(super) fn note_asked(&mut self, what: Asked) {
        self.asked = Some((self.generation, what));
    }

    /// The newest request has ended, with rows or with an error.
    pub(super) fn answered(&mut self) {
        self.asked = None;
    }

    /// What is on its way, only while no newer request, run or cancel has come after it.
    #[must_use]
    pub(in crate::gui::rough_plan) fn asked_now(&self) -> Option<&Asked> {
        self.asked
            .as_ref()
            .filter(|(generation, _)| *generation == self.generation)
            .map(|(_, what)| what)
    }

    /// Each published list gets the identity of its own rendering request.
    pub(in crate::gui::rough_plan) fn publish_revision(&mut self, loaded: bool, count: usize) {
        self.revision = ResultsRevision {
            identity: self.generation,
            edits: 0,
        };
        self.checkpoint = loaded.then_some(self.revision);
        self.results_unsaved = count != 0 && self.checkpoint != Some(self.revision);
    }

    /// An edit changes the saved content even when the number of rows stays the same.
    pub(in crate::gui::rough_plan) const fn edit_revision(&mut self) {
        self.revision.edits += 1;
        self.results_unsaved = !self.shown.layouts.is_empty();
    }

    /// Only a complete save of the current list and its current edits can set the checkpoint.
    pub(in crate::gui::rough_plan) fn checkpoint(&mut self, revision: ResultsRevision) -> bool {
        if self.revision != revision || self.shown.layouts.is_empty() {
            return false;
        }
        self.checkpoint = Some(revision);
        self.results_unsaved = false;
        true
    }

    /// The list `revision` belongs to, whatever was edited since: the one on screen, or the one a
    /// running plan set aside. `None` when other layouts took its place.
    pub(in crate::gui::rough_plan) fn list_of(
        &mut self,
        revision: ResultsRevision,
    ) -> Option<&mut Self> {
        let wanted = revision.identity();
        // A state without layouts is never the answer: while a plan runs it has the revision
        // of a list that was never published.
        if !self.shown.layouts.is_empty() && self.revision.identity() == wanted {
            return Some(self);
        }
        let state = &mut self.replaced.as_mut()?.state;
        (!state.shown.layouts.is_empty() && state.revision.identity() == wanted).then_some(state)
    }

    /// The stored plan `id` is called `name` now: the list on screen and the list a running
    /// plan set aside follow, when they were loaded from it.
    pub(in crate::gui::rough_plan) fn rename_plan(&mut self, id: i64, name: &str) {
        self.shown.source.rename(id, name);
        if let Some(replaced) = &mut self.replaced {
            replaced.state.shown.source.rename(id, name);
        }
    }

    /// The stored plan these layouts belonged to is gone or holds others now: they count as
    /// unsaved.
    pub(in crate::gui::rough_plan) fn detach_from_plan(&mut self) {
        self.detach_list();
        if let Some(replaced) = &mut self.replaced {
            replaced.state.detach_list();
        }
    }

    /// [`Self::detach_from_plan`] for the list of this state alone.
    fn detach_list(&mut self) {
        if matches!(self.shown.source, ResultsSource::Loaded { .. }) {
            self.shown.source = ResultsSource::Detached;
        }
        self.checkpoint = None;
        self.results_unsaved = !self.shown.layouts.is_empty();
    }

    /// The banner above the rows of a loaded plan, with its date in local time; empty for
    /// every other list.
    #[must_use]
    pub(in crate::gui::rough_plan) fn banner(&self) -> String {
        match &self.shown.source {
            ResultsSource::Loaded {
                name, created_at, ..
            } => banner_text(name, WallClock::at(*created_at).seconds()),
            ResultsSource::Planned | ResultsSource::Detached => String::new(),
        }
    }

    /// Forgets the shown results (the list is cleared) and supersedes any push in flight.
    pub(in crate::gui::rough_plan) fn clear(&mut self) {
        let generation = self.generation + 1;
        *self = Self {
            generation,
            ..Self::default()
        };
    }

    /// A new run starts: the shown results and what `screen` showed of them are kept
    /// aside until the run publishes its own, and any push in flight is superseded.
    pub(in crate::gui::rough_plan) fn begin_run(&mut self, screen: Screen) {
        let generation = self.generation + 1;
        let mut state = std::mem::take(self);
        state.replaced = None;
        state.pending = None;
        *self = Self {
            generation,
            replaced: Some(Box::new(Replaced { state, screen })),
            ..Self::default()
        };
    }

    /// The run ended without results: the state [`Self::begin_run`] set aside is the
    /// shown state again, and its screen is returned for the window to show. `None` when
    /// nothing was set aside (the run already published, or none began).
    pub(in crate::gui::rough_plan) fn restore_replaced(&mut self) -> Option<Screen> {
        let Replaced { state, screen } = *self.replaced.take()?;
        let generation = self.generation + 1;
        *self = Self {
            generation,
            ..state
        };
        Some(screen)
    }

    /// How many result rows have their keep box ticked.
    #[must_use]
    pub(in crate::gui::rough_plan) fn kept(&self) -> usize {
        self.keep.iter().filter(|&&kept| kept).count()
    }

    /// A state that shows `layouts` and leaves every other field at its default; for tests.
    #[cfg(test)]
    #[must_use]
    pub(super) fn with_layouts(layouts: Vec<RoughLayout>) -> Self {
        Self {
            shown: ShownPlan {
                layouts,
                ..ShownPlan::default()
            },
            ..Self::default()
        }
    }
}

/// The poses the rows of the results are worked out with: the planner's choices and the
/// color wizard's, applied by the one effective-layout rule the view draws with.
#[derive(Clone)]
pub(in crate::gui::rough_plan) struct PoseSnapshot {
    /// The cutter's choices in the planner (`history.overrides`).
    pub planner: PlanSettingsOverrides,
    /// The color wizard's stored pose choices.
    pub wizard: PoseChoices,
}

impl PoseSnapshot {
    /// `layouts` with every stone in the pose it is really cut in.
    #[must_use]
    pub(in crate::gui::rough_plan) fn effective(
        &self,
        layouts: &[RoughLayout],
    ) -> Vec<RoughLayout> {
        layouts
            .iter()
            .enumerate()
            .map(|(index, layout)| effective_layout(layout, index, &self.planner, &self.wizard))
            .collect()
    }
}

/// A list to format and show.
pub(in crate::gui::rough_plan) struct ShownLayouts {
    /// The list.
    pub plan: ShownPlan,
    /// The poses the rows' figures (the orientation line) are worked out with; `None` formats
    /// the layouts as they are (fresh results, whose stones nobody turned).
    pub poses: Option<PoseSnapshot>,
    /// What `plan.rows` were worked out with; `None` formats every row.
    pub rows_were: Option<RowsBasis>,
    /// What kind of list it is.
    pub kind: ListKind,
}

/// Why a list is shown.
pub(in crate::gui::rough_plan) enum ListKind {
    /// A plan that was just run.
    Planned,
    /// A saved plan; its form is installed with its rows. A newer open, run or edit retires it
    /// while it is still being formatted.
    Opened(Box<OpenInstall>),
    /// The list on screen, formatted again after a stone was changed.
    Refreshed,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::rough_plan::format::ResultRow;
    use pleochroma_cut_core::rough_plan::PlanSettings;
    use std::sync::Arc;

    /// A list whose material is quartz.
    fn quartz() -> ShownPlan {
        ShownPlan {
            material_name: "Quartz".to_string(),
            ..ShownPlan::default()
        }
    }

    /// A list with every field filled, written out so that a new field breaks the test until it
    /// is filled here.
    fn every_field_filled() -> ShownPlan {
        use crate::gui::{
            rough_colour::store::PoseChoices,
            rough_plan::{
                axis::PoseSignature,
                plan_color::PlanColor,
                run::RowsBasis,
                saved::{
                    convert::CandidateSource,
                    fixtures::{plain_block, sample_layout, settings},
                    format::design_shape,
                    staleness::DesignStatus,
                },
            },
        };
        use pleochroma_cut_core::rough_plan::{
            orientation::RuleSetting, shape::hull::SourceFrame,
        };
        use pleochroma_editor::rough_planner::history::LayoutEdits;
        use pleochroma_vault::model::solid_extents::SolidExtents;
        use std::collections::BTreeMap;

        let extents = SolidExtents {
            width_caliper: 6.0,
            length_caliper: 8.0,
            width_axis: 6.0,
            length_axis: 8.0,
            height: 4.0,
            volume: 150.0,
        };
        let mut planned = sample_layout();
        planned.total_carat = 9.0;
        let mut plan_overrides = PlanSettingsOverrides::default();
        plan_overrides.set_design(
            1,
            RuleSetting {
                reason: "kept".to_owned(),
                ..RuleSetting::default()
            },
        );
        ShownPlan {
            layouts: vec![sample_layout()],
            plan_model: Some(plain_block()),
            source_frame: Some(SourceFrame::IDENTITY),
            plan_settings: Some(settings()),
            material_name: "Aquamarine".to_owned(),
            weighed_ct: Some(8.9),
            candidate_source: CandidateSource::Library,
            titles: BTreeMap::from([(1, "Barion Oval".to_owned())]),
            statuses: BTreeMap::from([(2, DesignStatus::Deleted)]),
            shapes: BTreeMap::from([(1, design_shape(&extents))]),
            source: ResultsSource::Loaded {
                plan_id: 3,
                name: "Aqua".to_owned(),
                created_at: 5,
            },
            plan_overrides,
            labels: vec!["Best Yield (Unrefined)".to_owned()],
            base: vec![planned],
            basis: RowsBasis {
                edits: LayoutEdits::from([(0, sample_layout())]),
                poses: PoseSignature::of(
                    &PlanSettingsOverrides::default(),
                    &PoseChoices::from([((0, 0), 2)]),
                ),
            },
            rows: Arc::new(vec![ResultRow {
                rank: 1,
                total_ct: "0.40 ct".to_owned(),
                yield_pct: "1.0 %".to_owned(),
                yield_weight_text: String::new(),
                saw_text: String::new(),
                stone_count: 3,
                groups: Vec::new(),
                cut_plan: "Slab 1".to_owned(),
            }]),
            data: Some(Arc::default()),
            skipped: 4,
            summary: "3 layouts from 5 designs".to_owned(),
            stopped_at_limit: Some(120),
            color: PlanColor::opened_with(
                PoseChoices::from([((0, 0), 1)]),
                crate::gui::rough_colour::preview::PoseOption::BestColour,
            ),
        }
    }

    /// Asserts that every field of `back` equals the one of `shown`.
    fn assert_same_list(back: &ShownPlan, shown: &ShownPlan) {
        let ShownPlan {
            layouts,
            plan_model,
            source_frame,
            plan_settings,
            material_name,
            weighed_ct,
            candidate_source,
            titles,
            statuses,
            shapes,
            source,
            plan_overrides,
            labels,
            base,
            basis,
            rows,
            data,
            skipped,
            summary,
            stopped_at_limit,
            color,
        } = back;
        assert_eq!(*layouts, shown.layouts);
        assert_eq!(*plan_model, shown.plan_model);
        assert_eq!(*source_frame, shown.source_frame);
        assert_eq!(*plan_settings, shown.plan_settings);
        assert_eq!(*material_name, shown.material_name);
        assert_eq!(*weighed_ct, shown.weighed_ct);
        assert_eq!(*candidate_source, shown.candidate_source);
        assert_eq!(*titles, shown.titles);
        assert_eq!(*statuses, shown.statuses);
        assert_eq!(*shapes, shown.shapes);
        assert_eq!(*source, shown.source);
        assert_eq!(*plan_overrides, shown.plan_overrides);
        assert_eq!(*labels, shown.labels);
        assert_eq!(*base, shown.base);
        assert!(*basis == shown.basis);
        assert_eq!(*rows, shown.rows);
        assert!(matches!((data, &shown.data), (Some(a), Some(b)) if Arc::ptr_eq(a, b)));
        assert_eq!(*skipped, shown.skipped);
        assert_eq!(*summary, shown.summary);
        assert_eq!(*stopped_at_limit, shown.stopped_at_limit);
        assert_eq!(*color, shown.color);
    }

    /// A run sets the whole list aside, also its base and what its rows were worked out with,
    /// and a cancel brings all of it back.
    #[test]
    fn a_list_set_aside_comes_back_with_everything_that_describes_it() {
        let shown = every_field_filled();
        let mut state = RunState {
            shown: shown.clone(),
            keep: vec![true],
            ..RunState::default()
        };

        state.begin_run(Screen::default());
        assert_eq!(state.shown.layouts, [] as [pleochroma_cut_core::rough_plan::RoughLayout; 0]);
        assert!(state.shown.base.is_empty() && state.shown.rows.is_empty());
        assert!(state.shown.basis == crate::gui::rough_plan::run::RowsBasis::default());

        let _ = state.restore_replaced().expect("kept");
        assert_same_list(&state.shown, &shown);
        assert_eq!(state.keep, [true]);
    }

    #[test]
    fn a_save_completion_cannot_mark_other_results_or_other_edits_saved() {
        let sample = crate::gui::rough_plan::saved::fixtures::sample_layout();
        let mut state = RunState {
            generation: 1,
            ..RunState::with_layouts(vec![sample])
        };
        state.publish_revision(false, 1);
        let first = state.revision;
        state.generation += 1;
        state.publish_revision(false, 1);
        assert!(state.results_unsaved);
        assert!(!state.checkpoint(first));
        let current = state.revision;
        state.edit_revision();
        assert!(!state.checkpoint(current));
        assert!(state.results_unsaved);
        assert!(state.checkpoint(state.revision));
        assert!(!state.results_unsaved);
    }

    #[test]
    fn clearing_forgets_everything_but_moves_the_generation_on() {
        let mut state = RunState {
            shown: ShownPlan {
                plan_settings: Some(PlanSettings::default()),
                material_name: "Quartz".to_string(),
                source: ResultsSource::Loaded {
                    plan_id: 3,
                    name: "Aqua".to_string(),
                    created_at: 0,
                },
                ..ShownPlan::default()
            },
            keep: vec![true, false, true],
            results_unsaved: true,
            generation: 4,
            ..RunState::default()
        };
        assert_eq!(state.kept(), 2);
        state.clear();
        assert_eq!(state.generation, 5);
        assert!(state.shown.plan_settings.is_none() && state.shown.summary.is_empty());
        assert!(state.shown.material_name.is_empty() && state.keep.is_empty());
        assert_eq!(state.shown.source, ResultsSource::Planned);
        assert!(!state.results_unsaved);
        assert_eq!(state.kept(), 0);
    }

    #[test]
    fn a_run_keeps_the_previous_results_aside_and_a_cancel_brings_them_back() {
        let mut state = RunState {
            shown: ShownPlan {
                skipped: 7,
                ..quartz()
            },
            keep: vec![true, false],
            results_unsaved: true,
            generation: 4,
            ..RunState::default()
        };
        let screen = Screen {
            selected_result: 1,
            ..Screen::default()
        };

        state.begin_run(screen);
        assert_eq!(state.generation, 5, "a push in flight is superseded");
        assert!(state.shown.material_name.is_empty() && state.keep.is_empty());
        assert!(!state.results_unsaved, "the run starts with nothing shown");
        assert!(state.replaced.is_some());

        let back = state.restore_replaced().expect("the old results were kept");
        assert_eq!((state.shown.skipped, back.selected_result), (7, 1));
        assert_eq!(state.shown.material_name, "Quartz");
        assert_eq!(state.keep, vec![true, false]);
        assert!(state.results_unsaved, "the old results were still unsaved");
        assert_eq!(state.generation, 6, "restoring supersedes pushes as well");
        assert!(state.replaced.is_none());
        assert!(
            state.restore_replaced().is_none(),
            "there is nothing left to put back"
        );
    }

    #[test]
    fn publishing_a_new_result_drops_the_previous_one_for_good() {
        let mut state = RunState {
            shown: quartz(),
            ..RunState::default()
        };
        state.begin_run(Screen::default());
        // What `publish` does when the run's own results arrive.
        state.replaced = None;
        state.shown.material_name = "Beryl".to_string();
        assert!(state.restore_replaced().is_none());
        assert_eq!(state.shown.material_name, "Beryl");
    }

    #[test]
    fn beginning_a_run_twice_never_nests_the_kept_state() {
        let mut state = RunState {
            shown: quartz(),
            ..RunState::default()
        };
        state.begin_run(Screen::default());
        state.shown.material_name = "Beryl".to_string();
        state.begin_run(Screen::default());
        let _ = state.restore_replaced().expect("kept");
        assert_eq!(state.shown.material_name, "Beryl");
        assert!(state.replaced.is_none(), "only the latest state is kept");
    }
}
