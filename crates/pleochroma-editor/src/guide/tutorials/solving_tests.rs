//! Plays every solving, optimizing and comparing tutorial in a real [`EditorSession`].
//!
//! A tutorial is data, so the only way to know a step can be finished is to finish it. Each test
//! here walks one lesson: for every step the learner's action is made through the same session
//! calls the desktop editor makes (the inline angle cell, an edit, Undo, a jump through the
//! history, a Fix planned by the verdict, a retarget checked and applied, a sweep angle used, the
//! text of Edit as Text applied), or, for what leaves no trace in the design (the Solve button
//! was pressed, a result list appeared), the UI event the desktop reports. Before the action the
//! step's goal must be unmet, so no step can complete by itself, and after it the goal must be
//! met. A reading step has no action and must be a manual one.
//!
//! Beside the walks, the premises a lesson states about the design are asserted: a girdle with no
//! anchor does not solve and says so, the verdict offers the Fix a lesson presses, a retarget to
//! quartz is valid, a search for quartz offers an option, a sweep can reach the pavilion.
//!
//! The submodules hold the walks, one for each file of lessons, the wording check, the registry
//! and step-title checks of every lesson together, and the checks of the lesson prose.
//!
mod compare;
mod docs;
mod lesson_text;
mod optimize;
mod paths;
mod registry;
mod solve;
mod tuning;

use super::{solving, solving_events as events};
use crate::{
    EditorSession,
    guide::{
        Goal, GoalContext, Guide, GuideFacts, HistoryView, InspectorTab, OptimizeView,
        StartingState, UiFact, goal_met, start,
    },
    loading::naming::name_tokens,
    view_model::solid_status::status_text_and_is_problem_from_result,
};
use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_cut_core::{Design, Edit, MaterialSelection};

/// The session template index of the Standard Round Brilliant.
const STANDARD: usize = 1;

/// The session template index of the Rich Teaching Design.
const RICH: usize = 5;

/// The editor as a learner has it: the session, the UI events reported during the current step,
/// whether the last solve closed the stone, the inspector tab, and the variants kept so far.
struct Sim {
    session: EditorSession,
    events: Vec<String>,
    solved: bool,
    facts: GuideFacts,
    variants: Vec<Design>,
}

/// What the learner does in one step: nothing for a reading step, otherwise the action.
enum Move {
    /// A reading step: the learner presses Next.
    Read,
    /// An action step: the learner does this.
    Act(fn(&mut Sim)),
}

/// A reading step: the learner presses Next.
const fn read() -> Move {
    Move::Read
}

/// An action step: the learner does this.
const fn act(play: fn(&mut Sim)) -> Move {
    Move::Act(play)
}

/// A material choice by name, as the Stone tab's Material list makes it.
fn material(name: &str) -> MaterialSelection {
    MaterialSelection {
        name: Some(name.to_owned()),
        specific_gravity_override: None,
        refractive_index_override: None,
        body_color_override: None,
        body_color_bands_override: None,
        absorption_path_scale_override: None,
        color_pattern_override: None,
        color_variant_override: None,
    }
}

/// A session over teaching template `card`, built from the start plan the desktop's guide route
/// follows, so the stone is the one the learner sees.
fn template_session(card: usize) -> EditorSession {
    let state = StartingState::Template(card);
    start::started_session(&state).unwrap_or_else(|| panic!("{state:?} creates no design"))
}

impl Sim {
    /// The editor a lesson starts from.
    fn start(state: &StartingState) -> Self {
        let session = match state {
            StartingState::Template(card) => template_session(*card),
            // The Deep Solve lesson only reads: any open design will do.
            StartingState::RequiresOpenDesign => template_session(RICH),
            other => panic!("the solving tutorials do not start from {other:?}"),
        };
        Self {
            session,
            events: Vec::new(),
            solved: false,
            facts: GuideFacts::UNKNOWN,
            variants: Vec::new(),
        }
    }

    /// Whether `goal` holds in the editor as it is now.
    fn met(&self, goal: &Goal) -> bool {
        let context = GoalContext::new(&self.session.design)
            .solved_closed(self.solved)
            .events(&self.events)
            .facts(&self.facts);
        goal_met(goal, &context)
    }

    /// The row of the tier called `name`.
    fn row(&self, name: &str) -> usize {
        self.session
            .design
            .tiers
            .iter()
            .position(|tier| name_tokens(&tier.name).any(|known| known.eq_ignore_ascii_case(name)))
            .unwrap_or_else(|| panic!("no tier is called {name:?}"))
    }

    /// Applies an edit the way the editor does. An edit marks the design not solved.
    fn apply(&mut self, edit: Edit) {
        self.session.apply(edit).expect("the edit applies");
        self.solved = false;
    }

    /// The inline angle cell: double-click, type `text`, press Enter.
    fn set_angle(&mut self, name: &str, text: &str) {
        let row = self.row(name);
        self.session
            .set_tier_angle_from_text(row, text)
            .expect("the angle reads");
        self.solved = false;
    }

    /// What the lessons tell the learner to do: pick `name` in the Stone tab's Material list.
    /// The pick is written to the design at once (one undo step); there is no Apply button.
    fn set_material(&mut self, name: &str) {
        self.apply(Edit::SetMaterial {
            material: Box::new(material(name)),
        });
    }

    /// Ctrl+Z.
    fn undo(&mut self) {
        self.session
            .undo()
            .expect("undo works")
            .expect("there was something to undo");
        self.solved = false;
    }

    /// A click on a row of the History tab: the design goes to `position` (0 is Start).
    fn jump(&mut self, position: usize) {
        self.session.jump_to(position).expect("the jump works");
        self.solved = false;
    }

    /// The UI reports event `name`.
    fn raise(&mut self, name: &str) {
        self.events.push(name.to_owned());
    }

    /// A solve lands: the result and the status strip judge the stone as the desktop does.
    fn settle(&mut self) {
        let result = self.session.design.solve();
        let (_, problem) = status_text_and_is_problem_from_result(&self.session.design, &result);
        self.solved = result.is_ok() && !problem;
    }

    /// The Solve button (or F5): the solve runs, then the desktop reports the press.
    fn solve(&mut self) {
        self.settle();
        self.raise(events::SOLVE_REQUESTED);
    }

    /// The inspector shows tab `tab`.
    fn open_tab(&mut self, tab: InspectorTab) {
        self.facts.inspector_tab = Some(tab);
    }

    /// The History tab shows view `view`.
    fn open_history_view(&mut self, view: HistoryView) {
        self.facts.history_view = Some(view);
    }

    /// The Optimize tab shows view `view`.
    fn open_optimize_view(&mut self, view: OptimizeView) {
        self.facts.optimize_view = Some(view);
    }
}

/// A step that waits for a History or Optimize view is met by the view the UI reports and by no
/// other.
#[test]
fn a_view_goal_is_met_only_by_the_view_the_ui_reports() {
    let mut sim = Sim::start(&StartingState::Template(RICH));
    let history = Goal::All(vec![
        Goal::InspectorTab(InspectorTab::History),
        Goal::Ui(UiFact::HistoryView(HistoryView::Trials)),
    ]);
    sim.open_tab(InspectorTab::History);
    assert!(!sim.met(&history), "the view is not known yet");
    sim.open_history_view(HistoryView::Steps);
    assert!(!sim.met(&history), "the Steps view is not the Trials view");
    sim.open_history_view(HistoryView::Trials);
    assert!(sim.met(&history));
    let optimize = Goal::Ui(UiFact::OptimizeView(OptimizeView::Tune));
    assert!(!sim.met(&optimize), "the Optimize view is not known yet");
    sim.open_optimize_view(OptimizeView::Search);
    assert!(!sim.met(&optimize), "the Search view is not the Tune view");
    sim.open_optimize_view(OptimizeView::Tune);
    assert!(sim.met(&optimize));
}

/// Every tutorial of the solving files.
fn all_guides() -> Vec<Guide> {
    solving::guides()
}

/// The tutorial with this id.
fn guide_named(id: &str) -> Guide {
    all_guides()
        .into_iter()
        .find(|guide| guide.id == id)
        .unwrap_or_else(|| panic!("there is no solving tutorial called {id:?}"))
}

/// Plays the tutorial `id`: one move for each of its steps. Returns the editor as the lesson
/// leaves it, for a test that wants to look at the result.
fn walk(id: &str, moves: Vec<Move>) -> Sim {
    let guide = guide_named(id);
    assert_eq!(guide.problem(), None, "{id} is not fit to run");
    assert_eq!(
        moves.len(),
        guide.steps.len(),
        "{id} needs one move for each of its steps"
    );
    let mut sim = Sim::start(&guide.starting_state);
    for (number, (step, play)) in guide.steps.iter().zip(moves).enumerate() {
        let at = number + 1;
        sim.events.clear();
        match play {
            Move::Read => assert!(
                step.is_manual(),
                "{id}, step {at} ({:?}) waits for something, but the walk does nothing",
                step.title
            ),
            Move::Act(play) => {
                assert!(
                    !step.is_manual(),
                    "{id}, step {at} ({:?}) is a reading step",
                    step.title
                );
                assert!(
                    !sim.met(&step.goal),
                    "{id}, step {at} ({:?}) is already met before the learner does anything",
                    step.title
                );
                play(&mut sim);
                assert!(
                    sim.met(&step.goal),
                    "{id}, step {at} ({:?}) is not met after the learner's action",
                    step.title
                );
            }
        }
    }
    sim
}

#[test]
fn settle_reads_solved_as_the_desktop_does() {
    let cases = [
        (RICH, None),
        (STANDARD, None),
        (RICH, Some(MeetConstraint::MeetExisting)),
    ];
    for (card, constraint) in cases {
        let mut sim = Sim::start(&StartingState::Template(card));
        if let Some(wanted) = &constraint {
            let girdle = sim.row("Girdle");
            sim.apply(Edit::SetConstraint {
                index: girdle,
                constraint: wanted.clone(),
            });
        }
        let result = sim.session.design.solve();
        let (_, problem) = status_text_and_is_problem_from_result(&sim.session.design, &result);
        sim.settle();
        assert_eq!(
            sim.solved,
            result.is_ok() && !problem,
            "{card:?} {constraint:?}"
        );
    }
}
