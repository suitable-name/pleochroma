//! A picture pair is not stored when an input it is named by cannot be read
//! or changed since the render was launched.

use super::{
    super::{LaneShared, resolve_design, test_lane::LaneParts},
    *,
};
use crate::gui::batch::{
    frosting_scan::test_faults::{Library, SideInput},
    preview::wiring::{PreviewBatchOutcome, summary_line},
    stored_materials::StoredMaterials,
};
use pleochroma::optics::raytracer::surface::FacetingMachine;
use pleochroma_vault::model::surface_finish::{
    StoredSurfaceFinish, StoredSurfaceGrade, StoredTierSurface,
};
use rusqlite::types::Value;
use std::{
    collections::BTreeSet,
    sync::{Mutex, atomic::AtomicBool},
};

/// What one design's completion came to.
struct Completion {
    generated: u32,
    partial: u32,
    failed: u32,
    /// The classification of the write the completion attempted, read from the same state.
    write: Result<Written, RefusedInputs>,
    /// The batch's summary line.
    summary: String,
}

/// [`complete_views`] with both views made.
fn complete(
    library: &Library,
    origin: Origin,
    machine: FacetingMachine,
    fault: impl FnOnce(&Library),
) -> Completion {
    complete_views(
        library,
        origin,
        Some(b"new-front"),
        Some(b"new-top"),
        machine,
        fault,
    )
}

/// Stores a finish of the grade `surface` for the design of `library`.
fn store_finish(library: &Library, surface: &str) {
    let finish = StoredSurfaceFinish {
        tiers: vec![StoredTierSurface {
            tier: 1,
            grade: StoredSurfaceGrade {
                surface: Some(surface.to_string()),
                ..StoredSurfaceGrade::default()
            },
            facets: Vec::new(),
        }],
        edge: None,
    };
    library
        .db
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .set_diagram_surface_finish(library.entry_id, &finish)
        .expect("the finish stores");
}

/// The save compares with the machine of the batch, whatever the settings hold by then; a
/// finish changed meanwhile is still refused.
#[test]
fn a_machine_changed_during_a_batch_costs_no_picture() {
    let turned = FacetingMachine {
        arm_offset_deg: 12.0,
        ..FacetingMachine::DEFAULT
    };
    let library = Library::with_prior_results();
    store_finish(&library, "Commercial");
    let done = complete(&library, Origin::Local, turned, |_| {});
    assert_eq!(done.write, Ok(Written::Stored));
    assert_eq!((done.generated, done.failed), (1, 0));

    let library = Library::with_prior_results();
    store_finish(&library, "Commercial");
    let done = complete(&library, Origin::Local, turned, |library| {
        store_finish(library, "Ground (Fine)");
    });
    assert!(
        matches!(done.write, Err(RefusedInputs::Changed(_))),
        "{:?}",
        done.write
    );
}

/// Launches `library`'s design with every side input absent, applies `fault`, and completes
/// both views through the `origin` lane's entry; a view given as `None` failed.
fn complete_views(
    library: &Library,
    origin: Origin,
    front: Option<&[u8]>,
    top: Option<&[u8]>,
    machine: FacetingMachine,
    fault: impl FnOnce(&Library),
) -> Completion {
    let angle_table_entries = Mutex::new(BTreeSet::new());
    let ctx = BatchContext {
        machine,
        materials: &library.materials,
        ..BatchContext::for_tests(&library.db, &angle_table_entries)
    };
    let revision = resolve_design(&ctx, library.entry_id, &AtomicBool::new(false))
        .expect("the design resolves before the fault")
        .revision;
    fault(library);
    let RecordRevision::Stamp(stamp, inputs) = revision else {
        panic!("a resolved design reports its revision");
    };

    let parts = LaneParts::new(&[library.entry_id]);
    let shared = LaneShared {
        local_lane_total: 1,
        ..parts.shared(&ctx)
    };
    let done = FinishedViews {
        front: front.map(<[u8]>::to_vec),
        top: top.map(<[u8]>::to_vec),
        revision,
    };
    // The write is classified first in a transaction that is rolled back, so the completion
    // below starts from the same library.
    let mut classified = None;
    let guard = library.db.lock().unwrap_or_else(PoisonError::into_inner);
    let _: Result<(), RefusedInputs> = guard.in_write_transaction(|db| {
        classified = Some(write_pair(
            &ctx,
            db,
            library.entry_id,
            &done,
            Some((stamp, inputs)),
            2,
        ));
        Err(RefusedInputs::Changed(
            "roll the trial write back".to_string(),
        ))
    });
    drop(guard);

    for (view, bytes) in [
        (PreviewView::Front, done.front.clone()),
        (PreviewView::Top, done.top),
    ] {
        finish_from(
            &shared,
            &Weak::<MainWindow>::default(),
            library.entry_id,
            view,
            bytes,
            revision,
            origin,
        );
    }
    let outcome = PreviewBatchOutcome {
        unread_input: ctx.unread_input.get().cloned(),
        ..PreviewBatchOutcome::from_tally(&parts.tally, 0, false)
    };
    Completion {
        summary: summary_line(&outcome, false),
        generated: outcome.generated,
        partial: outcome.partial,
        failed: outcome.failed,
        write: classified.expect("the trial write ran"),
    }
}

/// The control: absence that stays readable is written, from the local and the remote lane.
/// Fails when a genuinely empty library no longer counts as the launch state.
#[test]
fn unchanged_readable_absence_stores_the_pair() {
    for origin in [Origin::Local, Origin::Remote] {
        let library = Library::with_prior_results();
        let before = library.stored();
        let done = complete(&library, origin, FacetingMachine::DEFAULT, |_| {});
        assert_eq!(done.write, Ok(Written::Stored));
        assert_eq!((done.generated, done.failed), (1, 0));
        let after = library.stored();
        assert_ne!(after[..4], before[..4], "the new pair is stored");
        assert_eq!(after[4..], before[4..], "curves and stamp are untouched");
    }
}

/// The front and the top picture of one finish, each present when its view worked.
type Views<'a> = (Option<&'a [u8]>, Option<&'a [u8]>);

/// One new view does not cost the design its other stored picture.
#[test]
fn half_a_pair_never_replaces_a_whole_one() {
    let halves: [Views<'_>; 2] = [(Some(b"new-front"), None), (None, Some(b"new-top"))];
    for (front, top) in halves {
        for origin in [Origin::Local, Origin::Remote] {
            let library = Library::with_prior_results();
            let before = library.stored();
            let done =
                complete_views(&library, origin, front, top, FacetingMachine::DEFAULT, |_| {});
            assert_eq!(done.write, Ok(Written::OlderPairKept));
            assert_eq!(library.stored(), before);
            assert_eq!((done.generated, done.partial, done.failed), (0, 0, 1));
        }
    }
}

/// A design without pictures still gets the one view that worked, and half a pair may follow
/// half a pair.
#[test]
fn half_a_pair_is_stored_where_no_whole_one_was() {
    let library = Library::with_prior_results();
    library
        .db
        .lock()
        .unwrap()
        .delete_preview_images(library.entry_id)
        .unwrap();

    let done = complete_views(
        &library,
        Origin::Local,
        Some(b"new-front"),
        None,
        FacetingMachine::DEFAULT,
        |_| {},
    );
    assert_eq!(done.write, Ok(Written::Stored));
    assert_eq!(
        library.stored()[..2],
        [Value::Blob(b"new-front".to_vec()), Value::Null]
    );
    assert_eq!((done.generated, done.partial, done.failed), (0, 1, 0));

    let done = complete_views(
        &library,
        Origin::Local,
        None,
        Some(b"new-top"),
        FacetingMachine::DEFAULT,
        |_| {},
    );
    assert_eq!(done.write, Ok(Written::Stored));
    assert_eq!(
        library.stored()[..2],
        [Value::Null, Value::Blob(b"new-top".to_vec())]
    );
    assert_eq!((done.generated, done.partial, done.failed), (0, 1, 0));
}

/// A pair of an older record is refused, and says so by its own answer.
#[test]
fn a_design_that_moved_on_is_not_written() {
    let library = Library::with_prior_results();
    let angle_table_entries = Mutex::new(BTreeSet::new());
    let ctx = BatchContext {
        materials: &library.materials,
        ..BatchContext::for_tests(&library.db, &angle_table_entries)
    };
    let revision = resolve_design(&ctx, library.entry_id, &AtomicBool::new(false))
        .expect("the design resolves")
        .revision;
    let RecordRevision::Stamp(_, inputs) = revision else {
        panic!("a resolved design reports its revision");
    };
    let older = RecordRevision::Stamp(Some(-1), inputs);
    let whole = FinishedViews {
        front: Some(b"new-front".to_vec()),
        top: Some(b"new-top".to_vec()),
        revision: older,
    };
    let half = FinishedViews {
        front: Some(b"new-front".to_vec()),
        top: None,
        revision: older,
    };
    let before = library.stored();

    let mut written = Vec::new();
    let guard = library.db.lock().unwrap_or_else(PoisonError::into_inner);
    let committed: Result<(), RefusedInputs> = guard.in_write_transaction(|db| {
        for done in [&whole, &half] {
            written.push(write_pair(
                &ctx,
                db,
                library.entry_id,
                done,
                Some((Some(-1), inputs)),
                2,
            ));
        }
        Ok(())
    });
    drop(guard);

    assert_eq!(committed, Ok(()));
    assert_eq!(
        written,
        [Ok(Written::DesignMoved), Ok(Written::OlderPairKept)]
    );
    assert!(!save_finished_design(&ctx, library.entry_id, &whole));
    assert_eq!(library.stored(), before);
}

/// A side table changed since the launch refuses the pair as stale. Fails when the save compares
/// anything but the stored value.
#[test]
fn a_readable_change_refuses_the_pair_as_stale() {
    for input in SideInput::ALL {
        for origin in [Origin::Local, Origin::Remote] {
            let library = Library::with_prior_results();
            let mut before = Vec::new();
            let done = complete(&library, origin, FacetingMachine::DEFAULT, |library| {
                library.change(input);
                before = library.stored();
            });
            assert!(
                matches!(done.write, Err(RefusedInputs::Changed(_))),
                "{input:?}: {:?}",
                done.write
            );
            assert_eq!((done.generated, done.failed), (0, 1), "{input:?}");
            assert_eq!(library.stored(), before, "{input:?}");
        }
    }
}

/// A side table that cannot be read after the change is a storage error naming it, and nothing
/// is written. Fails when a failed read takes the value of an absent row: that value equals the
/// launch state, so the pair is stored.
#[test]
fn a_failed_side_table_read_stores_nothing_and_names_the_input() {
    for input in SideInput::ALL {
        for origin in [Origin::Local, Origin::Remote] {
            let library = Library::with_prior_results();
            let mut before = Vec::new();
            let done = complete(&library, origin, FacetingMachine::DEFAULT, |library| {
                library.change(input);
                library.make_unreadable(input);
                before = library.stored();
            });
            match &done.write {
                Err(RefusedInputs::Storage(sentence)) => {
                    assert!(sentence.contains(input.named()), "{input:?}: {sentence}");
                }
                other => panic!("{input:?}: {other:?}"),
            }
            assert_eq!((done.generated, done.failed), (0, 1), "{input:?}");
            assert_eq!(library.stored(), before, "{input:?}");
            assert!(done.summary.contains(input.named()), "{}", done.summary);
        }
    }
}

/// A side table unreadable already when the design is resolved: it is not rendered and the
/// batch names the input. The inputs of the material are not part of it: a resolve takes them
/// from the launch snapshot, and a launch that cannot read them is refused. Fails when the
/// resolve drops the sentence.
#[test]
fn an_unreadable_input_at_launch_is_named_to_the_batch() {
    for input in SideInput::ALL {
        let library = Library::with_prior_results();
        library.make_unreadable(input);
        let angle_table_entries = Mutex::new(BTreeSet::new());
        let ctx = BatchContext {
            materials: &library.materials,
            ..BatchContext::for_tests(&library.db, &angle_table_entries)
        };
        if input.is_material() {
            let error = StoredMaterials::read(&library.db).expect_err("launch refuses its materials");
            let expected = match input {
                SideInput::Zones => "the color zones of the library could not be read",
                SideInput::Pattern => "the Color Patterns of the library could not be read",
                _ => "the library's custom materials could not be read",
            };
            assert!(error.to_string().contains(expected), "{error}");
            assert!(
                resolve_design(&ctx, library.entry_id, &AtomicBool::new(false)).is_some(),
                "{input:?}"
            );
            continue;
        }
        assert!(
            resolve_design(&ctx, library.entry_id, &AtomicBool::new(false)).is_none(),
            "{input:?}"
        );
        let noted = ctx.unread_input.get().map_or("", String::as_str);
        let expected = format!("entry {}: {}", library.entry_id, input.named());
        assert!(noted.starts_with(&expected), "{input:?}: {noted}");
    }
}

/// The same for the material state at launch: the design is not rendered and the batch names
/// it.
#[test]
fn an_unreadable_material_state_at_launch_is_named_to_the_batch() {
    let library = Library::with_prior_results();
    library.make_material_unreadable();
    let angle_table_entries = Mutex::new(BTreeSet::new());
    let ctx = BatchContext {
        materials: &library.materials,
        ..BatchContext::for_tests(&library.db, &angle_table_entries)
    };
    assert!(resolve_design(&ctx, library.entry_id, &AtomicBool::new(false)).is_none());
    let noted = ctx.unread_input.get().map_or("", String::as_str);
    assert!(
        noted.contains("the preview material could not be read"),
        "{noted}"
    );
}

/// An unreadable material state is a storage error, not a design without a material. Fails when
/// the lookup defaults and the pair is stored under the default fingerprint.
#[test]
fn a_failed_material_lookup_stores_nothing() {
    for origin in [Origin::Local, Origin::Remote] {
        let library = Library::with_prior_results();
        let mut before = Vec::new();
        let done = complete(&library, origin, FacetingMachine::DEFAULT, |library| {
            library.make_material_unreadable();
            before = library.stored();
        });
        match &done.write {
            Err(RefusedInputs::Storage(sentence)) => {
                assert!(
                    sentence.contains("the preview material could not be read"),
                    "{sentence}"
                );
            }
            other => panic!("{other:?}"),
        }
        assert_eq!((done.generated, done.failed), (0, 1));
        assert_eq!(library.stored(), before);
    }
}
