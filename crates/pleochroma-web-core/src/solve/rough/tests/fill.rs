//! The measuring of a planned rough and its pieces.

use super::*;

#[test]
fn the_worker_measures_a_rough_and_its_pieces() {
    let cancel = AtomicBool::new(false);
    let answer_of = |job: &RoughJob| {
        let answer = handle(job.clone(), &SolveHooks::quiet(&cancel));
        assert_eq!(handle_ref(job, &SolveHooks::quiet(&cancel)), answer);
        answer
    };
    let job = RoughJob::MeasureRough {
        model: block_model(),
        pieces: vec![([0.0; 3], [4.0; 3]), ([18.0, 0.0, 0.0], [4.0; 3])],
    };
    let bytes = postcard::to_allocvec(&job).expect("encodes");
    let back: RoughJob = postcard::from_bytes(&bytes).expect("decodes");
    assert_eq!(back, job);
    assert_eq!(job.key(), JobKey::RoughFill);
    assert!(!job.streams_progress());
    assert!(!job.supports_graceful_cancel());

    let RoughAnswer::RoughMeasured(Some(measured)) = answer_of(&job) else {
        panic!("the block is measured");
    };
    assert!((measured.volume_mm3 - 3000.0).abs() < 1e-9);
    for (side, expected) in measured.extents_mm.iter().zip([20.0, 15.0, 10.0]) {
        assert!((side - expected).abs() < 1e-9, "{side}");
    }
    assert_eq!(measured.pieces.len(), 2);
    for ((_, volume), expected) in measured.pieces.iter().zip([64.0, 32.0]) {
        assert!(
            volume.is_some_and(|volume| (volume - expected).abs() < 1e-9),
            "{volume:?}"
        );
    }

    let empty = RoughJob::MeasureRough {
        model: RoughModel::new(
            RoughBase::Block {
                x_mm: 0.0,
                y_mm: 0.0,
                z_mm: 0.0,
            },
            Vec::new(),
        ),
        pieces: Vec::new(),
    };
    assert_eq!(answer_of(&empty), RoughAnswer::RoughMeasured(None));
}
