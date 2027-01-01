use super::*;
use crate::{SolidPreviewModel, ViewportModel, bridge::render_thread::RenderContext};
use pleochroma_cut_ui_units::on_ui_thread;
use std::sync::{Arc, Mutex};

/// Pins the list without a window: what it refuses, ends and knows about chips.
#[test]
fn the_job_list_starts_ends_and_refuses() {
    let mut list = JobList::default();
    list.start(JobId(1), LongJob::Optimize, Some(4));
    list.start(JobId(2), LongJob::PreviewBatch, None);
    list.start(JobId(3), LongJob::RoughPlan, None);
    assert_eq!(
        list.refusal(LongJob::Solve),
        Some("Optimize is running. Wait for it to finish or cancel it first.".to_owned())
    );
    assert_eq!(
        list.refusal(LongJob::TiltBatch),
        Some("The preview batch is running. Wait for it to finish or cancel it first.".to_owned())
    );
    assert_eq!(list.refusal(LongJob::LibraryImport), None);
    assert_eq!(
        list.end(JobId(2)).map(|ended| ended.job),
        Some(LongJob::PreviewBatch)
    );
    assert_eq!(list.jobs(), [LongJob::Optimize, LongJob::RoughPlan]);
    assert!(list.end(JobId(2)).is_none());
    assert_eq!(list.chip_of(JobId(1)), Some(4));
    assert_eq!(list.chip_of(JobId(3)), None);
    assert_eq!(list.chip_of(JobId(9)), None);
}

/// Pins the readings: each flag, and `busy_action` for jobs that block a Solve or do not.
#[test]
fn the_flags_are_read_off_the_list() {
    use LongJob::{
        AngleSweep, DeepSolve, LibraryImport, Optimize, PreviewBatch, RiRangeBatch, RoughPlan,
        Solve, TiltBatch,
    };
    let rows: [(&[LongJob], &[LongJob], &str); 8] = [
        (&[], &[], ""),
        (&[Solve], &[Solve], "Solve"),
        (
            &[PreviewBatch, DeepSolve],
            &[PreviewBatch, DeepSolve],
            "Deep Solve",
        ),
        (&[RoughPlan], &[], ""),
        (&[AngleSweep], &[AngleSweep], "the Angle Sweep"),
        (
            &[TiltBatch, LibraryImport],
            &[TiltBatch, LibraryImport],
            "",
        ),
        (&[RiRangeBatch], &[RiRangeBatch], ""),
        (&[Optimize], &[Optimize], "Optimize"),
    ];
    for (running, flagged, busy_action) in rows {
        let expected = Readings {
            busy_action,
            flagged: flagged.to_vec(),
        };
        assert_eq!(Readings::of(running), expected, "{running:?}");
    }
}

/// Pins the rule between the jobs of Trials, the Tune view and the Baseline strip and an
/// Optimize, in both directions where the cutter starts both.
#[test]
fn the_four_jobs_of_trials_tune_and_the_strip_ask_the_one_rule() {
    use LongJob::{BaselineFigures, Optimize, PatternMeasure, TrialScores, TuneSweep};
    const BY_OPTIMIZE: &str = "Optimize is running. Wait for it to finish or cancel it first.";
    const BY_RESCORE: &str =
        "Re-score Trials is running. Wait for it to finish or cancel it first.";
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window builds");
        let during = |held: LongJob, wanted: LongJob| {
            let ticket = enter(&ui, JobSpec::plain(held));
            let said = refusal(wanted);
            ticket.finish(&ui);
            said
        };
        for wanted in [TrialScores, PatternMeasure, TuneSweep, BaselineFigures] {
            assert_eq!(during(Optimize, wanted).as_deref(), Some(BY_OPTIMIZE), "{wanted:?}");
        }
        for wanted in [Optimize, PatternMeasure, TrialScores, TuneSweep] {
            assert_eq!(during(TrialScores, wanted).as_deref(), Some(BY_RESCORE), "{wanted:?}");
        }
        for wanted in [Optimize, TrialScores] {
            assert!(during(PatternMeasure, wanted).is_some(), "{wanted:?}");
            assert_eq!(during(TuneSweep, wanted), None, "{wanted:?}");
        }
        assert!(during(TuneSweep, BaselineFigures).is_some());
        assert!(during(BaselineFigures, TuneSweep).is_some());
        assert_eq!(during(BaselineFigures, Optimize), None);
        for wanted in [TrialScores, PatternMeasure, TuneSweep, BaselineFigures] {
            assert_eq!(refusal(wanted), None, "nothing runs: {wanted:?}");
        }
        assert_eq!(running(), [] as [LongJob; 0]);
    });
}

/// Pins that a refused Re-score names the run in its way.
#[test]
fn a_rescore_refused_by_a_deep_solve_names_it() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window builds");
        crate::gui::messages::install(&ui);
        let cases = [
            (LongJob::DeepSolve, "Deep Solve is running."),
            (LongJob::Optimize, "Optimize is running."),
            (LongJob::AngleSweep, "The Angle Sweep is running."),
            (LongJob::DesignPaths, "Design Paths is running."),
        ];
        for (held, start) in cases {
            let ticket = enter(&ui, JobSpec::plain(held));
            let asked = begin_or_tell(
                &ui,
                JobSpec::with_chip(LongJob::TrialScores, "Re-score Trials", Box::new(|| ())),
            );
            assert!(asked.is_none(), "{held:?}");
            assert_eq!(
                ui.get_toast_message().as_str(),
                format!("{start} Wait for it to finish or cancel it first.")
            );
            ticket.finish(&ui);
        }
    });
}

/// A window whose picture can be held, for the tests of the render hold.
fn held_picture() -> (MainWindow, Arc<Mutex<RenderContext>>) {
    let ui = MainWindow::new().expect("the window builds");
    let ctx = Arc::new(Mutex::new(RenderContext::default()));
    render_hold::install(&ctx);
    (ui, ctx)
}

#[test]
fn design_paths_pauses_the_picture_under_its_own_name() {
    on_ui_thread(|| {
        let (ui, ctx) = held_picture();
        ui.global::<SolidPreviewModel>().set_view_mode(1);
        let model = ui.global::<ViewportModel>();

        let ticket =
            begin(&ui, JobSpec::plain(LongJob::DesignPaths)).expect("nothing else runs");
        assert_eq!(model.get_render_hold_reason(), "Paused while Design Paths runs");
        assert!(!RenderContext::lock(&ctx).suspend.tab_visible);

        ticket.finish(&ui);
        assert_eq!(model.get_render_hold_reason(), "");
        assert!(RenderContext::lock(&ctx).suspend.tab_visible);
        crate::gui::window_local::release_all();
    });
}

#[test]
fn a_late_end_of_an_ended_run_keeps_the_hold_of_the_next() {
    on_ui_thread(|| {
        let (ui, _ctx) = held_picture();
        let model = ui.global::<ViewportModel>();
        let spec = || JobSpec::plain(LongJob::DesignPaths);

        let ticket = begin(&ui, spec()).expect("nothing else runs");
        let first = ticket.id();
        ticket.finish(&ui);
        let second = begin(&ui, spec()).expect("the first run has ended");

        assert!(!end(&ui, first));
        assert_eq!(model.get_render_hold_reason(), "Paused while Design Paths runs");
        second.finish(&ui);
        assert_eq!(model.get_render_hold_reason(), "");
        crate::gui::window_local::release_all();
    });
}

/// Pins starting and ending on a window: the refusals, `enter`, one end per job, the calls on
/// an ended run and `disarm`.
#[test]
fn a_ticket_ends_its_job_once() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window builds");
        crate::gui::messages::install(&ui);
        let editor = ui.global::<EditorModel>();
        let generation = || ui.global::<LongJobModel>().get_generation();
        let deep = "Deep Solve is running. Wait for it to finish or cancel it first.";

        let before = generation();
        let a = begin(&ui, JobSpec::plain(LongJob::DeepSolve)).expect("nothing runs");
        assert_eq!(generation(), before + 1);
        assert!(editor.get_deep_solve_running());
        assert_eq!(editor.get_busy_action(), "Deep Solve");
        let refused = begin(&ui, JobSpec::plain(LongJob::Optimize)).err();
        assert_eq!(refused.as_deref(), Some(deep));
        assert!(begin_or_tell(&ui, JobSpec::plain(LongJob::Optimize)).is_none());
        assert_eq!(ui.get_toast_message(), deep);

        let s = enter(&ui, JobSpec::plain(LongJob::Solve));
        assert_eq!(running(), [LongJob::DeepSolve, LongJob::Solve]);
        let first = a.id();
        a.finish(&ui);
        assert!(!editor.get_deep_solve_running());
        assert_eq!(running(), [LongJob::Solve]);
        let ended = generation();
        assert!(!end(&ui, first));
        assert_eq!(generation(), ended);

        s.finish(&ui);
        let tilt = JobSpec::with_chip(LongJob::TiltCurves, "Tilt Batch", Box::new(|| ()));
        let tilt = begin(&ui, tilt).expect("nothing runs");
        let id = tilt.id();
        // No activity registry is wired, so the job has no chip.
        assert_eq!(JOBS.peek(|list| list.chip_of(id)), None);
        progress(id, 0.5);
        stopping(id);
        assert_eq!(running(), [LongJob::TiltCurves]);
        tilt.finish(&ui);
        progress(id, 0.5);
        stopping(id);

        assert!(JobTicket::for_test(9).disarm().is_none());
        let mut ticket = enter(&ui, JobSpec::plain(LongJob::Solve));
        assert!(ticket.disarm().is_some());
        assert!(ticket.disarm().is_none());
    });
}
