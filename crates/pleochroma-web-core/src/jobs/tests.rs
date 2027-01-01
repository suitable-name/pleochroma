//! The lane rules: job order, replacement, refusal, cancel and the key table.

use super::*;
use pleochroma_editor::baseline_view::Side;

/// The admitted push's `(ticket, replaced, stop_running)`.
fn admitted(push: Push<&'static str>) -> (Ticket, Vec<&'static str>, bool) {
    match push {
        Push::Admitted {
            ticket,
            replaced,
            stop_running,
        } => (ticket, replaced, stop_running),
        Push::Refused { holder, job } => panic!("refused by {holder:?}: {job}"),
    }
}

/// The ticket of an admitted push.
fn ticket(push: Push<&'static str>) -> Ticket {
    admitted(push).0
}

/// The queue's next job.
fn start(queue: &mut LaneQueue<&'static str>) -> Start<&'static str> {
    queue.start_next().expect("a job waits to start")
}

#[test]
fn a_holding_job_runs_before_waiting_ones_and_refuses_a_second_holder() {
    let mut queue = LaneQueue::default();
    let h = ticket(queue.push(JobKey::Hud, "h"));
    let started = start(&mut queue);
    assert_eq!(
        (started.ticket, started.key, started.job),
        (h, JobKey::Hud, "h")
    );
    assert_eq!(queue.holder(), None);

    let u = ticket(queue.push(JobKey::TuneSweep, "u"));
    let t = ticket(queue.push(JobKey::Tilt, "t"));
    assert_eq!(queue.running(), Some(JobKey::Hud));
    assert_eq!(queue.holder(), Some(JobKey::Tilt));

    assert_eq!(queue.finish(h), Ended::Answer);
    let started = start(&mut queue);
    assert_eq!(
        (started.ticket, started.key, started.job),
        (t, JobKey::Tilt, "t")
    );

    assert_eq!(
        queue.push(JobKey::AngleSweep, "s"),
        Push::Refused {
            holder: JobKey::Tilt,
            job: "s",
        }
    );

    assert_eq!(queue.finish(t), Ended::Answer);
    let started = start(&mut queue);
    assert_eq!(
        (started.ticket, started.key, started.job),
        (u, JobKey::TuneSweep, "u")
    );
    assert_eq!(queue.finish(u), Ended::Answer);
    assert!(queue.start_next().is_none());
}

#[test]
fn a_newer_job_replaces_its_waiting_twin_and_drops_its_running_twins_answer() {
    let mut queue = LaneQueue::default();
    let a = ticket(queue.push(JobKey::BodyColor { row: 0 }, "a"));
    assert_eq!(start(&mut queue).job, "a");

    let (b, replaced, stop_running) = admitted(queue.push(JobKey::BodyColor { row: 0 }, "b"));
    assert_eq!(replaced.len(), 0);
    assert!(stop_running);

    let (c, replaced, stop_running) = admitted(queue.push(JobKey::BodyColor { row: 0 }, "c"));
    assert_eq!(replaced, vec!["b"]);
    assert!(stop_running);

    assert_eq!(queue.finish(a), Ended::Dropped);
    let started = start(&mut queue);
    assert_eq!(
        (started.key, started.job),
        (JobKey::BodyColor { row: 0 }, "c")
    );
    assert_eq!(started.ticket, c);
    assert!(b < c);
    assert_eq!(queue.finish(c), Ended::Answer);
}

/// Each queued Rough Planner key keeps the newest job alone: a waiting one is replaced. Fails
/// when a planner key queues every job.
#[test]
fn a_newer_planner_job_replaces_its_waiting_twin() {
    for key in [
        JobKey::RoughReadout,
        JobKey::RoughImport,
        JobKey::RoughScale,
        JobKey::RoughMeshes,
        REFIT_OF_ONE,
        JobKey::RoughMeasure,
        JobKey::RoughFill,
    ] {
        let mut queue = LaneQueue::default();
        let _running = ticket(queue.push(key, "a"));
        assert_eq!(start(&mut queue).job, "a");
        let _ = admitted(queue.push(key, "b"));

        let (_, replaced, _) = admitted(queue.push(key, "c"));

        assert_eq!(replaced, vec!["b"], "{key:?}");
    }
}

/// The re-fit of stone 0 of the first result.
const REFIT_OF_ONE: JobKey = JobKey::RoughRefit {
    stone: StoneKey {
        result: 0,
        stone: 0,
    },
};

/// The lane keeps the re-fits of two stones and replaces only the same stone's.
#[test]
fn the_refits_of_two_stones_wait_side_by_side() {
    let two = JobKey::RoughRefit {
        stone: StoneKey {
            result: 0,
            stone: 1,
        },
    };
    let mut queue = LaneQueue::default();
    let a = ticket(queue.push(REFIT_OF_ONE, "a"));
    assert_eq!(start(&mut queue).job, "a");

    let (_, replaced, stop_running) = admitted(queue.push(two, "b"));
    assert_eq!(replaced.len(), 0);
    assert!(!stop_running);
    let (c, replaced, stop_running) = admitted(queue.push(two, "c"));
    assert_eq!(replaced, vec!["b"]);
    assert!(!stop_running);

    assert_eq!(queue.finish(a), Ended::Answer);
    let started = start(&mut queue);
    assert_eq!((started.ticket, started.job), (c, "c"));
}

#[test]
fn the_hud_runs_only_when_nothing_else_waits_and_no_other_job_stops_it() {
    let mut queue = LaneQueue::default();
    let h1 = ticket(queue.push(JobKey::Hud, "h1"));
    assert_eq!(start(&mut queue).job, "h1");

    let (t, replaced, stop_running) = admitted(queue.push(JobKey::Tilt, "t"));
    assert_eq!(replaced.len(), 0);
    assert!(!stop_running);

    let (h2, replaced, stop_running) = admitted(queue.push(JobKey::Hud, "h2"));
    assert_eq!(replaced.len(), 0);
    assert!(stop_running);

    assert_eq!(queue.finish(h1), Ended::Dropped);
    let started = start(&mut queue);
    assert_eq!(
        (started.ticket, started.key, started.job),
        (t, JobKey::Tilt, "t")
    );
    assert_eq!(queue.finish(t), Ended::Answer);
    let started = start(&mut queue);
    assert_eq!(
        (started.ticket, started.key, started.job),
        (h2, JobKey::Hud, "h2")
    );
    assert_eq!(queue.finish(h2), Ended::Answer);
}

#[test]
fn a_cancel_drops_the_waiting_job_and_keeps_the_running_jobs_answer() {
    let mut queue = LaneQueue::default();
    let s = ticket(queue.push(JobKey::AngleSweep, "s"));
    assert_eq!(start(&mut queue).job, "s");
    let _ = ticket(queue.push(JobKey::TuneSweep, "u"));

    assert_eq!(
        queue.cancel(JobKey::TuneSweep),
        Cancelled {
            dropped: vec!["u"],
            stop_running: false,
        }
    );
    assert_eq!(
        queue.cancel(JobKey::AngleSweep),
        Cancelled {
            dropped: Vec::new(),
            stop_running: true,
        }
    );
    assert_eq!(queue.running(), Some(JobKey::AngleSweep));
    assert_eq!(queue.finish(s), Ended::Answer);
    assert_eq!(queue.running(), None);
}

#[test]
fn the_jobs_run_on_the_decided_lanes() {
    let table: [(JobKey, Lane, Share, Option<&str>); 27] = [
        (JobKey::Hud, Lane::Analysis, Share::Yields, None),
        (
            JobKey::Tilt,
            Lane::Analysis,
            Share::Holds,
            Some("Tilt Performance"),
        ),
        (
            JobKey::AngleSweep,
            Lane::Analysis,
            Share::Holds,
            Some("Angle Sweep"),
        ),
        (JobKey::TuneSweep, Lane::Analysis, Share::Queues, None),
        (
            JobKey::Paths,
            Lane::Analysis,
            Share::Holds,
            Some("Design Paths"),
        ),
        (
            JobKey::BodyColor { row: 0 },
            Lane::Figures,
            Share::Queues,
            None,
        ),
        (
            JobKey::BodyColor { row: 3 },
            Lane::Figures,
            Share::Queues,
            None,
        ),
        (JobKey::PatternColors, Lane::Figures, Share::Queues, None),
        (
            JobKey::ImportSolid { seq: 0 },
            Lane::Figures,
            Share::Queues,
            None,
        ),
        (
            JobKey::ImportSolid { seq: 1 },
            Lane::Figures,
            Share::Queues,
            None,
        ),
        (
            JobKey::Card(Side::Baseline),
            Lane::Figures,
            Share::Queues,
            None,
        ),
        (
            JobKey::Card(Side::Design),
            Lane::Figures,
            Share::Queues,
            None,
        ),
        (JobKey::Rescore(1), Lane::Figures, Share::Queues, None),
        (JobKey::TrialPreview(1), Lane::Figures, Share::Queues, None),
        (JobKey::Pattern, Lane::Figures, Share::Queues, None),
        (JobKey::Compare(0), Lane::Figures, Share::Queues, None),
        (JobKey::PathsMap(3), Lane::Figures, Share::Queues, None),
        (JobKey::PathsBaseMap, Lane::Figures, Share::Queues, None),
        (JobKey::RawTextCompare, Lane::Figures, Share::Queues, None),
        (JobKey::RoughReadout, Lane::Planner, Share::Queues, None),
        (JobKey::RoughImport, Lane::Planner, Share::Queues, None),
        (JobKey::RoughScale, Lane::Planner, Share::Queues, None),
        (
            JobKey::RoughPlan,
            Lane::Planner,
            Share::Holds,
            Some("Rough Planner"),
        ),
        (JobKey::RoughMeshes, Lane::Planner, Share::Queues, None),
        (REFIT_OF_ONE, Lane::Planner, Share::Queues, None),
        (JobKey::RoughMeasure, Lane::Planner, Share::Queues, None),
        (JobKey::RoughFill, Lane::Planner, Share::Queues, None),
    ];
    for (key, lane, share, title) in table {
        assert_eq!(key.lane(), lane, "{key:?} lane");
        assert_eq!(key.share(), share, "{key:?} share");
        assert_eq!(key.title(), title, "{key:?} title");
        assert_eq!(title.is_some(), share == Share::Holds, "{key:?}");
    }
}

#[test]
fn the_refusal_names_the_holder() {
    assert_eq!(
        refusal(JobKey::Paths),
        "Disabled while Design Paths is running."
    );
    assert_eq!(refusal(JobKey::Hud), "");
    for key in [JobKey::Tilt, JobKey::AngleSweep, JobKey::RoughPlan] {
        let title = key.title().expect("a holding job has a title");
        assert_eq!(
            refusal(key),
            format!("Disabled while {title} is running."),
            "{key:?}"
        );
    }
}
