//! A library design with a frosted tier is swept frosted.
//!
//! The batch resolves its frosted planes (as the preview batch does), the local sweep sees the
//! finishes they make, and the curves differ from the same stone swept polished.

use super::{
    BatchContext, LaneShared, LiveProgress, ResolvedDesign, local_sweep, resolve_design,
    run_local_lane, sweep::compute_tilt_curves_locally,
};
use crate::{
    bridge::preview_render::ri_candidates,
    gui::{
        batch::{
            batch_queue::WorkQueue,
            design_tally::{Outcome, Tally},
            remote_dispatch::LaneClock,
            remote_peer::RemotePeer,
            test_records::{design_file_text, store_design_file, store_titled_design_file},
        },
        editor::{GeometryFidelity, resolve_catalogue_planes},
        library::local::test_gem::{SYNTHETIC_GEM_TIERS, encode_gem},
    },
};
use pleochroma::{color::metrics::FinishedStone, optics::raytracer::FacetFinish};
use pleochroma_cut_core::material::MaterialSelection;
use pleochroma_vault::{
    db::sqlite::Database,
    model::{frosting::StoredTierFrosting, material_match::RiPresetCandidate},
};
use std::{
    collections::BTreeSet,
    sync::{Mutex, atomic::AtomicBool},
};

/// A database with the synthetic `.gem` design, its crown (tier 2, eight facets) frosted when
/// `frosted`, and the entry id.
fn library_with_synthetic_gem(frosted: bool) -> (Mutex<Database>, i64) {
    let db = Database::new(Some(":memory:")).expect("in-memory database opens");
    let entry_id = store_design_file(
        &db,
        "Synthetic.GEM",
        encode_gem(SYNTHETIC_GEM_TIERS, 96, "Synthetic"),
    );
    if frosted {
        db.set_diagram_frosting(entry_id, &[StoredTierFrosting::whole(2)])
            .expect("the frosting stores");
    }
    (Mutex::new(db), entry_id)
}

/// Resolves `entry_id` the way the tilt batch does.
fn resolve(db: &Mutex<Database>, entry_id: i64) -> ResolvedDesign {
    let candidates = [RiPresetCandidate {
        name: "Quartz".to_string(),
        refractive_index: 1.545,
    }];
    let angle_table_entries = Mutex::new(BTreeSet::new());
    let ctx = BatchContext {
        material_candidates: &candidates,
        ..BatchContext::for_tests(db, &angle_table_entries)
    };
    resolve_design(&ctx, entry_id, &AtomicBool::new(false)).expect("the design resolves")
}

/// The tilt engine takes the cancel flag to the pick: a raised one gives no design, no
/// sentence and no stored material.
#[test]
fn a_cancelled_choice_leaves_no_tilt_curves() {
    let db = Database::new(Some(":memory:")).expect("in-memory database opens");
    let text = design_file_text(MaterialSelection::none(), None, None);
    let entry_id = store_design_file(&db, "unnamed.psdd", text.into_bytes());
    let db = Mutex::new(db);
    let candidates = ri_candidates();
    let angle_table_entries = Mutex::new(BTreeSet::new());
    let ctx = BatchContext {
        material_candidates: &candidates,
        ..BatchContext::for_tests(&db, &angle_table_entries)
    };
    assert!(matches!(
        resolve_design(&ctx, entry_id, &AtomicBool::new(true)),
        Err(Outcome::Cancelled)
    ));
    assert_eq!(ctx.failures.summary(), "");
    assert_eq!(
        db.lock()
            .expect("the database lock is not poisoned")
            .get_preview_material(entry_id)
            .expect("the material reads"),
        None
    );
    assert_eq!(resolve(&db, entry_id).material_name, "Quartz");
}

/// A design whose stone cannot be rebuilt is skipped, not failed, and the summary names it.
#[test]
fn a_design_that_cannot_be_rebuilt_is_skipped_and_named() {
    let db = Database::new(Some(":memory:")).expect("in-memory database opens");
    let selection = MaterialSelection {
        name: Some("Sapphire".to_string()),
        ..MaterialSelection::none()
    };
    let text = design_file_text(selection, Some(9.0), None);
    let good = store_titled_design_file(&db, "Good", "good.psdd", text.into_bytes());
    let broken =
        store_titled_design_file(&db, "Broken", "broken.asc", b"not a schedule".to_vec());
    let full = db
        .get_diagram_full(broken)
        .expect("the record reads")
        .expect("the record exists");
    let planes = resolve_catalogue_planes(&full);
    let GeometryFidelity::Approximate(reason) = planes.fidelity() else {
        panic!("the broken design has no exact geometry");
    };
    let db = Mutex::new(db);
    let angle_table_entries = Mutex::new(BTreeSet::new());
    let ctx = BatchContext::for_tests(&db, &angle_table_entries);
    let queue = WorkQueue::new([good, broken]);
    let tally = Tally::default();
    let progress = Mutex::new(LiveProgress::default());
    let cancel = AtomicBool::new(false);
    let sweep = local_sweep(1);
    let peer = RemotePeer::new(true);
    let shared = LaneShared {
        ctx: &ctx,
        queue: &queue,
        tally: &tally,
        progress: &progress,
        cancel: &cancel,
        design_total: 2,
        local_lane_total: 1,
        remote_lane_total: 0,
        sweep: &sweep,
        fetch: None,
        peer: &peer,
        clock: LaneClock::real(),
    };

    run_local_lane(&shared, &slint::Weak::default());

    let counts = tally.counts();
    assert_eq!((counts.computed, counts.failed, counts.skipped), (1, 0, 1));
    assert_eq!(counts.completed(), 2);
    assert_eq!(
        ctx.skipped.summary(),
        format!(
            " Skipped 1 design: 1 whose stone cannot be rebuilt exactly (first: \"Broken\": {}).",
            reason.trim_end_matches('.')
        )
    );
}

/// The stored frosting of a library design becomes the frosted planes of its resolved stone,
/// and those planes become frosted facet finishes; a polished design resolves none.
#[test]
fn a_frosted_library_design_resolves_frosted_finishes_and_a_polished_one_none() {
    let (db, entry_id) = library_with_synthetic_gem(true);
    let resolved = resolve(&db, entry_id);
    assert!(!resolved.frosted.is_empty(), "the crown is frosted");
    assert!(
        resolved.frosted.len() < resolved.planes.len(),
        "only the frosted tier's planes"
    );
    let finishes = resolved.finishes();
    assert_eq!(finishes.len(), resolved.planes.len());
    assert_eq!(
        finishes
            .iter()
            .filter(|finish| **finish == FacetFinish::Frosted)
            .count(),
        resolved.frosted.len()
    );

    let (db, polished_id) = library_with_synthetic_gem(false);
    let polished = resolve(&db, polished_id);
    assert_eq!(polished.frosted, [] as [u32; 0]);
    assert!(
        polished.finishes().is_empty(),
        "no frosting is the empty finish list of the polished sweep"
    );
}

/// The batch's local sweep of a frosted design differs from the polished sweep of the same
/// stone, in every axis; this is what makes the `frosting=` part of the stored fingerprint a
/// true dependency of the curves.
#[test]
fn the_local_sweep_of_a_frosted_design_differs_from_its_polished_sweep() {
    let (db, entry_id) = library_with_synthetic_gem(true);
    let resolved = resolve(&db, entry_id);
    let cancel = AtomicBool::new(false);
    let finishes = resolved.finishes();

    let polished = compute_tilt_curves_locally(
        FinishedStone::polished(resolved.stone()),
        &resolved.material,
        &cancel,
    )
    .expect("the polished sweep completes");
    let frosted = compute_tilt_curves_locally(
        FinishedStone::new(resolved.stone(), &finishes),
        &resolved.material,
        &cancel,
    )
    .expect("the frosted sweep completes");

    for (axis, (p, f)) in polished.axes.iter().zip(&frosted.axes).enumerate() {
        assert!(
            p.brilliance_pct != f.brilliance_pct
                || p.extinction_pct != f.extinction_pct
                || p.windowing_pct != f.windowing_pct,
            "axis {axis}: the frosted curves equal the polished ones"
        );
    }
}
