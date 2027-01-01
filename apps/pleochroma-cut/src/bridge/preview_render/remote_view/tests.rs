use super::*;
use crate::bridge::{
    preview_render::tests::plain_job,
    remote::{
        guard_fixtures::material_with_unwireable_inclusions,
        lossy_peer::LossyPeer,
        remote_render::{Down, FailureCause},
    },
};
use pleochroma::{
    geometry::cuts::StandardGemCuts,
    optics::materials::GemMaterial,
    renderer::{
        engine::{EngineSpec, RenderEngine},
        env_map::EnvironmentMap,
    },
};
use pleochroma_net::{messages::LostLight, scene::effects::SceneEffects};
use std::{cell::Cell, collections::VecDeque};

/// A good picture passes unchanged, and every fault is named.
#[test]
fn only_a_readable_picture_of_the_right_size_passes() {
    let png = |width: u32, height: u32| {
        let pixels = usize::try_from(width * height).unwrap();
        pleochroma::render_setup::encode_preview_png(
            width,
            height,
            &vec![glam::Vec3::splat(0.5); pixels],
            1,
        )
        .unwrap()
    };
    let good = png(8, 8);
    assert_eq!(checked_preview_png(good.clone(), 8), Ok(good));

    let refused = |bytes: Vec<u8>| checked_preview_png(bytes, 8).unwrap_err();
    assert_eq!(refused(Vec::new()), "it is empty");
    assert_eq!(
        refused(vec![0; 66_049]),
        "it has 66049 bytes, too many for a picture of 8 x 8 pixels"
    );
    for bytes in [vec![0; 66_048], b"not a picture".to_vec()] {
        let why = refused(bytes);
        assert!(why.starts_with("it is not a PNG picture: "), "{why}");
    }
    assert_eq!(refused(png(9, 8)), "it has 9 x 8 pixels, not 8 x 8");

    // The header is whole and the pixels are missing.
    let mut cut = png(8, 8);
    let at = cut.windows(4).position(|w| w == b"IDAT").unwrap();
    cut.truncate(at + 6);
    let why = refused(cut);
    assert!(why.starts_with("it is damaged: "), "{why}");
}

/// Fails when a single remote preview comes back without what the worker's samples lost,
/// or reports a loss for a clean worker.
#[test]
fn a_single_remote_preview_reports_what_the_worker_lost() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let effects = SceneEffects::default();
    let material = GemMaterial::diamond();
    let job = PreviewJob {
        spp: 4,
        ..plain_job(&planes, &material, &effects)
    };
    let lossy = LostLight {
        solves: 3,
        pixels: 2,
    };
    for lost in [LostLight::NONE, lossy] {
        let peer = LossyPeer::start(lost);
        let (png, report) = render_view_remote_checked(
            &job,
            PreviewView::Top,
            peer.worker(),
            &AtomicBool::new(false),
        )
        .expect("the scripted worker answers");
        assert_ne!(png.len(), 0);
        assert_eq!(report.is_clean(), lost.is_none(), "{lost:?}");
    }
}

/// The thumbnail of a stone whose inclusions the wire record cannot hold is refused on the
/// single path and the batch path alike, so it is never sent without them; a Ray-Traced
/// picture of it and an ordinary stone are not.
#[test]
fn a_preview_with_unwireable_inclusions_is_refused_on_both_paths() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let effects = SceneEffects::default();
    let bad = material_with_unwireable_inclusions();
    let bad_job = plain_job(&planes, &bad, &effects);
    let refused = RemoteShortfall::Refused(RemoteRefusal::UnrepresentableInclusions);

    let item = remote_batch_item(0, &bad_job, PreviewView::Top);
    assert_eq!(item.err(), Some(refused.clone()));
    let single = render_view_remote_checked(
        &bad_job,
        PreviewView::Top,
        &WorkerSettings::default(),
        &AtomicBool::new(false),
    );
    assert_eq!(single.err(), Some(refused.clone()));
    assert_eq!(
        refused.to_string(),
        "not sent to the coordinator: This stone's inclusions cannot be sent to the \
         coordinator."
    );

    let ray_job = PreviewJob {
        engine: EngineSpec {
            engine: RenderEngine::RayTraced,
            ..EngineSpec::default()
        },
        ..bad_job
    };
    let plain = GemMaterial::diamond();
    let diamond_job = plain_job(&planes, &plain, &effects);
    for job in [&ray_job, &diamond_job] {
        let item = remote_batch_item(0, job, PreviewView::Top).expect("the picture is sendable");
        assert_eq!(
            (item.item_id, item.first_sample, item.samples),
            (0, 0, 1)
        );
        assert_eq!((item.width, item.height), (8, 8));
    }
}

/// The rule for the light is asked of the scene that is sent.
#[test]
fn a_scene_with_a_light_the_remote_cannot_draw_is_refused_by_the_same_rule() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let effects = SceneEffects::default();
    let material = GemMaterial::diamond();
    let job = plain_job(&planes, &material, &effects);
    let mut snapshot = remote_snapshot(&job, PreviewView::Top);
    let state = scene_state_for_job(&snapshot, 8, 8);
    assert_eq!(picture_refusal(&snapshot, &state), Ok(()));
    // A map without a file cannot be sent.
    snapshot.env_map = Some(Arc::new(EnvironmentMap::uniform(4, 4, [0.5, 0.5, 0.5])));
    assert_eq!(
        picture_refusal(&snapshot, &state),
        Err(RemoteRefusal::HdrNotTransferable)
    );
}

/// What a played wait came to: its outcome, the time on its clock and the `CANCEL`s sent.
type Played = (Result<(), RemoteShortfall>, Duration, u32);

const fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

const fn progress(samples_done: u32) -> RemoteUpdate {
    RemoteUpdate::Progress {
        request_id: 1,
        samples_done,
        rows_done: 0,
    }
}

const fn done(cancelled: bool) -> RemoteUpdate {
    RemoteUpdate::Done {
        request_id: 1,
        cancelled,
    }
}

/// Runs the wait on a clock of its own: the `events` arrive at their times (in order), and the
/// channel closes at `closes_at`. `cancel` is raised from the start.
fn run(cancel: bool, events: &[(Duration, RemoteUpdate)], closes_at: Option<Duration>) -> Played {
    let start = Instant::now();
    let clock = Cell::new(Duration::ZERO);
    let cancels = Cell::new(0);
    let mut queue: VecDeque<_> = events.iter().cloned().collect();
    let mut next = |timeout: Duration| {
        let until = clock.get() + timeout;
        if queue.front().is_some_and(|(at, _)| *at <= until)
            && let Some((at, update)) = queue.pop_front()
        {
            clock.set(at);
            return Ok(update);
        }
        if let Some(at) = closes_at.filter(|at| *at <= until) {
            clock.set(at);
            return Err(RecvTimeoutError::Disconnected);
        }
        clock.set(until);
        Err(RecvTimeoutError::Timeout)
    };
    let now = || start + clock.get();
    let cancel_remote = || cancels.set(cancels.get() + 1);
    let mut wait = RemoteWait {
        next: &mut next,
        now: &now,
        cancel_remote: &cancel_remote,
        limits: WaitLimits::PREVIEW,
    };
    let outcome = wait_for_remote(&mut wait, &AtomicBool::new(cancel));
    (outcome, clock.get(), cancels.get())
}

#[test]
fn a_cancel_the_remote_never_answers_ends_after_the_answer_limit() {
    let expected = (Err(RemoteShortfall::Cancelled), ms(10_100), 1);
    assert_eq!(run(true, &[], None), expected);
    assert_eq!(run(true, &[(ms(4_000), progress(1))], None), expected);
}

#[test]
fn a_stalled_remote_is_cancelled_and_named() {
    let stalled = || {
        Err(RemoteShortfall::Stalled {
            samples_done: 4,
            stalled_for: ms(60_100),
        })
    };
    let first = (ms(5_000), progress(4));
    let silent = run(false, std::slice::from_ref(&first), None);
    assert_eq!(silent, (stalled(), ms(75_100), 1));
    let answered = run(false, &[first.clone(), (ms(67_100), done(true))], None);
    assert_eq!(answered, (stalled(), ms(67_100), 1));
    let late_work = [
        first.clone(),
        (ms(66_000), progress(5)),
        (ms(68_000), done(false)),
    ];
    assert_eq!(run(false, &late_work, None), (stalled(), ms(68_000), 1));
    let closed = run(false, std::slice::from_ref(&first), Some(ms(66_000)));
    assert_eq!(closed, (stalled(), ms(66_000), 1));
    // An update exactly when the answer limit ends.
    let at_the_limit = run(false, &[first, (ms(75_100), progress(5))], None);
    assert_eq!(at_the_limit, (stalled(), ms(75_100), 1));
}

#[test]
fn a_done_after_the_cancel_ends_the_wait_at_once() {
    let failed = RemoteUpdate::Failed {
        request_id: 1,
        cause: FailureCause::Down(Down::Request),
        message: "gone".to_owned(),
    };
    for (update, outcome) in [
        (done(true), Err(RemoteShortfall::Cancelled)),
        (done(false), Ok(())),
        (failed, Err(RemoteShortfall::Failed("gone".to_owned()))),
    ] {
        let played = run(true, &[(ms(1_000), update)], None);
        assert_eq!(played, (outcome, ms(1_000), 1));
    }
}

#[test]
fn a_closed_channel_is_a_lost_connection() {
    let lost = |at| (Err(RemoteShortfall::Disconnected), at, 0);
    assert_eq!(run(false, &[], Some(ms(500))), lost(ms(500)));
    let after_work = run(false, &[(ms(5_000), progress(1))], Some(ms(6_000)));
    assert_eq!(after_work, lost(ms(6_000)));
}

#[test]
fn preparing_and_steady_progress_have_their_own_limits() {
    let preparing = RemoteUpdate::Preparing {
        request_id: 1,
        done: 3,
        total: 40,
    };
    let events = [
        (ms(50_000), preparing),
        (ms(55_000), RemoteUpdate::Preview { request_id: 1 }),
    ];
    let stalled = Err(RemoteShortfall::Stalled {
        samples_done: 0,
        stalled_for: ms(60_100),
    });
    assert_eq!(run(false, &events, None), (stalled, ms(120_100), 1));

    let steady: Vec<_> = (1..=6_u32)
        .map(|k| (ms(u64::from(k) * 50_000), progress(k)))
        .collect();
    let over_time = Err(RemoteShortfall::WallClock {
        samples_done: 6,
        elapsed: ms(300_100),
    });
    assert_eq!(run(false, &steady, None), (over_time, ms(310_100), 1));
}
