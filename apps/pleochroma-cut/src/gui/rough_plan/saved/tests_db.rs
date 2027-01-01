//! Tests of the stored plans against a temporary on-disk library: save, list, load, rename,
//! export, import, and opening a plan made in another library.

use super::{
    clock::current_unix_time,
    convert::CandidateSource,
    dto::{CURRENT_SCHEMA_VERSION, SavedDesignDto},
    fixtures::{plain_block, sample_layout, write},
    format::{
        RankedLayout, SerializeInput, design_shape, parse_and_validate_plan, payload_version_of,
        plan_summary, serialize_checked_plan,
    },
    open::{OpenedPlan, check_staleness, opened_list, prepare_open},
    save::{prepare_save, snapshot, write_plan},
    store,
    tests_replace::fresh_session,
    transfer::{export_text, import_text},
};
use crate::{
    gui::rough_plan::{
        run::{DesignStatus, install_list},
        session::Session,
    },
    local_time::{WallClock, with_test_offset},
};
use pleochroma_cut_core::rough_plan::{
    CandidateDesign, PlanInput, PlanSettings, RoughBase, RoughCut, RoughLayout, RoughModel,
    plan::plan,
};
use pleochroma_vault::{
    db::sqlite::Database,
    model::{
        entry::FacetingDiagramEntry,
        solid_extents::{SolidExtents, SolidExtentsSource},
    },
};
use std::sync::{Arc, Mutex};

mod listing;
mod naming_and_reading;

pub(in crate::gui::rough_plan) struct TestVault {
    database: Arc<Mutex<Database>>,
    directory: tempfile::TempDir,
}

impl std::ops::Deref for TestVault {
    type Target = Mutex<Database>;

    fn deref(&self) -> &Self::Target {
        &self.database
    }
}

impl TestVault {
    /// The shared handle of the library, as the planner holds it.
    pub(in crate::gui::rough_plan) fn handle(&self) -> Arc<Mutex<Database>> {
        Arc::clone(&self.database)
    }

    /// The library's file.
    pub(super) fn path(&self) -> std::path::PathBuf {
        self.directory.path().join("vault.sqlite")
    }
}

/// An isolated vault which exercises the same SQLite transactions as the app.
pub(in crate::gui::rough_plan) fn library() -> TestVault {
    let directory = tempfile::tempdir().expect("private vault directory");
    let path = directory.path().join("vault.sqlite");
    let db = Database::new(Some(path.to_str().expect("UTF-8 vault path"))).expect("vault opens");
    TestVault {
        database: Arc::new(Mutex::new(db)),
        directory,
    }
}

/// Stores `payload` as a new plan called `name`, whatever the text holds, and returns its id.
pub(in crate::gui::rough_plan) fn store_plan_text(
    db: &Mutex<Database>,
    name: &str,
    payload: &str,
) -> i64 {
    let version = payload_version_of(payload).unwrap_or(CURRENT_SCHEMA_VERSION);
    let summary = plan_summary(payload);
    db.lock()
        .expect("lock")
        .save_rough_plan(name, version, payload, &summary, current_unix_time())
        .expect("stored")
}

/// A stored plan with its payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct StoredPlan {
    /// The plan's name in the table.
    pub(super) name: String,
    /// When it was stored (Unix seconds).
    pub(super) created_at: i64,
    /// The schema version recorded when the plan was stored.
    pub(super) payload_version: u32,
    /// The TOML text.
    pub(super) payload: String,
}

/// The stored plan `id`; an error when the query fails or the plan is gone.
pub(super) fn load_saved(db: &Mutex<Database>, id: i64) -> Result<StoredPlan, String> {
    let plan = db
        .lock()
        .expect("lock")
        .get_saved_rough_plan(id)
        .map_err(|e| format!("Could not load saved rough plan #{id}: {e:#}"))?
        .ok_or_else(|| store::gone_message(id))?;
    Ok(StoredPlan {
        name: plan.meta.name,
        created_at: plan.meta.created_at,
        payload_version: plan.payload_version,
        payload: plan.payload,
    })
}

/// The session of the planner after `opened` is on screen, through the code the window runs.
pub(super) fn opened_session(opened: OpenedPlan) -> Session {
    let mut session = Session::default();
    let shown = opened_list(session.saved.open_seq, opened);
    let _ = install_list(&mut session, shown);
    session
}

/// Every float of `layout` as bits, so two layouts compare exactly (`-0.0` and `0.0`
/// differ, a NaN equals itself).
pub(super) fn bits(layout: &RoughLayout) -> Vec<u64> {
    let mut out = vec![
        layout.total_carat.to_bits(),
        layout.total_volume_mm3.to_bits(),
        layout.yield_fraction.to_bits(),
    ];
    for slab in &layout.cut_plan.slabs {
        out.push(slab.thickness_mm.to_bits());
        for bar in &slab.bars {
            out.push(bar.width_mm.to_bits());
            out.extend(bar.pieces_mm.iter().map(|piece| piece.to_bits()));
        }
    }
    for stone in &layout.stones {
        let scalars = [stone.carat, stone.volume_mm3, stone.pose.mm_per_unit];
        out.extend(
            stone
                .piece_origin_mm
                .iter()
                .chain(&stone.piece_size_mm)
                .chain(&stone.stone_size_mm)
                .chain(&scalars)
                .chain(&stone.pose.center_mm)
                .chain(stone.pose.axes.iter().flatten())
                .map(|value| value.to_bits()),
        );
    }
    out
}

/// A real plan run: a 10 mm cube with one corner edge cut away, two candidate designs, three
/// results wanted, no stone cap. Returns the model, settings, candidates and layouts found.
fn planned_rough() -> (
    RoughModel,
    PlanSettings,
    [CandidateDesign; 2],
    Vec<RoughLayout>,
) {
    planned_rough_with(0)
}

/// [`planned_rough`] planned with at most `max_stones` stones per layout (0: no limit).
pub(super) fn planned_rough_with(
    max_stones: u8,
) -> (
    RoughModel,
    PlanSettings,
    [CandidateDesign; 2],
    Vec<RoughLayout>,
) {
    let model = RoughModel::new(
        RoughBase::Block {
            x_mm: 10.0,
            y_mm: 10.0,
            z_mm: 10.0,
        },
        vec![RoughCut::Face {
            normal: [1.0, 1.0, 0.0],
            depth_mm: 1.0,
        }],
    );
    let settings = PlanSettings {
        max_designs: 3,
        max_stones,
        kerf_mm: 0.3,
        allowance_mm: 0.2,
        skin_mm: 0.0,
        min_width_mm: 1.0,
        specific_gravity: 2.65,
    };
    let candidates = [
        CandidateDesign {
            entry_id: 1,
            width: 1.0,
            length: 1.5,
            height: 0.7,
            volume: 0.9,
            orientation: None,
        },
        CandidateDesign {
            entry_id: 2,
            width: 1.0,
            length: 1.0,
            height: 0.6,
            volume: 0.5,
            orientation: None,
        },
    ];
    let input = PlanInput {
        model: &model,
        settings: &settings,
        designs: &candidates,
        hulls: &[],
    };
    let planned = plan(&input, &mut |_| true).expect("the plan is not cancelled");
    assert!(
        !planned.is_empty(),
        "a 10 mm rough holds a stone of width 1"
    );
    (model, settings, candidates, planned)
}

/// The text a save writes for a planned run: the designs the layouts use recorded by shape,
/// the layouts ranked in order, and the loader's own checks passed.
pub(super) fn checked_plan_text(
    model: &RoughModel,
    settings: &PlanSettings,
    candidates: &[CandidateDesign],
    planned: &[RoughLayout],
) -> String {
    // The plan's designs, as a save records them.
    let mut used: Vec<i64> = planned
        .iter()
        .flat_map(|layout| layout.stones.iter().map(|stone| stone.entry_id))
        .collect();
    used.sort_unstable();
    used.dedup();
    let records: Vec<SavedDesignDto> = used
        .iter()
        .filter_map(|id| candidates.iter().find(|c| c.entry_id == *id))
        .map(|c| {
            let shape = design_shape(&SolidExtents {
                width_caliper: c.width,
                length_caliper: c.length,
                width_axis: c.width,
                length_axis: c.length,
                height: c.height,
                volume: c.volume,
            });
            SavedDesignDto {
                entry_id: c.entry_id,
                title: format!("Design {}", c.entry_id),
                fingerprint: shape.fingerprint,
                width_caliper: shape.width_caliper,
                extents_version: shape.extents_version,
            }
        })
        .collect();
    let ranked: Vec<RankedLayout<'_>> = planned
        .iter()
        .enumerate()
        .map(|(i, layout)| RankedLayout {
            rank: i + 1,
            layout,
        })
        .collect();
    serialize_checked_plan(&SerializeInput {
        name: "Planned",
        created_at: 1_790_000_000,
        library_id: Some(5),
        model,
        material_name: "Quartz",
        weighed_ct: None,
        settings,
        candidate_source: CandidateSource::Filter,
        designs: &records,
        layouts: &ranked,
    })
    .expect("the planner's own output passes the loader's checks")
}

#[test]
fn the_date_of_a_saved_plan_follows_the_local_clock() -> Result<(), String> {
    let db = library();
    let text = write(&plain_block(), &[sample_layout()]);
    let id = store_plan_text(&db, "Plan", &text);
    let created = load_saved(&db, id)?.created_at;

    let east = with_test_offset(43_200, || store::list_saved(&db))?;
    let west = with_test_offset(-43_200, || store::list_saved(&db))?;
    assert_eq!(east.len(), 1);
    assert_eq!(west.len(), 1);
    assert_eq!(east[0].date, WallClock::with_offset(created, 43_200).date_text());
    assert_eq!(west[0].date, WallClock::with_offset(created, -43_200).date_text());
    assert_ne!(east[0].date, west[0].date);
    Ok(())
}

#[test]
fn planned_layouts_survive_save_list_load_and_parse_bit_for_bit() {
    let (model, settings, candidates, planned) = planned_rough();
    let text = checked_plan_text(&model, &settings, &candidates, &planned);

    let db = library();
    let id = store_plan_text(&db, "Planned", &text);
    let listed = store::list_saved(&db).expect("listed");
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, id);
    assert_eq!(listed[0].summary, plan_summary(&text));
    assert!(listed[0].summary.starts_with("Block \u{b7} Quartz \u{b7} "));

    let stored = load_saved(&db, id).expect("loaded");
    assert_eq!(stored.payload, text);
    assert_eq!(stored.payload_version, 1);
    let loaded = parse_and_validate_plan(&stored.payload).expect("parsed");
    assert_eq!(loaded.layouts.len(), planned.len());
    for (before, after) in planned.iter().zip(&loaded.layouts) {
        assert_eq!(bits(before), bits(after), "every float survives exactly");
        assert_eq!(before.cut_order, after.cut_order);
        assert_eq!(before.exact_fit, after.exact_fit);
        let ids = |layout: &RoughLayout| -> Vec<_> {
            layout
                .stones
                .iter()
                .map(|s| (s.entry_id, s.table_axis))
                .collect()
        };
        assert_eq!(ids(before), ids(after));
    }
}

/// The lines of `text` and of `other` that differ, as `(text's, other's)` pairs.
fn differing_lines<'a>(text: &'a str, other: &'a str) -> Vec<(&'a str, &'a str)> {
    assert_eq!(
        text.lines().count(),
        other.lines().count(),
        "same line count"
    );
    text.lines()
        .zip(other.lines())
        .filter(|(left, right)| left != right)
        .collect()
}

#[test]
fn a_rename_changes_the_table_and_the_name_line_of_the_payload_and_nothing_else() {
    let db = library();
    let text = write(&plain_block(), &[sample_layout()]);
    let id = store_plan_text(&db, "Test plan", &text);
    let summary_before = store::list_saved(&db).expect("listed")[0].summary.clone();

    store::rename_saved(&db, id, "Better name").expect("renamed");
    let stored = load_saved(&db, id).expect("loaded");
    assert_eq!(stored.name, "Better name");
    let changed = differing_lines(&text, &stored.payload);
    assert_eq!(changed.len(), 1, "{changed:?}");
    assert_eq!(changed[0].0, "name = \"Test plan\"");
    assert!(changed[0].1.starts_with("name = "), "{}", changed[0].1);
    assert_eq!(
        parse_and_validate_plan(&stored.payload)
            .expect("still a plan")
            .name,
        "Better name"
    );

    let listed = store::list_saved(&db).expect("listed");
    assert_eq!(listed[0].name, "Better name");
    assert_eq!(
        listed[0].summary, summary_before,
        "a rename keeps the summary"
    );
}

#[test]
fn an_invalid_rename_leaves_the_row_and_payload_intact() {
    let db = library();
    let payload = write(&plain_block(), &[]);
    let id = store_plan_text(&db, "Existing", &payload);
    let before = load_saved(&db, id).expect("read");
    let refusal = store::rename_saved(&db, id, &"é".repeat(201)).expect_err("name is too long");
    let error = refusal.sentence();
    assert!(error.contains("name is longer than 200"), "{error}");
    assert_eq!(load_saved(&db, id).expect("untouched"), before);
}

#[test]
fn renaming_or_deleting_a_plan_that_is_gone_says_so() {
    let db = library();
    let id = store_plan_text(&db, "Gone", &write(&plain_block(), &[]));
    assert_eq!(store::delete_saved(&db, id), Ok(true));
    assert_eq!(store::delete_saved(&db, id), Ok(false));
    let refusal = store::rename_saved(&db, id, "Again").expect_err("nothing to rename");
    let error = refusal.sentence();
    assert!(error.contains("no longer exists"), "{error}");
    let error = load_saved(&db, id).expect_err("nothing to load");
    assert!(error.contains("no longer exists"), "{error}");
    rusqlite::Connection::open(db.path())
        .expect("a second connection")
        .execute_batch("DROP TABLE saved_rough_plans")
        .expect("the table is dropped");
    let error = store::delete_saved(&db, id).expect_err("the table is gone");
    assert!(
        error.starts_with("Could not delete rough plan #"),
        "{error}"
    );
}

#[test]
fn names_that_differ_in_case_are_two_plans() {
    let db = library();
    let taken = snapshot(&fresh_session(), false).expect("a snapshot");
    let first = write_plan(&db, "Pebble", &taken).expect("stored");
    write_plan(&db, "pebble", &taken).expect("stored");

    let free = prepare_save(&db, "Cobble", &taken).expect("prepared");
    assert_eq!(free.replacement_message(), None);
    let replacing = prepare_save(&db, "Pebble", &taken).expect("prepared");
    assert!(replacing.replacement_message().is_some());
    let saved = replacing.commit(&db).expect("saved");
    assert_eq!(saved.revision.plan.id, first, "replaced in place");
    assert_eq!(store::list_saved(&db).expect("listed").len(), 2);
}

#[test]
fn a_refused_save_names_its_reason_and_the_library() {
    const LOCKED: &str = "The library could not be locked for editing: ";
    crate::gui::window_thread::mark();
    let db = library();
    let text = write(&plain_block(), &[sample_layout()]);
    let id = store_plan_text(&db, "A", &text);
    db.lock().expect("lock").library_stamp().expect("a stamp");
    let taken = snapshot(&fresh_session(), false).expect("a snapshot");
    let other = rusqlite::Connection::open(db.path()).expect("a second connection");
    other.execute_batch("BEGIN IMMEDIATE").expect("locks");

    let prepared = prepare_save(&db, "B2", &taken).expect("prepared");
    let Err(saved) = prepared.commit(&db) else {
        panic!("another program writes");
    };
    let refusal = store::rename_saved(&db, id, "B").expect_err("another program writes");
    let renamed = refusal.sentence().to_owned();
    let Err(imported) = import_text(&db, "a.psrd", &text) else {
        panic!("another program writes");
    };
    for error in [&saved, &renamed, &imported] {
        assert!(error.contains(LOCKED), "{error}");
        assert!(error.contains("locked"), "{error}");
    }
    assert!(
        renamed.starts_with("Could not rename rough plan #1: "),
        "{renamed}"
    );
    assert!(
        imported.starts_with("a.psrd could not be imported: "),
        "{imported}"
    );

    other.execute_batch("ROLLBACK").expect("lets go");
    other
        .execute_batch("DROP TABLE stone_pose_choice")
        .expect("the table is dropped");
    assert!(prepare_open(&db, id).is_ok(), "a missing side table reads as empty");
    let Err(unchecked) = prepare_save(&db, "C", &taken) else {
        panic!("the table is gone");
    };
    assert!(
        unchecked.contains("The library table stone_pose_choice could not be checked"),
        "{unchecked}"
    );
    for error in [saved, renamed, imported, unchecked] {
        assert!(!error.to_lowercase().contains("vault"), "{error}");
    }
}

#[test]
fn an_exported_plan_imports_into_another_library_unchanged_and_keeps_an_unknown_key() {
    let first = library();
    let second = library();
    let text = format!(
        "future_key = \"kept\"\n{}",
        write(&plain_block(), &[sample_layout()])
    );
    let id = store_plan_text(&first, "Test plan", &text);
    store::rename_saved(&first, id, "Renamed").expect("renamed");

    let exported = export_text(&first, id).expect("exported");
    let opened = import_text(&second, "plan.toml", &exported).expect("imported");

    let stored = load_saved(&second, opened.plan_id).expect("loaded");
    assert_eq!(stored.payload, exported);
    assert!(
        stored.payload.starts_with("future_key = \"kept\""),
        "{}",
        stored.payload
    );
    assert_eq!(
        opened.plan,
        parse_and_validate_plan(&exported).expect("the export is a plan")
    );
    assert_eq!(opened.plan.name, "Renamed");
}

#[test]
fn the_payload_version_is_recorded_at_save_and_compared_at_open() {
    let db = library();
    let text = write(&plain_block(), &[sample_layout()]);
    let id = store_plan_text(&db, "Current", &text);
    assert_eq!(
        load_saved(&db, id).expect("loaded").payload_version,
        1
    );
    let opened = prepare_open(&db, id).expect("opens");
    assert_eq!(opened.plan.version, 1);
    assert!(
        !opened
            .staleness
            .warnings
            .iter()
            .any(|w| w.contains("schema version")),
        "{:?}",
        opened.staleness.warnings
    );

    // A row whose record disagrees with its text is opened as its text says, with a note.
    let odd = db
        .lock()
        .expect("lock")
        .save_rough_plan("Odd", 7, &text, &plan_summary(&text), 1)
        .expect("stored");
    let opened = prepare_open(&db, odd).expect("opens");
    assert_eq!(opened.plan.version, 1);
    let note = opened
        .staleness
        .warnings
        .iter()
        .find(|w| w.contains("schema version 7"))
        .expect("a note about the record");
    assert!(note.contains("version 1"), "{note}");
}

/// The library of these tests is a file in a temporary folder.
#[test]
fn the_test_library_is_a_file() {
    let db = library();
    let path = db
        .lock()
        .expect("lock")
        .path()
        .map(std::path::PathBuf::from)
        .expect("the library has a file");
    assert!(path.ends_with("vault.sqlite"), "{}", path.display());
    assert!(path.exists(), "{}", path.display());
}

/// Adds a design titled `title` with the extents of `width` model units (ratios fixed) and
/// returns its id.
pub(in crate::gui::rough_plan) fn add_design(library: &Mutex<Database>, title: &str, width: f64) -> i64 {
    let db = library.lock().expect("lock");
    let count = db.all_entry_ids().expect("ids").len();
    let id = db
        .save_diagram_entry(
            &FacetingDiagramEntry {
                title: title.to_string(),
                url: format!("local://{title}-{count}.asc"),
                design_id: String::new(),
            },
            "local-import",
        )
        .expect("entry saved");
    db.save_solid_extents_and_hull(
        id,
        Some(SolidExtents {
            width_caliper: width,
            length_caliper: 1.5 * width,
            width_axis: width,
            length_axis: 1.5 * width,
            height: 0.7 * width,
            volume: 0.9 * width * width * width,
        }),
        SolidExtentsSource::DesignFile,
        None,
        1,
    )
    .expect("extents saved");
    id
}

#[test]
fn a_plan_from_another_library_is_not_bound_to_the_local_designs_that_share_its_ids() {
    let db = library();
    // The plan's designs are entries 1 ("Barion Oval") and 2 ("Emerald") of the library that
    // wrote it. Here entries 1 and 2 are two other designs.
    let other_a = add_design(&db, "Zircon", 3.0);
    let other_b = add_design(&db, "Topaz", 4.0);
    assert_eq!(
        (other_a, other_b),
        (1, 2),
        "a fresh library hands out ids 1 and 2"
    );

    let text = write(&plain_block(), &[sample_layout()]);
    let plan = parse_and_validate_plan(&text).expect("a good plan");
    assert_eq!(plan.designs[0].entry_id, 1);
    let staleness = check_staleness(&db, &plan).expect("checked");
    assert_eq!(staleness.statuses[&1], DesignStatus::Deleted);
    assert_eq!(staleness.statuses[&2], DesignStatus::Deleted);

    // When the library does hold those designs under their titles, the titles find them, at
    // other ids, and the stones move there.
    let oval = add_design(&db, "Barion Oval", 1.25);
    let emerald = add_design(&db, "Emerald", 0.8);
    // Their shapes are not the plan's recorded ratios, so the match is refused ...
    let staleness = check_staleness(&db, &plan).expect("checked");
    assert_eq!(staleness.statuses[&1], DesignStatus::Deleted);
    // ... until a plan records what the library measured.
    let mut measured = plan;
    for (design, id) in measured.designs.iter_mut().zip([oval, emerald]) {
        let stored = db
            .lock()
            .expect("lock")
            .solid_extents_for(&[id])
            .expect("extents");
        let shape = design_shape(&stored[&id].extents.expect("measured"));
        design.fingerprint = shape.fingerprint;
        design.width_caliper = shape.width_caliper;
        design.extents_version = shape.extents_version;
    }
    let staleness = check_staleness(&db, &measured).expect("checked");
    assert_eq!(
        staleness.statuses[&1],
        DesignStatus::MatchedByTitle {
            resolved_entry_id: oval
        }
    );
    assert_eq!(
        staleness.statuses[&2],
        DesignStatus::MatchedByTitle {
            resolved_entry_id: emerald
        }
    );
}

#[test]
fn a_plan_keeps_its_ids_in_the_library_that_wrote_it_even_when_a_design_was_renamed() {
    let db = library();
    let renamed = add_design(&db, "Renamed since", 1.25);
    assert_eq!(renamed, 1);
    let mut plan =
        parse_and_validate_plan(&write(&plain_block(), &[sample_layout()])).expect("a good plan");
    // The plan was written by this very library: its stamp is the library's own.
    plan.library_id = db.lock().expect("lock").library_stamp().ok();
    assert!(plan.library_id.is_some());
    let shape = design_shape(&SolidExtents {
        width_caliper: 1.25,
        length_caliper: 1.875,
        width_axis: 1.25,
        length_axis: 1.875,
        height: 0.875,
        volume: 0.9 * 1.25 * 1.25 * 1.25,
    });
    plan.designs[0].fingerprint = shape.fingerprint;
    plan.designs[0].width_caliper = shape.width_caliper;
    let staleness = check_staleness(&db, &plan).expect("checked");
    assert_eq!(
        staleness.statuses[&1],
        DesignStatus::Unchanged,
        "same library: the id is the design whatever its title now is"
    );
    // Design 2 is gone from this library, and no design carries its title.
    assert_eq!(staleness.statuses[&2], DesignStatus::Deleted);
}
