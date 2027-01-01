//! Tests for native save/export round-tripping, the degenerate-marker header,
//! cached-solve reuse, and the library write-back.
//! The `.psdd` design file's own tests (names, autosave naming, atomic write)
//! are in [`super::design_tests`].

use super::save_helpers::apply_closure_marker;
use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_cut_core::{
    ConstraintTier, Design, FreshDesignSpec, MaterialSelection, PreformSpec, catalogue_asc,
    native::{DesignExtras, design_from_str, design_to_string},
};
use pleochroma_editor::files::NOT_CLOSED_SOLID_MARKER;

/// The material name and RI override, gear, symmetry and mirror survive a save and reopen,
/// through the same `design_to_string` and `design_from_str` pair the save and open paths use.
/// The app writes all four together, so this checks that combination.
#[test]
fn gear_symmetry_mirror_and_material_all_round_trip_through_save_and_open() {
    let spec = FreshDesignSpec {
        gear_teeth: 80,
        symmetry_order: 5,
        mirror: false,
        material: MaterialSelection {
            name: Some("Quartz".to_string()),
            specific_gravity_override: Some(2.65),
            refractive_index_override: Some(1.55),
            body_color_override: None,
            body_color_bands_override: None,
            absorption_path_scale_override: None,
            color_pattern_override: None,
            color_variant_override: None,
        },
        preform: PreformSpec::cylinder(80, 1.4, 1.0, 1.3),
    };
    let mut design = Design::fresh_from_spec(spec);
    // One real, anchored tier is what a saved design would actually look like.
    design.tiers.push(ConstraintTier {
        angle_deg: -40.0,
        name: "P1".to_string(),
        indices: vec![0.0, 16.0, 32.0, 48.0, 64.0],
        constraint: MeetConstraint::ScaleReference(0.5),
        imported_meet: None,
        original_notes: None,
        detached: Vec::new(),
    });

    let text = design_to_string(&design, None, &DesignExtras::default())
        .expect("a fresh design must save");
    let loaded = design_from_str(&text).expect("must load back");

    assert_eq!(loaded.design.meta.gear_teeth, 80);
    assert_eq!(loaded.design.meta.symmetry_order, 5);
    assert!(!loaded.design.meta.mirror);
    assert_eq!(loaded.design.material.name.as_deref(), Some("Quartz"));
    assert_eq!(loaded.design.material.specific_gravity_override, Some(2.65));
    assert_eq!(loaded.design.material.refractive_index_override, Some(1.55));
    // The effective RI, as written to the `.asc` `I` line: the override reaches the export too.
    assert!((loaded.design.effective_refractive_index() - 1.55).abs() < 1e-9);
}

/// A state that is in use is not the same as no editor.
#[test]
fn a_state_in_use_is_busy_and_not_missing() {
    use super::{CloseState, close_state, remember_editor_state};
    use crate::gui::editor::state::EditorState;
    use std::{cell::RefCell, rc::Rc};

    std::thread::spawn(|| {
        assert!(matches!(close_state(), CloseState::NoEditor));
        let state = Rc::new(RefCell::new(EditorState::fresh()));
        remember_editor_state(&state);
        assert!(matches!(close_state(), CloseState::Document(d) if !d.dirty));
        {
            let _held = state.borrow_mut();
            assert!(matches!(close_state(), CloseState::Busy));
        }
        assert!(matches!(close_state(), CloseState::Document(_)));
        crate::gui::window_local::release_all();
    })
    .join()
    .expect("the thread of the test");
}

// --- closure marker header ---

/// A save removes a stale leading marker. A design saved with the marker and saved again as a closed solid loses it, and a
/// degenerate one carries exactly one marker however often it is saved.
#[test]
fn closure_marker_is_dropped_when_the_design_closes_and_never_doubled() {
    let mut design = Design::fresh(PreformSpec::cylinder(80, 1.4, 1.0, 1.3), 80, 4, 1.54);
    design.meta.headers = vec!["GemCad 5.0".to_string()];

    apply_closure_marker(&mut design, Some("Degenerate: only 2 distinct vertices."));
    apply_closure_marker(&mut design, Some("Degenerate: only 2 distinct vertices."));
    let marked = design
        .meta
        .headers
        .iter()
        .filter(|h| h.starts_with(NOT_CLOSED_SOLID_MARKER))
        .count();
    assert_eq!(marked, 1);
    assert!(design.meta.headers[0].contains("only 2 distinct vertices"));
    assert_eq!(design.meta.headers.len(), 2);

    apply_closure_marker(&mut design, None);
    assert_eq!(design.meta.headers, vec!["GemCad 5.0".to_string()]);
}

// --- Cached-solve reuse ---

use super::{
    confirm::{StatusDecision, decide_write_status},
    solve::{
        SolveFailure, SolveLane, classify_solve_result, shared_cache_matching, solve_matches_design,
    },
};
use crate::gui::{editor::solve_service::SolveOutcome, solid_preview::preview_state::LastSolved};
use std::sync::{Arc, Mutex};

/// A standard round brilliant: 8 tiers, all `ScaleReference`, always solves and closes.
fn round_brilliant_design() -> Design {
    Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        pleochroma_cut_core::ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    )
}

/// A cache solved for the same inputs is reused.
#[test]
fn solve_matches_design_accepts_a_cache_solved_for_the_same_inputs() {
    let design = round_brilliant_design();
    let solved = design.solve().expect("standard round brilliant solves");
    assert_eq!(solved.len(), design.tiers.len());
    assert!(solve_matches_design(Some(&solved), Some(&design), &design).is_some());
}

/// An edit that keeps the tier count but moves a tier's angle must
/// not reuse the old masts; comparing the tier count alone would accept this cache.
#[test]
fn solve_matches_design_rejects_a_cache_after_an_edit_at_constant_tier_count() {
    let design = round_brilliant_design();
    let solved = design.solve().expect("standard round brilliant solves");
    let mut edited = design.clone();
    edited.tiers[1].angle_deg += 1.0;
    assert_eq!(edited.tiers.len(), solved.len());
    assert!(solve_matches_design(Some(&solved), Some(&design), &edited).is_none());
}

/// A cache whose design is unknown proves nothing and is not reused.
#[test]
fn solve_matches_design_rejects_a_cache_with_no_known_design() {
    let design = round_brilliant_design();
    let solved = design.solve().expect("standard round brilliant solves");
    assert!(solve_matches_design(Some(&solved), None, &design).is_none());
}

#[test]
fn solve_matches_design_rejects_a_cache_whose_tier_count_no_longer_matches() {
    let design = round_brilliant_design();
    let solved = design.solve().expect("standard round brilliant solves");
    // One tier short of `design.tiers.len()` -- the shape an edit that added or
    // removed a tier since this solve was cached would leave behind.
    assert!(
        solve_matches_design(Some(&solved[..solved.len() - 1]), Some(&design), &design).is_none()
    );
}

/// The picture's solve answers only for the design it was solved for.
/// After an angle edit at the same tier count, or when the writer did not know the design, it
/// answers nothing.
#[test]
fn the_pictures_solve_is_reused_only_for_the_design_it_was_solved_for() {
    let design = round_brilliant_design();
    let solved = design.solve().expect("standard round brilliant solves");
    let cache = Arc::new(Mutex::new(Some(LastSolved::for_design(
        3,
        solved.clone(),
        Arc::new(design.clone()),
    ))));
    assert!(shared_cache_matching(&cache, &design).is_some());
    let mut edited = design.clone();
    edited.tiers[1].angle_deg += 1.0;
    assert!(shared_cache_matching(&cache, &edited).is_none());
    let unknown = Arc::new(Mutex::new(Some(LastSolved::without_design(3, solved))));
    assert!(shared_cache_matching(&unknown, &design).is_none());
}

#[test]
fn solve_matches_design_rejects_no_cache_at_all() {
    let design = round_brilliant_design();
    assert!(solve_matches_design(None, Some(&design), &design).is_none());
}

// --- The write-confirm decision ---

#[test]
fn decide_write_status_is_fine_for_a_closed_solid() {
    let design = round_brilliant_design();
    let solved = design.solve().expect("standard round brilliant solves");
    assert!(matches!(
        decide_write_status(&design, Ok(solved.as_slice())),
        StatusDecision::Fine
    ));
}

#[test]
fn decide_write_status_needs_confirm_when_the_design_does_not_solve() {
    let design = round_brilliant_design();
    match decide_write_status(&design, Err("no scale-reference tier")) {
        StatusDecision::NeedsConfirm(message) => {
            assert_eq!(message, "no scale-reference tier");
        }
        StatusDecision::Fine => panic!("a solve error must always need confirmation"),
    }
}

// The picker's test hook is covered in `gui::pickers` (`pick_test_hook_is_consumed_exactly_once`).

// --- Write-time solves: typed outcome and one request at a time ---

#[test]
fn a_displaced_write_solve_is_told_and_never_trusted() {
    let error = || {
        pleochroma_cut_core::DesignSolveError::Solve(
            pleochroma::geometry::meet_solver::SolveError::Cancelled,
        )
    };
    assert!(
        matches!(
            classify_solve_result(SolveOutcome::Displaced),
            Err(SolveFailure::Superseded)
        ),
        "a displaced result must not reach the not-a-closed-solid prompt or the file header"
    );
    let current = classify_solve_result(SolveOutcome::Solved(Ok(Vec::new())));
    assert!(matches!(current, Ok(ref solved) if solved.is_empty()));
    assert_eq!(
        classify_solve_result(SolveOutcome::Solved(Err(error()))).err(),
        Some(SolveFailure::Failed(error().to_string()))
    );
    assert_eq!(
        classify_solve_result(SolveOutcome::Verified(Err(error()))).err(),
        Some(SolveFailure::Failed(
            "unexpected solve result kind".to_owned()
        ))
    );
    assert_eq!(
        classify_solve_result(SolveOutcome::Panicked("x".into())).err(),
        Some(SolveFailure::Failed(
            "the solver stopped unexpectedly: x".to_owned()
        ))
    );
}

/// What a Save accepts from the solve it asked for: the masts of a plain solve, and nothing else.
#[test]
fn the_solve_a_save_asks_for_gives_masts() {
    let error = || {
        pleochroma_cut_core::DesignSolveError::Solve(
            pleochroma::geometry::meet_solver::SolveError::Cancelled,
        )
    };
    let solved = round_brilliant_design()
        .solve()
        .expect("standard round brilliant solves");
    let count = solved.len();
    let accepted = classify_solve_result(SolveOutcome::Solved(Ok(solved)));
    assert_eq!(accepted.map(|masts| masts.len()), Ok(count));
    for (outcome, failure) in [
        (
            SolveOutcome::Solved(Err(error())),
            SolveFailure::Failed(error().to_string()),
        ),
        (
            SolveOutcome::Verified(Err(error())),
            SolveFailure::Failed("unexpected solve result kind".to_owned()),
        ),
        (
            SolveOutcome::Panicked("x".into()),
            SolveFailure::Failed("the solver stopped unexpectedly: x".to_owned()),
        ),
        (SolveOutcome::Displaced, SolveFailure::Superseded),
    ] {
        assert_eq!(classify_solve_result(outcome).err(), Some(failure));
    }
}

#[test]
fn the_solve_lane_runs_one_request_at_a_time_in_order() {
    let mut lane = SolveLane::default();
    lane.enqueue(1);
    lane.enqueue(2);
    lane.enqueue(3);
    assert_eq!(lane.start_next(), Some(1));
    assert_eq!(
        lane.start_next(),
        None,
        "a second request must not reach the worker while the first computes"
    );
    assert!(lane.finish(1));
    assert_eq!(lane.start_next(), Some(2));
    assert!(lane.finish(2));
    assert_eq!(lane.start_next(), Some(3));
}

#[test]
fn finishing_a_key_that_is_not_running_changes_nothing() {
    let mut lane = SolveLane::default();
    lane.enqueue(7);
    assert_eq!(lane.start_next(), Some(7));
    assert!(!lane.finish(8));
    assert_eq!(lane.start_next(), None, "7 is still on the worker");
}

// --- Catalogue write-back: the panic guard around the parse-and-measure step ---

/// A new library in a folder of its own. The caller declares the folder first, so that it goes
/// after the library: an open database keeps its file.
fn temp_library() -> (
    tempfile::TempDir,
    Arc<Mutex<pleochroma_vault::db::sqlite::Database>>,
) {
    let folder = tempfile::tempdir().expect("library folder");
    let db =
        pleochroma_vault::db::sqlite::Database::new(folder.path().join("vault.sqlite").to_str())
            .expect("create fresh temp test db");
    (folder, Arc::new(Mutex::new(db)))
}

/// The design file is the text `design_file_text` produces, as Save writes it.
fn saved_design_text(design: &pleochroma_cut_core::Design) -> String {
    super::save_helpers::design_file_text(
        design,
        None,
        &pleochroma_cut_core::native::DesignExtras::default(),
        false,
    )
    .expect("a solved design serializes to a design file")
}

/// The ordinary path through the panic-guarded parse-and-measure step. A solved design's
/// catalogue `.asc` (built with `catalogue_asc`, as Save builds it) lands as a new catalogue row
/// with its angle settings and both attachments, the `.asc` and its design file.
#[test]
fn write_back_to_catalogue_still_creates_a_new_row_through_its_panic_guard() {
    let design = round_brilliant_design();
    design.solve().expect("standard round brilliant solves");
    let asc = catalogue_asc(&design, None, None)
        .expect("a closed, solved design must save without a draft fallback");
    let design_text = saved_design_text(&design);
    assert!(
        asc.draft_reason.is_none(),
        "the round-brilliant fixture must not fall back to a draft save"
    );

    let (_folder, db) = temp_library();

    let (id, outcome) = super::catalogue::write_back_to_catalogue(
        &db,
        None,
        "write_back_guard_test.asc",
        &asc.asc_text,
        "write_back_guard_test.psdd",
        &design_text,
    )
    .expect("an ordinary, non-panicking save must still succeed through the panic guard");
    assert!(
        matches!(outcome, super::catalogue::CatalogueWriteBack::NewRow),
        "a design with no known source_entry_id must insert a brand-new row"
    );

    let conn = db.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let full = conn
        .get_diagram_full(id)
        .expect("query must succeed")
        .expect("the row just written must read back");
    assert!(
        !full.angle_settings.is_empty(),
        "the measured design's angle settings must have been saved"
    );
    assert_eq!(
        full.attached_files.len(),
        2,
        "both the .asc and its design file must be attached"
    );
    drop(conn);
}

/// A panic of the parse-and-measure step keeps the write-back's own sentence and writes no row.
#[test]
fn a_panic_while_a_saved_design_is_measured_keeps_the_write_backs_sentence() {
    let design = round_brilliant_design();
    design.solve().expect("standard round brilliant solves");
    let asc = catalogue_asc(&design, None, None).expect("saves");
    let design_text = saved_design_text(&design);
    let (_folder, db) = temp_library();

    crate::gui::background::panic_in_next_guard("measuring a saved design for the library");
    let error = super::catalogue::write_back_to_catalogue(
        &db,
        None,
        "panic_test.asc",
        &asc.asc_text,
        "panic_test.psdd",
        &design_text,
    )
    .expect_err("the panic ends the write-back");

    assert_eq!(
        error,
        "The design could not be measured (deliberate). Save again to repeat the update"
    );
    let count = db
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get_total_count()
        .expect("count");
    assert_eq!(count, 0, "no row is written");
}

/// The catalogue row is built from one decode of the saved design file
/// (`parse_verified`). A text that is no design file is refused by that one decode: the save's
/// message says the catalogue was not updated, and no row is written.
#[test]
fn write_back_to_catalogue_reports_a_design_file_it_cannot_decode_and_writes_no_row() {
    let design = round_brilliant_design();
    design.solve().expect("standard round brilliant solves");
    let asc = catalogue_asc(&design, None, None).expect("saves");
    let (_folder, db) = temp_library();
    let error = super::catalogue::write_back_to_catalogue(
        &db,
        None,
        "bad_design_test.asc",
        &asc.asc_text,
        "bad_design_test.psdd",
        "this is not a design file",
    )
    .expect_err("an undecodable design file is not written back");
    assert_ne!(error, "");
    assert!(!error.contains("Saved to disk"), "{error}");
    let count = db
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get_total_count()
        .expect("count");
    assert_eq!(count, 0, "no row is written");
}

/// Save must not overwrite a catalogue design that already owns the
/// `local://<file>` url: the write-back declines, reports the owner and leaves its
/// title and attachments untouched.
#[test]
fn write_back_to_catalogue_declines_to_overwrite_a_design_that_owns_the_url() {
    let design = round_brilliant_design();
    design.solve().expect("standard round brilliant solves");
    let asc = catalogue_asc(&design, None, None).expect("saves");
    let design_text = saved_design_text(&design);
    let (_folder, db) = temp_library();
    let owner_id = db
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .save_design(
            &pleochroma_vault::model::entry::FacetingDiagramEntry {
                title: "Imported Original".to_string(),
                url: "local://collide_test.asc".to_string(),
                design_id: String::new(),
            },
            &pleochroma_vault::model::detail::FacetingDiagramDetail {
                attached_files: vec![pleochroma_vault::model::file::AttachedFile {
                    name: "collide_test.asc".to_string(),
                    url: String::new(),
                    content: b"original bytes".to_vec(),
                }],
                ..Default::default()
            },
            pleochroma_vault::local::LOCAL_SOURCE_ID,
        )
        .expect("seed the owning design");

    let (id, outcome) = super::catalogue::write_back_to_catalogue(
        &db,
        None,
        "collide_test.asc",
        &asc.asc_text,
        "collide_test.psdd",
        &design_text,
    )
    .expect("a collision is an outcome, not an error");
    assert_eq!(id, owner_id);
    assert!(
        matches!(
            outcome,
            super::catalogue::CatalogueWriteBack::UrlCollision { ref title }
                if title == "Imported Original"
        ),
        "the owner of the url must be reported, not overwritten"
    );

    let conn = db.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let full = conn
        .get_diagram_full(owner_id)
        .expect("query must succeed")
        .expect("the owning row must still exist");
    assert_eq!(full.title, "Imported Original");
    assert_eq!(full.attached_files.len(), 1);
    assert_eq!(full.attached_files[0].content, b"original bytes");
    assert_eq!(conn.get_total_count().expect("count"), 1);
    drop(conn);
}

/// A design whose only change is its color variant still clears the row's cached previews. The
/// preview fingerprints do not include the body color (`bridge::preview_render::fingerprint`),
/// so a saved color reaches a thumbnail only through that clearing. The write-back always
/// replaces the row and deletes its previews, whatever changed.
#[test]
fn write_back_to_catalogue_clears_the_cached_previews_when_only_the_color_variant_changed() {
    use pleochroma::optics::{
        absorption::{AbsorptionBand, AbsorptionTensor},
        materials::AbsorptionUnit,
    };
    use pleochroma_cut_core::material::VariantChoice;

    let mut plain = round_brilliant_design();
    plain.material = MaterialSelection {
        name: Some("Sapphire".to_string()),
        ..MaterialSelection::default()
    };
    plain.solve().expect("standard round brilliant solves");
    let asc = catalogue_asc(&plain, None, None).expect("saves");
    let plain_text = saved_design_text(&plain);

    let mut recolored = plain.clone();
    recolored.material = plain.material.with_color_variant(Some(VariantChoice {
        key: "sapphire.test".to_string(),
        label: "Test Pink".to_string(),
        absorption: AbsorptionTensor::uniaxial(
            vec![AbsorptionBand::new(550.0, 40.0, 0.35)],
            vec![AbsorptionBand::new(430.0, 40.0, 0.12)],
        ),
        unit: AbsorptionUnit::PerMm,
        reference_path_mm: 7.0,
    }));
    let recolored_text = saved_design_text(&recolored);
    assert_ne!(
        plain_text, recolored_text,
        "test premise: the variant is the only difference, and it is in the file"
    );

    let (_folder, db) = temp_library();

    let (id, outcome) = super::catalogue::write_back_to_catalogue(
        &db,
        None,
        "write_back_variant_test.asc",
        &asc.asc_text,
        "write_back_variant_test.psdd",
        &plain_text,
    )
    .expect("the first save inserts the row");
    assert!(matches!(
        outcome,
        super::catalogue::CatalogueWriteBack::NewRow
    ));
    // Each call takes the lock for its own statement only: no guard outlives its last use.
    let lock = || db.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let revision = lock().entry_updated_at(id).expect("the row has a revision");
    let stored = lock()
        .save_preview_images(
            id,
            Some(&[1, 2, 3]),
            Some(&[4, 5, 6]),
            1,
            "cached",
            revision,
        )
        .expect("the preview row is written");
    assert!(stored, "a write at the current revision is stored");
    assert!(
        lock()
            .get_preview_images(id)
            .expect("reads")
            .front
            .is_some()
    );

    let (again, outcome) = super::catalogue::write_back_to_catalogue(
        &db,
        Some(id),
        "write_back_variant_test.asc",
        &asc.asc_text,
        "write_back_variant_test.psdd",
        &recolored_text,
    )
    .expect("the second save updates the row");
    assert_eq!(again, id);
    assert!(
        matches!(
            outcome,
            super::catalogue::CatalogueWriteBack::UpdatedExisting
        ),
        "the row is updated in place and its caches were cleared"
    );

    let conn = db.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let previews = conn.get_preview_images(id).expect("reads");
    assert!(
        previews.front.is_none() && previews.top.is_none(),
        "the recolored design must not keep the thumbnail made without its variant"
    );
    drop(conn);
}

#[test]
fn the_open_file_is_the_design_file_or_the_file_it_came_from() {
    use super::{open_design_file, remember_editor_state};
    use crate::gui::editor::state::EditorState;
    use std::{cell::RefCell, path::PathBuf, rc::Rc};

    assert_eq!(open_design_file(), None, "no window");
    let state = Rc::new(RefCell::new(EditorState::fresh()));
    remember_editor_state(&state);
    assert_eq!(open_design_file(), None, "no file");

    state.borrow_mut().set_opened_from("/d/ring.asc".into());
    assert_eq!(open_design_file(), Some(PathBuf::from("/d/ring.asc")));
    state
        .borrow_mut()
        .set_native_location(Some("/d/ring.psdd".into()), None);
    assert_eq!(open_design_file(), Some(PathBuf::from("/d/ring.psdd")));

    let snapshot = Rc::new(RefCell::new(EditorState::fresh()));
    snapshot
        .borrow_mut()
        .set_native_location(Some("/d/ring.autosave.psdd".into()), None);
    remember_editor_state(&snapshot);
    assert_eq!(open_design_file(), None, "a recovery snapshot");

    remember_editor_state(&state);
    let held = state.borrow_mut();
    assert_eq!(open_design_file(), None, "borrowed");
    drop(held);
    crate::gui::window_local::release_all();
}

// --- .gcs export and .gem/.gcs open: see `foreign_files` ---

mod foreign_files;
