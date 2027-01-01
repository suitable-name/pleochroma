//! The lines of `pleochroma-vault` that carry the forbidden spelling of "color".
//!
//! Each entry is one line of a file, its exact trimmed text. All of them are SQL table names of
//! the on-disk schema (the rough-color tables). The SQL and its documentation must name
//! the same tables, including the migration tests that drop them.
//!
//! The texts are built with `c!(before, after)` so that this file does not contain the
//! forbidden spelling itself.

use pleochroma_rules::{Allow, SPELLING};

/// The forbidden spelling with a prefix and a suffix.
macro_rules! c {
    ($before:literal, $after:literal) => {
        concat!($before, "col", "our", $after)
    };
}

const REASON: &str = "Exact SQL table name in the on-disk schema or its documentation.";
const ZONING: &str = "src/db/sqlite/zoning_store.rs";

const PLANS: &str = "src/db/sqlite/saved_rough_plans.rs";
const ZONING_TESTS: &str = "src/db/sqlite/tests/zoning_store.rs";
const FIXTURES: &str = "src/db/sqlite/tests/fixtures.rs";
const PERSONAL: &str = "src/db/sqlite/personal_rows.rs";

const fn entry(path: &'static str, text: &'static str) -> Allow {
    Allow {
        path,
        rule: SPELLING,
        text,
        reason: REASON,
    }
}

/// One entry per breach line.
pub const ALLOW: &[Allow] = &[
    entry(
        "README.md",
        concat!(
            c!("| `rough_", "` / `rough_"),
            c!(
                "",
                "_photo` | The fitted color of a saved rough plan (zoned absorption and fit report, keyed by `plan_id`) and the working-resolution photos it was fitted from (BLOB last). Plain keyed rows without foreign keys |"
            )
        ),
    ),
    entry(
        "src/db/sqlite/open_library_tests.rs",
        concat!(
            c!("\"DROP TABLE rough_", "; DROP TABLE rough_"),
            c!("", "_photo;")
        ),
    ),
    entry(ZONING, c!("CREATE TABLE IF NOT EXISTS rough_", " (")),
    entry(ZONING, c!("CREATE TABLE IF NOT EXISTS rough_", "_photo (")),
    entry(ZONING, c!("FROM rough_", " WHERE plan_id = ?1\",")),
    entry(
        ZONING,
        c!(
            "\"SELECT version, created, zoned_json FROM rough_",
            " WHERE plan_id = ?1\","
        ),
    ),
    entry(ZONING, c!("\"rough_", "\",")),
    entry(ZONING, c!("\"DELETE FROM rough_", "")),
    entry(ZONING, c!("\"rough_", "_photo\",")),
    entry(ZONING, c!("\"DELETE FROM rough_", "_photo")),
    entry(
        ZONING,
        c!(
            "\"INSERT INTO rough_",
            " (plan_id, version, created, zoned_json, fit_json)"
        ),
    ),
    entry(ZONING, c!("\"INSERT INTO rough_", "_photo")),
    entry(PERSONAL, c!("\"rough_", "\",")),
    entry(PERSONAL, c!("\"rough_", "_photo\",")),
    entry(PLANS, c!("\"rough_", "\",")),
    entry(PLANS, c!("\"rough_", "_photo\",")),
    entry(
        FIXTURES,
        c!(
            ".prepare(\"SELECT plan_id FROM rough_",
            " ORDER BY plan_id\")"
        ),
    ),
    entry(ZONING_TESTS, c!("\"rough_", "\",")),
    entry(ZONING_TESTS, c!("\"rough_", "_photo\",")),
    entry(
        ZONING_TESTS,
        c!(
            "\"CREATE TRIGGER refuse_boom BEFORE INSERT ON rough_",
            "_photo"
        ),
    ),
    entry(
        ZONING_TESTS,
        c!(
            "\"INSERT INTO rough_",
            "_photo (plan_id, view, kind, width, height, encoding, data_blob)"
        ),
    ),
    entry(
        ZONING_TESTS,
        concat!(
            c!("\"DROP TABLE rough_", "; DROP TABLE rough_"),
            c!("", "_photo;")
        ),
    ),
];
