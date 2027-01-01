use super::super::{
    AxisState, StoneSize, axes_start_solver, lch_start_solver, tests::fake_solve,
};
use super::*;
use crate::{gui::background::Question, gui::window_local, harness_support::refuse_next_thread};
use pleochroma::optics::materials::variants::TensorRank;
use pleochroma_cut_ui_units::on_ui_thread;
use slint::Model as _;
use std::{
    rc::Rc,
    sync::{Mutex, mpsc},
    thread::{self, ThreadId},
    time::Duration,
};

const WAIT: Duration = Duration::from_secs(10);

/// Two rows of a uniaxial stone.
const L: [[f64; 3]; 2] = [[50.0, 40.0, 265.0], [60.0, 40.0, 140.0]];

/// A worker with a made-up solve, and what it sends.
struct Probe {
    worker: LatestWorker<Request>,
    /// The thread of every single solve.
    ran_on: mpsc::Receiver<ThreadId>,
    landed: mpsc::Receiver<(Asked, Option<Matched>)>,
}

/// A worker whose solve panics for the tone 13.
fn probe() -> Probe {
    let (ids, ran_on) = mpsc::channel();
    let (answers, landed) = mpsc::channel();
    let solve = move |wanted: &Match, _: &AtomicBool| match wanted {
        Match::Single { lch, stone } => {
            assert!((lch[0] - 13.0).abs() > f64::EPSILON, "boom");
            ids.send(thread::current().id()).expect("the test listens");
            Some(Matched::Single(fake_solve(*lch), *stone))
        }
        Match::Rows { lch, .. } => Some(Matched::Rows {
            input: lch.clone(),
            solves: lch.iter().copied().map(fake_solve).collect(),
        }),
    };
    let land: Land = Arc::new(move |asked: Asked, matched: Option<Matched>| {
        answers.send((asked, matched)).expect("the test listens");
    });
    Probe {
        worker: worker(solve, land),
        ran_on,
        landed,
    }
}

fn single(tone: f64) -> Match {
    Match::Single {
        lch: [tone, 20.0, 80.0],
        stone: StoneSize {
            width_mm: 7.0,
            path_mm: 9.9,
        },
    }
}

#[test]
fn a_match_that_panics_is_answered_and_the_next_one_runs_on_the_worker() {
    let probe = probe();
    let question = Question::default();
    let request = |tone| Request {
        asked: question.ask(),
        wanted: single(tone),
    };

    probe.worker.submit(request(13.0)).expect("the worker starts");
    let (asked, matched) = probe.landed.recv_timeout(WAIT).expect("an answer");
    assert!(matched.is_none());
    assert!(asked.still_wanted());

    probe.worker.submit(request(50.0)).expect("the worker goes on");
    let (_, matched) = probe.landed.recv_timeout(WAIT).expect("an answer");
    let Some(Matched::Single(solve, _)) = matched else {
        panic!("a solve: {matched:?}");
    };
    assert!((solve.lch[0] - 50.0).abs() < 1e-12);
    let ran_on = probe.ran_on.recv_timeout(WAIT).expect("the solve ran");
    assert_ne!(ran_on, thread::current().id());
}

#[test]
fn a_refused_match_thread_is_an_error_and_the_next_match_starts_it() {
    let probe = probe();
    let question = Question::default();
    let request = |tone| Request {
        asked: question.ask(),
        wanted: single(tone),
    };

    let fault = refuse_next_thread("color-solve");
    assert!(!fault.reached());
    let refused = probe
        .worker
        .submit(request(50.0))
        .expect_err("the start is refused");
    assert!(fault.reached());
    assert_eq!(refused.error.to_string(), "refused by the UI harness");
    assert!(probe.landed.try_recv().is_err());
    assert!(probe.ran_on.try_recv().is_err());

    assert!(matches!(probe.worker.submit(request(60.0)), Ok(None)));
    let (_, matched) = probe.landed.recv_timeout(WAIT).expect("an answer");
    let Some(Matched::Single(solve, _)) = matched else {
        panic!("a solve: {matched:?}");
    };
    assert!((solve.lch[0] - 60.0).abs() < 1e-12);
}

#[test]
fn a_match_solves_what_it_was_asked_for_and_stops_when_cancelled() {
    let rows = Match::Rows {
        lch: L.to_vec(),
        previous: vec![None, None],
        path_mm: 5.0,
    };
    let stone = StoneSize {
        width_mm: 3.5,
        path_mm: 5.0,
    };
    let one = Match::Single { lch: L[0], stone };
    let running = AtomicBool::new(false);

    let Some(Matched::Rows { input, solves }) = solve(&rows, &running) else {
        panic!("rows");
    };
    assert_eq!(input, L);
    assert_eq!(solves.iter().map(|solve| solve.lch).collect::<Vec<_>>(), L);
    assert_eq!(
        solve(&one, &running),
        lch_color::solve_lch(L[0], 5.0, &running).map(|solve| Matched::Single(solve, stone))
    );

    let cancelled = AtomicBool::new(true);
    assert_eq!(solve(&rows, &cancelled), None);
    assert_eq!(solve(&one, &cancelled), None);
}

/// The open rows of a uniaxial stone, none matched yet.
fn open_rows() -> SharedAxes {
    let mut state = AxisState::closed();
    state.rank = TensorRank::Uniaxial;
    state.host_known = true;
    state.lch = L.to_vec();
    state.solves = vec![None; 2];
    Arc::new(Mutex::new(state))
}

#[test]
fn each_answer_of_a_match_ends_the_matching_state() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let model = ui.global::<BodyColorEditorModel>();
        let axes = open_rows();
        let last = LastSolve::default();
        let question = Question::default();
        let land = |asked: &Asked, matched| {
            model.set_busy(true);
            model.set_has_solution(false);
            land_match(&ui, &axes, &last, asked, matched);
        };
        let rows = |input: [[f64; 3]; 2]| {
            Some(Matched::Rows {
                input: input.to_vec(),
                solves: input.into_iter().map(fake_solve).collect(),
            })
        };
        let unmatched = |step: &str| {
            assert!(!model.get_busy(), "{step}");
            assert!(!model.get_has_solution(), "{step}");
            assert_eq!(model.get_badge_text().as_str(), UNMATCHED_TEXT, "{step}");
            assert!(!model.get_reachable(), "{step}");
            assert!(lock_axes(&axes).solves.iter().all(Option::is_none), "{step}");
        };

        let replaced = question.ask();
        let _newer = question.ask();
        let stone = StoneSize::of_girdle(None);
        land(&replaced, Some(Matched::Single(fake_solve(L[0]), stone)));
        assert!(model.get_busy());
        assert!(last.lock().expect("the last solve").is_none());

        land(&question.ask(), None);
        unmatched("a lost answer");

        let mut other = L;
        other[1][0] = 70.0;
        land(&question.ask(), rows(other));
        unmatched("rows of another input");

        land(&question.ask(), rows(L));
        assert!(!model.get_busy());
        assert!(model.get_has_solution());
        assert!(lock_axes(&axes).solves.iter().all(Option::is_some));
        let labels: Vec<_> = model.get_swatch_labels().iter().collect();
        assert_eq!(labels, ["Face-Up", "Along", "Across"]);

        land(
            &question.ask(),
            Some(Matched::Single(fake_solve(L[0]), stone)),
        );
        assert!(!model.get_busy());
        assert!(model.get_has_solution());
        assert_eq!(
            last.lock().expect("the last solve").as_ref(),
            Some(&fake_solve(L[0]))
        );
        window_local::release_all();
    });
}

#[test]
fn a_match_that_cannot_start_says_why_and_ends_the_matching_state() {
    const REFUSED: &str = "The color could not be matched: the worker thread could not be \
                           created (refused by the UI harness).";
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let model = ui.global::<BodyColorEditorModel>();
        let axes = open_rows();
        let last = LastSolve::default();
        let question = Question::default();
        let refused = |step: &str| {
            assert!(!model.get_busy(), "{step}");
            assert!(!model.get_has_solution(), "{step}");
            assert_eq!(model.get_badge_text().as_str(), REFUSED, "{step}");
        };

        let rows = probe();
        let landed = rows.landed;
        let worker = Rc::new(rows.worker);
        let start = axes_start_solver(question.clone(), Arc::clone(&axes), Rc::clone(&worker));
        {
            let _fault = refuse_next_thread("color-solve");
            start(&ui);
        }
        refused("the rows");

        start(&ui);
        assert!(model.get_busy());
        assert!(!model.get_has_solution());
        landed.recv_timeout(WAIT).expect("an answer");

        let before = question.ask();
        model.set_busy(true);
        lock_axes(&axes).lch.clear();
        start(&ui);
        assert!(!model.get_busy());
        assert!(!before.still_wanted());
        assert!(landed.try_recv().is_err());

        let fresh = probe();
        let landed = fresh.landed;
        let start_single = lch_start_solver(
            question,
            Arc::clone(&last),
            Rc::new(|_| StoneSize::of_girdle(None)),
            Rc::new(fresh.worker),
        );
        *last.lock().expect("the last solve") = Some(fake_solve(L[0]));
        {
            let _fault = refuse_next_thread("color-solve");
            start_single(&ui, [50.0, 20.0, 80.0]);
        }
        assert!(last.lock().expect("the last solve").is_none());
        refused("the single color");
        start_single(&ui, [50.0, 20.0, 80.0]);
        assert!(model.get_busy());
        landed.recv_timeout(WAIT).expect("an answer");
        window_local::release_all();
    });
}
