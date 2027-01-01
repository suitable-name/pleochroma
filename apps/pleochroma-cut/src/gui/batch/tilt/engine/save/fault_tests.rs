//! A curve set is not stored when an input it is named by cannot be read or
//! changed since the sweep was launched, from the batch and from the editor.

use super::{
    super::{BatchContext, ResolvedDesign, resolve_design},
    *,
};
use crate::gui::batch::{
    design_tally::{DesignReport, Outcome, Tally},
    frosting_scan::test_faults::{Library, SideInput},
    stored_materials::StoredMaterials,
    test_records::flat_curves,
};
use std::collections::BTreeSet;

/// Launches a batch sweep of `library`'s design, applies `fault` and completes it.
fn complete_batch(library: &Library, fault: impl FnOnce(&Library)) -> SaveOutcome {
    let angle_table_entries = Mutex::new(BTreeSet::new());
    let ctx = BatchContext {
        materials: &library.materials,
        ..BatchContext::for_tests(&library.db, &angle_table_entries)
    };
    let resolved =
        resolve_design(&ctx, library.entry_id, &std::sync::atomic::AtomicBool::new(false)).expect("the design resolves before the fault");
    fault(library);
    save_curves(
        &library.db,
        library.entry_id,
        &flat_curves(2.0),
        resolved.fingerprint_material(),
        resolved.updated_at,
        Some(resolved.inputs),
    )
}

#[test]
fn a_default_axis_changed_after_launch_refuses_the_sweep() {
    let library = Library::with_prior_results();
    let entries = Mutex::new(BTreeSet::new());
    let ctx = BatchContext {
        materials: &library.materials,
        ..BatchContext::for_tests(&library.db, &entries)
    };
    library.change(SideInput::MaterialRow);
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let resolved = resolve_design(&ctx, library.entry_id, &cancel).expect("design resolves");
    let before = library.stored();
    let saved = save_curves(
        &library.db,
        library.entry_id,
        &flat_curves(2.0),
        resolved.fingerprint_material(),
        resolved.updated_at,
        Some(resolved.inputs),
    );
    assert_eq!(saved, SaveOutcome::Stale);
    assert_eq!(library.stored(), before);
}

/// The design of `library`, resolved as a sweep launched now takes it.
fn resolved_design(library: &Library) -> ResolvedDesign {
    let angle_table_entries = Mutex::new(BTreeSet::new());
    let ctx = BatchContext {
        materials: &library.materials,
        ..BatchContext::for_tests(&library.db, &angle_table_entries)
    };
    resolve_design(&ctx, library.entry_id, &std::sync::atomic::AtomicBool::new(false))
        .expect("the design resolves before the fault")
}

/// Stores a sweep of `resolved` as the editor's action does, asking `row_now` for the row.
fn store_for_editor(
    library: &Library,
    resolved: &ResolvedDesign,
    row_now: impl FnOnce(&Database) -> anyhow::Result<Option<HeldRow>>,
) -> SaveOutcome {
    save_curves_while(
        &library.db,
        library.entry_id,
        &flat_curves(2.0),
        resolved.fingerprint_material(),
        Some(resolved.inputs),
        row_now,
    )
}

/// The row of `library`'s design as it is now.
fn row_of(db: &Database, entry_id: i64) -> anyhow::Result<Option<HeldRow>> {
    Ok(db
        .entries_updated_at(&[entry_id])?
        .get(&entry_id)
        .map(|&updated_at| HeldRow { updated_at }))
}

/// Launches an editor sweep of `library`'s design, applies `fault` and completes it.
fn complete_editor(library: &Library, fault: impl FnOnce(&Library)) -> SaveOutcome {
    let resolved = resolved_design(library);
    fault(library);
    store_for_editor(library, &resolved, |db| row_of(db, library.entry_id))
}

/// A row that is no longer held takes no curves, and a row that cannot be asked for is a
/// storage failure.
#[test]
fn a_row_that_is_gone_or_unreadable_at_the_save_stores_no_curves() {
    let library = Library::with_prior_results();
    let resolved = resolved_design(&library);
    let before = library.stored();
    assert_eq!(
        store_for_editor(&library, &resolved, |_| Ok(None)),
        SaveOutcome::Stale
    );
    assert_eq!(
        store_for_editor(&library, &resolved, |_| Err(anyhow::anyhow!("locked"))),
        SaveOutcome::StorageFailed("locked".to_owned())
    );
    assert_eq!(library.stored(), before);
}

/// The control: absence that stays readable is written by both completions.
#[test]
fn unchanged_readable_absence_stores_the_curves() {
    let library = Library::with_prior_results();
    let before = library.stored();
    assert_eq!(complete_batch(&library, |_| {}), SaveOutcome::Stored);
    assert_ne!(library.stored(), before);

    let library = Library::with_prior_results();
    let before = library.stored();
    assert_eq!(complete_editor(&library, |_| {}), SaveOutcome::Stored);
    assert_ne!(library.stored(), before);
}

/// Surface finish, abraded edge and inclusions are no input of the curves: a change of one, and
/// one that cannot be read, costs no curves.
#[test]
fn an_effect_that_changed_meanwhile_does_not_cost_the_curves() {
    let stored = |library: &Library| {
        library
            .db
            .lock()
            .expect("lock")
            .get_tilt_curves(library.entry_id)
            .expect("the curves read")
    };
    for input in SideInput::EFFECTS {
        for unreadable in [false, true] {
            let fault = |library: &Library| {
                library.change(input);
                if unreadable {
                    library.make_unreadable(input);
                }
            };
            let library = Library::with_prior_results();
            assert_eq!(
                complete_batch(&library, fault),
                SaveOutcome::Stored,
                "{input:?} {unreadable}"
            );
            assert_eq!(
                stored(&library),
                Some(flat_curves(2.0)),
                "{input:?} {unreadable}"
            );

            let library = Library::with_prior_results();
            assert_eq!(
                complete_editor(&library, fault),
                SaveOutcome::Stored,
                "{input:?} {unreadable}"
            );
            assert_eq!(
                stored(&library),
                Some(flat_curves(2.0)),
                "{input:?} {unreadable}"
            );
        }

        let library = Library::with_prior_results();
        library.make_unreadable(input);
        let entries = Mutex::new(BTreeSet::new());
        let ctx = BatchContext {
            materials: &library.materials,
            ..BatchContext::for_tests(&library.db, &entries)
        };
        let cancel = std::sync::atomic::AtomicBool::new(false);
        assert!(
            resolve_design(&ctx, library.entry_id, &cancel).is_ok(),
            "{input:?}"
        );
    }
}

/// A readable change since the launch is stale, never a storage failure.
#[test]
fn a_readable_change_refuses_the_curves_as_stale() {
    for input in SideInput::CURVES {
        let library = Library::with_prior_results();
        let mut before = Vec::new();
        let outcome = complete_batch(&library, |library| {
            library.change(input);
            before = library.stored();
        });
        assert_eq!(outcome, SaveOutcome::Stale, "{input:?}");
        assert_eq!(library.stored(), before, "{input:?}");

        let library = Library::with_prior_results();
        let refused = complete_editor(&library, |library| {
            library.change(input);
            before = library.stored();
        });
        assert_eq!(refused, SaveOutcome::Stale, "{input:?}");
        assert_eq!(library.stored(), before, "{input:?}");
    }
}

/// A failed read is a storage failure naming the input, and nothing is written. Fails when a
/// failed read takes the value of an absent row: that value equals the launch state, so the
/// curves are stored.
#[test]
fn a_failed_side_table_read_stores_no_curves_and_names_the_input() {
    for input in SideInput::CURVES {
        let library = Library::with_prior_results();
        let mut before = Vec::new();
        let outcome = complete_batch(&library, |library| {
            library.change(input);
            library.make_unreadable(input);
            before = library.stored();
        });
        match &outcome {
            SaveOutcome::StorageFailed(sentence) => {
                assert!(sentence.contains(input.named()), "{input:?}: {sentence}");
            }
            other => panic!("{input:?}: {other:?}"),
        }
        assert_eq!(library.stored(), before, "{input:?}");

        let library = Library::with_prior_results();
        let refused = complete_editor(&library, |library| {
            library.change(input);
            library.make_unreadable(input);
            before = library.stored();
        });
        match &refused {
            SaveOutcome::StorageFailed(sentence) => {
                assert!(sentence.contains(input.named()), "{input:?}: {sentence}");
            }
            other => panic!("{input:?}: {other:?}"),
        }
        assert_eq!(library.stored(), before, "{input:?}");
    }
}

/// A side table unreadable already when the design is resolved: it is not swept and the batch's
/// summary line names the design and the input. The inputs of the material are not part of it: a resolve takes
/// them from the launch snapshot, and a launch that cannot read them is refused. Fails when the
/// resolve drops the sentence.
#[test]
fn an_unreadable_input_at_launch_is_named_on_the_summary_line() {
    for input in SideInput::CURVES {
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
            let cancel = std::sync::atomic::AtomicBool::new(false);
            assert!(resolve_design(&ctx, library.entry_id, &cancel).is_ok(), "{input:?}");
            continue;
        }
        let cancel = std::sync::atomic::AtomicBool::new(false);
        assert!(
            matches!(
                resolve_design(&ctx, library.entry_id, &cancel),
                Err(Outcome::Failed)
            ),
            "{input:?}"
        );
        let summary = ctx.failures.summary();
        assert!(
            summary.starts_with(" Failed: 1 could not be read (first: \"Stored Design\": "),
            "{input:?}: {summary}"
        );
        let named = format!("\"Stored Design\": {}: ", input.named());
        assert!(summary.contains(&named), "{input:?}: {summary}");
    }
}

#[test]
fn a_tilt_batch_counts_an_untraceable_design_as_skipped() {
    use crate::gui::batch::{
        batch_queue::WorkQueue,
        remote_dispatch::LaneClock,
        remote_peer::RemotePeer,
        test_records::{UNTRACEABLE_SUMMARY, store_design_with_index},
        tilt::engine::{LaneShared, LiveProgress, local_sweep, run_local_lane},
    };
    use pleochroma_cut_core::MaterialSelection;
    use pleochroma_vault::model::material_match::RiPresetCandidate;
    use std::sync::atomic::AtomicBool;

    let db = Database::new(Some(":memory:")).expect("database");
    let good = store_design_with_index(&db, "Good", MaterialSelection::none(), Some("1.54"));
    let skipped = store_design_with_index(&db, "Skipped", MaterialSelection::none(), None);
    let db = Mutex::new(db);
    let entries = Mutex::new(BTreeSet::new());
    let candidates = [RiPresetCandidate { name: "Quartz".to_owned(), refractive_index: 1.544 }];
    let ctx = BatchContext { material_candidates: &candidates, ..BatchContext::for_tests(&db, &entries) };
    let queue = WorkQueue::new([good, skipped]);
    let tally = Tally::default();
    let progress = Mutex::new(LiveProgress::default());
    let cancel = AtomicBool::new(false);
    let sweep = local_sweep(1);
    let peer = RemotePeer::new(true);
    let shared = LaneShared {
        ctx: &ctx, queue: &queue, tally: &tally, progress: &progress, cancel: &cancel,
        design_total: 2, local_lane_total: 1, remote_lane_total: 0, sweep: &sweep, fetch: None,
        peer: &peer, clock: LaneClock::real(),
    };
    run_local_lane(&shared, &slint::Weak::default());
    let counts = tally.counts();
    assert_eq!((counts.computed, counts.failed, counts.skipped), (1, 0, 1));
    assert_eq!(counts.completed(), 2);
    let report = DesignReport {
        what: "tilt curves",
        counts,
        design_total: 2,
        details: ctx.skipped.summary(),
        ..DesignReport::default()
    };
    assert!(report.line().ends_with(UNTRACEABLE_SUMMARY));
}
