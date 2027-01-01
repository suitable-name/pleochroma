//! One run plans with one revision of the library: its rows are replaced and another writer
//! changes them while it runs.
//!
//! The rough is a 10 x 6 x 8 mm block whose Crystal Axis points up, under a Required "Table
//! Across" rule, so a stone's table height must fit the 6 mm side. The designs are boxes of
//! width 2 and length 3 model units and a height `h`: under the rule the scale is `6 / h` mm per
//! unit, so `h = 2` gives a 6 mm wide stone of `12 * 3^3 = 324` cubic mm (6.48 ct at specific
//! gravity 4), and `h = 3` gives 4 mm, under the 5 mm minimum width.

use super::{
    super::{IdSource, tracker::stepping_clock},
    *,
};
use crate::gui::{library::search::FilterSnapshot, rough_plan::saved::convert::CandidateSource};
use pleochroma_cut_core::{
    CrystalOrientation, OrientationRule, OrientationRuleKind, RuleStrength,
    rough_plan::{
        Axis, BoxFace, PlacedStone, PlanSettings, RoughBase, RoughCut, RoughModel,
        fit::StonePose,
        orientation::{PlanSettingsOverrides, RuleChoice, RuleSetting},
    },
};
use pleochroma_vault::{
    db::sqlite::CustomMaterialParams,
    model::{
        entry::FacetingDiagramEntry, filter::RangeFilter, solid_extents::SolidExtentsSource,
        solid_hull::SolidHull,
    },
};
use slint::Weak;
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU64, Ordering},
};

const CARAT: f64 = 6.48;

fn extents(height: f64) -> SolidExtents {
    SolidExtents {
        width_caliper: 2.0,
        length_caliper: 3.0,
        width_axis: 2.0,
        length_axis: 3.0,
        height,
        volume: 6.0 * height,
    }
}

/// Writes design `id`'s cache row: the box of height `height`, its hull moved by `shift`.
pub(super) fn cache(db: &Mutex<Database>, id: i64, height: f64, shift: [f64; 3]) {
    let mut vertices = Vec::new();
    for sx in [-1.0, 1.0] {
        for sy in [-0.5_f64, 0.5] {
            for sz in [-1.5, 1.5] {
                let vertex = [sx + shift[0], sy.mul_add(height, shift[1]), sz + shift[2]];
                // f32 is the hull storage precision; these are small binary fractions.
                vertices.push(vertex.map(pleochroma::cast::f64_to_f32));
            }
        }
    }
    db.lock()
        .expect("the vault")
        .save_solid_extents_and_hull(
            id,
            Some(extents(height)),
            SolidExtentsSource::DesignFile,
            Some(&SolidHull { vertices }),
            1,
        )
        .expect("the row is saved");
}

pub(super) fn library(titles: &[&str]) -> (Mutex<Database>, Vec<i64>) {
    library_at(":memory:", titles)
}

fn library_at(path: &str, titles: &[&str]) -> (Mutex<Database>, Vec<i64>) {
    let db = Database::new(Some(path)).expect("a vault");
    let ids = titles
        .iter()
        .map(|title| {
            db.save_diagram_entry(
                &FacetingDiagramEntry {
                    title: (*title).to_string(),
                    url: format!("local://{title}.asc"),
                    design_id: String::new(),
                },
                "local-import",
            )
            .expect("entry saved")
        })
        .collect();
    (Mutex::new(db), ids)
}

pub(super) fn job(locked_rule: bool, max_stones: u8, locked: Vec<PlacedStone>) -> PlanJob {
    let mut model = RoughModel::new(
        RoughBase::Block {
            x_mm: 10.0,
            y_mm: 6.0,
            z_mm: 8.0,
        },
        Vec::new(),
    );
    model.orientation = Some(CrystalOrientation::from_angles(0.0, 0.0, None));
    let choice = if locked_rule {
        RuleChoice::Set(OrientationRule {
            kind: OrientationRuleKind::TableAcross,
            tolerance_deg: 2.0,
            strength: RuleStrength::Required,
        })
    } else {
        RuleChoice::Ignore
    };
    PlanJob {
        source_frame: None,
        ids: IdSource::Library,
        job: pleochroma_cut_core::rough_plan::job::PlanJob {
            ids: Vec::new(),
            model,
            settings: PlanSettings {
                max_designs: 1,
                max_stones,
                kerf_mm: 0.0,
                allowance_mm: 0.0,
                skin_mm: 0.0,
                min_width_mm: 5.0,
                specific_gravity: 4.0,
            },
            material_name: "Sapphire".to_string(),
            overrides: PlanSettingsOverrides {
                plan: RuleSetting {
                    choice,
                    ..RuleSetting::default()
                },
                ..PlanSettingsOverrides::default()
            },
            locked,
        },
        weighed_ct: None,
        candidate_source: CandidateSource::from_use_filter(false),
        time_limit_secs: 0,
    }
}

fn run(db: &Mutex<Database>, job: &PlanJob, reached: &mut dyn FnMut(ReadPoint)) -> Box<ShownPlan> {
    let reporter = Reporter::new(Weak::default(), Arc::new(AtomicBool::new(false)));
    let watch = Watch {
        reached,
        clock: &Instant::now,
    };
    match run_plan_observed(db, job, &reporter, watch) {
        PlanOutcome::Done(finished) => finished,
        PlanOutcome::Cancelled => panic!("the run was not cancelled"),
        PlanOutcome::Failed(message) => panic!("the run failed: {message}"),
    }
}

/// The design of every planned stone, without repeats.
fn planned_ids(layouts: &[RoughLayout]) -> BTreeSet<i64> {
    layouts
        .iter()
        .flat_map(|layout| layout.stones.iter().map(|stone| stone.entry_id))
        .collect()
}

/// Weight, design and the locked orientation of the best layout.
fn assert_one_upright_stone(finished: &ShownPlan, id: i64) {
    let layouts = &finished.layouts;
    assert_eq!(planned_ids(layouts), BTreeSet::from([id]));
    let best = &layouts[0];
    assert!((best.total_carat - CARAT).abs() < 1e-2, "{best:?}");
    let stone = &best.stones[0];
    assert_eq!(stone.table_axis, Axis::Y);
    // Within the rule's 2 degrees of the rough's y axis.
    assert!(stone.pose.axes[1][1].abs() > 0.999, "{stone:?}");
}

/// Fails when a run keeps a replaced row's old height (the first design stays
/// planned), drops the orientation rule (the then-taller first design wins in another
/// orientation), or lets a write made after the gathering into the result.
#[test]
fn a_run_plans_with_one_revision_and_keeps_the_locked_orientation() {
    let (db, ids) = library(&["first", "second"]);
    let [first, second] = ids[..] else {
        panic!("two designs")
    };
    cache(&db, first, 2.0, [0.0; 3]);
    cache(&db, second, 3.0, [0.0; 3]);
    let upright = job(true, 1, Vec::new());
    assert_one_upright_stone(&run(&db, &upright, &mut |_| {}), first);
    // The unchanged input gives the same plan again.
    assert_one_upright_stone(&run(&db, &upright, &mut |_| {}), first);

    // One height of each design changes: only the second design is feasible now.
    cache(&db, first, 3.0, [0.0; 3]);
    cache(&db, second, 2.0, [0.0; 3]);
    let replaced = run(&db, &upright, &mut |_| {});
    assert_one_upright_stone(&replaced, second);

    // A pure translation of the replacement changes neither weight nor placement.
    cache(&db, second, 2.0, [64.0, -32.0, 16.0]);
    let moved = run(&db, &upright, &mut |_| {});
    assert_one_upright_stone(&moved, second);
    let centre = |finished: &ShownPlan| finished.layouts[0].stones[0].pose.center_mm;
    for (moved, kept) in centre(&moved).into_iter().zip(centre(&replaced)) {
        assert!((moved - kept).abs() < 1e-3, "{moved} against {kept}");
    }

    // Without the rule the other design would be planned.
    let free = run(&db, &job(false, 1, Vec::new()), &mut |_| {});
    assert_eq!(free.layouts[0].stones[0].entry_id, first);

    // Another writer replaces and excludes the design after the run gathered it.
    let during = run(&db, &upright, &mut |point| {
        if point == ReadPoint::Gathered {
            cache(&db, second, 3.0, [0.0; 3]);
            db.lock()
                .expect("the vault")
                .set_planner_excluded(second, true)
                .expect("excluded");
        }
    });
    assert_one_upright_stone(&during, second);
    assert_eq!(during.shapes[&second], design_shape(&extents(2.0)));
    // The newer write is kept, and the next run plans with it.
    {
        let guard = db.lock().expect("the vault");
        let row = guard.solid_extents_for(&[second]).expect("read");
        let excluded = guard.planner_excluded_ids().expect("read");
        drop(guard);
        assert_eq!(row[&second].extents, Some(extents(3.0)));
        assert!(excluded.contains(&second));
    }
    assert_eq!(
        planned_ids(&run(&db, &upright, &mut |_| {}).layouts),
        BTreeSet::new()
    );
}

const HOST: &str = "Host stone";

fn save_host(db: &Mutex<Database>) {
    db.lock()
        .expect("the vault")
        .save_custom_material(&CustomMaterialParams {
            name: HOST,
            refractive_index: 1.76,
            dispersion: 0.018,
            birefringence: 0.008,
            absorption_rgb: [0.0; 3],
            crystal_system: None,
            optical_character: None,
            biaxial_delta_beta_alpha: None,
            per_axis_dispersion_json: None,
            specific_gravity: Some(4.0),
            color_recipe_json: None,
            dispersion_model_json: None,
            absorption_bands_json: None,
            c_axis_tilt_deg: None,
            c_axis_azimuth_deg: None,
            c_axis_second_azimuth_deg: None,
            inclusion_families_json: None,
            structure_json: None,
            gem_data_json: None,
        })
        .expect("the material is saved");
}

/// The message a run refuses with.
fn refusal(db: &Mutex<Database>, job: &PlanJob) -> String {
    let reporter = Reporter::new(Weak::default(), Arc::new(AtomicBool::new(false)));
    match run_plan(db, job, &reporter) {
        PlanOutcome::Failed(message) => message,
        PlanOutcome::Done(finished) => panic!(
            "the run planned {:?} instead of refusing",
            planned_ids(&finished.layouts)
        ),
        PlanOutcome::Cancelled => panic!("the run was cancelled"),
    }
}

/// A plan whose tag or host material is gone, or cannot be looked up, is
/// refused; fails when the tag filter then plans the whole library, or the rough's rule is
/// applied with another material or dropped.
#[test]
fn a_missing_tag_or_host_material_refuses_the_plan_instead_of_widening_it() {
    let folder = tempfile::tempdir().expect("a folder");
    let path = folder.path().join("vault.sqlite");
    let (db, ids) = library_at(path.to_str().expect("a UTF-8 path"), &["inside", "outside"]);
    let [inside, outside] = ids[..] else {
        panic!("two designs")
    };
    cache(&db, inside, 2.0, [0.0; 3]);
    cache(&db, outside, 2.1, [0.0; 3]);
    save_host(&db);
    let add_tag = || {
        db.lock()
            .expect("the vault")
            .add_tag_to_entry(inside, "keep")
            .expect("tagged")
    };
    let tag = add_tag();
    let mut tagged = job(true, 1, Vec::new());
    tagged.job.material_name = HOST.to_string();
    tagged.ids = IdSource::Filter(Box::new(FilterSnapshot {
        search: String::new(),
        clean_shape: "All".to_string(),
        clean_gear: "All".to_string(),
        range: RangeFilter::default(),
        local_only: false,
        tag_filter_name: Some("keep".to_string()),
        id_filter: None,
    }));
    let eligible = |job: &PlanJob| job.ids.resolve(&db).map(|candidates| candidates.ids);
    let planned = |job: &PlanJob| planned_ids(&run(&db, job, &mut |_| {}).layouts);
    assert_eq!(eligible(&tagged), Ok(vec![inside]));
    assert_eq!(planned(&tagged), BTreeSet::from([inside]));

    db.lock()
        .expect("the vault")
        .delete_tag(tag.id)
        .expect("deleted");
    assert!(eligible(&tagged).is_err());
    let message = refusal(&db, &tagged);
    assert!(message.contains("\"keep\" no longer exists"), "{message}");
    add_tag();
    assert_eq!(eligible(&tagged), Ok(vec![inside]));

    db.lock()
        .expect("the vault")
        .delete_custom_material(HOST)
        .expect("deleted");
    let message = refusal(&db, &tagged);
    assert!(
        message.contains("\"Host stone\" could not be read"),
        "{message}"
    );
    save_host(&db);
    assert_eq!(planned(&tagged), BTreeSet::from([inside]));

    // A lookup that fails, not one that finds nothing.
    let other = rusqlite::Connection::open(&path).expect("a second connection");
    pleochroma_vault::db::sqlite::register_sql_functions(&other).expect("the functions");
    let rename = |from: &str, to: &str| {
        other
            .execute_batch(&format!("ALTER TABLE {from} RENAME TO {to}"))
            .expect("renamed");
    };
    rename("tags", "tags_away");
    assert!(eligible(&tagged).is_err());
    let message = refusal(&db, &tagged);
    assert!(message.contains("filtered set"), "{message}");
    rename("tags_away", "tags");
    rename("custom_gem_materials", "materials_away");
    let message = refusal(&db, &tagged);
    assert!(
        message.contains("\"Host stone\" could not be read"),
        "{message}"
    );
    rename("materials_away", "custom_gem_materials");

    // Everything restored: the same eligible designs, with the excluded one still outside.
    assert_eq!(eligible(&tagged), Ok(vec![inside]));
    assert_eq!(planned(&tagged), BTreeSet::from([inside]));
    tagged.ids = IdSource::Library;
    assert_eq!(eligible(&tagged), Ok(vec![inside, outside]));
}

/// A design that is locked and planned keeps the shape the search used; fails
/// when the row read for the lock, before the gathering, overrides the gathered one.
#[test]
fn a_locked_design_is_recorded_with_the_shape_the_search_planned_with() {
    let (db, ids) = library(&["locked"]);
    let id = ids[0];
    cache(&db, id, 2.0, [0.0; 3]);
    let locked = job(true, 2, vec![locked_stone(id)]);
    let finished = run(&db, &locked, &mut |point| {
        if point == ReadPoint::LockedRead {
            cache(&db, id, 2.2, [0.0; 3]);
        }
    });
    assert_eq!(
        finished.layouts[0].stones.len(),
        2,
        "one stone beside the locked one: {}",
        finished.summary
    );
    assert_eq!(finished.shapes[&id], design_shape(&extents(2.2)));
}

/// The core's count of unusable designs reaches the list.
#[test]
fn a_finished_plan_carries_its_count_of_skipped_designs() {
    let (db, ids) = library(&["good", "table"]);
    cache(&db, ids[0], 2.0, [0.0; 3]);
    db.lock()
        .expect("the vault")
        .save_solid_extents_and_hull(
            ids[1],
            Some(extents(2.0)),
            SolidExtentsSource::AngleTable,
            None,
            1,
        )
        .expect("the row is saved");

    let finished = run(&db, &job(true, 1, Vec::new()), &mut |_| {});

    assert_eq!(finished.skipped, 1);
    assert_eq!(
        planned_ids(&finished.layouts),
        BTreeSet::from([ids[0]])
    );
}

/// A stone of design `entry_id` locked at one end of the block of [`job`].
fn locked_stone(entry_id: i64) -> PlacedStone {
    PlacedStone {
        entry_id,
        piece_origin_mm: [0.0; 3],
        piece_size_mm: [1.5, 6.0, 8.0],
        stone_size_mm: [1.0; 3],
        table_axis: Axis::Y,
        carat: 0.02,
        volume_mm3: 1.0,
        pose: StonePose {
            center_mm: [0.75, 3.0, 4.0],
            axes: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            mm_per_unit: 3.0,
        },
    }
}

/// The job of a 20 x 6 x 8 mm block with a sphere of 1 mm near its far end. The rough has a
/// mesh, so its plan obeys the time limit, and 17 mm of it are clear for a stone.
pub(super) fn job_with_an_inclusion(limit_secs: u32) -> PlanJob {
    use pleochroma_cut_core::rough_plan::{PrimitivePose, PrimitiveShape, primitive_mesh};
    let mut job = job(false, 2, Vec::new());
    job.job.model.base = RoughBase::Block {
        x_mm: 20.0,
        y_mm: 6.0,
        z_mm: 8.0,
    };
    let sphere = primitive_mesh(
        PrimitiveShape::Sphere { radius_mm: 0.5 },
        PrimitivePose::at([18.0, 3.0, 4.0]),
    )
    .expect("a sphere");
    job.job.model = job
        .job
        .model
        .with_inclusions_added(&[sphere], 0.0)
        .expect("the sphere is inside the block");
    job.time_limit_secs = limit_secs;
    job
}

/// A plan of a rough with a mesh that reaches its limit after the six cut orders lists the
/// layouts found so far, marked as stopped.
#[test]
fn a_plan_stopped_by_the_limit_keeps_the_layouts_it_found() {
    let (db, ids) = library(&["first"]);
    cache(&db, ids[0], 2.0, [0.0; 3]);
    let job = job_with_an_inclusion(120);
    let reporter = Reporter::new(Weak::default(), Arc::new(AtomicBool::new(false)));
    let clock = limit_after_found(&reporter);
    let watch = Watch {
        reached: &mut |_| {},
        clock: &clock,
    };
    let outcome = run_plan_observed(&db, &job, &reporter, watch);
    let finished = match outcome {
        PlanOutcome::Done(finished) => finished,
        PlanOutcome::Failed(message) => panic!("the run failed: {message}"),
        PlanOutcome::Cancelled => panic!("cancelled"),
    };
    assert!(
        !finished.layouts.is_empty(),
        "the six cut orders must find a stone in the clear part of the fixture"
    );
    assert_eq!(
        planned_ids(&finished.layouts),
        BTreeSet::from([ids[0]])
    );
    assert!(finished.stopped_at_limit.is_some());
    assert!(
        finished
            .summary
            .ends_with(&crate::plan_limit::stop_note(120)),
        "{}",
        finished.summary
    );
    assert!(reporter.best_text().contains(" so far"));
}

/// The outcome of `job` with a tracker that reads `clock`; `cancel` is the flag of its
/// reporter.
fn outcome_at(
    db: &Mutex<Database>,
    job: &PlanJob,
    cancel: &Arc<AtomicBool>,
    clock: &(dyn Fn() -> Instant + Sync),
) -> PlanOutcome {
    let reporter = Reporter::new(Weak::default(), Arc::clone(cancel));
    let watch = Watch {
        reached: &mut |_| {},
        clock,
    };
    run_plan_observed(db, job, &reporter, watch)
}

/// The other ends of a plan with a limit: nothing found yet, a cancel after the limit, and a
/// rough the limit does not concern.
#[test]
fn a_limit_that_passes_before_any_layout_says_so_and_a_cancel_wins() {
    let (db, ids) = library(&["first"]);
    cache(&db, ids[0], 2.0, [0.0; 3]);

    let cancel = Arc::new(AtomicBool::new(false));
    let outcome = outcome_at(&db, &job_with_an_inclusion(120), &cancel, &stepping_clock(200));
    assert!(matches!(
        outcome,
        PlanOutcome::Failed(message) if message == crate::plan_limit::nothing_found_message(120)
    ));

    let cancel = Arc::new(AtomicBool::new(false));
    let steps = stepping_clock(200);
    let reads = AtomicU64::new(0);
    let flag = Arc::clone(&cancel);
    let clock = move || {
        if reads.fetch_add(1, Ordering::Relaxed) == 1 {
            flag.store(true, Ordering::Relaxed);
        }
        steps()
    };
    let outcome = outcome_at(&db, &job_with_an_inclusion(120), &cancel, &clock);
    assert!(matches!(outcome, PlanOutcome::Cancelled));

    let mut plain = job(false, 1, Vec::new());
    plain.time_limit_secs = 120;
    let cancel = Arc::new(AtomicBool::new(false));
    let outcome = outcome_at(&db, &plain, &cancel, &stepping_clock(200));
    let PlanOutcome::Done(finished) = outcome else {
        panic!("a rough without a mesh has no limit");
    };
    assert!(finished.stopped_at_limit.is_none());
    assert_eq!(finished.layouts[0].stones[0].entry_id, ids[0]);
    assert!(!finished.summary.contains("Stopped at the time limit"));
}

/// A plan around a locked stone that reaches its limit before a layout exists, and the locked
/// design's id.
fn stopped_beside_a_lock() -> (Box<ShownPlan>, i64) {
    let (db, ids) = library(&["locked"]);
    cache(&db, ids[0], 2.0, [0.0; 3]);
    // The locked piece is left out of the rough, which gives it a mesh: the limit is armed.
    let mut job = job(true, 2, vec![locked_stone(ids[0])]);
    job.time_limit_secs = 120;
    let cancel = Arc::new(AtomicBool::new(false));
    let PlanOutcome::Done(finished) = outcome_at(&db, &job, &cancel, &stepping_clock(200)) else {
        panic!("the plan keeps the locked stone");
    };
    (finished, ids[0])
}

#[test]
fn a_plan_with_a_locked_stone_names_the_limit_that_stopped_it() {
    let (finished, id) = stopped_beside_a_lock();
    assert_eq!(finished.layouts.len(), 1);
    assert_eq!(finished.layouts[0].stones, vec![locked_stone(id)]);
    assert!(finished.stopped_at_limit.is_some());
    assert_eq!(
        finished.summary,
        format!(
            "The layout keeps the locked stones: the time limit came before another stone was \
             found. {}",
            crate::plan_limit::stop_note(120)
        )
    );
    assert!(finished.shapes.contains_key(&id));
    assert!(finished.titles.contains_key(&id));
}

#[test]
fn a_run_beside_locked_stones_reads_as_whole_sentences() {
    let (finished, _) = stopped_beside_a_lock();
    let facts_line = search_summary(&SearchFacts {
        run: &JobRun {
            locked_only: Some(LockedOnly::StoppedAtLimit),
            stopped: true,
            designs: 1,
            ..JobRun::default()
        },
        selected: 1,
        elapsed_secs: 0.0,
        note: "",
        stop_note: Some(&crate::plan_limit::stop_note(120)),
    });
    assert_eq!(finished.summary, facts_line);
    assert!(!finished.summary.contains(".."));
}

/// The other reasons for a plan that only keeps the locked stones reach the desktop's line,
/// with the note and the skipped count of the run.
#[test]
fn a_plan_that_only_keeps_the_locked_stones_tells_the_cutter_why() {
    let check = |max_stones: u8,
                 max_designs: u8,
                 height: Option<f64>,
                 excluded: bool,
                 expected: &str,
                 skipped: usize| {
        let (db, ids) = library(&["locked", "a", "b"]);
        cache(&db, ids[0], 2.0, [0.0; 3]);
        for &id in &ids[1..] {
            if let Some(height) = height {
                cache(&db, id, height, [0.0; 3]);
            } else {
                db.lock()
                    .expect("the vault")
                    .save_solid_extents_and_hull(
                        id,
                        Some(extents(2.0)),
                        SolidExtentsSource::AngleTable,
                        None,
                        1,
                    )
                    .expect("the row is saved");
            }
        }
        if excluded {
            db.lock()
                .expect("the vault")
                .set_planner_excluded(ids[0], true)
                .expect("excluded");
        }
        let mut job = job(true, max_stones, vec![locked_stone(ids[0])]);
        job.job.settings.max_designs = max_designs;
        let finished = run(&db, &job, &mut |_| {});
        assert_eq!(finished.summary, expected);
        assert_eq!(finished.skipped, skipped, "{expected}");
        assert_eq!(finished.layouts.len(), 1, "{expected}");
        assert_eq!(
            finished.layouts[0].stones,
            vec![locked_stone(ids[0])]
        );
        assert!(finished.stopped_at_limit.is_none(), "{expected}");
    };
    check(
        1,
        1,
        Some(2.0),
        false,
        "The layout keeps the locked stones. They use every stone the limit allows",
        0,
    );
    check(
        2,
        1,
        Some(3.0),
        true,
        "The layout keeps the locked stones. Their designs use every design the limit allows, \
         and none of them is a candidate; 1 design excluded from planning",
        0,
    );
    check(
        2,
        2,
        Some(3.0),
        true,
        "The layout keeps the locked stones: no other stone fits beside them; 1 design excluded \
         from planning",
        0,
    );
    check(
        2,
        2,
        None,
        true,
        "The layout keeps the locked stones: none of the 2 selected designs has a usable design \
         file; 1 design excluded from planning",
        2,
    );
}

/// The check the app runs refuses a rough that does not exist, before the library is asked.
#[test]
fn an_impossible_rough_is_refused_by_the_run_and_says_why() {
    let (db, ids) = library(&["first"]);
    cache(&db, ids[0], 2.0, [0.0; 3]);

    let mut cut_away = job(false, 1, Vec::new());
    cut_away.job.model.cuts = vec![RoughCut::Edge {
        faces: [BoxFace::Top, BoxFace::Front],
        setbacks_mm: [50.0, 1.0],
    }];
    let message = refusal(&db, &cut_away);
    assert!(message.contains("Cut 1"), "{message}");
    assert!(message.contains("setback"), "{message}");

    let mut flat = job(false, 1, Vec::new());
    flat.job.model.base = RoughBase::Block {
        x_mm: 10.0,
        y_mm: 0.0,
        z_mm: 8.0,
    };
    assert_ne!(refusal(&db, &flat), "");

    let (empty, _) = library(&[]);
    assert_eq!(refusal(&empty, &cut_away), message);

    let finished = run(&db, &job(false, 1, Vec::new()), &mut |_| {});
    assert_ne!(
        finished.layouts,
        [] as [pleochroma_cut_core::rough_plan::RoughLayout; 0]
    );
}
