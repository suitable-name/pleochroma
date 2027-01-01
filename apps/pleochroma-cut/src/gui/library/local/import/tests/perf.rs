//! Manual perf and stress probes, all `#[ignore]`d.
//!
//! They time the per-file parse-and-measure cost, and import an adversarial corpus into a fresh
//! database and into a scratch copy of a real catalogue.

use super::{
    super::{apply_measured_metadata, confirm::count_pending_collisions},
    run_import_catching_panics, verify_every_imported_id_reads_back,
};
use crate::gui::library::local::helpers::test_support::{
    VALID_ASC, open_temp_db, temp_db_path_for_test, temp_dir_for_test,
};
use pleochroma_formats::asc::hostile_inputs::HOSTILE_ASC;
use pleochroma_vault::{db::sqlite::Database, local, model::filter::RangeFilter};
use std::sync::{Arc, Mutex};

/// Perf probe: the cost of parsing and measuring one file, to judge whether the steps
/// would be visible to a user (roughly 100 ms is the usual perceptible threshold).
/// `#[ignore]`d because it is a timing measurement, not a correctness test. Run with
/// `cargo test -p pleochroma-cut -- --ignored perf_probe --nocapture`.
#[test]
#[ignore = "manual perf probe, not for CI"]
fn perf_probe_single_file_parse_and_measure_cost() {
    const ITERATIONS: u32 = 500;
    let t0 = std::time::Instant::now();
    for _ in 0..ITERATIONS {
        let mut parsed = local::import_asc("trichecker.asc", VALID_ASC, None).expect("valid .asc");
        apply_measured_metadata(&mut parsed.detail);
    }
    let elapsed = t0.elapsed();
    eprintln!(
        "parse + apply_measured_metadata: {elapsed:?} total over {ITERATIONS} iterations, \
             {:?} average",
        elapsed / ITERATIONS
    );
}

// --- Manual stress probes against a scratch copy of a real catalogue ---
//
// These tests are `#[ignore]`d and not part of the ordinary `cargo test -p pleochroma-cut
// --lib` run. They read a copy of a real-layout catalogue named by the
// `PLEOCHROMA_SCRATCH_DB` environment variable, never the real catalogue itself, and run the
// whole `import_path` batch loop against that migrated data. Run explicitly with, e.g.:
// `PLEOCHROMA_SCRATCH_DB=C:\path\to\scratch.sqlite cargo test -p pleochroma-cut --lib \
//  -- --ignored --nocapture manual_import`

/// Writes every hostile input of the reader's tests into `dir`, as `<name>.asc`.
fn write_hostile_files(dir: &std::path::Path) {
    for (name, content) in HOSTILE_ASC {
        std::fs::write(dir.join(format!("{name}.asc")), content)
            .unwrap_or_else(|e| panic!("write manual-probe fixture '{name}': {e}"));
    }
}

/// Writes up to about 300 `.asc` files, rebuilt from the catalogue's stored angle settings.
///
/// The rebuild uses `local::reconstruct_asc_schedule_checked` and `pleochroma_formats::asc`.
///
/// Entries that yield no schedule, or fail to rebuild, are skipped. Returns how many were written.
fn write_catalogue_derived_corpus(db: &Arc<Mutex<Database>>, dir: &std::path::Path) -> usize {
    let items = {
        let conn = db.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        conn.search_diagrams_page("", None, None, &RangeFilter::default(), None, 5000)
            .expect("search_diagrams_page must succeed against the migrated catalog")
    };
    if items.is_empty() {
        return 0;
    }
    let stride = (items.len() / 300).max(1);
    let mut written = 0usize;
    for item in items.iter().step_by(stride) {
        let meta = {
            let conn = db.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            conn.get_diagram_full_meta(item.id)
                .unwrap_or_else(|e| panic!("get_diagram_full_meta({}) failed: {e}", item.id))
        };
        let Some(meta) = meta else { continue };
        let Ok(Some(rebuilt)) = local::reconstruct_asc_schedule_checked(&local::ReconstructInput {
            title: &meta.title,
            refractive_index: meta.refractive_index.as_deref(),
            fallback_refractive_index: 1.54,
            index_gear: meta.index_gear.as_deref(),
            symmetry_order: meta.symmetry_order.as_deref(),
            mirror: meta.mirror_symmetry,
            angle_settings: &meta.angle_settings,
        }) else {
            continue;
        };
        let Ok(text) = pleochroma_formats::asc::to_asc_string(&rebuilt.schedule) else {
            continue;
        };
        std::fs::write(dir.join(format!("catalogue_entry_{}.asc", item.id)), text)
            .unwrap_or_else(|e| panic!("write catalog-derived corpus file: {e}"));
        written += 1;
    }
    written
}

/// Writes two `.asc` + `.psdd` design-file pairs, each from a solved template.
///
/// The templates are in `pleochroma_cut_core::templates::TEMPLATES`. The `.asc` comes from
/// `pleochroma_cut_core::native::catalogue_asc`, the design file from
/// `pleochroma_cut_core::native::design_to_string`.
fn write_design_pairs(dir: &std::path::Path) {
    for (i, spec) in pleochroma_cut_core::templates::TEMPLATES
        .iter()
        .take(2)
        .enumerate()
    {
        let design = pleochroma_cut_core::design::Design::new(
            pleochroma_cut_core::preform::PreformSpec::cylinder(
                spec.gear_teeth.unsigned_abs() as usize,
                1.5,
                1.0,
                1.5,
            ),
            spec.schedule_meta(),
            spec.tiers(),
        );
        design
            .solve()
            .unwrap_or_else(|e| panic!("template {:?} failed to solve: {e:?}", spec.name));
        let asc_filename = format!("template_{i}.asc");
        let asc = pleochroma_cut_core::native::catalogue_asc(&design, None, None)
            .unwrap_or_else(|e| panic!("catalogue_asc for template {:?}: {e}", spec.name));
        std::fs::write(dir.join(&asc_filename), &asc.asc_text)
            .unwrap_or_else(|e| panic!("write {asc_filename}: {e}"));
        let design_text = pleochroma_cut_core::native::design_to_string(
            &design,
            None,
            &pleochroma_cut_core::native::DesignExtras::default(),
        )
        .unwrap_or_else(|e| panic!("design_to_string for template {:?}: {e}", spec.name));
        std::fs::write(dir.join(format!("template_{i}.psdd")), design_text)
            .unwrap_or_else(|e| panic!("write template_{i}.psdd: {e}"));
    }
}

/// Stress probe on a copy of the catalogue named by `PLEOCHROMA_SCRATCH_DB`.
///
/// The original is never opened or written. The copy is a throwaway temp file, opened with
/// [`Database::new`]. The corpus holds catalogue-derived `.asc` files, the adversarial inputs,
/// design-file pairs, one garbage design file and one 0-byte `.asc`. The directory is imported
/// recursively and every imported row must read back. Then it is imported again, to exercise
/// the collision path.
///
/// Skips itself, without failing, when `PLEOCHROMA_SCRATCH_DB` is unset or names a missing file.
#[test]
#[ignore = "manual: needs a real-layout scratch catalog named by PLEOCHROMA_SCRATCH_DB"]
fn manual_import_stress_against_the_migrated_scratch_catalogue() {
    let Ok(scratch_path) = std::env::var("PLEOCHROMA_SCRATCH_DB") else {
        pleochroma_cut_test_support::skip::report(
            "manual_import_stress_against_the_migrated_scratch_catalogue",
            "PLEOCHROMA_SCRATCH_DB is not set",
        );
        return;
    };
    if !std::path::Path::new(&scratch_path).is_file() {
        pleochroma_cut_test_support::skip::report(
            "manual_import_stress_against_the_migrated_scratch_catalogue",
            "the scratch catalog does not exist",
        );
        return;
    }

    let db_path = temp_db_path_for_test("scratch_migrated");
    std::fs::copy(&scratch_path, &db_path)
        .unwrap_or_else(|e| panic!("copy the scratch catalog to a scratch temp file: {e}"));
    // `Database::new` runs every migration against this copy.
    let db = open_temp_db(db_path);

    let corpus_dir = temp_dir_for_test("scratch_corpus");
    let catalogue_written = write_catalogue_derived_corpus(&db, &corpus_dir);
    write_hostile_files(&corpus_dir);
    write_design_pairs(&corpus_dir);
    std::fs::write(corpus_dir.join("garbage_design.asc"), VALID_ASC)
        .expect("write garbage_design.asc");
    std::fs::write(
        corpus_dir.join("garbage_design.psdd"),
        "\u{0}not valid toml {{{",
    )
    .expect("write garbage_design.psdd");
    std::fs::write(corpus_dir.join("zero_byte.asc"), []).expect("write zero_byte.asc");

    eprintln!(
        "manual scratch-catalog import stress: {catalogue_written} catalog-derived .asc + \
         {} adversarial inputs + 2 template design pairs + 1 garbage design file + 1 zero-byte file, \
         corpus at {}",
        HOSTILE_ASC.len(),
        corpus_dir.display()
    );

    let outcome = run_import_catching_panics(&db, &corpus_dir).unwrap_or_else(|panic_msg| {
        panic!(
            "import_path PANICKED against the migrated scratch catalog (this is exactly the \
             crash this probe exists to catch): {panic_msg}"
        )
    });
    eprintln!(
        "first import: {}\nimported_ids.len()={} had_failures={} had_collision={}",
        outcome.report.summary(),
        outcome.report.imported_ids().len(),
        outcome.report.has_failures(),
        outcome.report.had_collision()
    );
    verify_every_imported_id_reads_back(&db, outcome.report.imported_ids());

    let (collisions, total) = count_pending_collisions(&db, &corpus_dir, true);
    eprintln!("count_pending_collisions after first import: {collisions}/{total}");

    let second = run_import_catching_panics(&db, &corpus_dir).unwrap_or_else(|panic_msg| {
        panic!("import_path PANICKED on the second (collision) pass: {panic_msg}")
    });
    eprintln!(
        "second import (collision pass): {}\nimported_ids.len()={} had_failures={} had_collision={}",
        second.report.summary(),
        second.report.imported_ids().len(),
        second.report.has_failures(),
        second.report.had_collision()
    );
    verify_every_imported_id_reads_back(&db, second.report.imported_ids());

}

/// Stress probe on a fresh empty database.
///
/// The corpus is that of [`manual_import_stress_against_the_migrated_scratch_catalogue`]
/// without the catalogue-derived files, which need existing rows. A crash that only occurs on
/// the migrated schema can then be told apart from one on a fresh database. Template solving
/// and the worker thread make it slow, hence `#[ignore]`.
#[test]
#[ignore = "manual: template-solving + worker-thread stress probe, not for the default run"]
fn manual_import_stress_against_a_fresh_empty_db() {
    let db_path = temp_db_path_for_test("empty_stress");
    let db = open_temp_db(db_path);

    let corpus_dir = temp_dir_for_test("empty_stress_corpus");
    write_hostile_files(&corpus_dir);
    write_design_pairs(&corpus_dir);
    std::fs::write(corpus_dir.join("garbage_design.asc"), VALID_ASC)
        .expect("write garbage_design.asc");
    std::fs::write(
        corpus_dir.join("garbage_design.psdd"),
        "\u{0}not valid toml {{{",
    )
    .expect("write garbage_design.psdd");
    std::fs::write(corpus_dir.join("zero_byte.asc"), []).expect("write zero_byte.asc");

    let outcome = run_import_catching_panics(&db, &corpus_dir).unwrap_or_else(|panic_msg| {
        panic!("import_path PANICKED against a fresh empty database: {panic_msg}")
    });
    eprintln!(
        "fresh-db import: {}\nimported_ids.len()={} had_failures={} had_collision={}",
        outcome.report.summary(),
        outcome.report.imported_ids().len(),
        outcome.report.has_failures(),
        outcome.report.had_collision()
    );
    verify_every_imported_id_reads_back(&db, outcome.report.imported_ids());

}

/// Stress probe on a migrated scratch catalogue opened with [`Database::open_read_only`].
///
/// That is the connection shape `Database::new`'s `immutable=1` fallback can produce for a
/// read-only file. Every write failure must surface as a `had_failures` entry, not as a panic
/// or a silent success.
#[test]
#[ignore = "manual: needs a real-layout scratch catalog named by PLEOCHROMA_SCRATCH_DB"]
fn manual_import_against_a_read_only_scratch_catalogue_surfaces_errors_not_panics() {
    let Ok(scratch_path) = std::env::var("PLEOCHROMA_SCRATCH_DB") else {
        pleochroma_cut_test_support::skip::report(
            "manual_import_against_a_read_only_scratch_catalogue_surfaces_errors_not_panics",
            "PLEOCHROMA_SCRATCH_DB is not set",
        );
        return;
    };
    if !std::path::Path::new(&scratch_path).is_file() {
        pleochroma_cut_test_support::skip::report(
            "manual_import_against_a_read_only_scratch_catalogue_surfaces_errors_not_panics",
            "the scratch catalog does not exist",
        );
        return;
    }

    let db_path = temp_db_path_for_test("scratch_readonly");
    std::fs::copy(&scratch_path, &db_path)
        .unwrap_or_else(|e| panic!("copy the scratch catalog to a scratch temp file: {e}"));
    let db_path_str = db_path.to_str().expect("temp path is valid UTF-8");
    // Open read-write once to run every migration before opening the same file read-only.
    drop(Database::new(Some(db_path_str)).expect("migrate the scratch catalog"));

    // Opened without SQLITE_OPEN_CREATE, rather than by making the file read-only, which
    // would have to be undone before the temp file could be removed.
    let db = Arc::new(Mutex::new(
        Database::open_read_only(db_path_str).unwrap_or_else(|e| {
            panic!("open_read_only must succeed against a read-only file: {e}")
        }),
    ));

    let corpus_dir = temp_dir_for_test("scratch_readonly_corpus");
    std::fs::write(corpus_dir.join("one.asc"), VALID_ASC).expect("write one.asc");

    let outcome = run_import_catching_panics(&db, &corpus_dir).unwrap_or_else(|panic_msg| {
        panic!("import_path PANICKED against a read-only database: {panic_msg}")
    });
    eprintln!("read-only db import: {}", outcome.report.summary());
    assert!(
        outcome.report.has_failures(),
        "importing into a read-only database must fail cleanly (a save error), not silently \
         succeed: {}",
        outcome.report.summary()
    );
    assert!(
        outcome.report.imported_ids().is_empty(),
        "a read-only database must not report anything as imported"
    );

}
