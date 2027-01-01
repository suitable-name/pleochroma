//! Doc facts of the README of `pleochroma-vault`: the migration names, the writer
//! generation error and the version columns that the README states, and the stored extents
//! version that a test comment states.

use pleochroma_vault::model::solid_extents::SOLID_EXTENTS_VERSION;

use super::{Fact, Rel, check, values_after, words_with_prefix};

const README: &str = include_str!("../../README.md");
const SQLITE_MOD: &str = include_str!("../../src/db/sqlite/mod.rs");
const BASE_SCHEMA: &str = include_str!("../../src/db/sqlite/base_schema.rs");
const SIDE_SCHEMA: &str = include_str!("../../src/db/sqlite/migrations/schema.rs");
const EXTENTS_TESTS: &str = include_str!("../../src/db/sqlite/solid_extents/tests.rs");

/// Every source that defines a migration method.
fn migration_sources() -> String {
    super::readme::MIGRATION_SOURCES.join("\n")
}

/// The first word of every line: the column names of a `CREATE TABLE` text.
fn first_words(text: &str) -> Vec<String> {
    text.lines()
        .filter_map(|line| line.split_whitespace().next())
        .map(str::to_owned)
        .collect()
}

/// The field names of the struct that starts at the line `header`.
fn struct_fields(source: &str, header: &str) -> Vec<String> {
    source
        .lines()
        .skip_while(|line| !line.trim_start().starts_with(header))
        .skip(1)
        .take_while(|line| line.trim() != "}")
        .filter_map(|line| {
            let field = line.trim().strip_prefix("pub ")?;
            field.split_once(':').map(|(name, _)| name.to_owned())
        })
        .collect()
}

#[test]
fn the_readme_names_only_migration_methods_that_exist() {
    let mut stated = words_with_prefix(README, "migrate_");
    stated.extend(words_with_prefix(README, "create_tables_if_not_exist"));
    stated.extend(words_with_prefix(README, "add_render_job_revision"));
    let defined = values_after(&migration_sources(), "fn ");
    check(&[Fact {
        row: "README: every migration method it names is defined",
        file: "README.md",
        stated,
        rel: Rel::AllIn,
        code: defined,
    }]);
}

/// Every migration method the sources define is named in the README, so a new migration
/// without a README line fails here.
#[test]
fn the_readme_names_every_migration_method_the_sources_define() {
    let sources = migration_sources();
    let mut defined: Vec<String> = values_after(&sources, "fn ")
        .into_iter()
        .filter(|name| name.starts_with("migrate_"))
        .collect();
    defined.sort();
    defined.dedup();
    check(&[Fact {
        row: "README: every migration method defined in the sources is named",
        file: "README.md",
        stated: defined,
        rel: Rel::AllIn,
        code: words_with_prefix(README, "migrate_"),
    }]);
}

#[test]
fn the_readme_states_the_fields_of_the_library_too_new_error() {
    let stated: Vec<String> = README
        .split("LibraryTooNew { ")
        .nth(1)
        .and_then(|rest| rest.split(" }").next())
        .map_or_else(Vec::new, |list| {
            list.split(", ").map(str::to_owned).collect()
        });
    check(&[Fact {
        row: "README: the fields of LibraryTooNew",
        file: "README.md",
        stated,
        rel: Rel::Equal,
        code: struct_fields(SQLITE_MOD, "pub struct LibraryTooNew"),
    }]);
}

#[test]
fn the_readme_names_columns_the_schema_creates() {
    let mut writer = values_after(README, "holds one row, `");
    let mut versions = values_after(README, "`source` and an `");
    versions.extend(values_after(README, "`entry_id`, with a `"));
    versions.extend(values_after(README, "range per design, with the `"));
    versions.sort();
    writer.sort();
    check(&[
        Fact {
            row: "README: the version columns of the side tables",
            file: "README.md",
            stated: versions,
            rel: Rel::AllIn,
            code: first_words(SIDE_SCHEMA),
        },
        Fact {
            row: "README: the column of the library_writer row",
            file: "README.md",
            stated: writer,
            rel: Rel::AllIn,
            code: first_words(BASE_SCHEMA),
        },
    ]);
}

#[test]
fn the_extents_test_names_the_stored_extents_version() {
    check(&[Fact {
        row: "solid_extents tests: the version that no longer reads the old rows",
        file: "src/db/sqlite/solid_extents/tests.rs",
        stated: values_after(EXTENTS_TESTS, "stored measurements that version "),
        rel: Rel::Equal,
        code: vec![SOLID_EXTENTS_VERSION.to_string()],
    }]);
}
