//! Actual Fast collection and ordered reply delivery through the CUDA worker.
use super::*;
use crate::gpu_optics::{CudaOpticalScorer, OpticalMeasurement};
use pleochroma::{
    geometry::cuts::StandardGemCuts,
    optics::absorption::{AbsorptionBand, AbsorptionTensor},
};

type Reply = Receiver<Result<ScoredOptics, OpticalError>>;

#[test]
fn latched_failure_replies_to_parked_and_queued_work() {
    let counters = Counters::default();
    let (sender, receiver) = mpsc::sync_channel(2);
    let (parked, parked_reply) = request(4, ObjectiveFidelity::Full);
    let (queued, queued_reply) = request(4, ObjectiveFidelity::Fast);
    let (cancelled, cancelled_reply) = request(4, ObjectiveFidelity::Fast);
    cancelled.cancel.store(true, Ordering::Relaxed);
    assert!(sender.send(queued).is_ok());
    assert!(sender.send(cancelled).is_ok());
    counters.queued.store(3, Ordering::Relaxed);
    counters.fail("injected driver loss".into());
    reply_to_abandoned(&receiver, VecDeque::from([parked]), &counters);
    for reply in [parked_reply, queued_reply] {
        assert!(
            matches!(reply.try_recv().unwrap(), Err(OpticalError::Runtime(reason))
            if reason == "injected driver loss")
        );
    }
    assert!(matches!(
        cancelled_reply.try_recv().unwrap(),
        Err(OpticalError::Cancelled)
    ));
    assert_eq!(counters.completed.load(Ordering::Relaxed), 3);
    assert_eq!(counters.queued.load(Ordering::Relaxed), 0);
}

#[test]
fn fast_collection_accounts_for_cancelled_full_and_parks_next_live_full() {
    let counters = Counters::default();
    let (sender, receiver) = mpsc::sync_channel(4);
    let (first, first_reply) = request(4, ObjectiveFidelity::Fast);
    let (mut cancelled, cancelled_reply) = request(4, ObjectiveFidelity::Full);
    cancelled.scope = Some(Arc::new(AtomicBool::new(true)));
    let (fast, fast_reply) = request(4, ObjectiveFidelity::Fast);
    let (full, full_reply) = request(4, ObjectiveFidelity::Full);
    let (later, later_reply) = request(4, ObjectiveFidelity::Fast);
    for candidate in [cancelled, fast, full, later] {
        assert!(sender.send(candidate).is_ok());
    }
    counters.queued.store(5, Ordering::Relaxed);

    let mut pending = VecDeque::new();
    let batch = collect_fast_batch(first, &receiver, &mut pending, 4, 0, &counters);

    assert_eq!(batch.len(), 2);
    assert!(matches!(
        cancelled_reply.try_recv().unwrap(),
        Err(OpticalError::Cancelled)
    ));
    assert_eq!(counters.completed.load(Ordering::Relaxed), 1);
    assert_eq!(counters.queued.load(Ordering::Relaxed), 4);
    assert_eq!(counters.snapshot().batch_coalesce_wait_micros, 0);
    assert_eq!(counters.snapshot().batch_coalesce_overshoot_micros, 0);
    assert_eq!(pending.len(), 1);
    assert!(matches!(pending[0].fidelity, ObjectiveFidelity::Full));
    let later = receiver.try_recv().unwrap();
    assert!(matches!(later.fidelity, ObjectiveFidelity::Fast));
    for reply in [first_reply, fast_reply, full_reply, later_reply] {
        assert!(matches!(reply.try_recv(), Err(mpsc::TryRecvError::Empty)));
    }
}

fn request(index: usize, fidelity: ObjectiveFidelity) -> (Candidate, Reply) {
    let (reply, receive) = mpsc::sync_channel(1);
    let planes = if index == 4 {
        Vec::new()
    } else {
        StandardGemCuts::standard_round_brilliant()
    };
    let fan = FanGeometry::for_planes(&planes);
    let mut material = if index % 2 == 0 {
        GemMaterial::diamond()
    } else {
        GemMaterial::sapphire()
    };
    if index == 1 {
        material.absorption = AbsorptionTensor::uniaxial(
            vec![AbsorptionBand::new(530.0, 40.0, 0.8)],
            vec![AbsorptionBand::new(650.0, 55.0, 1.2)],
        );
    }
    let tools = if index == 3 {
        vec![ToolPrimitive {
            kind: 0,
            sweep_kind: 0,
            pad: [0; 2],
            origin: [0.0, 0.0, 0.0, 100.0],
            axis: [0.0, 1.0, 0.0, 0.0],
            profile: [0.0; 4],
            sweep_dir: [1.0, 0.0, 0.0, 0.0],
        }]
    } else {
        Vec::new()
    };
    (
        Candidate {
            planes,
            tools,
            finishes: Vec::new(),
            material,
            fidelity,
            preset: LightingPreset::LightTent,
            cancel: Arc::new(AtomicBool::new(false)),
            scope: None,
            fan,
            admitted: Instant::now(),
            reply,
        },
        receive,
    )
}

fn assert_same(actual: &ScoredOptics, expected: &ScoredOptics) {
    assert_eq!(actual.poses, expected.poses);
    assert_eq!(actual.measurement, expected.measurement);
    let values = |score: &ScoredOptics| {
        [
            score.components.tilt_brilliance_pct,
            score.components.extinction_pct,
            score.components.windowing_pct,
            score.tone.l_star,
            score.tone.chroma,
            score.tone.hue_deg,
            score.tone.returned_fraction,
            score.tone.mean_path_units,
        ]
        .map(f32::to_bits)
    };
    assert_eq!(values(actual), values(expected));
}

#[test]
#[ignore = "requires explicitly authorized NVIDIA CUDA/NVRTC execution"]
fn fast_worker_forms_large_batches_and_consumes_every_tone_chunk_in_order() {
    let counters = Arc::new(Counters::default());
    let mut state = CudaState::new(0, 128, Arc::clone(&counters)).expect("native optics");
    let references: Vec<_> = (0..5)
        .map(|i| {
            state
                .evaluate_fast_batch(&[request(i, ObjectiveFidelity::Fast).0])
                .expect("singleton")
                .pop()
                .unwrap()
        })
        .collect();
    assert_eq!(
        references[3].measurement,
        OpticalMeasurement::MissingRequiredPoses
    );
    assert_eq!(references[4].measurement, OpticalMeasurement::NoGeometry);
    assert!(references[0].tone.returned_fraction > 0.0);
    for size in [127, 128, 129, 255, 256, 3] {
        let (sender, receiver) = mpsc::sync_channel(size);
        let (first, first_reply) = request(0, ObjectiveFidelity::Fast);
        let mut replies = vec![(0, first_reply)];
        let (cancelled, cancelled_reply) = request(0, ObjectiveFidelity::Fast);
        cancelled.cancel.store(true, Ordering::Relaxed);
        assert!(sender.send(cancelled).is_ok());
        for index in 1..size {
            // Reserve enough measured candidates to cross 128 resident tone rows.
            let fixture = if index == 3 || index == 4 {
                index
            } else {
                index % 3
            };
            let (request, reply) = request(fixture, ObjectiveFidelity::Fast);
            assert!(sender.send(request).is_ok());
            replies.push((fixture, reply));
        }
        let batch = collect_fast_batch(first, &receiver, &mut VecDeque::new(), size, 0, &counters);
        assert_eq!(batch.len(), size);
        assert!(!evaluate_fast(&mut state, batch, &counters));
        assert!(matches!(
            cancelled_reply.try_recv().unwrap(),
            Err(OpticalError::Cancelled)
        ));
        for (index, reply) in replies {
            assert_same(
                &reply.try_recv().unwrap().expect("Fast reply"),
                &references[index],
            );
        }
    }
    assert_eq!(counters.max_batch.load(Ordering::Relaxed), 256);
    let (full, reply) = request(0, ObjectiveFidelity::Full);
    assert!(!evaluate_full(&mut state, full, &counters));
    let full = reply.try_recv().unwrap().expect("Full reply");
    assert_eq!(full.measurement, OpticalMeasurement::Complete);
    assert!(full.poses > 1);
    assert!(counters.error().is_none());
}

#[test]
#[ignore = "requires explicitly authorized NVIDIA CUDA/NVRTC execution"]
fn invalid_material_admission_does_not_poison_adjacent_requests() {
    let scorer = CudaOpticalScorer::new(0, 16).expect("native optics");
    let (candidate, _) = request(0, ObjectiveFidelity::Fast);
    let stone = candidate.stone();
    let cancel = AtomicBool::new(false);
    let score = |material: &GemMaterial| {
        scorer.evaluate(
            stone,
            material,
            ObjectiveFidelity::Fast,
            candidate.preset,
            &cancel,
        )
    };
    let expected = score(&candidate.material).expect("valid material");
    for scale in [f32::NAN, f32::INFINITY, -1.0] {
        let mut malformed = candidate.material.clone();
        malformed.absorption_path_scale = scale;
        assert!(
            matches!(score(&malformed), Err(OpticalError::InvalidInput(reason))
            if reason.contains("absorption_path_scale"))
        );
    }
    let mut malformed = candidate.material.clone();
    malformed.alpha_axis = Some(glam::Vec3::splat(f32::NAN));
    assert!(
        matches!(score(&malformed), Err(OpticalError::InvalidInput(reason))
        if reason.contains("alpha_axis"))
    );
    let mut malformed = candidate.material.clone();
    malformed.absorption = AbsorptionTensor::isotropic(vec![AbsorptionBand::new(540.0, 30.0, 0.7)]);
    malformed.absorption.o_ray[0].width_nm = f32::NAN;
    assert!(
        matches!(score(&malformed), Err(OpticalError::InvalidInput(reason))
        if reason.contains("o_ray") && reason.contains("width_nm"))
    );
    malformed.absorption.o_ray = vec![AbsorptionBand::new(540.0, 30.0, 0.7); 4097];
    assert!(
        matches!(score(&malformed), Err(OpticalError::Unsupported(reason))
        if reason.contains("o_ray") && reason.contains("4096"))
    );
    assert_same(
        &score(&candidate.material).expect("valid after refusal"),
        &expected,
    );
    assert!(scorer.diagnostics().first_error.is_none());
}

#[test]
#[ignore = "requires explicitly authorized NVIDIA CUDA/NVRTC execution"]
fn full_optics_cancels_after_one_tile_and_the_next_request_completes() {
    let counters = Arc::new(Counters::default());
    let mut state = CudaState::new(0, 1, Arc::clone(&counters)).expect("native optics");
    let (candidate, _) = request(0, ObjectiveFidelity::Full);
    let cancelled = || counters.launches.load(Ordering::Relaxed) != 0;
    let interrupted = state.evaluate(
        candidate.stone(),
        &candidate.material,
        candidate.fidelity,
        candidate.preset,
        &cancelled,
        candidate.fan,
    );
    assert!(matches!(interrupted, Err(OpticalError::Cancelled)));
    assert_eq!(counters.launches.load(Ordering::Relaxed), 1);
    let (replacement, reply) = request(0, ObjectiveFidelity::Fast);
    assert!(!evaluate_fast(&mut state, vec![replacement], &counters));
    let score = reply.try_recv().unwrap().expect("next optics request");
    assert_eq!(score.measurement, OpticalMeasurement::Complete);
    assert!(counters.error().is_none());
}
