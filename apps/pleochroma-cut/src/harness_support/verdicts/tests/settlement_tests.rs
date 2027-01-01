//! The settle waits of the director, driven by a script of facts in virtual time.

use crate::harness_support::verdicts::{
    GirdleSolveReadback, RenderFacts, SettleFacts, SettleMark, SettleNeed, SettleProbe, SolveBadge,
    SolveFacts, TraceFrame, TraceState, VerdictFacts, authored_girdle_need, before_deadline,
    settle_step,
};
use std::time::Duration;

mod path_entry;
mod tier_lessons;

const MARK: SettleMark = SettleMark {
    solve: 3,
    design: Some(20),
    epoch: None,
    canceled: false,
    frame: 10,
    scene: Some(SCENE),
};
const DEBOUNCE: Duration = Duration::from_millis(350);
/// The scene of the step's finished picture.
const SCENE: u64 = 7;

/// The facts as a function of the virtual time the waits advanced.
struct Script<F> {
    at: Duration,
    facts: F,
}

impl<F: Fn(Duration) -> SettleFacts> SettleProbe for Script<F> {
    fn facts(&mut self) -> SettleFacts {
        (self.facts)(self.at)
    }

    fn pump(&mut self, time: Duration) {
        self.at += time;
    }

    fn wait(&mut self, cap: Duration, done: &mut dyn FnMut(&SettleFacts, Duration) -> bool) -> bool {
        let start = self.at;
        loop {
            let at = self.at;
            let elapsed = at.checked_sub(start).expect("virtual time must not regress");
            match before_deadline(cap, || elapsed, || done(&(self.facts)(at), elapsed)) {
                Some(false) => self.at += Duration::from_millis(100),
                Some(true) => return true,
                None => return false,
            }
        }
    }
}

fn settle(facts: impl Fn(Duration) -> SettleFacts) -> Result<SettleMark, &'static str> {
    settle_as(SettleNeed::Observe, facts)
}

fn settle_as(
    need: SettleNeed,
    facts: impl Fn(Duration) -> SettleFacts,
) -> Result<SettleMark, &'static str> {
    settle_step(
        &mut Script {
            at: Duration::ZERO,
            facts,
        },
        MARK,
        need,
        DEBOUNCE,
    )
}

#[test]
fn the_girdle_solver_expectation_is_tied_to_the_authored_lesson_recipes() {
    use pleochroma_editor::guide::{GuideCatalog, Perform};
    let catalog = GuideCatalog::new();
    let guide = catalog.get("solving-status").expect("the status tutorial");
    let expected = [
        SettleNeed::Observe, SettleNeed::Observe, SettleNeed::GirdleAnchorEdit,
        SettleNeed::GirdleAnchorSolve, SettleNeed::GirdleAnchorRepair, SettleNeed::Observe,
    ];
    for (index, need) in expected.into_iter().enumerate() {
        assert_eq!(authored_girdle_need(guide, index), Ok(need));
    }
    let mut changed = guide.clone();
    changed.steps[3].perform = Some(Perform::undo());
    assert!(authored_girdle_need(&changed, 3).is_err());
    changed.id = "another-lesson".to_owned();
    assert_eq!(authored_girdle_need(&changed, 3), Ok(SettleNeed::Observe));
}

fn girdle_failed() -> SettleFacts {
    use pleochroma::geometry::meet_solver::Block;
    use pleochroma_cut_core::MissingAnchor;
    use pleochroma_editor::guide::MeetKind;
    let mut facts = finished();
    facts.render.expected = false;
    facts.solve.epoch = Some(8);
    facts.solve.badge = SolveBadge::Failed;
    facts.solve.girdle = GirdleSolveReadback::from_window(
        Some(MeetKind::Unspecified), true, &MissingAnchor::block_sentence(Block::Girdle), 0,
    );
    facts
}

fn settle_girdle(need: SettleNeed, prior_design: u64, facts: SettleFacts)
    -> Result<SettleMark, &'static str> {
    let before = SettleMark { design: Some(prior_design), epoch: Some(8), ..MARK };
    settle_step(&mut Script { at: Duration::ZERO, facts: |_| facts }, before, need, DEBOUNCE)
}

#[test]
fn the_girdle_edit_accepts_a_current_failure_or_an_unattempted_solve_with_auto_solve_off() {
    let broken = girdle_failed();
    assert!(settle_girdle(SettleNeed::GirdleAnchorEdit, 20, broken).is_ok());
    failed_with(settle_girdle(SettleNeed::Observe, 20, broken), "solve failed");
    failed_with(settle_girdle(SettleNeed::GirdleAnchorEdit, 21, broken), "wrong editor revision");
    let mut waiting = broken;
    waiting.solve.badge = SolveBadge::NotSolved;
    waiting.solve.generation = MARK.solve;
    waiting.solve.girdle.missing_girdle_only = false;
    assert!(settle_girdle(SettleNeed::GirdleAnchorEdit, 20, waiting).is_ok());
    waiting.solve.owes_solve = true;
    failed_with(settle_girdle(SettleNeed::GirdleAnchorEdit, 20, waiting), "required solve did not land");
}

#[test]
fn deliberate_girdle_solve_requires_a_fresh_failure_of_the_same_design_for_only_that_block() {
    use pleochroma::geometry::meet_solver::Block;
    use pleochroma_cut_core::MissingAnchor;
    let need = SettleNeed::GirdleAnchorSolve;
    let valid = girdle_failed();
    assert!(settle_girdle(need, 21, valid).is_ok());
    let mut changed = valid;
    changed.solve.generation = MARK.solve;
    failed_with(settle_girdle(need, 21, changed), "required solve did not land");
    changed = valid;
    changed.solve.epoch = Some(9);
    failed_with(settle_girdle(need, 21, changed), "wrong editor revision");
    failed_with(settle_girdle(need, 20, valid), "wrong editor revision");
    changed = valid;
    changed.solve.badge = SolveBadge::Solved;
    failed_with(settle_girdle(need, 21, changed), "authored failed solve");
    changed = valid;
    changed.render.expected = true;
    changed.render.trace = TraceState::Refused;
    failed_with(settle_girdle(need, 21, changed), "tracer refused the scene");
    changed = valid;
    changed.solve.girdle = GirdleSolveReadback::from_window(
        valid.solve.girdle.meet, false, &MissingAnchor::block_sentence(Block::Girdle), 0,
    );
    failed_with(settle_girdle(need, 21, changed), "only the missing Girdle anchor");
    for blocks in [vec![Block::Pavilion], vec![Block::Girdle, Block::Crown]] {
        let wrong = MissingAnchor { blocks }.to_string();
        changed = valid;
        changed.solve.girdle = GirdleSolveReadback::from_window(
            valid.solve.girdle.meet, true, &wrong, 0,
        );
        failed_with(settle_girdle(need, 21, changed), "only the missing Girdle anchor");
    }
}

#[test]
fn the_girdle_repair_requires_a_new_closed_solid_with_the_scale_anchor_restored() {
    use pleochroma_editor::guide::MeetKind;
    let need = SettleNeed::GirdleAnchorRepair;
    let mut restored = girdle_failed();
    restored.solve.badge = SolveBadge::Solved;
    restored.solve.girdle =
        GirdleSolveReadback::from_window(Some(MeetKind::ExactScale), false, "Closed solid.", 13);
    assert!(settle_girdle(need, 20, restored).is_ok());
    failed_with(settle_girdle(need, 21, restored), "wrong editor revision");
    let mut not_closed = restored;
    not_closed.solve.girdle =
        GirdleSolveReadback::from_window(Some(MeetKind::ExactScale), false, "Closed solid.", 0);
    failed_with(settle_girdle(need, 20, not_closed), "fresh closed solve");
    restored.solve.girdle.meet = Some(MeetKind::Unspecified);
    failed_with(settle_girdle(need, 20, restored), "fresh closed solve");
}

/// A step whose solve, verdict and frame are all new and finished.
fn finished() -> SettleFacts {
    SettleFacts {
        solve: SolveFacts {
            running: false,
            generation: 4,
            design: Some(21),
            badge: SolveBadge::Solved,
            ..SolveFacts::default()
        },
        verdict: VerdictFacts::default(),
        render: RenderFacts {
            expected: true,
            editor_picture: true,
            trace: TraceState::Idle,
            scene: Some(SCENE),
            picture_scene: Some(SCENE),
            frame_generation: 11,
            trace_frame: None,
            local: false,
            editor_path: None,
        },
    }
}

fn failed_with(result: Result<SettleMark, &'static str>, part: &str) {
    assert!(
        result.is_err_and(|why| why.contains(part)),
        "{part}: {result:?}"
    );
}

/// The control of the cases below; a fast new result settles and moves the
/// mark.
#[test]
fn a_fast_new_result_settles_and_moves_the_mark() {
    assert_eq!(
        settle_as(SettleNeed::Solve, |_| finished()),
        Ok(SettleMark {
            solve: 4,
            design: Some(21),
            frame: 11,
            ..MARK
        })
    );
}

/// An idle verdict that is still stale on a solved design fails the step, although
/// `busy` is off. A design left "Not solved" keeps its dimmed badge.
#[test]
fn an_idle_stale_verdict_fails_a_solved_design_only() {
    let stale = |badge| {
        let mut facts = finished();
        facts.verdict.stale = true;
        facts.solve.badge = badge;
        facts
    };
    failed_with(settle(|_| stale(SolveBadge::Solved)), "earlier design");
    failed_with(settle(|_| stale(SolveBadge::Failed)), "earlier design");
    assert!(settle(|_| stale(SolveBadge::NotSolved)).is_ok());
    let busy = settle(|_| {
        let mut facts = finished();
        facts.verdict.busy = true;
        facts
    });
    failed_with(busy, "verdict was still being worked out");
}

/// A refusal is a failed render, not a landed one.
#[test]
fn a_trace_refusal_is_not_a_landed_picture() {
    let refused = settle(|_| {
        let mut facts = finished();
        facts.render.trace = TraceState::Refused;
        facts
    });
    failed_with(refused, "refused");
}

/// The picture of an earlier scene never settles a step, whether no frame
/// came at all or a late earlier one did (the frame counter moved); the current picture that
/// comes later does. A reading step whose scene stayed put can keep a current frame.
#[test]
fn only_the_picture_of_the_current_scene_settles_a_render() {
    for frame_generation in [MARK.frame, MARK.frame + 1] {
        let earlier = settle(|_| {
            let mut facts = finished();
            facts.render.picture_scene = Some(SCENE - 1);
            facts.render.frame_generation = frame_generation;
            facts
        });
        failed_with(earlier, "earlier scene");
    }
    let old_frame_after_a_solve = settle(|_| {
        let mut facts = finished();
        facts.render.frame_generation = MARK.frame;
        facts
    });
    failed_with(old_frame_after_a_solve, "no finished frame");

    let late = settle(|at| {
        let mut facts = finished();
        if at < Duration::from_secs(5) {
            facts.render.picture_scene = Some(SCENE - 1);
        }
        facts
    });
    assert!(late.is_ok(), "{late:?}");
    let no_solve = settle(|_| {
        let mut facts = finished();
        facts.solve.generation = MARK.solve;
        facts.solve.design = MARK.design;
        facts.render.frame_generation = MARK.frame;
        facts
    });
    assert_eq!(no_solve, Ok(MARK));
}

/// A solve that ran and ended with the design "Not solved" and no result was
/// canceled; a solve that never ends is named as running.
#[test]
fn a_canceled_or_endless_solve_fails_the_step() {
    let canceled = settle(|at| {
        let mut facts = finished();
        facts.solve = SolveFacts {
            running: at < Duration::from_secs(1),
            generation: MARK.solve,
            badge: SolveBadge::NotSolved,
            ..SolveFacts::default()
        };
        facts
    });
    failed_with(canceled, "without a result");
    let missed_running = settle(|_| {
        let mut facts = finished();
        facts.solve.generation = MARK.solve;
        facts.solve.badge = SolveBadge::NotSolved;
        facts.solve.canceled = true;
        facts
    });
    failed_with(missed_running, "without a result");

    let second_canceled = settle(|at| {
        let mut facts = finished();
        if at < Duration::from_secs(1) {
            facts.solve.generation = MARK.solve;
            facts.solve.running = true;
        } else if at >= Duration::from_millis(1300) {
            facts.solve.canceled = true;
            facts.solve.badge = SolveBadge::NotSolved;
        }
        facts
    });
    failed_with(second_canceled, "without a result");
    let endless = settle(|_| {
        let mut facts = finished();
        facts.solve.running = true;
        facts
    });
    failed_with(endless, "solve was still running");
}

/// Between the finished frame's first observation (1100 ms) and the last paint pump (1400 ms).
const LAST_PUMP: Duration = Duration::from_millis(1200);

/// A step that moved only the camera or the light has no new solve: the picture of the scene
/// before it is not its outcome. Fails when a current-looking old frame settles the step.
#[test]
fn an_old_frame_after_a_render_only_action_is_rejected() {
    let camera_only = |frames| {
        let mut facts = finished();
        facts.solve.generation = MARK.solve;
        facts.solve.design = MARK.design;
        facts.render.frame_generation = frames;
        facts
    };
    failed_with(
        settle_as(SettleNeed::Render, |_| camera_only(MARK.frame)),
        "no finished frame",
    );
    assert_eq!(
        settle_as(SettleNeed::Render, |_| camera_only(MARK.frame + 1)),
        Ok(SettleMark { frame: MARK.frame + 1, ..MARK })
    );
}

/// A solve that ends after its cap is a failed step, although it has ended by the time the
/// facts are read.
#[test]
fn a_solve_that_ends_just_past_its_deadline_fails_the_step() {
    let late = settle(|at| {
        let mut facts = finished();
        // The first wait starts at 350 ms and expires at 20,350 ms.
        facts.solve.running = at < Duration::from_millis(20_351);
        facts
    });
    failed_with(late, "solve was still running");
}

#[test]
fn a_verdict_that_turns_current_after_the_deadline_cannot_settle() {
    // The verdict wait starts at 800 ms. At its 30-second cutoff the badge is still busy.
    let expired = settle(|at| {
        let mut facts = finished();
        facts.verdict.busy = at <= Duration::from_millis(30_800);
        facts
    });
    failed_with(expired, "verdict was still being worked out");
}

#[test]
fn an_observation_that_crosses_its_deadline_does_not_count() {
    use std::cell::Cell;

    let deadline = Duration::from_millis(10);
    let at = Cell::new(Duration::from_millis(9));
    assert_eq!(before_deadline(deadline, || at.get(), || true), Some(true));
    let observed = before_deadline(deadline, || at.get(), || {
        at.set(Duration::from_millis(11));
        true
    });
    assert_eq!(observed, None);
    assert_eq!(
        before_deadline(deadline, || at.get(), || panic!("the deadline already passed")),
        None
    );
}

#[test]
fn a_requested_solve_needs_a_result_from_this_action() {
    let missing = settle_as(SettleNeed::Solve, |_| {
        let mut facts = finished();
        facts.solve.generation = MARK.solve;
        facts
    });
    failed_with(missing, "required solve did not land");

    let delayed = settle_as(SettleNeed::Solve, |at| {
        let mut facts = finished();
        if at < Duration::from_secs(2) {
            facts.solve.generation = MARK.solve;
            facts.solve.running = at >= Duration::from_secs(1);
            facts.solve.badge = SolveBadge::NotSolved;
        }
        facts
    });
    assert_eq!(delayed, Ok(SettleMark { solve: 4, design: Some(21), frame: 11, ..MARK }));
}

#[test]
fn no_render_context_cannot_supply_a_current_frame() {
    let missing = settle_as(SettleNeed::Render, |_| {
        let mut facts = finished();
        facts.render.scene = None;
        facts.render.picture_scene = None;
        facts
    });
    failed_with(missing, "traced scene was unavailable");
}

/// Every fact is read again after the last pump: a refusal, a new solve or a moved scene that
/// appears during it leaves the step unsettled. Fails when the mark is taken from the last
/// pump without a second look.
#[test]
fn a_change_during_the_last_pump_fails_the_step() {
    let during = |change: fn(&mut SettleFacts)| {
        settle(move |at| {
            let mut facts = finished();
            if at >= LAST_PUMP {
                change(&mut facts);
            }
            facts
        })
    };
    assert!(during(|_| ()).is_ok(), "the premise");
    failed_with(
        during(|facts| facts.render.trace = TraceState::Refused),
        "refused",
    );
    failed_with(
        during(|facts| facts.solve.generation += 1),
        "another solve",
    );
    failed_with(during(|facts| facts.solve.running = true), "another solve");
    failed_with(
        during(|facts| facts.render.scene = Some(SCENE + 1)),
        "scene changed",
    );
    failed_with(
        during(|facts| facts.verdict.stale = true),
        "earlier design",
    );
}

#[test]
fn an_editor_solve_does_not_invalidate_a_different_picture() {
    let library = settle(|_| {
        let mut facts = finished();
        facts.render.editor_picture = false;
        facts.render.frame_generation = MARK.frame;
        facts
    });
    assert_eq!(library, Ok(SettleMark { solve: 4, design: Some(21), ..MARK }));
}

/// A step with no traced view is exempt from the render wait, and keeps its
/// verdict check.
#[test]
fn an_unrendered_step_is_exempt_from_the_render_wait_only() {
    let unrendered = |stale| {
        let mut facts = finished();
        facts.verdict.stale = stale;
        facts.render = RenderFacts {
            expected: false,
            editor_picture: true,
            trace: TraceState::Refused,
            scene: Some(SCENE),
            picture_scene: None,
            frame_generation: MARK.frame,
            trace_frame: None,
            local: false,
            editor_path: None,
        };
        facts
    };
    assert_eq!(
        settle(|_| unrendered(false)),
        Ok(SettleMark {
            solve: 4,
            design: Some(21),
            ..MARK
        })
    );
    failed_with(settle(|_| unrendered(true)), "earlier design");
}

const TRACE_START: Duration = Duration::from_millis(1100);

#[test]
fn a_refusal_already_visible_before_the_render_pump_cannot_clear_into_success() {
    let before_render_pump = TRACE_START
        .checked_sub(Duration::from_millis(300))
        .expect("the scripted trace start includes a full 300 ms render pump");
    let result = settle_as(SettleNeed::Render, |at| {
        let mut facts = tracing(11, 256, true);
        if at == before_render_pump {
            facts.render.trace = TraceState::Refused;
        }
        facts
    });
    failed_with(result, "tracer refused");
}

#[test]
fn an_idle_local_view_cannot_settle_on_a_preview_or_stale_receipt() {
    for stale in [false, true] {
        let result = settle_as(SettleNeed::Render, |_| {
            let mut facts = tracing(11, 256, true);
            facts.render.trace_frame = if stale {
                facts.render.trace_frame.map(|frame| TraceFrame { scene: SCENE - 1, ..frame })
            } else {
                None
            };
            facts
        });
        failed_with(result, "no finished frame");
    }
}

fn tracing(frame: usize, samples: u32, converged: bool) -> SettleFacts {
    let mut facts = finished();
    facts.render.frame_generation = frame;
    facts.render.local = true;
    facts.render.trace = if converged { TraceState::Idle } else { TraceState::Running };
    facts.render.trace_frame = Some(TraceFrame { scene: SCENE, frame, samples, target: 256, converged });
    facts
}

fn trace_seconds(at: Duration) -> u64 {
    at.saturating_sub(TRACE_START).as_secs()
}

#[test]
fn current_samples_keep_a_slow_live_trace_alive_only_until_its_hard_limit() {
    let scripted = |finish| {
        settle_as(SettleNeed::Render, |at| match trace_seconds(at) {
            sec if sec >= finish => tracing(15, 256, true),
            700.. => tracing(14, 230, false),
            450.. => tracing(13, 180, false),
            200.. => tracing(12, 72, false),
            _ => tracing(11, 0, false),
        })
    };
    assert_eq!(
        scripted(850),
        Ok(SettleMark { frame: 15, ..finished().mark() })
    );
    failed_with(scripted(900), "total limit");
}

#[test]
fn other_scenes_old_frames_and_progress_at_the_deadline_cannot_buy_time() {
    for frame in [
        TraceFrame { scene: SCENE - 1, frame: 11, samples: 64, target: 256, converged: false },
        TraceFrame { scene: SCENE, frame: 10, samples: 64, target: 256, converged: false },
    ] {
        failed_with(settle_as(SettleNeed::Render, |at| match trace_seconds(at) {
            350.. => tracing(12, 256, true),
            299.. => {
                let mut facts = tracing(11, 0, false);
                facts.render.trace_frame = Some(frame);
                facts
            }
            _ => tracing(11, 0, false),
        }), "no finished frame");
    }
    failed_with(settle_as(SettleNeed::Render, |at| match trace_seconds(at) {
        350.. => tracing(13, 256, true),
        300.. => tracing(12, 64, false),
        _ => tracing(11, 0, false),
    }), "no finished frame");
}

#[test]
fn duplicate_samples_and_idle_nonconverged_frames_do_not_extend_or_finish_a_trace() {
    for (frame, samples, state) in [
        (13, 198, TraceState::Running),
        (12, 205, TraceState::Running),
        (13, 205, TraceState::Idle),
    ] {
        let stalled = settle_as(SettleNeed::Render, |at| match trace_seconds(at) {
            520.. => tracing(14, 256, true),
            499.. => {
                let mut facts = tracing(frame, samples, false);
                facts.render.trace = state;
                facts
            }
            200.. => tracing(12, 198, false),
            _ => tracing(11, 0, false),
        });
        failed_with(stalled, "stopped advancing");
    }
}

#[test]
fn a_new_scene_or_a_reset_sample_budget_cannot_take_over_the_wait() {
    for (scene, samples, target, reason) in [
        (SCENE + 1, 200, 256, "scene changed"),
        (SCENE, 200, 224, "samples or target reset"),
        (SCENE, 150, 256, "samples or target reset"),
    ] {
        let moved = settle_as(SettleNeed::Render, |at| match trace_seconds(at) {
            400.. => {
                let mut facts = tracing(13, samples, false);
                facts.render.scene = Some(scene);
                facts.render.picture_scene = Some(scene);
                facts.render.trace_frame = Some(TraceFrame {
                    scene, frame: 13, samples, target, converged: false,
                });
                facts
            }
            200.. => tracing(12, 198, false),
            _ => tracing(11, 0, false),
        });
        failed_with(moved, reason);
    }
}

#[test]
fn a_later_incomplete_local_picture_invalidates_the_finished_receipt() {
    let result = settle_as(SettleNeed::Render, |at| {
        if at >= TRACE_START + Duration::from_millis(300) {
            let mut facts = tracing(12, 254, false);
            facts.render.trace = TraceState::Idle;
            facts
        } else {
            tracing(11, 256, true)
        }
    });
    failed_with(result, "scene changed");
}

