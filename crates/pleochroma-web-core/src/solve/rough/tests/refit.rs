//! The re-fit of one stone: its answer from both handlers and what it does to the layout.

use super::*;
use pleochroma_cut_core::rough_plan::{
    RoughCut, job::replace_stone, saved::fixtures::sample_layout,
};

/// A re-fit of a piece with sides of `side` mm, cut from `model`.
fn refit_job(model: RoughModel, side: f64) -> RoughJob {
    RoughJob::Refit {
        kit: Box::new(DesignKit {
            design: CandidateDesign {
                entry_id: 7,
                width: 4.0,
                length: 6.0,
                height: 3.0,
                volume: 60.0,
                orientation: None,
            },
            hull: DesignHull {
                entry_id: 7,
                vertices: vec![
                    [-2.0, 0.0, -3.0],
                    [2.0, 0.0, -3.0],
                    [2.0, 0.0, 3.0],
                    [-2.0, 0.0, 3.0],
                    [0.0, 3.0, 0.0],
                ],
                volume: 60.0,
                width: 4.0,
            },
        }),
        model,
        settings: PlanSettings::default(),
        stone: Box::new(PlacedStone {
            piece_size_mm: [side; 3],
            ..sample_stone()
        }),
        orient: None,
        place: StoneKey {
            result: 0,
            stone: 0,
        },
    }
}

/// The answer of `job`, the same from both handlers and unchanged by postcard.
fn refit_answer(job: &RoughJob) -> Option<Refitted> {
    let cancel = AtomicBool::new(false);
    let answer = handle(job.clone(), &SolveHooks::quiet(&cancel));
    assert_eq!(handle_ref(job, &SolveHooks::quiet(&cancel)), answer);
    let bytes = postcard::to_allocvec(&answer).expect("encodes");
    let back: RoughAnswer = postcard::from_bytes(&bytes).expect("decodes");
    assert_eq!(back, answer);
    let RoughAnswer::Refitted(found) = answer else {
        panic!("expected a re-fit answer, got {answer:?}");
    };
    found
}

#[test]
fn a_refit_brings_the_volume_of_its_rough() {
    let found = refit_answer(&refit_job(block_model(), 8.0)).expect("the piece holds a stone");
    let volume = block_model()
        .measure()
        .expect("the block measures")
        .volume_mm3;
    let measured = found.rough_volume_mm3.expect("the rough is measured");
    assert!((measured - volume).abs() < 1e-9, "{measured}");

    assert_eq!(refit_answer(&refit_job(block_model(), 0.1)), None);

    let mut nothing_left = block_model();
    nothing_left.cuts.push(RoughCut::Face {
        normal: [1.0, 0.0, 0.0],
        depth_mm: 1000.0,
    });
    if let Some(unmeasured) = refit_answer(&refit_job(nothing_left, 8.0)) {
        assert_eq!(unmeasured.rough_volume_mm3, None);
    }

    // The fitted stone is another one than the stone it replaces, so the yield is its new total
    // over the rough the answer measured.
    let mut layout = sample_layout();
    let total = layout.total_volume_mm3 - layout.stones[0].volume_mm3 + found.stone.volume_mm3;
    let mut unmeasured_layout = layout.clone();
    let scaled = layout.yield_fraction * total / layout.total_volume_mm3;
    assert!(replace_stone(
        &mut layout,
        0,
        found.stone,
        found.rough_volume_mm3
    ));
    assert!((layout.total_volume_mm3 - total).abs() < 1e-9);
    assert!((layout.yield_fraction - total / volume).abs() < 1e-12);

    // An unmeasured rough keeps the old basis: the yield moves with the volume of the stones.
    assert!(replace_stone(&mut unmeasured_layout, 0, found.stone, None));
    assert!((unmeasured_layout.yield_fraction - scaled).abs() < 1e-12);
}
