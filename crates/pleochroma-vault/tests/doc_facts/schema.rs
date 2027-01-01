//! Source-text facts of the schema and the state words.

use pleochroma_vault::model::render_job::RenderJobState;

const ZONING_STORE: &str = include_str!("../../src/db/sqlite/zoning_store.rs");
const RENDER_JOBS: &str = include_str!("../../src/db/sqlite/render_jobs.rs");
const SCHEMA: &str = include_str!("../../src/db/sqlite/migrations/schema.rs");
const TABLES: &str = include_str!("../../src/db/sqlite/migrations/tables.rs");
const LOCAL_FILTER: &str = include_str!("../../src/local/search/filter.rs");
const SQL_TYPES: &str = include_str!("../../src/db/sqlite/search/types.rs");
const TILT_TESTS: &str = include_str!("../../src/db/sqlite/tilt_curves/tests.rs");
const RENDER_JOBS_STATE: &str = include_str!("../../../pleochroma-render-jobs/src/state.rs");

/// `text` with the line endings of a Windows checkout turned into `\n`.
fn lf(text: &str) -> String {
    text.replace("\r\n", "\n")
}

/// The lines of `text` that are code: no doc comment and no line comment.
fn code_lines(text: &str) -> Vec<String> {
    lf(text)
        .lines()
        .map(str::trim)
        .filter(|line| !line.starts_with("//"))
        .map(str::to_owned)
        .collect()
}

/// The text from the first `from` up to the next `to`; empty when either is missing.
fn between(text: &str, from: &str, to: &str) -> String {
    let text = lf(text);
    text.find(from)
        .and_then(|start| {
            let rest = &text[start..];
            rest.find(to).map(|end| rest[..end].to_owned())
        })
        .unwrap_or_default()
}

/// `load_render_job_zoning` reads without a `PRAGMA table_info` probe, and the
/// only `column_exists` probes of `zoning_store.rs` are the two of the opening migration.
#[test]
fn only_the_zoning_migration_probes_the_columns() {
    let reader = between(
        ZONING_STORE,
        "pub fn load_render_job_zoning",
        "pub fn delete_render_job_zoning",
    );
    assert!(
        reader.contains("read(\"SELECT version"),
        "the reader's query was not found"
    );
    assert!(!reader.contains("column_exists"), "{reader}");
    assert!(!reader.contains("table_info"), "{reader}");
    let migration = between(
        ZONING_STORE,
        "fn migrate_zoning_tables",
        "// ---- rough color",
    );
    assert!(migration.contains("Self::column_exists("), "{migration}");
    let probes = code_lines(ZONING_STORE)
        .iter()
        .filter(|line| line.contains("column_exists("))
        .count();
    // The migration probes the two columns it adds (`render_job_zoning.version`
    // and `material_zoning.adopted`); no reader probes any.
    assert_eq!(probes, 2, "the two probes of the migration, none elsewhere");
    let in_migration = code_lines(&migration)
        .iter()
        .filter(|line| line.contains("column_exists("))
        .count();
    assert_eq!(in_migration, probes, "every probe sits in the migration");
}

/// A list never reads the snapshot, and the table definition puts `revision`
/// in front of `snapshot_version` and `snapshot`; the opening migration moves it for a table
/// whose `revision` column is last.
#[test]
fn the_render_jobs_definition_has_the_revision_before_the_snapshot() {
    let columns = between(RENDER_JOBS, "const META_COLUMNS", ";");
    assert!(columns.contains("revision"), "{columns}");
    assert!(!columns.contains("snapshot"), "{columns}");
    let table = between(SCHEMA, "CREATE TABLE IF NOT EXISTS render_jobs", ");");
    let at = |name: &str| table.find(name).unwrap_or_else(|| panic!("no {name}"));
    assert!(at("revision INTEGER") < at("snapshot_version"), "{table}");
    assert!(at("snapshot_version") < at("snapshot TEXT"), "{table}");
    let migrate = between(
        TABLES,
        "fn migrate_render_jobs_table",
        "fn migrate_ri_ranges_table",
    );
    assert!(
        migrate.contains("self.move_render_job_revision_before_snapshot()"),
        "{migrate}"
    );
}

/// The state words of `pleochroma-render-jobs` (`JobState::as_str`), which does
/// not depend on the vault, are the stored words the vault's `RenderJobState` names: the same
/// variants with the same texts, in the same order, and `JobState::parse` reads exactly those words
/// back to the variant of the same name. The two tables stay separate on purpose: the vault's
/// `render_jobs.state` column and the worker's job state file are two stored formats that agree.
/// A word changed, added or misspelled in one place fails here.
#[test]
fn the_render_job_state_words_are_the_vault_words() {
    let as_str = between(RENDER_JOBS_STATE, "pub const fn as_str", "pub fn parse");
    let pairs: Vec<(String, String)> = as_str
        .lines()
        .filter_map(|line| {
            let (variant, word) = line.trim().strip_prefix("Self::")?.split_once(" => \"")?;
            Some((variant.to_owned(), word.strip_suffix("\",")?.to_owned()))
        })
        .collect();
    let vault: Vec<(String, String)> = RenderJobState::ALL
        .iter()
        .map(|state| (format!("{state:?}"), state.as_str().to_owned()))
        .collect();
    assert!(!pairs.is_empty(), "the pattern found nothing:\n{as_str}");
    assert_eq!(pairs, vault);
    let parse = between(RENDER_JOBS_STATE, "pub fn parse", "pub const fn label");
    let arms: Vec<(String, String)> = parse
        .lines()
        .filter_map(|line| {
            let (word, variant) = line
                .trim()
                .strip_prefix('"')?
                .split_once("\" => Some(Self::")?;
            Some((variant.strip_suffix("),")?.to_owned(), word.to_owned()))
        })
        .collect();
    assert_eq!(
        arms, vault,
        "parse reads back exactly the vault's words:\n{parse}"
    );
}

/// The in-memory search does not spell the `"All"` convention of its own: its
/// `Filter::new` calls `filter_text`, and the literal appears once in that file and not at all in
/// the SQL search's `types.rs`, which re-exports the function.
#[test]
fn the_filter_text_convention_is_written_once() {
    let local: Vec<String> = code_lines(LOCAL_FILTER)
        .into_iter()
        .filter(|line| line.contains("\"All\""))
        .collect();
    assert_eq!(local.len(), 1, "{local:?}");
    assert!(local[0].contains("text != \"All\""), "{local:?}");
    let new = between(
        LOCAL_FILTER,
        "pub(super) fn new(",
        "/// Whether `record` passes",
    );
    assert!(new.contains("filter_text(gear_filter)"), "{new}");
    assert!(new.contains("filter_text(shape_filter)"), "{new}");
    assert!(
        code_lines(LOCAL_FILTER)
            .iter()
            .any(|line| line.contains("shape: filter_text(shape_filter)"))
    );
    assert!(
        code_lines(SQL_TYPES)
            .iter()
            .all(|line| !line.contains("\"All\"")),
        "types.rs spells the convention again"
    );
    assert!(
        code_lines(SQL_TYPES)
            .iter()
            .any(|line| line.contains("pub use crate::local::search::filter_text;"))
    );
}

/// No test of `tilt_curves/tests.rs` ends with a manual `drop(db)` and
/// `remove_file`; `TempDb` removes the file.
#[test]
fn the_tilt_curve_tests_leave_the_file_removal_to_the_temp_database() {
    let code = code_lines(TILT_TESTS);
    assert!(code.len() > 100, "the test file was not read");
    assert!(code.iter().all(|line| !line.contains("remove_file")));
    assert!(code.iter().all(|line| line != "drop(db);"));
}
