//! One keyed worker at a time measures the search cost and counts independent angles.
//!
//! - [`claim`] and [`settle`] keep one probe per key: a burst of slider changes asks for the
//!   same key again and again, and only the first asks a worker to time it.
//! - [`timed_probe`] is the worker's body: it looks at its cancel flag before the warm-up
//!   evaluation too, so a superseded probe pays for no evaluation at all.

use super::{
    Design, MainWindow, PROBE_SERIAL, PROBED, RetargetPlan, STEP_MS, SearchSettings,
    estimate::SCOPE, probe_evaluation, refresh_estimate,
};
use crate::gui::{
    background::{self, Lost},
    messages::MessageKind,
    show_toast,
};
use pleochroma_editor::solve_policy::design_to_gpu_planes_from_solved;
use std::{
    sync::{Arc, atomic::Ordering as AtomicOrdering},
    time::{Duration, Instant},
};

/// The plan influences live bounds through the target index. All offered ranges
/// are positive whole degrees, with identical eligibility. A fixed range locks
/// every angle. Lighting is always the grading tray.
pub(super) type ProbeKey = (u64, bool, u64);

pub(super) const fn key(generation: u64, settings: SearchSettings, n_to: f64) -> ProbeKey {
    (generation, settings.range_deg > 0.0, n_to.to_bits())
}

pub(super) fn free_tiers(key: ProbeKey, fallback: usize) -> usize {
    PROBED.with(|state| match *state {
        ProbeState::Done(held, free) if held == key => free,
        _ => fallback,
    })
}

pub(super) fn search_steps(
    key: ProbeKey,
    moving: usize,
    settings: SearchSettings,
    part: f64,
) -> Option<usize> {
    let count = free_tiers(key, moving);
    (count > 0).then(|| settings.search_budget(count, part).most_steps())
}

pub(super) fn invalidate() {
    PROBE_SERIAL.fetch_add(1, AtomicOrdering::SeqCst);
    PROBED.set(ProbeState::Idle);
    STEP_MS.set(None);
}

/// Where the probe of the current key stands.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(super) enum ProbeState {
    /// Nothing is timed or pending.
    #[default]
    Idle,
    /// A worker was asked to time this key.
    Pending(ProbeKey),
    /// This key was timed.
    Done(ProbeKey, usize),
}

/// Whether the caller must start a worker for `key`: `false` when that key is already timed or
/// pending. A different key supersedes whatever was pending.
pub(super) fn claim(key: ProbeKey) -> bool {
    PROBED.with_mut(|state| match *state {
        ProbeState::Pending(held) | ProbeState::Done(held, _) if held == key => false,
        _ => {
            STEP_MS.set(None);
            *state = ProbeState::Pending(key);
            true
        }
    })
}

/// A failed probe can be retried. Store a successful count and its timing together.
pub(super) fn settle(key: ProbeKey, result: Option<(usize, Option<f64>)>) {
    STEP_MS.set(result.and_then(|(_, ms)| ms));
    PROBED.set(match result {
        Some((free, _)) => ProbeState::Done(key, free),
        None => ProbeState::Idle,
    });
}

/// Times one evaluation of `design` in the target material on a worker thread (twice: the
/// first run pays for one-off setup) and shows the estimate when it is done. Skipped when the
/// same design, range and target were timed before.
pub(super) fn begin_probe(
    ui: &MainWindow,
    design: &Arc<Design>,
    plan: &Arc<RetargetPlan>,
    settings: SearchSettings,
    key: ProbeKey,
) {
    // One probe per key: a burst of slider changes asks for the same key repeatedly.
    if !claim(key) {
        return;
    }
    let serial = PROBE_SERIAL.fetch_add(1, AtomicOrdering::SeqCst) + 1;
    // A template-index target has no material to rate; there is nothing to time.
    let Some(material) = plan.target.material().cloned() else {
        settle(key, None);
        return;
    };
    let design = Arc::clone(design);
    let plan = Arc::clone(plan);
    #[cfg(feature = "ui-harness")]
    let counted = crate::harness_support::ProbeWorker::start();
    let work = move || {
        #[cfg(feature = "ui-harness")]
        let _counted = counted;
        // Sized once for the starting stone, outside the timed step: the editor's probe
        // measures a gem already sized for `design`.
        probe_with(
            || PROBE_SERIAL.load(AtomicOrdering::SeqCst) != serial,
            || {
                design.solve().ok().map(|solved| {
                    let planes = design_to_gpu_planes_from_solved(&design, &solved);
                    material.rated(&design, &planes)
                })
            },
            |gem| {
                let started = Instant::now();
                let outcome = probe_evaluation(&design, gem, &plan, &settings);
                let measured = (outcome.solved && outcome.projected).then(|| started.elapsed());
                (outcome.free_tiers, measured)
            },
        )
    };
    background::run_in_background("retarget-probe", ui, work, move |ui, answer| {
        let newest = PROBE_SERIAL.load(AtomicOrdering::SeqCst) == serial;
        show_landing(ui, newest, key, &answer);
    });
}

/// The work of one probe: sizes the starting stone, then times one evaluation of it. A
/// superseded probe solves and evaluates nothing more.
fn probe_with<G>(
    superseded: impl Fn() -> bool,
    size: impl FnOnce() -> Option<G>,
    mut time_one: impl FnMut(&G) -> (Option<usize>, Option<Duration>),
) -> Probed<(usize, Option<f64>)> {
    let Probed::Finished(sized) = sized_unless_superseded(&superseded, size) else {
        return Probed::Superseded;
    };
    let Some(gem) = sized else {
        return Probed::Finished(None);
    };
    timed_probe(superseded, || time_one(&gem))
}

/// Files the answer of the probe of `key`; `false` when a newer probe replaced it (`newest` is
/// false, or `key` is not pending any more). A lost or failed probe leaves `key` free, so the
/// next request times it again.
pub(super) fn land(
    newest: bool,
    key: ProbeKey,
    answer: &Result<Probed<(usize, Option<f64>)>, Lost>,
) -> bool {
    if !newest || PROBED.with(|state| *state) != ProbeState::Pending(key) {
        return false;
    }
    let result = match answer {
        Ok(Probed::Superseded) => return false,
        Ok(Probed::Finished(result)) => *result,
        Err(_) => None,
    };
    settle(key, result);
    if let Some((free, _)) = result {
        SCOPE.with_mut(|scope| {
            if let Some(scope) = scope {
                scope.free = free;
            }
        });
    }
    true
}

/// A probe's answer, back on the UI thread: shows the new estimate, and tells a probe that
/// was lost. An answer of a replaced probe changes nothing.
fn show_landing(
    ui: &MainWindow,
    newest: bool,
    key: ProbeKey,
    answer: &Result<Probed<(usize, Option<f64>)>, Lost>,
) {
    if !land(newest, key, answer) {
        return;
    }
    refresh_estimate(ui);
    if let Err(lost) = answer {
        show_toast(
            ui,
            &lost.sentence("The search could not be timed"),
            MessageKind::Error,
        );
    }
}

/// How a probe step ended: replaced by a newer probe, or run to its own result.
#[derive(Debug, PartialEq)]
pub(super) enum Probed<T> {
    /// A newer probe replaced this one; nothing was paid for beyond what had already run.
    Superseded,
    /// The step ran; `None` when it had no result (the stone did not solve).
    Finished(Option<T>),
}

/// Runs `size` (the starting stone's solve and rating) unless `superseded` already says the
/// probe was replaced; [`Probed::Superseded`] then, with nothing solved, so a burst of
/// distinct keys does not pay one solve each.
pub(super) fn sized_unless_superseded<T>(
    superseded: impl Fn() -> bool,
    size: impl FnOnce() -> Option<T>,
) -> Probed<T> {
    if superseded() {
        return Probed::Superseded;
    }
    Probed::Finished(size())
}

/// Times one evaluation with `time_one` (which reports the angle count, and how long it took),
/// after one warm-up that pays for the one-off setup. [`Probed::Superseded`] when `superseded`
/// said so before the warm-up or after it, with the evaluations that were not needed left unrun.
pub(super) fn timed_probe(
    superseded: impl Fn() -> bool,
    mut time_one: impl FnMut() -> (Option<usize>, Option<Duration>),
) -> Probed<(usize, Option<f64>)> {
    if superseded() {
        return Probed::Superseded;
    }
    #[cfg(feature = "ui-harness")]
    crate::harness_support::note_probe_warm_up();
    let _warm_up = time_one();
    if superseded() {
        return Probed::Superseded;
    }
    let (count, took) = time_one();
    Probed::Finished(count.map(|free| (free, took.map(|time| time.as_secs_f64() * 1000.0))))
}

#[cfg(test)]
mod tests {
    use super::super::estimate::SearchScope;
    use super::*;
    use crate::{
        RetargetModel,
        gui::{editor::callbacks::test_window::TestWindow, window_local},
    };
    use pleochroma_cut_ui_units::on_ui_thread;
    use slint::ComponentHandle;
    use std::cell::Cell;

    #[test]
    fn a_completed_count_overrides_the_plan_only_for_the_same_probe() {
        invalidate();
        let settings = SearchSettings::default();
        let first = key(3, settings, 1.76);
        let fixed = key(
            3,
            SearchSettings {
                range_deg: 0.0,
                ..settings
            },
            1.76,
        );
        assert!(claim(first));
        assert_eq!(free_tiers(first, 5), 5);
        // Three runs with one start and 300 + 20 + 3 per independent angle.
        assert_eq!(search_steps(first, 5, settings, 1.0), Some(1005));
        settle(first, Some((2, Some(4.0))));
        assert!(!claim(first));
        assert_eq!(free_tiers(first, 5), 2);
        assert_eq!(search_steps(first, 5, settings, 1.0), Some(978));
        assert_eq!(free_tiers(key(4, settings, 1.76), 5), 5);
        assert_eq!(free_tiers(fixed, 5), 5);
        assert!(claim(fixed));
        settle(fixed, Some((0, None)));
        assert_eq!(search_steps(fixed, 5, settings, 1.0), None);
        invalidate();
        assert_eq!(free_tiers(fixed, 5), 5);
        assert!(STEP_MS.with(|timing| *timing).is_none());

        // Reopening on the same design must not accept the previous worker.
        assert!(claim(first));
        invalidate();
        assert!(claim(first));
        assert!(!land(false, first, &Ok(Probed::Finished(None))));
        invalidate();
    }

    #[test]
    fn a_probe_that_panicked_may_be_asked_again() {
        let key: ProbeKey = (4, true, 1.76_f64.to_bits());
        for lost in [Lost::Panicked, Lost::NotStarted("x".into()), Lost::Closed] {
            invalidate();
            assert!(claim(key));
            assert!(land(true, key, &Err(lost)));
            assert!(claim(key));
            assert!(STEP_MS.with(|timing| *timing).is_none());
        }
        invalidate();
    }

    #[test]
    fn a_landed_probe_files_its_count_or_frees_the_key() {
        let key: ProbeKey = (4, true, 1.76_f64.to_bits());

        invalidate();
        assert!(claim(key));
        assert!(land(true, key, &Ok(Probed::Finished(Some((2, Some(4.0)))))));
        assert_eq!(free_tiers(key, 5), 2);
        assert_eq!(STEP_MS.with(|timing| *timing), Some(4.0));
        assert!(!claim(key));

        invalidate();
        assert!(claim(key));
        assert!(land(true, key, &Ok(Probed::Finished(None))));
        assert!(claim(key));

        invalidate();
        assert!(claim(key));
        assert!(!land(true, key, &Ok(Probed::Superseded)));
        assert!(!claim(key), "still pending");
        invalidate();
    }

    #[test]
    fn a_late_probe_changes_nothing() {
        let first: ProbeKey = (4, true, 1.76_f64.to_bits());
        let other: ProbeKey = (4, true, 1.54_f64.to_bits());
        invalidate();
        assert!(claim(first));
        assert!(claim(other));
        let answer = Ok(Probed::Finished(Some((2, None))));
        assert!(!land(false, other, &answer));
        assert!(!land(true, first, &answer));
        assert!(!land(true, first, &Err(Lost::Panicked)));
        assert!(!claim(other), "still pending");
        assert!(STEP_MS.with(|timing| *timing).is_none());
        invalidate();
    }

    #[test]
    fn a_probe_sizes_then_warms_up_then_times() {
        let sizes = Cell::new(0_u32);
        let timings = Cell::new(0_u32);
        let size = |gem: Option<u8>| {
            sizes.set(sizes.get() + 1);
            gem
        };
        let time_one = |_: &u8| {
            timings.set(timings.get() + 1);
            let took = if timings.get() == 1 { 90 } else { 5 };
            (Some(5), Some(Duration::from_millis(took)))
        };

        let replaced = probe_with(|| true, || size(Some(1)), time_one);
        assert_eq!(replaced, Probed::Superseded);
        assert_eq!((sizes.get(), timings.get()), (0, 0));

        let unsolved = probe_with(|| false, || size(None), time_one);
        assert_eq!(unsolved, Probed::Finished(None));
        assert_eq!((sizes.get(), timings.get()), (1, 0));

        let was_sized = Cell::new(false);
        let after_sizing = probe_with(
            || was_sized.get(),
            || {
                was_sized.set(true);
                size(Some(1))
            },
            time_one,
        );
        assert_eq!(after_sizing, Probed::Superseded);
        assert_eq!((sizes.get(), timings.get()), (2, 0));

        let normal = probe_with(|| false, || size(Some(1)), time_one);
        let Probed::Finished(Some((5, Some(ms)))) = normal else {
            panic!("the second evaluation solved: {normal:?}");
        };
        assert!((ms - 5.0).abs() < 1e-9, "{ms}");
        assert_eq!((sizes.get(), timings.get()), (3, 2));
    }

    #[test]
    fn a_lost_probe_is_told_and_an_old_one_is_not() {
        on_ui_thread(|| {
            let window = TestWindow::on(pleochroma_editor::EditorSession::fresh().design);
            let model = window.ui.global::<RetargetModel>();
            let key: ProbeKey = (4, true, 1.76_f64.to_bits());

            invalidate();
            assert!(claim(key));
            show_landing(&window.ui, false, key, &Err(Lost::Panicked));
            assert_eq!(window.message().0, "");
            show_landing(&window.ui, true, key, &Err(Lost::Panicked));
            assert_eq!(
                window.message(),
                (
                    "The search could not be timed: the work stopped because of an internal error."
                        .to_string(),
                    "error".to_string(),
                )
            );

            assert!(claim(key));
            SCOPE.set(Some(SearchScope { free: 5, part: 1.0 }));
            let answer = Ok(Probed::Finished(Some((3, Some(2.0)))));
            show_landing(&window.ui, true, key, &answer);
            assert_eq!(model.get_free_tier_count(), 3);
            let line = model.get_estimate_text();
            assert!(line.contains("2 ms a step"), "{line}");
            window_local::release_all();
        });
    }

    /// A burst asking for one key starts one worker; a new key supersedes
    /// it, and a probe that failed may be asked again.
    #[test]
    fn a_burst_of_requests_for_one_key_starts_one_probe() {
        let key: ProbeKey = (4, true, 1.76_f64.to_bits());
        let other: ProbeKey = (4, true, 1.54_f64.to_bits());
        settle(key, None);
        assert!(claim(key));
        assert!(!claim(key), "pending already");
        assert!(!claim(key));
        assert!(claim(other), "a new key supersedes");
        assert!(claim(key), "the old key is no longer pending");
        settle(key, Some((5, Some(2.0))));
        assert!(!claim(key), "already timed");
        settle(key, None);
        assert!(claim(key), "a failed probe is asked again");
        settle(key, None);
    }

    /// A probe superseded before its warm-up runs no evaluation.
    #[test]
    fn a_superseded_probe_runs_no_warm_up() {
        let runs = Cell::new(0_u32);
        let time_one = || {
            runs.set(runs.get() + 1);
            (Some(5), Some(Duration::from_millis(4)))
        };
        assert_eq!(timed_probe(|| true, time_one), Probed::Superseded);
        assert_eq!(runs.get(), 0, "no warm-up for a superseded probe");

        let after_warm_up = Cell::new(false);
        let result = timed_probe(
            || after_warm_up.get(),
            || {
                runs.set(runs.get() + 1);
                after_warm_up.set(true);
                (Some(5), Some(Duration::from_millis(4)))
            },
        );
        assert_eq!(result, Probed::Superseded, "superseded during the warm-up");
        assert_eq!(runs.get(), 1);
    }

    /// A probe superseded before it sized its stone runs no solve.
    #[test]
    fn a_superseded_probe_does_not_size_its_stone() {
        let solves = Cell::new(0_u32);
        let size = || {
            solves.set(solves.get() + 1);
            Some(1.0_f64)
        };
        assert_eq!(sized_unless_superseded(|| true, size), Probed::Superseded);
        assert_eq!(solves.get(), 0, "no solve for a superseded probe");
        assert_eq!(
            sized_unless_superseded(|| false, size),
            Probed::Finished(Some(1.0))
        );
        assert_eq!(solves.get(), 1);
    }

    #[test]
    fn a_current_probe_times_the_second_evaluation_after_one_warm_up() {
        let calls = Cell::new(0_u32);
        let result = timed_probe(
            || false,
            || {
                calls.set(calls.get() + 1);
                let took = if calls.get() == 1 { 90 } else { 5 };
                (Some(5), Some(Duration::from_millis(took)))
            },
        );
        assert_eq!(calls.get(), 2);
        let Probed::Finished(Some((5, Some(ms)))) = result else {
            panic!("the second evaluation solved: {result:?}");
        };
        assert!((ms - 5.0).abs() < 1e-9, "{ms}");
        assert_eq!(
            timed_probe(|| false, || (Some(0), None)),
            Probed::Finished(Some((0, None)))
        );
        assert_eq!(
            timed_probe(|| false, || (None, None)),
            Probed::Finished(None)
        );
    }
}
