use super::*;
use crate::{
    gui::batch::{
        catalogue_material::Untraceable,
        design_tally::Counts,
        remote_peer::Shortfall,
        test_records::{design_file_text, flat_curves, store_design_file, store_titled_design_file},
        tilt::scan::scan_missing_tilt_curve_ids,
    },
    harness_support::refuse_next_thread,
    settings::LiveComputeTarget,
};
use pleochroma_cut_core::material::MaterialSelection;
use pleochroma_vault::{
    db::sqlite::{CustomMaterialParams, Database},
    model::frosting::StoredTierFrosting,
};

mod reasons;
mod shared_loop;
mod whole_batch;

/// An in-memory library with `count` designs that name Sapphire at 9 mm, and their ids in the
/// order stored.
pub(in crate::gui::batch::tilt) fn library(count: usize) -> (Mutex<Database>, Vec<i64>) {
    let db = Database::new(Some(":memory:")).expect("in-memory database opens");
    let ids = (0..count).map(|n| store_numbered_design(&db, n)).collect();
    (Mutex::new(db), ids)
}

/// Stores "Design `n`", which names Sapphire at 9 mm.
fn store_numbered_design(db: &Database, n: usize) -> i64 {
    let selection = MaterialSelection {
        name: Some("Sapphire".to_string()),
        ..MaterialSelection::none()
    };
    let text = design_file_text(selection, Some(9.0), None);
    store_titled_design_file(
        db,
        &format!("Design {n}"),
        &format!("design-{n}.psdd"),
        text.into_bytes(),
    )
}

/// What `LaneShared` borrows in a test.
pub(in crate::gui::batch::tilt) struct Parts {
    pub(in crate::gui::batch::tilt) angle: Mutex<BTreeSet<i64>>,
    pub(in crate::gui::batch::tilt) queue: WorkQueue<i64>,
    pub(in crate::gui::batch::tilt) tally: Tally,
    pub(in crate::gui::batch::tilt) progress: Mutex<LiveProgress>,
    pub(in crate::gui::batch::tilt) cancel: AtomicBool,
    pub(in crate::gui::batch::tilt) peer: RemotePeer,
}

impl Parts {
    /// Fresh state with `ids` in the queue; `local_lanes` says that lanes of this computer run
    /// beside the coordinator.
    pub(in crate::gui::batch::tilt) fn of(ids: &[i64], local_lanes: bool) -> Self {
        Self {
            angle: Mutex::new(BTreeSet::new()),
            queue: WorkQueue::new(ids.to_vec()),
            tally: Tally::default(),
            progress: Mutex::new(LiveProgress::default()),
            cancel: AtomicBool::new(false),
            peer: RemotePeer::new(local_lanes),
        }
    }
}

/// The shared state of a batch of `total` designs with one local lane and one dispatcher.
pub(in crate::gui::batch::tilt) fn lanes<'a>(
    ctx: &'a BatchContext<'a>,
    parts: &'a Parts,
    total: u32,
    sweep: &'a LocalSweep<'a>,
    fetch: Option<&'a RemoteFetch<'a>>,
    clock: LaneClock<'a>,
) -> LaneShared<'a> {
    LaneShared {
        ctx,
        queue: &parts.queue,
        tally: &parts.tally,
        progress: &parts.progress,
        cancel: &parts.cancel,
        design_total: total,
        local_lane_total: 1,
        remote_lane_total: 1,
        sweep,
        fetch,
        peer: &parts.peer,
        clock,
    }
}

/// The batch thread works through the queue when its helpers are refused.
#[test]
fn refused_lanes_leave_no_design_of_a_tilt_batch_unclaimed() {
    for (name, plan, local, remote) in [
        (
            "tilt-lane",
            LanePlan::for_target(LiveComputeTarget::LocalOnly, false).expect("the plan has a side"),
            3,
            0,
        ),
        (
            "tilt-dispatcher",
            LanePlan::for_target(LiveComputeTarget::RemoteOnly, true).expect("the plan has a side"),
            0,
            2,
        ),
        (
            "tilt-dispatcher",
            LanePlan::for_target(LiveComputeTarget::Both, true).expect("the plan has a side"),
            1,
            1,
        ),
    ] {
        let (db, _) = library(0);
        let parts = Parts::of(&[101, 102, 103], plan.fallback_to_local);
        let ctx = BatchContext::for_tests(&db, &parts.angle);
        let sweep = |_: &ResolvedDesign, _: &AtomicBool| -> Option<TiltPerformanceCurves> {
            panic!("no design resolves")
        };
        let fetch = |_: &ResolvedDesign,
                     _: &AtomicBool|
         -> Result<TiltPerformanceCurves, FetchEnd> { panic!("no design resolves") };
        let shared = LaneShared {
            local_lane_total: local,
            remote_lane_total: remote,
            ..lanes(&ctx, &parts, 3, &sweep, Some(&fetch), LaneClock::real())
        };
        let fault = refuse_next_thread(name);
        let lost = run_batch_lanes(&shared, plan, &Weak::default());
        assert_eq!(lost, 0, "{name} {local} {remote}");
        assert_eq!(parts.tally.counts().computed, 0);
        assert_eq!(parts.tally.counts().gone, 3, "{name}");
        assert_eq!(parts.tally.counts().failed, 0, "{name}");
        assert!(parts.queue.claim_local().is_none(), "{name}");
        assert!(fault.reached(), "{name}");
    }
}

/// The stored curves of `entry_id`.
fn stored(db: &Mutex<Database>, entry_id: i64) -> Option<TiltPerformanceCurves> {
    db.lock()
        .expect("lock")
        .get_tilt_curves(entry_id)
        .expect("the curves read")
}

/// A batch of three designs of which the first was computed and the second cut off.
fn assert_cut_off(db: &Mutex<Database>, ids: &[i64], parts: &Parts, calls: &AtomicU32) {
    let counts = parts.tally.counts();
    assert_eq!(
        counts,
        Counts {
            computed: 1,
            ..Counts::default()
        }
    );
    assert_eq!(counts.completed(), 1);
    assert_eq!(counts.not_reached(3), 2);
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    assert_eq!(stored(db, ids[0]), Some(flat_curves(2.0)));
    assert_eq!(stored(db, ids[1]), None);
    assert_eq!(parts.queue.claim_local(), Some(ids[2]));
}

/// Cancel after the local lane has resolved the real row, as its shipped sweep starts.
#[test]
fn cancelling_at_the_real_local_sweep_keeps_the_row_unwritten() {
    let (db, ids) = library(1);
    let entry = ids[0];
    let entries = Mutex::new(BTreeSet::new());
    let ctx = BatchContext::for_tests(&db, &entries);
    let cancel = AtomicBool::new(false);
    let sweep = local_sweep(1);
    let cancelled = process_local_entry(&ctx, &|resolved, flag| {
        assert_eq!(resolved.title, "Design 0");
        assert!(!resolved.stone().planes.is_empty(), "the lane resolved the real stone");
        assert!(!flag.swap(true, Ordering::SeqCst), "cancel only after resolution");
        sweep(resolved, flag)
    }, entry, &cancel);
    assert_eq!(cancelled, Outcome::Cancelled);
    assert!(cancel.load(Ordering::SeqCst));
    assert!(stored(&db, entry).is_none());
}

#[test]
fn a_design_cut_off_by_cancel_is_not_counted_as_failed() {
    for late_curves in [false, true] {
        let (db, ids) = library(3);
        let parts = Parts::of(&ids, true);
        let ctx = BatchContext::for_tests(&db, &parts.angle);
        let calls = AtomicU32::new(0);
        let sweep = |_: &ResolvedDesign, cancel: &AtomicBool| -> Option<TiltPerformanceCurves> {
            if calls.fetch_add(1, Ordering::SeqCst) == 0 {
                return Some(flat_curves(2.0));
            }
            cancel.store(true, Ordering::Release);
            late_curves.then(|| flat_curves(3.0))
        };
        let shared = lanes(&ctx, &parts, 3, &sweep, None, LaneClock::real());
        run_local_lane(&shared, &Weak::default());
        assert_cut_off(&db, &ids, &parts, &calls);
    }

    for fallback_to_local in [false, true] {
        let (db, ids) = library(3);
        let parts = Parts::of(&ids, fallback_to_local);
        let ctx = BatchContext::for_tests(&db, &parts.angle);
        let calls = AtomicU32::new(0);
        let sweep = |_: &ResolvedDesign, _: &AtomicBool| -> Option<TiltPerformanceCurves> {
            panic!("no local lane runs here")
        };
        let fetch = |_: &ResolvedDesign,
                     cancel: &AtomicBool|
         -> Result<TiltPerformanceCurves, FetchEnd> {
            if calls.fetch_add(1, Ordering::SeqCst) == 0 {
                return Ok(flat_curves(2.0));
            }
            cancel.store(true, Ordering::Relaxed);
            Err(FetchEnd::Cancelled)
        };
        let shared = lanes(&ctx, &parts, 3, &sweep, Some(&fetch), LaneClock::real());
        run_remote_lane(
            &shared,
            &Weak::default(),
            &fetch,
            parts.queue.may_return(),
        );
        assert_eq!(parts.queue.returns_open(), 0, "{fallback_to_local}");
        assert_cut_off(&db, &ids, &parts, &calls);
    }
}

/// Runs the id `entry` picks in a fresh one-design library through `process_local_entry`.
/// Returns the outcome, the calls of the sweep, the design's stored curves and the sentence about
/// skipped designs.
fn ended(
    entry: impl FnOnce(&Database, i64) -> i64,
    sweep: impl Fn(&Mutex<Database>, i64, &AtomicBool) -> Option<TiltPerformanceCurves> + Sync,
) -> (Outcome, u32, Option<TiltPerformanceCurves>, String) {
    let (db, ids) = library(1);
    let id = ids[0];
    let claimed = entry(&db.lock().expect("lock"), id);
    let angle = Mutex::new(BTreeSet::new());
    let ctx = BatchContext::for_tests(&db, &angle);
    let calls = AtomicU32::new(0);
    let counted = |_: &ResolvedDesign, cancel: &AtomicBool| -> Option<TiltPerformanceCurves> {
        calls.fetch_add(1, Ordering::SeqCst);
        sweep(&db, claimed, cancel)
    };
    let outcome = process_local_entry(&ctx, &counted, claimed, &AtomicBool::new(false));
    (
        outcome,
        calls.load(Ordering::SeqCst),
        stored(&db, id),
        ctx.skipped.summary(),
    )
}

#[test]
fn a_local_design_ends_with_the_outcome_of_its_last_step() {
    let gone = ended(|_, _| 999_999, |_, _, _| Some(flat_curves(2.0)));
    assert_eq!((gone.0, gone.1, gone.2), (Outcome::Gone, 0, None));

    let broken = ended(
        |db, _| store_titled_design_file(db, "Broken", "broken.psdd", b"not a design".to_vec()),
        |_, _, _| Some(flat_curves(2.0)),
    );
    assert_eq!((broken.0, broken.1, broken.2), (Outcome::Skipped, 0, None));
    assert!(broken.3.contains("Broken"), "{}", broken.3);

    let nothing = ended(|_, id| id, |_, _, _| None);
    assert_eq!((nothing.0, nothing.2), (Outcome::Failed, None));

    let cancelled = ended(
        |_, id| id,
        |_, _, cancel| {
            cancel.store(true, Ordering::Relaxed);
            None
        },
    );
    assert_eq!((cancelled.0, cancelled.2), (Outcome::Cancelled, None));

    let computed = ended(|_, id| id, |_, _, _| Some(flat_curves(2.0)));
    assert_eq!(
        (computed.0, computed.2),
        (Outcome::Computed, Some(flat_curves(2.0)))
    );

    let edited = ended(
        |_, id| id,
        |db, id, _| {
            db.lock()
                .expect("lock")
                .set_diagram_frosting(id, &[StoredTierFrosting::whole(1)])
                .expect("the frosting stores");
            Some(flat_curves(2.0))
        },
    );
    assert_eq!((edited.0, edited.2), (Outcome::Stale, None));
}

#[test]
fn a_lane_goes_on_after_a_design_that_panics() {
    let (db, ids) = library(2);
    let parts = Parts::of(&ids, true);
    let ctx = BatchContext::for_tests(&db, &parts.angle);
    let calls = AtomicU32::new(0);
    let sweep = |_: &ResolvedDesign, _: &AtomicBool| -> Option<TiltPerformanceCurves> {
        assert!(calls.fetch_add(1, Ordering::SeqCst) > 0, "boom");
        Some(flat_curves(2.0))
    };
    let shared = lanes(&ctx, &parts, 2, &sweep, None, LaneClock::real());
    run_local_lane(&shared, &Weak::default());
    let counts = parts.tally.counts();
    assert_eq!(
        counts,
        Counts {
            computed: 1,
            failed: 1,
            ..Counts::default()
        }
    );
    assert_eq!(counts.not_reached(2), 0);
    assert_eq!(stored(&db, ids[1]), Some(flat_curves(2.0)));
}

#[test]
fn a_design_without_a_material_ends_by_the_answer_of_the_material_rule() {
    let answered = |chosen: anyhow::Result<CheckedMaterial>| {
        let (db, _) = library(0);
        let angle = Mutex::new(BTreeSet::new());
        let ctx = BatchContext::for_tests(&db, &angle);
        let answer = chosen_or_outcome(&ctx, 7, "Oval 7", chosen);
        (answer, ctx.skipped.holds(7), ctx.failures.summary())
    };

    let moved = answered(Ok(CheckedMaterial::Moved));
    assert!(matches!(moved.0, Err(Outcome::Stale)));
    assert_eq!((moved.1, moved.2.as_str()), (false, ""));

    let cancelled = answered(Ok(CheckedMaterial::Cancelled));
    assert!(matches!(cancelled.0, Err(Outcome::Cancelled)));
    assert_eq!((cancelled.1, cancelled.2.as_str()), (false, ""));

    let untraceable = answered(Ok(CheckedMaterial::Untraceable(Untraceable::NoMaterial)));
    assert!(matches!(untraceable.0, Err(Outcome::Skipped)));
    assert_eq!((untraceable.1, untraceable.2.as_str()), (true, ""));

    let unread = answered(Err(anyhow::anyhow!("disk full")));
    assert!(matches!(unread.0, Err(Outcome::Failed)));
    assert_eq!(
        unread.2,
        " Failed: 1 got no material (first: \"Oval 7\": disk full)."
    );

    let found = answered(Ok(CheckedMaterial::Material {
        material: Box::new(CatalogueMaterial {
            material: GemMaterial::by_name("Quartz").expect("a built-in"),
            name: "Quartz".to_string(),
            source: CatalogueMaterialSource::RefractiveIndex,
            girdle_mm: 0.0,
        }),
        stamp: Some(5),
    }));
    assert!(matches!(
        found.0,
        Ok((ref material, Some(5))) if material.name == "Quartz"
    ));
    assert_eq!((found.1, found.2.as_str()), (false, ""));
}

/// A library file with the design "Design 0", whose curves cannot be stored until `free`.
struct Refusing {
    db: Mutex<Database>,
    id: i64,
    raw: Mutex<rusqlite::Connection>,
    _folder: tempfile::TempDir,
}

impl Refusing {
    fn new() -> Self {
        let folder = tempfile::tempdir().expect("a temporary folder");
        let path = folder.path().join("vault.sqlite");
        let db = Database::new(Some(path.to_str().expect("a UTF-8 path"))).expect("opens");
        let id = store_numbered_design(&db, 0);
        let raw = rusqlite::Connection::open(&path).expect("a second connection opens");
        raw.execute_batch(
            "CREATE TRIGGER no_curves BEFORE INSERT ON diagram_tilt_curves \
             BEGIN SELECT RAISE(ABORT, 'disk full'); END;",
        )
        .expect("the trigger is created");
        Self {
            db: Mutex::new(db),
            id,
            raw: Mutex::new(raw),
            _folder: folder,
        }
    }

    /// Lets the curves be stored.
    fn free(&self) {
        self.raw
            .lock()
            .expect("lock")
            .execute_batch("DROP TRIGGER no_curves;")
            .expect("the trigger is dropped");
    }
}

#[test]
fn a_busy_library_does_not_cost_a_local_sweep() {
    let refusing = Refusing::new();
    let angle = Mutex::new(BTreeSet::new());
    let waits = Mutex::new(Vec::new());
    let wait = |delay: Duration, _: &AtomicBool| {
        waits.lock().expect("lock").push(delay);
        refusing.free();
        false
    };
    let ctx = BatchContext {
        retry_wait: &wait,
        ..BatchContext::for_tests(&refusing.db, &angle)
    };
    let calls = AtomicU32::new(0);
    let sweep = |_: &ResolvedDesign, _: &AtomicBool| -> Option<TiltPerformanceCurves> {
        calls.fetch_add(1, Ordering::SeqCst);
        Some(flat_curves(2.0))
    };
    let cancel = AtomicBool::new(false);
    let outcome = process_local_entry(&ctx, &sweep, refusing.id, &cancel);
    assert_eq!(outcome, Outcome::Computed);
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert_eq!(*waits.lock().expect("lock"), [Duration::from_millis(250)]);
    assert_eq!(stored(&refusing.db, refusing.id), Some(flat_curves(2.0)));
    assert_eq!(ctx.failures.summary(), "");

    // A Cancel during the wait.
    let refusing = Refusing::new();
    let ctx = BatchContext {
        retry_wait: &|_, _| true,
        ..BatchContext::for_tests(&refusing.db, &angle)
    };
    calls.store(0, Ordering::SeqCst);
    let outcome = process_local_entry(&ctx, &sweep, refusing.id, &cancel);
    assert_eq!(outcome, Outcome::Failed);
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert_eq!(stored(&refusing.db, refusing.id), None);
    let sentence = ctx.failures.summary();
    assert!(sentence.contains("disk full"), "{sentence}");
}

#[test]
fn a_busy_library_costs_no_second_request() {
    let refusing = Refusing::new();
    let angle = Mutex::new(BTreeSet::new());
    let waits = Mutex::new(Vec::new());
    let wait = |delay: Duration, _: &AtomicBool| {
        waits.lock().expect("lock").push(delay);
        refusing.free();
        false
    };
    let ctx = BatchContext {
        retry_wait: &wait,
        ..BatchContext::for_tests(&refusing.db, &angle)
    };
    let calls = AtomicU32::new(0);
    let fetch =
        |_: &ResolvedDesign, _: &AtomicBool| -> Result<TiltPerformanceCurves, FetchEnd> {
            calls.fetch_add(1, Ordering::SeqCst);
            Ok(flat_curves(2.0))
        };
    let cancel = AtomicBool::new(false);
    let step = process_remote_entry(&ctx, &fetch, refusing.id, &cancel, |_| {});
    assert_eq!(step, RemoteStep::Answered(Outcome::Computed));
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert_eq!(*waits.lock().expect("lock"), [Duration::from_millis(250)]);

    let refusing = Refusing::new();
    let ctx = BatchContext {
        retry_wait: &|_, _| true,
        ..BatchContext::for_tests(&refusing.db, &angle)
    };
    calls.store(0, Ordering::SeqCst);
    let step = process_remote_entry(&ctx, &fetch, refusing.id, &cancel, |_| {});
    assert_eq!(step, RemoteStep::Answered(Outcome::Failed));
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    let sentence = ctx.failures.summary();
    assert!(
        sentence.starts_with(" Failed: 1 could not be saved (first: \"Design 0\": "),
        "{sentence}"
    );
    assert!(sentence.contains("disk full"), "{sentence}");
}

#[test]
fn the_shipped_wait_ends_with_a_cancel() {
    assert!(storage_wait(
        Duration::from_secs(3600),
        &AtomicBool::new(true)
    ));
    assert!(!storage_wait(Duration::ZERO, &AtomicBool::new(false)));
}

/// Stores the custom material "My Garnet" with the default crystal axis `axis` (tilt and
/// azimuth).
fn save_garnet(db: &Mutex<Database>, axis: Option<(f32, f32)>) {
    db.lock()
        .expect("lock")
        .save_custom_material(&CustomMaterialParams {
            name: "My Garnet",
            refractive_index: 1.75,
            dispersion: 0.02,
            birefringence: 0.0,
            absorption_rgb: [0.0; 3],
            crystal_system: None,
            optical_character: None,
            biaxial_delta_beta_alpha: None,
            per_axis_dispersion_json: None,
            specific_gravity: None,
            color_recipe_json: None,
            dispersion_model_json: None,
            absorption_bands_json: None,
            c_axis_tilt_deg: axis.map(|(tilt, _)| tilt),
            c_axis_azimuth_deg: axis.map(|(_, azimuth)| azimuth),
            c_axis_second_azimuth_deg: None,
            inclusion_families_json: None,
            structure_json: None,
            gem_data_json: None,
        })
        .expect("the material saves");
}

#[test]
fn curves_swept_with_a_replaced_axis_are_refused_and_the_design_stays_listed() {
    for (replaced, expected) in [(true, Outcome::Stale), (false, Outcome::Computed)] {
        let db = Mutex::new(Database::new(Some(":memory:")).expect("in-memory database opens"));
        save_garnet(&db, None);
        let selection = MaterialSelection {
            name: Some("My Garnet".to_string()),
            ..MaterialSelection::none()
        };
        let text = design_file_text(selection, Some(9.0), None);
        let id = store_design_file(
            &db.lock().expect("lock"),
            "garnet.psdd",
            text.into_bytes(),
        );
        let materials = StoredMaterials::read(&db).expect("the materials read");
        if replaced {
            save_garnet(&db, Some((30.0, 120.0)));
        }
        let angle = Mutex::new(BTreeSet::new());
        let ctx = BatchContext {
            materials: &materials,
            ..BatchContext::for_tests(&db, &angle)
        };
        let sweep = |_: &ResolvedDesign, _: &AtomicBool| Some(flat_curves(2.0));
        let outcome = process_local_entry(&ctx, &sweep, id, &AtomicBool::new(false));
        assert_eq!(outcome, expected, "{replaced}");
        assert_eq!(stored(&db, id), (!replaced).then(|| flat_curves(2.0)));
        let listed = scan_missing_tilt_curve_ids(&db.lock().expect("lock")).expect("the scan");
        assert_eq!(listed, if replaced { vec![id] } else { Vec::new() });
    }
}
