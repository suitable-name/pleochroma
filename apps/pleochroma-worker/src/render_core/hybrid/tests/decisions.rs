//! The cached calibration decisions: expiry of a GPU-only decision, the write-back of a blended
//! split, and the single-flight probe of a key.

use super::*;

/// A test key no real profile takes.
fn test_key(sentinel: u64) -> JobKey {
    JobKey {
        compute_mode: compute_mode_tag(ComputeMode::Hybrid),
        gpu_id: sentinel,
        threads: 1,
        resolution_bucket: 6,
        tool_bucket: 0,
        estimator: 0,
    }
}

/// A GPU-only decision is checked again at the first job after five minutes; a split
/// decision never expires.
#[test]
fn a_gpu_only_decision_expires_after_the_recheck_time() {
    assert_eq!(GPU_ONLY_RECHECK, Duration::from_secs(300), "five minutes");
    let key = test_key(0xDEAD_0010);
    let made = Instant::now();
    CALIBRATION_CACHE
        .lock()
        .unwrap()
        .insert(key, CachedDecision::GpuOnly { since: made });
    assert_eq!(
        cached_decision(
            &key,
            made + GPU_ONLY_RECHECK.saturating_sub(Duration::from_secs(1))
        ),
        Some(CachedDecision::GpuOnly { since: made }),
        "still standing just before the recheck time"
    );
    assert_eq!(
        cached_decision(&key, made + GPU_ONLY_RECHECK),
        None,
        "due at the recheck time"
    );
    assert!(
        !CALIBRATION_CACHE.lock().unwrap().contains_key(&key),
        "an expired decision is removed, so the next job probes"
    );

    let split_key = test_key(0xDEAD_0011);
    CALIBRATION_CACHE
        .lock()
        .unwrap()
        .insert(split_key, CachedDecision::Split { gpu_frac: 0.4 });
    assert_eq!(
        cached_decision(&split_key, made + GPU_ONLY_RECHECK * 100),
        Some(CachedDecision::Split { gpu_frac: 0.4 })
    );
    CALIBRATION_CACHE.lock().unwrap().remove(&split_key);
}

/// A split whose blend passed the cutoff (`blend_gpu_frac` gives `1.0`) is written
/// back as a GPU-only decision, which expires, not as `Split { 1.0 }`, which nothing
/// re-evaluates.
#[test]
fn a_split_that_blended_past_the_cutoff_is_stored_as_a_gpu_only_decision() {
    let key = test_key(0xDEAD_0012);
    finalize_split_cache(key, Some(1.0));
    let stored = CALIBRATION_CACHE.lock().unwrap().remove(&key);
    assert!(
        matches!(stored, Some(CachedDecision::GpuOnly { .. })),
        "{stored:?}"
    );
}

/// The probe of a key is single-flight. A slot that finds the key being probed does
/// not probe at the same time; once the claim is released it can take it.
#[test]
fn a_key_is_probed_by_one_slot_at_a_time() {
    let key = test_key(0xDEAD_0013);
    let never = never_cancel();
    let claim = CalibrationClaim::take(key, &never).expect("the first claim is free");
    let waiter_cancel = AtomicBool::new(true);
    assert!(
        CalibrationClaim::take(key, &waiter_cancel).is_none(),
        "a second slot waits, and gives up when its own request is cancelled"
    );
    drop(claim);
    let again = CalibrationClaim::take(key, &never);
    assert!(again.is_some(), "the key is free after the probe ended");
}

/// While one slot probes a key, another slot of the same key runs no probe
/// of its own, and later slots take the first decision. The second slot gives up at once (its
/// `cancel` is up) so the test stays on one thread. Fails when the probe is not single-flight.
#[test]
fn two_slots_of_one_key_run_one_calibration() {
    let key = test_key(0xDEAD_0015);
    let (never, gave_up) = (never_cancel(), AtomicBool::new(true));
    let probes = std::cell::Cell::new(0_u32);
    let second_probe = || {
        probes.set(probes.get() + 1);
        CalibrationOutcome::Split(0.9, 3)
    };
    let mut during = None;
    let first = cached_or_probed(key, &never, || {
        probes.set(probes.get() + 1);
        during = Some(cached_or_probed(key, &gave_up, second_probe));
        CalibrationOutcome::Split(0.25, 3)
    });
    let later = cached_or_probed(key, &never, second_probe);
    CALIBRATION_CACHE.lock().unwrap().remove(&key);
    assert_eq!(during, Some(CachedCalibration::Cancelled { consumed: 0 }));
    assert_eq!(
        first,
        CachedCalibration::Split {
            gpu_frac: 0.25,
            consumed: 3
        }
    );
    assert_eq!(
        later,
        CachedCalibration::Split {
            gpu_frac: 0.25,
            consumed: 0
        }
    );
    assert_eq!(probes.get(), 1, "one calibration for the key");
}

/// A slot that waited for another slot's probe takes its decision and does not probe.
#[test]
fn a_slot_that_waited_for_the_probe_takes_its_decision() {
    let key = test_key(0xDEAD_0014);
    let gpu = GpuBackend::disabled();
    let scene = sized_scene(8, 8);
    let never = never_cancel();
    let claim = CalibrationClaim::take(key, &never).expect("the first claim is free");
    let waiter = crate::blocks::thread_start::spawn_named("test-calibration-waiter", move || {
        let mut out = vec![Vec3::ZERO; 64];
        calibrate_cached(
            key,
            &gpu,
            input(&scene, (0, 8), 1, &never_cancel()),
            &mut out,
        )
    })
    .expect("the system starts the thread");
    // The probing slot decides and releases the key; the waiter reads the decision.
    CALIBRATION_CACHE
        .lock()
        .unwrap()
        .insert(key, CachedDecision::Split { gpu_frac: 0.31 });
    drop(claim);
    let outcome = waiter.join().expect("the waiter ends");
    CALIBRATION_CACHE.lock().unwrap().remove(&key);
    assert_eq!(
        outcome,
        CachedCalibration::Split {
            gpu_frac: 0.31,
            consumed: 0
        }
    );
}
