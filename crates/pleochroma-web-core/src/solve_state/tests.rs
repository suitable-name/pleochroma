use super::*;
use crate::design_state::DesignSource;
use pleochroma::geometry::{meet_solver::MeetConstraint, stone_metrics::ExternalProportions};
use pleochroma_cut_core::{Edit, FreshDesignSpec, MaterialSelection, PreformSpec};
use pleochroma_editor::EditorSession;

/// A loaded design and its solve, as the page's `WebApp` holds them, with the Deep Solve
/// re-stamps the page was asked for.
struct Rig {
    design: DesignState,
    solve: SolveState,
    /// The `(before, now)` of every Deep Solve re-stamp requested.
    deep: Vec<(u64, u64)>,
}

fn rig() -> Rig {
    let spec = FreshDesignSpec {
        gear_teeth: 96,
        symmetry_order: 8,
        mirror: true,
        material: MaterialSelection::none(),
        preform: PreformSpec::cylinder(96, 1.5, 1.0, 1.5),
    };
    let session = EditorSession::from_template(spec, 1);
    Rig {
        design: DesignState::new(session, DesignSource::Template("test".to_string())),
        solve: SolveState::NotSolved,
        deep: Vec::new(),
    }
}

impl Rig {
    fn generation(&self) -> u64 {
        self.design.session.current_generation()
    }

    fn current_solved(&self) -> Option<&[SolvedTier]> {
        self.solve.current_solved(Some(self.generation()))
    }

    /// Installs a solve of the current generation, as `solve::install` does.
    fn solve_now(&mut self) {
        let tiers = self.design.session.design.solve().expect("solves");
        self.solve = SolveState::Solved {
            generation: self.generation(),
            tiers,
            status: String::new(),
            problem: false,
            took: Duration::ZERO,
            planes: Vec::new(),
            warnings: Vec::new(),
        };
    }

    fn apply(&mut self, edit: Edit) {
        self.design.session.apply(edit).expect("applies");
    }

    fn step(&mut self, step: StepKind) -> bool {
        let deep = &mut self.deep;
        self.solve
            .keep_after_step(Some(&self.design), step, |before, now| {
                deep.push((before, now));
            })
    }

    /// Jumps the session to `position` the way the History tab does and keeps the solve.
    fn jump(&mut self, position: usize) -> bool {
        let outcome = self.design.session.jump_to(position).expect("jumps");
        let deep = &mut self.deep;
        self.solve
            .keep_after_jump(Some(&self.design), outcome.finish_only, |before, now| {
                deep.push((before, now));
            })
    }
}

fn finish_edit() -> Edit {
    Edit::SetMaterial {
        material: Box::default(),
    }
}

fn moving_edit() -> Edit {
    Edit::SetConstraint {
        index: 0,
        constraint: MeetConstraint::ScaleReference(0.7),
    }
}

#[test]
fn a_finish_edit_on_a_solved_design_stays_solved() {
    let mut app = rig();
    app.solve_now();
    let before = app.generation();
    app.apply(finish_edit());
    assert_ne!(app.generation(), before, "the session counts the edit");
    assert!(app.current_solved().is_none(), "not re-stamped yet");
    assert!(app.step(StepKind::Applied));
    assert!(app.current_solved().is_some());
    assert_eq!(app.deep, [(before, before + 1)], "the verdict follows");
    // A second finish edit re-stamps again.
    app.apply(finish_edit());
    assert!(app.step(StepKind::Applied));
    assert!(app.current_solved().is_some());
    assert_eq!(app.deep.len(), 2);
}

#[test]
fn a_finish_edit_on_a_stale_design_stays_stale() {
    let mut app = rig();
    app.apply(finish_edit());
    assert!(!app.step(StepKind::Applied), "never solved");
    assert!(app.current_solved().is_none());
    assert_eq!(
        app.deep.len(),
        1,
        "a shown verdict follows whatever the solve's state"
    );

    // Solved, then a geometry edit leaves it stale; a finish edit after that must not
    // re-stamp the solve of two edits ago.
    app.solve_now();
    app.apply(moving_edit());
    app.apply(finish_edit());
    assert!(!app.step(StepKind::Applied));
    assert!(app.current_solved().is_none());
}

#[test]
fn a_geometry_edit_still_goes_stale() {
    let mut app = rig();
    app.solve_now();
    app.apply(moving_edit());
    assert!(!app.step(StepKind::Applied));
    assert!(app.current_solved().is_none());
    assert!(
        app.deep.is_empty(),
        "a geometry edit moves the verdict's stone"
    );
}

#[test]
fn undo_and_redo_of_a_finish_edit_keep_the_solve() {
    let mut app = rig();
    app.solve_now();
    app.apply(finish_edit());
    assert!(app.step(StepKind::Applied));

    app.design.session.undo().expect("undo").expect("a step");
    assert!(app.step(StepKind::Undone));
    assert!(app.current_solved().is_some());

    app.design.session.redo().expect("redo").expect("a step");
    assert!(app.step(StepKind::Redone));
    assert!(app.current_solved().is_some());
}

#[test]
fn a_jump_over_finish_steps_keeps_the_solve_both_ways() {
    let mut app = rig();
    app.solve_now();
    app.apply(finish_edit());
    assert!(app.step(StepKind::Applied));
    app.apply(finish_edit());
    assert!(app.step(StepKind::Applied));
    let end = app.design.session.history_position();
    assert!(app.jump(end - 2), "two steps back");
    assert!(app.current_solved().is_some());
    assert!(app.jump(end), "two steps forward");
    assert!(app.current_solved().is_some());
}

#[test]
fn a_jump_over_a_geometry_step_goes_stale() {
    let mut app = rig();
    app.solve_now();
    app.apply(moving_edit());
    app.apply(finish_edit());
    app.solve_now();
    assert!(!app.jump(0), "back over the geometry step");
    assert!(app.current_solved().is_none());
    app.solve_now();
    assert!(!app.jump(2), "forward over it");
    assert!(app.current_solved().is_none());
}

#[test]
fn a_jump_on_a_stale_design_stays_stale() {
    let mut app = rig();
    app.apply(finish_edit());
    assert!(!app.jump(0));
    assert!(app.current_solved().is_none());
}

#[test]
fn undoing_a_geometry_edit_after_a_finish_edit_goes_stale() {
    let mut app = rig();
    app.solve_now();
    app.apply(finish_edit());
    assert!(app.step(StepKind::Applied));
    app.apply(moving_edit());
    // Pretend that state was solved, then undo the geometry edit: the newest undo
    // entry is the older finish edit, but the step undone was a mast move.
    app.solve_now();
    app.design.session.undo().expect("undo").expect("a step");
    assert!(!app.step(StepKind::Undone));
    assert!(!app.step(StepKind::Applied), "redo steps remain");
}

#[test]
fn a_finished_solve_survives_a_changed_figure_on_the_web_and_the_verdict_does_not() {
    let figures = |lw: f64| {
        Some(ExternalProportions {
            lw: Some(lw),
            ..ExternalProportions::default()
        })
    };
    let mut app = rig();
    app.solve_now();
    app.design
        .session
        .set_printed_proportions(figures(1.1))
        .expect("applies")
        .expect("a step");
    assert!(app.step(StepKind::Applied));
    assert_eq!(app.deep.len(), 0);

    app.design.session.undo().expect("undo").expect("a step");
    assert!(app.step(StepKind::Undone));
    assert_eq!(app.deep.len(), 0);

    app.apply(finish_edit());
    assert!(app.step(StepKind::Applied));
    assert_eq!(app.deep.len(), 1);

    app.design
        .session
        .set_printed_proportions(figures(1.2))
        .expect("applies")
        .expect("a step");
    assert!(app.step(StepKind::Applied));
    let end = app.design.session.history_position();
    assert!(app.jump(end - 1), "back over the figures");
    assert_eq!(app.deep.len(), 1);
}

#[test]
fn without_a_design_nothing_is_kept() {
    let mut solve = SolveState::NotSolved;
    let mut asked = false;
    assert!(!solve.keep_after_step(None, StepKind::Applied, |_, _| asked = true));
    assert!(!solve.keep_after_jump(None, true, |_, _| asked = true));
    assert!(!asked);
    assert!(solve.current_solved(None).is_none());
}
