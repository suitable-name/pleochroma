use super::{super::denoise::tonemap_running_average, *};

/// A handle without a display thread and both far ends of its channels.
fn unthreaded() -> (DisplayHandle, Receiver<DisplayWork>, Sender<DisplayWork>) {
    DisplayHandle::unthreaded(Arc::default())
}

/// Fills `work` with a 1 x 1 picture of one sample with guides.
fn fill(work: &mut DisplayWork, ticket: CycleTicket, denoise_enabled: bool) {
    let flags = DisplayWork::empty().activity_flags;
    work.fill(
        ticket,
        &CycleSource {
            size: (1, 1),
            samples: 1,
            sum: &|out: &mut Vec<Vec3>| out.push(Vec3::ONE),
            guides: denoise_enabled.then_some(GuideSlices {
                depth: &[2.0],
                normal: &[Vec3::Y],
                facet_id: &[4],
                path_sig: &[9],
            }),
        },
        NOT_YET_EVALUATED,
        flags,
    );
}

fn ticket(cancel: &Arc<AtomicBool>) -> CycleTicket {
    CycleTicket {
        generation: 3,
        scene_generation: 7,
        cancel: Arc::clone(cancel),
    }
}

#[test]
fn a_reclaimed_work_carries_only_the_token_of_its_new_cycle() {
    let mut work = DisplayWork::empty();
    work.cancel = Some(Arc::new(AtomicBool::new(true)));
    let fresh = Arc::new(AtomicBool::new(false));
    fill(&mut work, ticket(&fresh), false);
    assert!(!work.cancelled());
    assert_eq!((work.generation, work.scene_generation), (3, 7));
    fresh.store(true, Ordering::Release);
    assert!(work.cancelled());
}

#[test]
fn a_work_copies_the_guides_only_for_the_denoiser() {
    let cancel = Arc::new(AtomicBool::new(false));
    let mut work = DisplayWork::empty();
    fill(&mut work, ticket(&cancel), true);
    assert_eq!(work.depth, [2.0]);
    assert_eq!(work.normal, [Vec3::Y]);
    assert_eq!(work.facet_id, [4]);
    assert_eq!(work.path_sig, [9]);
    assert_eq!(work.accum, [Vec3::ONE]);

    fill(&mut work, ticket(&cancel), false);
    assert_eq!(work.depth, [] as [f32; 0]);
    assert_eq!(work.normal, [] as [Vec3; 0]);
    assert_eq!(work.facet_id, [] as [i32; 0]);
    assert_eq!(work.path_sig, [] as [u32; 0]);
    assert_eq!(work.accum, [Vec3::ONE]);
}

#[test]
fn merged_remote_samples_drive_display_progress_and_final_filter() {
    let mut work = DisplayWork::empty();
    work.accum.push(Vec3::splat(4.0));
    work.current_sample_count = 4;
    work.activity_flags.phase = super::super::local_preview::RenderPhase::Final;
    work.activity_flags.target_samples = 16;
    work.activity_flags.samples = 4;
    assert_eq!(
        work.add_remote(|accum| {
            accum[0] += Vec3::splat(12.0);
            12
        }),
        12
    );
    assert_eq!(work.accum[0], Vec3::splat(16.0));
    assert_eq!(work.current_sample_count, 16);
    assert_eq!(work.activity_flags.samples, 16);
    assert!(work.activity_flags.converged);
}

#[test]
fn preview_remote_snapshot_never_reports_final_samples() {
    let mut work = DisplayWork::empty();
    work.activity_flags.target_samples = 16;
    work.add_remote(|_| 16);
    assert_eq!(work.activity_flags.samples, 0);
    assert!(!work.activity_flags.converged);
}

#[test]
fn preview_filter_is_cheap_and_final_filter_keeps_full_quality() {
    assert_eq!(display_params(true).num_passes, MOVING_DENOISE_PASSES);
    assert_eq!(
        display_params(false).num_passes,
        AtrousParams::default().num_passes
    );
}

#[test]
fn a_camera_change_invalidates_queued_display_work() {
    let cancel = Arc::new(AtomicBool::new(false));
    let mut work = DisplayWork::empty();
    work.cancel = Some(Arc::clone(&cancel));
    assert!(!work.cancelled());
    cancel.store(true, Ordering::Release);
    assert!(work.cancelled());
}

/// The display thread computes the plain average itself, the same as
/// `tonemap_running_average`. Fails when `render_rgba` divides by `current_sample_count + 1`.
#[test]
fn the_display_thread_shows_the_plain_average_of_the_remote_path() {
    let mut work = DisplayWork::empty();
    work.accum = (0u8..12)
        .map(|i| Vec3::new(f32::from(i) * 0.3, f32::from(i) * 0.1, 1.0))
        .collect();
    work.denoise_enabled = false;
    (work.width, work.height) = (4, 3);
    for count in [7, 0] {
        work.current_sample_count = count;
        let mut denoiser = AtrousDenoiser::new();
        let (mut average, mut filtered) = (Vec::new(), Vec::new());
        let mut rgba = [0u8; 48];
        assert!(work.render_rgba(
            &mut DenoiseScratch {
                denoiser: &mut denoiser,
                avg_color_buf: &mut average,
                filtered_buf: &mut filtered,
            },
            2,
            &mut rgba,
            &AtomicBool::new(false),
        ));
        assert_eq!(
            rgba.as_slice(),
            tonemap_running_average(4, 3, count, &work.accum).as_slice(),
            "{count} samples"
        );
    }
}

/// The wait for a free display gives way to a cancel. Fails when the check of the token inside
/// the loop goes: the first case then takes the whole time limit.
#[test]
fn the_final_picture_waits_for_a_free_display_and_gives_way_to_a_cancel() {
    let handle = DisplayHandle::detached();
    let cancel = AtomicBool::new(true);
    handle.in_flight.store(true, Ordering::Release);
    let started = std::time::Instant::now();
    assert!(!handle.wait_until_ready(&cancel), "busy and cancelled");
    assert!(started.elapsed() < super::super::pacing::DISPLAY_BUSY_WAIT_TIMEOUT);

    handle.in_flight.store(false, Ordering::Release);
    cancel.store(false, Ordering::Release);
    assert!(handle.wait_until_ready(&cancel), "free");
    cancel.store(true, Ordering::Release);
    assert!(!handle.wait_until_ready(&cancel), "free and cancelled");
}

/// Verifies that a failed send to a dead receiver clears `in_flight` instead of
/// leaving it stuck true, which would wedge the convergence wait forever, and that each kind
/// of handle answers for what it was sent.
/// Simulates the dead-thread case directly rather than panicking inside
/// `spawn_display_thread`'s Slint-coupled closure.
#[test]
fn send_to_a_dead_receiver_does_not_leave_in_flight_stuck() {
    let (handle, work_rx, _pool_tx) = unthreaded();
    // The display thread is "dead": nothing will ever receive from `work_rx`,
    // exactly like what's left behind once that thread's closure ends -- whether
    // a clean shutdown or an uncaught panic outside the per-cycle `catch_unwind`.
    drop(work_rx);

    assert!(!handle.busy(), "must start idle");
    handle.send(DisplayWork::empty());
    assert!(
        !handle.busy(),
        "a send into a dead receiver must not leave `in_flight` stuck `true`"
    );
    assert_eq!(
        handle.settled().collect::<Vec<_>>(),
        [(TraceStamp::NONE, Delivery::Failed)]
    );
    // And a SECOND send must behave identically -- not just the first one after
    // the receiver died.
    handle.send(DisplayWork::empty());
    assert!(!handle.busy());

    let detached = DisplayHandle::detached();
    detached.send(DisplayWork::empty());
    assert!(!detached.busy());
    assert_eq!(
        detached.settled().collect::<Vec<_>>(),
        [(TraceStamp::NONE, Delivery::Shown)]
    );

    let (living, _work_rx, _pool_tx) = unthreaded();
    living.send(DisplayWork::empty());
    assert!(living.busy());
    assert_eq!(living.settled().count(), 0);
}

/// The finished cycle returns its buffers and releases `in_flight` once; a job started
/// afterwards keeps its busy flag.
#[test]
fn a_finished_cycle_releases_busy_once_after_returning_the_buffers() {
    let (handle, _work_rx, pool_tx) = unthreaded();
    handle.send(DisplayWork::empty());
    assert!(handle.busy());
    let wake = LoopWake::default();
    finish_cycle(
        InFlightGuard(&handle.in_flight),
        &pool_tx,
        DisplayWork::empty(),
        &wake,
    );
    assert_eq!(wake.epoch(), 1, "the render loop is told");
    assert!(!handle.busy(), "released");
    assert!(handle.pool_rx.try_recv().is_ok(), "buffers came back");
    handle.send(DisplayWork::empty());
    assert!(
        handle.busy(),
        "nothing of the finished cycle clears the new job"
    );
}

/// The real display thread wakes a parked render loop when a cycle ends, with the handle
/// free again and the dropped cycle answered. Fails without the wake: the wait never ends.
#[test]
fn a_finished_cycle_of_the_display_thread_wakes_the_render_loop() {
    let wake: Arc<LoopWake> = Arc::default();
    let handle = spawn_display_thread(
        Weak::<crate::MainWindow>::default(),
        |_: &crate::MainWindow, _, _| {},
        |_: &crate::MainWindow, _| {},
        Arc::clone(&wake),
    );
    // A cancelled frame is dropped unshown, so no window is needed.
    let mut work = DisplayWork::empty();
    work.cancel = Some(Arc::new(AtomicBool::new(true)));
    let seen = wake.epoch();
    handle.send(work);
    let (woken, wait) = channel();
    let waiter = Arc::clone(&wake);
    thread::spawn(move || {
        waiter.wait_after(seen);
        let _ = woken.send(());
    });
    wait.recv_timeout(Duration::from_secs(120))
        .expect("the finished cycle wakes the loop");
    assert!(!handle.busy());
    assert_eq!(
        handle.settled().collect::<Vec<_>>(),
        [(TraceStamp::NONE, Delivery::Withdrawn)]
    );
}

/// The ordinary path (a live receiver) must still mark a cycle in flight --
/// only the dead-receiver edge case above gets the special handling.
#[test]
fn send_to_a_live_receiver_still_marks_busy() {
    let (handle, work_rx, _pool_tx) = unthreaded();

    handle.send(DisplayWork::empty());
    assert!(
        handle.busy(),
        "a send with the receiver still alive must mark a cycle in flight"
    );
    // Keep `work_rx` alive until here, or it would look dead to `send` too.
    drop(work_rx);
}
