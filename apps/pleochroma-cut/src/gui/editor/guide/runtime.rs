//! What the desktop remembers between a guide's steps: the catalogue of guides (the
//! built-in ones plus any generated at run time), the UI events reported since the
//! current step began, the guide waiting for its starting design, and a handle on the
//! editor state.
//!
//! The registry owns this state on the UI thread. Every access works on plain data and ends
//! before calling into Slint, so a handler cannot re-enter it while borrowed.

use crate::gui::{
    editor::{auto_solve, state::EditorState},
    solid_preview::preview_state::{LastSolved, SolidLastSolved},
};
use pleochroma_cut_core::Design;
use pleochroma_editor::guide::{
    GoalContext, Guide, GuideCatalog, GuideFacts, Perform, goal_met,
    solving_events::{DEEP_SOLVE_FINISHED, DEEP_SOLVE_STARTED},
};
use std::{cell::RefCell, rc::Rc};

/// A guide that has asked for its starting design and is waiting for it.
///
/// Every launch asks for a new design through the New Design callback; a guide starts on a
/// design that is already open at once and needs no launch.
#[derive(Clone, Debug)]
pub(super) struct Launch {
    /// The guide to open once the design is there.
    pub(super) guide_id: String,
    /// The New Design callback reported success since the launch began.
    pub(super) design_arrived: bool,
}

/// The state of the UI a goal may read besides the design.
#[derive(Clone, Debug)]
pub(super) struct UiFacts {
    /// The editor's own verdict: solved, and not a problem.
    pub(super) solved_closed: bool,
    /// What the UI can report for the guide's [`UiFact`] goals besides the design.
    pub(super) facts: GuideFacts,
}

#[derive(Default)]
struct Runtime {
    catalog: GuideCatalog,
    events: Vec<String>,
    entered_step: Option<(String, usize)>,
    launch: Option<Launch>,
    state: Option<Rc<RefCell<EditorState>>>,
}

crate::gui::window_local::window_local! {
    static RUNTIME: Runtime, holds: |rt| rt.state.is_some() || rt.launch.is_some();
}

fn with<R>(f: impl FnOnce(&mut Runtime) -> R) -> R {
    RUNTIME.with_mut(f)
}

/// Remembers the editor state, so a UI event can re-check the current step without a
/// handle being passed through every caller.
pub(super) fn install_state(state: &Rc<RefCell<EditorState>>) {
    with(|rt| rt.state = Some(Rc::clone(state)));
}

/// The editor state, once [`install_state`] has run.
pub(super) fn state() -> Option<Rc<RefCell<EditorState>>> {
    with(|rt| rt.state.clone())
}

/// A copy of the guide with this id.
pub(super) fn guide(id: &str) -> Option<Guide> {
    with(|rt| rt.catalog.get(id).cloned())
}

/// Reads the guide with this id in place, without copying it (its steps carry a reference
/// design, and the stage check runs on every poll).
pub(super) fn with_guide<R>(id: &str, read: impl FnOnce(&Guide) -> R) -> Option<R> {
    with(|rt| rt.catalog.get(id).map(read))
}

/// What Next does on step `index` of guide `guide_id` while it is unfinished, if anything.
pub(super) fn step_perform(guide_id: &str, index: usize) -> Option<Perform> {
    with(|rt| {
        rt.catalog
            .get(guide_id)
            .and_then(|guide| guide.steps.get(index))
            .and_then(|step| step.perform.clone())
    })
}

/// Reads the catalogue.
pub(super) fn with_catalog<R>(f: impl FnOnce(&GuideCatalog) -> R) -> R {
    with(|rt| f(&rt.catalog))
}

/// Adds a guide generated at run time (see `GuideCatalog::add_generated`).
pub(super) fn register_generated(guide: Guide) -> Result<(), String> {
    with(|rt| rt.catalog.add_generated(guide))
}

/// Notes that a UI event happened during the current step.
pub(super) fn record_event(name: &str) {
    with(|rt| {
        if name == DEEP_SOLVE_STARTED {
            rt.events.retain(|event| event != DEEP_SOLVE_FINISHED);
        }
        if !rt.events.iter().any(|event| event == name) {
            rt.events.push(name.to_owned());
        }
    });
}

/// Enters a step, retaining a completed Deep Solve only across its matching next step.
pub(super) fn enter_step(guide_id: &str, index: i32, revisiting: bool) {
    with(|rt| {
        let Some(index) = usize::try_from(index).ok() else {
            rt.events.clear();
            rt.entered_step = None;
            return;
        };
        let Some(guide) = rt.catalog.get(guide_id) else {
            rt.events.clear();
            rt.entered_step = None;
            return;
        };
        let current_goal = guide.steps.get(index).map(|step| &step.goal);
        let previous = rt.entered_step.as_ref();
        let preserve_deep_solve = !revisiting
            && previous.is_some_and(|(previous_id, previous_index)| {
                previous_id == guide_id && previous_index.checked_add(1) == Some(index)
            })
            && previous
                .and_then(|(_, previous_index)| guide.steps.get(*previous_index))
                .is_some_and(|step| step.goal.events().contains(&DEEP_SOLVE_STARTED))
            && current_goal.is_some_and(|goal| goal.events().contains(&DEEP_SOLVE_FINISHED))
            && rt.events.iter().any(|event| event == DEEP_SOLVE_STARTED)
            && rt.events.iter().any(|event| event == DEEP_SOLVE_FINISHED);

        if preserve_deep_solve {
            rt.events.retain(|event| event == DEEP_SOLVE_FINISHED);
        } else {
            rt.events.clear();
        }
        rt.entered_step = Some((guide_id.to_owned(), index));
    });
}

/// Forgets the events and step tracking when a guide starts or closes.
pub(super) fn clear_events() {
    with(|rt| {
        rt.events.clear();
        rt.entered_step = None;
    });
}

/// The solved depth of every tier, from the shared cache of the last solve that completed,
/// when that solve is the one of `design`.
///
/// A guide check has no editor generation of its own, so the proof is the design the solve was
/// made for: it must solve like `design` (`Design::solves_like`: every input of the solve is
/// equal), and cover its tiers. A solve of the same tier count for other angles, or one whose
/// design is not known, proves nothing and a depth goal waits for the solve of this design.
fn masts_if_current(cache: Option<&LastSolved>, design: &Design) -> Option<Vec<f64>> {
    let cache = cache?;
    let solved_for = cache.design.as_deref()?;
    (cache.masts.len() == design.tiers.len() && design.solves_like(solved_for))
        .then(|| cache.masts.iter().map(|tier| tier.mast).collect())
}

/// [`masts_if_current`] over the shared cache `cache`.
fn cached_masts(cache: Option<&SolidLastSolved>, design: &Design) -> Option<Vec<f64>> {
    let cache = cache?;
    let guard = cache
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    masts_if_current(guard.as_ref(), design)
}

/// Whether step `step` of guide `guide_id` has reached its goal.
///
/// A goal that compares solved depths (a "Build this design" lesson's last step) is given
/// the cached depths of the last solve, and only once the editor reports a closed solid.
pub(super) fn goal_is_met(guide_id: &str, step: usize, design: &Design, facts: &UiFacts) -> bool {
    let cache = auto_solve::solid_last_solved();
    goal_is_met_with(guide_id, step, design, facts, cache.as_ref())
}

/// [`goal_is_met`] reading the solved depths from `cache`.
fn goal_is_met_with(
    guide_id: &str,
    step: usize,
    design: &Design,
    facts: &UiFacts,
    cache: Option<&SolidLastSolved>,
) -> bool {
    with(|rt| {
        let Some(step) = rt
            .catalog
            .get(guide_id)
            .and_then(|guide| guide.steps.get(step))
        else {
            return false;
        };
        let masts = if facts.solved_closed && step.goal.wants_solved_masts() {
            cached_masts(cache, design)
        } else {
            None
        };
        let mut ctx = GoalContext::new(design)
            .solved_closed(facts.solved_closed)
            .events(&rt.events)
            .facts(&facts.facts);
        if let Some(masts) = masts.as_deref() {
            ctx = ctx.solved_masts(masts);
        }
        goal_met(&step.goal, &ctx)
    })
}

/// Starts waiting for a guide's starting design (replacing any earlier wait).
pub(super) fn set_launch(launch: Option<Launch>) {
    with(|rt| rt.launch = launch);
}

/// A copy of the launch in progress, if any.
pub(super) fn launch() -> Option<Launch> {
    with(|rt| rt.launch.clone())
}

/// Whether a guide is waiting for its starting design.
pub(super) fn launch_pending() -> bool {
    with(|rt| rt.launch.is_some())
}

/// Notes that the New Design callback succeeded, which is what a launch waits for. Does
/// nothing when no launch is in progress.
pub(super) fn mark_new_design_arrived() {
    with(|rt| {
        if let Some(launch) = rt.launch.as_mut() {
            launch.design_arrived = true;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma::geometry::meet_solver::{SolveStrategy, SolvedTier};
    use pleochroma_cut_core::{ConstraintTier, PreformSpec, ScheduleMeta};
    use pleochroma_editor::guide::{
        COMPARE_STEP_TITLE, Goal, GuideCategory, GuideStep, build_this_design_guide,
    };

    #[test]
    fn release_restores_the_builtin_guide_catalogue() {
        let built_in = with_catalog(|catalog| catalog.all().len());
        let generated = deep_solve_transition_guide();
        assert!(with_guide(&generated, |_| ()).is_some());
        crate::gui::window_local::release_all();
        assert!(with_guide(&generated, |_| ()).is_none());
        assert_eq!(with_catalog(|catalog| catalog.all().len()), built_in);
    }

    fn deep_solve_transition_guide() -> String {
        let id = "runtime-deep-solve-transition";
        let guide = Guide::new(
            id,
            "Deep Solve transition",
            "Exercise the desktop event handoff.",
            GuideCategory::Solving,
        )
        .step(
            GuideStep::new("Run", "Start a Deep Solve.")
                .actions(["Click Deep Solve."])
                .check("The Deep Solve run starts.")
                .goal(Goal::Event(DEEP_SOLVE_STARTED.into()), "a run started"),
        )
        .step(
            GuideStep::new("Wait", "Wait for the result.")
                .actions(["Wait for the run to finish."])
                .check("The run's result is shown.")
                .goal(Goal::Event(DEEP_SOLVE_FINISHED.into()), "the run finished"),
        );
        register_generated(guide).expect("test guide registered");
        id.to_owned()
    }

    fn events() -> Vec<String> {
        with(|rt| rt.events.clone())
    }

    fn solved(masts: &[f64]) -> LastSolved {
        let tiers = masts
            .iter()
            .map(|&mast| SolvedTier {
                mast,
                strategy: SolveStrategy::ScaleReference,
                detail: String::new(),
            })
            .collect();
        LastSolved::without_design(3, tiers)
    }

    fn solved_for(design: &Design, masts: &[f64]) -> LastSolved {
        let tiers = masts.iter().map(|&mast| SolvedTier::given(mast)).collect();
        LastSolved::for_design(3, tiers, std::sync::Arc::new(design.clone()))
    }

    /// Cached depths count only for the design they were solved for: a solve with the same number
    /// of tiers for other angles proves nothing.
    #[test]
    fn cached_depths_are_used_only_when_they_were_solved_for_the_design() {
        let design = Design::new(
            PreformSpec::cylinder(96, 1.5, 1.0, 1.5),
            ScheduleMeta::standard_round_brilliant(),
            ConstraintTier::standard_round_brilliant(),
        );
        let count = design.tiers.len();
        let masts = vec![0.5; count];
        let cache = solved_for(&design, &masts);
        assert_eq!(masts_if_current(Some(&cache), &design), Some(masts.clone()));

        let mut edited = design.clone();
        edited.tiers[0].angle_deg += 1.0;
        assert_eq!(
            masts_if_current(Some(&cache), &edited),
            None,
            "a stale solve with the same number of tiers"
        );
        let unknown = solved(&masts);
        assert_eq!(masts_if_current(Some(&unknown), &design), None);
        let shorter = solved_for(&design, &masts[1..]);
        assert_eq!(masts_if_current(Some(&shorter), &design), None);
        assert_eq!(masts_if_current(None, &design), None);
    }

    #[test]
    fn a_depth_goal_does_not_complete_without_a_closed_solve_and_cached_depths() {
        let design = Design::new(
            PreformSpec::cylinder(96, 1.5, 1.0, 1.5),
            ScheduleMeta::standard_round_brilliant(),
            ConstraintTier::standard_round_brilliant(),
        );
        let guide = build_this_design_guide(&design, None, "Round brilliant", "test-key")
            .expect("a lesson for the round brilliant");
        let compare = guide
            .steps
            .iter()
            .position(|step| step.title == COMPARE_STEP_TITLE)
            .expect("a compare step");
        let id = guide.id.clone();
        register_generated(guide).expect("a fit lesson");
        let facts = |solved_closed| UiFacts {
            solved_closed,
            facts: GuideFacts::UNKNOWN,
        };
        // The design is the lesson's own original, so every cut matches; what is missing is
        // the solve. Not solved: no. Solved, but no depths cached (no auto-solve ran): no.
        assert!(!goal_is_met(&id, compare, &design, &facts(false)));
        assert!(!goal_is_met(&id, compare, &design, &facts(true)));
    }

    /// Depths that arrive for an earlier design do not complete the depth
    /// step of the design on screen; only the depths of its own solve do. Fails when
    /// `goal_is_met` takes cached depths by tier count alone.
    #[test]
    fn a_depth_step_waits_for_the_depths_of_the_design_on_screen() {
        let design = Design::new(
            PreformSpec::cylinder(96, 1.5, 1.0, 1.5),
            ScheduleMeta::standard_round_brilliant(),
            ConstraintTier::standard_round_brilliant(),
        );
        let guide = build_this_design_guide(&design, None, "Round brilliant", "stale-depths")
            .expect("a lesson for the round brilliant");
        let compare = guide
            .steps
            .iter()
            .position(|step| step.title == COMPARE_STEP_TITLE)
            .expect("a compare step");
        let Goal::All(parts) = &guide.steps[compare].goal else {
            panic!("the compare step waits for the rebuild and the comparison");
        };
        let Some(Goal::DesignRebuilt { target_masts, .. }) = parts.first() else {
            panic!("the first part is the rebuild");
        };
        let masts = target_masts.clone();
        let opened = parts
            .iter()
            .flat_map(Goal::events)
            .map(str::to_owned)
            .collect::<Vec<_>>();
        let id = guide.id.clone();
        register_generated(guide).expect("a fit lesson");
        clear_events();
        for event in &opened {
            record_event(event);
        }
        let facts = UiFacts {
            solved_closed: true,
            facts: GuideFacts::UNKNOWN,
        };
        let mut earlier = design.clone();
        earlier.tiers[0].angle_deg += 1.0;
        let cache: SolidLastSolved =
            std::sync::Arc::new(std::sync::Mutex::new(Some(solved_for(&earlier, &masts))));
        assert!(
            !goal_is_met_with(&id, compare, &design, &facts, Some(&cache)),
            "the depths of an earlier design arrived"
        );
        *cache.lock().expect("cache") = Some(solved_for(&design, &masts));
        assert!(goal_is_met_with(
            &id,
            compare,
            &design,
            &facts,
            Some(&cache)
        ));
        clear_events();
    }

    #[test]
    fn a_goal_of_an_unknown_guide_is_never_met() {
        let design = Design::new(
            PreformSpec::cylinder(96, 1.5, 1.0, 1.5),
            ScheduleMeta::standard_round_brilliant(),
            Vec::new(),
        );
        let facts = UiFacts {
            solved_closed: true,
            facts: GuideFacts::UNKNOWN,
        };
        assert!(!goal_is_met("no-such-guide", 0, &design, &facts));
    }

    #[test]
    fn a_fast_deep_solve_completion_survives_its_matching_forward_step() {
        let id = deep_solve_transition_guide();
        clear_events();
        enter_step(&id, 0, false);
        record_event(DEEP_SOLVE_STARTED);
        record_event(DEEP_SOLVE_FINISHED);
        enter_step(&id, 1, false);
        assert_eq!(events(), [DEEP_SOLVE_FINISHED]);
    }

    #[test]
    fn a_deep_solve_finishing_after_step_entry_is_recorded_normally() {
        let id = deep_solve_transition_guide();
        clear_events();
        enter_step(&id, 0, false);
        record_event(DEEP_SOLVE_STARTED);
        enter_step(&id, 1, false);
        record_event(DEEP_SOLVE_FINISHED);
        assert_eq!(events(), [DEEP_SOLVE_FINISHED]);
    }

    #[test]
    fn back_navigation_clears_a_carried_deep_solve_completion() {
        let id = deep_solve_transition_guide();
        clear_events();
        enter_step(&id, 0, false);
        record_event(DEEP_SOLVE_STARTED);
        record_event(DEEP_SOLVE_FINISHED);
        enter_step(&id, 1, false);
        enter_step(&id, 0, true);
        enter_step(&id, 1, false);
        assert_eq!(events().len(), 0);
    }

    #[test]
    fn skipping_without_a_start_does_not_carry_a_finish() {
        let id = deep_solve_transition_guide();
        clear_events();
        enter_step(&id, 0, false);
        record_event(DEEP_SOLVE_FINISHED);
        enter_step(&id, 1, false);
        assert_eq!(events().len(), 0);
    }

    #[test]
    fn a_repeated_start_invalidates_an_older_finish() {
        let id = deep_solve_transition_guide();
        clear_events();
        enter_step(&id, 0, false);
        record_event(DEEP_SOLVE_STARTED);
        record_event(DEEP_SOLVE_FINISHED);
        record_event(DEEP_SOLVE_STARTED);
        enter_step(&id, 1, false);
        assert_eq!(events().len(), 0);
    }

    /// A released window leaves no editor state, no waiting launch and
    /// no events of the step behind.
    #[test]
    fn a_released_window_leaves_no_state_launch_or_events_in_the_guide() {
        let id = deep_solve_transition_guide();
        install_state(&Rc::new(RefCell::new(EditorState::fresh())));
        set_launch(Some(Launch {
            guide_id: id.clone(),
            design_arrived: false,
        }));
        enter_step(&id, 0, false);
        record_event(DEEP_SOLVE_STARTED);
        assert!(state().is_some() && launch_pending() && !events().is_empty());
        crate::gui::window_local::release_all();
        assert!(state().is_none(), "the editor state is let go");
        assert!(!launch_pending(), "the waiting launch is dropped");
        assert!(events().is_empty(), "the step's events are dropped");
        assert!(guide(&id).is_none(), "generated guides are released");
    }
}
