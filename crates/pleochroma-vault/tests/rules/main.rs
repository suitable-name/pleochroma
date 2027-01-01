//! The rules test of `pleochroma-vault`, in two parts.
//!
//! The whole tree (`src`, `tests`, the README and the manifest) must have every `.rs` file
//! reached by a module declaration and be well encoded. The listed files
//! of this crate are held to file length, spelling, wording and encoding. Existing lint
//! attributes are a deferred owner cleanup, so this test does not cover them.
//!
//! The allow list of the first part is empty: no breach of those two rules exists today. The
//! second part allows only the SQL table names of `rules/allow_spelling.rs`. A listed file that
//! does not exist fails the second part, because the scan cannot read it.

mod allow_spelling;
mod comments;

use std::path::Path;

use pleochroma_rules::{
    Allow, AllowFile, Breach, ENCODING, FORBIDDEN_SPELLING, LINT_ATTRIBUTE, SPELLING, Scan, SourceText,
    UNWIRED_FILE, WORDING,
};

/// The reason of the allowed term. The text names no forbidden word: the wording rule reads the
/// string literals of this file too.
const FIXTURE: &str = "The second of three test entries named after Greek letters (or the Greek-letter ray name in a doc comment); not a release status.";

const fn wording(path: &'static str) -> AllowFile {
    AllowFile {
        path,
        rule: WORDING,
        term: concat!("be", "ta"),
        reason: FIXTURE,
    }
}

/// The listed files that carry the term on purpose.
const WORDING_FILES: &[AllowFile] = &[
    wording("src/db/sqlite/materials.rs"),
    wording("src/db/sqlite/search/count_tests.rs"),
    wording("src/db/sqlite/tests/frosting.rs"),
    wording("src/db/sqlite/tests/pattern_store.rs"),
    wording("src/db/sqlite/tests/planner_exclusions.rs"),
    wording("src/db/sqlite/tests/render_job_update.rs"),
    wording("src/db/sqlite/tests/ri_ranges.rs"),
];

/// Breaches of the whole-crate part that stay on purpose: one entry per place, with a reason.
const WHOLE_CRATE_ALLOW: &[Allow] = &[];

/// The files of this crate that are held to the text rules.
const HELD_TO_THE_TEXT_RULES: &[&str] = &[
    // One line per file.
    "src/db/sqlite/tests/record_loaders.rs",
    "src/db/sqlite/tests/statement_trace.rs",
    "src/db/sqlite/tests/blob_order_wiring.rs",
    "src/local/native_design/storage.rs",
    "src/db/sqlite/design_file_storage.rs",
    "src/db/sqlite/repairs.rs",
    "src/db/sqlite/tests/design_file_storage.rs",
    "src/model/surface_finish.rs",
    "src/local/surface_finish.rs",
    "tests/doc_facts/schema.rs",
    "src/db/sqlite/search/types.rs",
    "src/local/search/filter.rs",
    "src/local/search.rs",
    "src/db/sqlite/render_jobs_table_tests.rs",
    "src/db/sqlite/migrations/render_job_revision.rs",
    "tests/doc_facts/test_modules.rs",
    "src/db/sqlite/tests/search.rs",
    "src/db/sqlite/tests/render_job_revision_migration.rs",
    "src/db/sqlite/tests/planner_exclusions.rs",
    "src/db/sqlite/mirror_state.rs",
    "src/db/sqlite/entries/snapshot.rs",
    "src/db/sqlite/undecodable_rows_tests.rs",
    "src/db/sqlite/open_order_tests.rs",
    "src/db/sqlite/search/predicate/tests.rs",
    "tests/doc_facts/file_lengths.rs",
    "src/db/sqlite/search/stats.rs",
    "src/db/sqlite/search/display.rs",
    "src/db/sqlite/search/predicate.rs",
    "src/db/sqlite/search/query.rs",
    "src/db/sqlite/search/count_tests.rs",
    "src/db/sqlite/open_library_tests.rs",
    "src/local/native_design/stored_file_tests.rs",
    "src/db/sqlite/prepared.rs",
    "src/db/sqlite/hand_edit_tests.rs",
    "tests/doc_facts/tool_line.rs",
    "src/model/render_job.rs",
    "src/db/sqlite/entries/import.rs",
    "src/db/sqlite/tests/design_side_migrations.rs",
    "src/model/solid_hull.rs",
    "src/local/naming.rs",
    "src/model/solid_extents.rs",
    "src/local/same_design.rs",
    "src/model/tag.rs",
    "src/db/sqlite/planner_exclusions.rs",
    "src/db/sqlite/design_lighting.rs",
    "src/db/sqlite/cut_progress.rs",
    "src/db/sqlite/variants.rs",
    "src/db/sqlite/migrations/schema.rs",
    "src/db/sqlite/migrations/mod.rs",
    "src/db/sqlite/migrations/tables.rs",
    "src/db/sqlite/tests/entries.rs",
    "tests/doc_facts/readme.rs",
    "src/db/sqlite/tests/readme_tables.rs",
    "src/db/sqlite/entries/edit.rs",
    "src/model/metadata_update.rs",
    "src/db/sqlite/tests/shape_vocabulary_seed.rs",
    "src/db/sqlite/tests/small_costs.rs",
    "src/db/sqlite/zoning_store.rs",
    "src/db/sqlite/personal_rows.rs",
    "src/local/measure.rs",
    "src/local/reimport.rs",
    "src/local/native_design/tests.rs",
    "src/local/inclusion_effects.rs",
    "src/db/sqlite/tests/inclusion_effects_text.rs",
    "src/db/sqlite/tests/stone_choice_store.rs",
    "src/db/sqlite/entries/detail.rs",
    "src/db/sqlite/tests/mod.rs",
    "src/db/sqlite/render_jobs/words.rs",
    "src/db/sqlite/color_variant_store.rs",
    "src/db/sqlite/previews.rs",
    "src/db/sqlite/solid_hull.rs",
    "src/db/sqlite/solid_extents.rs",
    "src/db/sqlite/frosting.rs",
    "src/db/sqlite/ri_ranges.rs",
    "src/db/sqlite/tests/design_side_data.rs",
    "src/db/sqlite/tests/color_variant_store.rs",
    "src/db/sqlite/tests/pattern_store.rs",
    "src/db/sqlite/previews/tests.rs",
    "src/db/sqlite/pattern_store.rs",
    "src/db/sqlite/tests/zoning_store.rs",
    "src/db/sqlite/migrations/blob_order.rs",
    "src/db/sqlite/search/mod.rs",
    "src/db/sqlite/tests/search/display.rs",
    "src/local/design_file.rs",
    "src/local/search/tests.rs",
    "src/db/sqlite/mod.rs",
    "src/local/search/parity_tests.rs",
    "src/local/reimport_tests.rs",
    "src/db/sqlite/tests/import_identity.rs",
    "src/db/sqlite/tests/performance.rs",
    "src/local/tests.rs",
    "src/local/native_design.rs",
    "src/local/mod.rs",
    "src/local/importer.rs",
    "src/local/error.rs",
    "tests/doc_facts/stores.rs",
    "src/db/sqlite/solid_extents/tests.rs",
    "src/db/sqlite/tests/ri_ranges.rs",
    "src/db/sqlite/tests/frosting.rs",
    "src/db/sqlite/tests/render_job_guards.rs",
    "src/db/sqlite/tests/saved_rough_plans_children.rs",
    "src/db/sqlite/tests/fixtures.rs",
    "src/db/sqlite/tags.rs",
    "src/db/sqlite/saved_rough_plans.rs",
    "src/db/sqlite/saved_rough_plans/tests.rs",
    "tests/rules/allow_spelling.rs",
    "src/db/sqlite/entries/read.rs",
    "src/db/sqlite/entries/lookups.rs",
    "src/model/damaged.rs",
    "src/db/sqlite/entries/read/tests.rs",
    "src/db/sqlite/tests/materials.rs",
    "src/db/sqlite/tests/provenance_migration.rs",
    "src/db/sqlite/tests/migrations_blob_order.rs",
    "src/db/sqlite/tests/fingerprint_migration.rs",
    "src/db/sqlite/tests/connection.rs",
    "src/db/sqlite/tests/search/bulk.rs",
    "src/db/sqlite/tests/schema_compare.rs",
    "src/db/sqlite/tests/migrations.rs",
    "src/db/sqlite/tests/schema_migrations.rs",
    "src/db/sqlite/tests/detail.rs",
    "src/db/sqlite/tilt_curves.rs",
    "src/db/sqlite/tilt_curves/tests.rs",
    "tests/model_api.rs",
    "src/db/sqlite/render_jobs/claim.rs",
    "src/db/sqlite/materials.rs",
    "src/db/sqlite/render_jobs.rs",
    "src/db/sqlite/surface_finish.rs",
    "src/db/sqlite/inclusion_effects.rs",
    "src/db/sqlite/tests/surface_finish.rs",
    "src/db/sqlite/tests/materials_name_case.rs",
    "src/db/sqlite/tests/render_job_update.rs",
    "src/db/sqlite/preview_material.rs",
    "src/db/sqlite/preview_axis.rs",
    "tests/rules/main.rs",
    "tests/doc_facts/main.rs",
    "tests/doc_facts/readme_migrations.rs",
    "README.md",
];

#[test]
fn every_source_file_is_wired_and_well_encoded() {
    let scan = Scan::standard(Path::new(env!("CARGO_MANIFEST_DIR")));
    let breaches: Vec<Breach> = scan
        .check()
        .expect("the crate sources can be read")
        .into_iter()
        .filter(|breach| breach.rule == UNWIRED_FILE || breach.rule == ENCODING)
        .collect();
    pleochroma_rules::assert_breaches_allowed(&breaches, WHOLE_CRATE_ALLOW);
}

// No module of the crate (`src`, `tests`, `benches`, `examples`, the build script)
// names its file with a path attribute; the module tree matches the folder tree.
pleochroma_rules::path_attribute_test!(no_module_names_its_file_with_a_path_attribute);

#[test]
fn the_listed_files_follow_the_text_rules() {
    let base = Path::new(env!("CARGO_MANIFEST_DIR"));
    assert!(
        !HELD_TO_THE_TEXT_RULES.is_empty(),
        "an empty file list would test nothing"
    );
    let mut scan = Scan::new(base);
    for file in HELD_TO_THE_TEXT_RULES {
        assert!(
            base.join(file).is_file(),
            "listed file does not exist: {file}"
        );
        scan = scan.file(file);
    }
    let breaches: Vec<Breach> = scan
        .check()
        .expect("the listed files can be read")
        .into_iter()
        .filter(|breach| breach.rule != LINT_ATTRIBUTE)
        .collect();
    pleochroma_rules::assert_breaches_allowed_in_files(
        &breaches,
        allow_spelling::ALLOW,
        WORDING_FILES,
    );
}

/// The nearest-preset code of `model/material_match.rs` has no lint attribute (`#[expect]`
/// or `#[allow]`) any more; the code is written so that none is needed.
#[test]
fn the_material_match_code_carries_no_lint_attribute() {
    let base = Path::new(env!("CARGO_MANIFEST_DIR"));
    let breaches: Vec<Breach> = Scan::new(base)
        .file("src/model/material_match.rs")
        .check()
        .expect("the file can be read")
        .into_iter()
        .filter(|breach| breach.rule == LINT_ATTRIBUTE)
        .collect();
    pleochroma_rules::assert_breaches_allowed(&breaches, &[]);
}

#[test]
fn every_spelling_allow_entry_names_the_rule_a_reason_and_the_spelling() {
    assert!(!allow_spelling::ALLOW.is_empty());
    for entry in allow_spelling::ALLOW {
        assert_eq!(entry.rule, SPELLING);
        assert_ne!(entry.reason.trim(), "");
        assert!(
            entry.text.to_ascii_lowercase().contains(FORBIDDEN_SPELLING),
            "{}",
            entry.text
        );
    }
}

const SNAPSHOT_FILE: &str = "src/test_designs.rs";

/// The only places of `src` that remove a file: `(file, number of calls, why)`. The database
/// fixtures are owned by the guard of `tests/fixtures.rs`.
const REMOVE_FILE_ALLOW: &[(&str, usize, &str)] = &[
    (
        "src/db/sqlite/tests/fixtures.rs",
        2,
        "the guard removes the database and its siblings, and the stale sweep removes old files",
    ),
    (
        "src/db/sqlite/render_jobs/claim.rs",
        7,
        "the claim and probe lock files: the claim's and the probe's own cleanup, and tests that \
         remove a lock file they placed or replace one as the act under test",
    ),
    (
        SNAPSHOT_FILE,
        1,
        "the snapshot removes its newly reserved destination if observation or copying fails",
    ),
];

/// The only places of `src` that remove a folder: `(file, number of calls, why)`. A test folder
/// is owned by the `TempDir` guard of `tests/fixtures.rs`.
const REMOVE_DIR_ALLOW: &[(&str, usize, &str)] = &[(
    "src/db/sqlite/tests/fixtures.rs",
    1,
    "the folder guard removes its folder when it is dropped",
)];

/// The only file of `src` that asks for the system temp folder.
const TEMP_DIR_FILE: &str = "src/db/sqlite/tests/fixtures.rs";

/// Calls to `name` in code with comments and strings already blanked.
fn count_calls(code: &str, name: &str) -> usize {
    code.match_indices(name)
        .filter(|&(at, _)| code[at + name.len()..].trim_start().starts_with('('))
        .count()
}

/// A temporary database has one owner, the guard of `tests/fixtures.rs`: no other file
/// of `src` asks for the temp folder. File removal is confined to the guard, an act under
/// test, or a failed operation that owns the file it just created. Removing a test database
/// after the assertions would leak it when an assertion fails.
#[test]
fn temporary_databases_have_one_owner() {
    // The counter sees a call in code and ignores one in a comment or a text.
    let sample = "std::fs::remove_file (a); // remove_file(b)\nlet t = \"remove_file(c)\";";
    let code = pleochroma_rules::code_view("sample.rs", sample);
    assert_eq!(count_calls(&code, "remove_file"), 1);

    let base = Path::new(env!("CARGO_MANIFEST_DIR"));
    let files = Scan::new(base)
        .dir("src")
        .walk()
        .expect("the sources can be read");
    let mut remove_counts: Vec<(String, usize)> = Vec::new();
    let mut remove_dir_counts: Vec<(String, usize)> = Vec::new();
    let mut temp_dir_files: Vec<String> = Vec::new();
    for file in files.iter().filter(|file| {
        Path::new(&file.path)
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("rs"))
    }) {
        let Some(text) = file.text() else { continue };
        let code = pleochroma_rules::code_view(&file.path, text);
        if file.path == SNAPSHOT_FILE {
            let source = SourceText::new(SNAPSHOT_FILE, text).expect("snapshot source is Rust");
            let body = source
                .block_after("fn snapshot_library_observed(")
                .expect("the snapshot function has a body");
            let body_code = pleochroma_rules::code_view(SNAPSHOT_FILE, &body);
            assert_eq!(count_calls(&body_code, "remove_file"), 1, "{body}");
            assert!(body_code.contains("fs::remove_file(&target)"), "{body}");
        }
        let removes = count_calls(&code, "remove_file");
        if removes > 0 {
            remove_counts.push((file.path.clone(), removes));
        }
        let dir_removes = count_calls(&code, "remove_dir_all");
        if dir_removes > 0 {
            remove_dir_counts.push((file.path.clone(), dir_removes));
        }
        if code.contains("env::temp_dir") {
            temp_dir_files.push(file.path.clone());
        }
    }

    assert_eq!(
        temp_dir_files,
        [TEMP_DIR_FILE],
        "only the temp-database guard asks for the temp folder"
    );
    let expected: Vec<(String, usize)> = REMOVE_FILE_ALLOW
        .iter()
        .map(|(file, count, _)| ((*file).to_owned(), *count))
        .collect();
    let mut expected_sorted = expected;
    expected_sorted.sort();
    assert_eq!(
        remove_counts, expected_sorted,
        "`remove_file(` appears outside the allow list, or an allow row no longer matches"
    );
    let expected_dirs: Vec<(String, usize)> = REMOVE_DIR_ALLOW
        .iter()
        .map(|(file, count, _)| ((*file).to_owned(), *count))
        .collect();
    assert_eq!(
        remove_dir_counts, expected_dirs,
        "`remove_dir_all(` appears outside the folder guard, or its allow row no longer matches"
    );
    for (file, count, reason) in REMOVE_DIR_ALLOW.iter().chain(REMOVE_FILE_ALLOW) {
        assert!(base.join(file).is_file(), "allowed file is gone: {file}");
        assert!(*count > 0, "{file}");
        assert_ne!(reason.trim(), "", "{file}");
    }
}
