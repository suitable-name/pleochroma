//! The render lease's rules: who holds the render pool and who waits.

use super::{Borrower, Grant, LeaseBook, SceneWriter};

/// A preview takes a free pool; the borrowers that follow wait in the order they asked
/// (each once), and the pool goes back to the live view after the last one.
#[test]
fn one_borrower_holds_the_pool_and_the_others_wait_in_turn() {
    let mut book = LeaseBook::default();
    assert_eq!(book.holder(), None);
    assert_eq!(book.request(Borrower::Stills), Grant::Now);
    assert_eq!(book.holder(), Some(Borrower::Stills));
    assert_eq!(book.request(Borrower::Stills), Grant::Now);
    assert_eq!(book.request(Borrower::CompareTrace), Grant::Wait);
    assert_eq!(book.request(Borrower::CompareTrace), Grant::Wait);
    assert_eq!(book.request(Borrower::RenderJob), Grant::Wait);
    assert_eq!(book.holder(), Some(Borrower::Stills));
    assert_eq!(book.release(Borrower::Stills), Some(Borrower::CompareTrace));
    assert_eq!(book.holder(), Some(Borrower::CompareTrace));
    assert_eq!(
        book.release(Borrower::CompareTrace),
        Some(Borrower::RenderJob)
    );
    assert_eq!(book.holder(), Some(Borrower::RenderJob));
    assert_eq!(book.release(Borrower::RenderJob), None);
    assert_eq!(book.holder(), None);
}

/// Only the stills queue, compare traces and the color-pattern Stone stage are previews.
#[test]
fn only_the_stills_compare_traces_and_pattern_stage_are_previews() {
    assert!(!Borrower::Export.is_preview());
    assert!(!Borrower::RenderJob.is_preview());
    assert!(Borrower::Stills.is_preview());
    assert!(Borrower::CompareTrace.is_preview());
    assert!(Borrower::PatternStage.is_preview());
}

/// An Export PNG takes the pool from a preview holder at once; the preview goes to the
/// front of the queue, ahead of an earlier waiting borrower, and continues when the export
/// gives the pool back.
#[test]
fn an_export_takes_the_pool_from_a_preview_which_continues_after_it() {
    let mut book = LeaseBook::default();
    assert_eq!(book.request(Borrower::Stills), Grant::Now);
    assert_eq!(
        book.request(Borrower::Export),
        Grant::Preempt {
            holder: Borrower::Stills
        }
    );
    assert_eq!(book.holder(), Some(Borrower::Export));
    assert_eq!(book.request(Borrower::Export), Grant::Now);
    assert_eq!(book.release(Borrower::Export), Some(Borrower::Stills));
    assert_eq!(book.holder(), Some(Borrower::Stills));
    assert_eq!(book.release(Borrower::Stills), None);
    assert_eq!(book.holder(), None);

    for preview in [Borrower::CompareTrace, Borrower::PatternStage] {
        assert_eq!(book.request(preview), Grant::Now);
        assert_eq!(book.request(Borrower::RenderJob), Grant::Wait);
        assert_eq!(
            book.request(Borrower::Export),
            Grant::Preempt { holder: preview }
        );
        assert_eq!(book.holder(), Some(Borrower::Export));
        assert_eq!(book.release(Borrower::Export), Some(preview));
        assert_eq!(book.release(preview), Some(Borrower::RenderJob));
        assert_eq!(book.release(Borrower::RenderJob), None);
        assert_eq!(book.holder(), None);
    }
}

/// An Export PNG is refused while a render job renders, and stays out of the queue; a
/// render job waits for an Export PNG and continues after it.
#[test]
fn an_export_is_refused_while_a_render_job_renders_and_a_job_waits_for_an_export() {
    let mut book = LeaseBook::default();
    assert_eq!(book.request(Borrower::RenderJob), Grant::Now);
    assert_eq!(book.request(Borrower::RenderJob), Grant::Now);
    assert_eq!(
        book.request(Borrower::Export),
        Grant::Refused {
            holder: Borrower::RenderJob
        }
    );
    assert_eq!(book.holder(), Some(Borrower::RenderJob));
    assert_eq!(book.release(Borrower::RenderJob), None);
    assert_eq!(book.holder(), None);

    assert_eq!(book.request(Borrower::Export), Grant::Now);
    assert_eq!(book.request(Borrower::RenderJob), Grant::Wait);
    assert_eq!(book.release(Borrower::Export), Some(Borrower::RenderJob));
    assert_eq!(book.holder(), Some(Borrower::RenderJob));
    assert_eq!(book.release(Borrower::RenderJob), None);
    assert_eq!(book.holder(), None);
}

/// Only the pool's owner of this moment sets its scene. Fails
/// when a waiting or preempted borrower, the live view beside a holder, or work of a tenure
/// that ended is let through.
#[test]
fn only_the_current_owner_may_set_the_scene() {
    let mut book = LeaseBook::default();
    assert!(book.may_set_scene(SceneWriter::LiveView), "a free pool");
    assert_eq!(book.tenure(), None);

    assert_eq!(book.request(Borrower::Stills), Grant::Now);
    let first = book.tenure().expect("the stills hold the pool");
    assert_eq!(first.borrower(), Borrower::Stills);
    assert!(book.may_set_scene(SceneWriter::Borrower(first)));
    assert!(!book.may_set_scene(SceneWriter::LiveView));
    assert_eq!(book.request(Borrower::Stills), Grant::Now);
    assert_eq!(
        book.tenure(),
        Some(first),
        "asking again is the same tenure"
    );

    assert_eq!(book.request(Borrower::CompareTrace), Grant::Wait);
    assert_eq!(
        book.tenure(),
        Some(first),
        "a waiting borrower changes nothing"
    );

    assert_eq!(
        book.request(Borrower::Export),
        Grant::Preempt {
            holder: Borrower::Stills
        }
    );
    let export = book.tenure().expect("the export holds the pool");
    assert!(book.may_set_scene(SceneWriter::Borrower(export)));
    assert!(
        !book.may_set_scene(SceneWriter::Borrower(first)),
        "preempted"
    );
    assert!(!book.may_set_scene(SceneWriter::LiveView));

    assert_eq!(book.release(Borrower::Export), Some(Borrower::Stills));
    let again = book.tenure().expect("the stills hold the pool again");
    assert!(book.may_set_scene(SceneWriter::Borrower(again)));
    assert!(
        !book.may_set_scene(SceneWriter::Borrower(first)),
        "an ended tenure"
    );
    assert!(
        !book.may_set_scene(SceneWriter::Borrower(export)),
        "released"
    );

    assert_eq!(book.release(Borrower::Stills), Some(Borrower::CompareTrace));
    assert_eq!(book.release(Borrower::CompareTrace), None);
    assert!(book.may_set_scene(SceneWriter::LiveView));
    assert!(!book.may_set_scene(SceneWriter::Borrower(again)));
}

/// A waiting borrower that withdraws leaves the holder in place and is not handed the pool
/// when the holder releases it.
#[test]
fn a_waiting_borrower_can_withdraw() {
    let mut book = LeaseBook::default();
    assert_eq!(book.request(Borrower::Export), Grant::Now);
    assert_eq!(book.request(Borrower::Stills), Grant::Wait);
    assert_eq!(book.release(Borrower::Stills), None);
    assert_eq!(book.holder(), Some(Borrower::Export));
    assert_eq!(book.release(Borrower::Export), None);
    assert_eq!(book.holder(), None);
}
