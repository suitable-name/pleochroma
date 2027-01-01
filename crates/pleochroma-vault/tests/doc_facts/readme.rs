//! Doc facts of the `db/sqlite` core: the README names the migrations the code runs
//! and the fields of `RangeFilter`.

use super::{Fact, Rel, check, values_after, words_with_prefix};

const README: &str = include_str!("../../README.md");
const FILTER: &str = include_str!("../../src/model/filter.rs");
const SQLITE_MOD: &str = include_str!("../../src/db/sqlite/mod.rs");
const DETAIL: &str = include_str!("../../src/model/detail.rs");
const ENTRY: &str = include_str!("../../src/model/entry.rs");
const ENTRIES_MOD: &str = include_str!("../../src/db/sqlite/entries/mod.rs");
const ENTRIES_DETAIL: &str = include_str!("../../src/db/sqlite/entries/detail.rs");
const ENTRIES_IMPORT: &str = include_str!("../../src/db/sqlite/entries/import.rs");
const SEARCH_QUERY: &str = include_str!("../../src/db/sqlite/search/query.rs");
const FIXTURES: &str = include_str!("../../src/db/sqlite/tests/fixtures.rs");
/// Test files that open a library in `:memory:` (the README's test paragraph says some tests do).
const MEMORY_TESTS: [&str; 2] = [
    include_str!("../../src/db/sqlite/tests/entries.rs"),
    include_str!("../../src/db/sqlite/tests/connection.rs"),
];

/// Every file that defines a `migrate_*` method.
pub const MIGRATION_SOURCES: [&str; 19] = [
    SQLITE_MOD,
    include_str!("../../src/db/sqlite/name_index.rs"),
    include_str!("../../src/db/sqlite/catalogue_identity.rs"),
    include_str!("../../src/db/sqlite/material_override.rs"),
    include_str!("../../src/db/sqlite/design_file_storage.rs"),
    include_str!("../../src/db/sqlite/migrations/render_job_revision.rs"),
    include_str!("../../src/db/sqlite/migrations/mod.rs"),
    include_str!("../../src/db/sqlite/migrations/tables.rs"),
    include_str!("../../src/db/sqlite/migrations/blob_order.rs"),
    include_str!("../../src/db/sqlite/materials.rs"),
    include_str!("../../src/db/sqlite/mirror_state.rs"),
    include_str!("../../src/db/sqlite/preview_axis.rs"),
    include_str!("../../src/db/sqlite/surface_finish.rs"),
    include_str!("../../src/db/sqlite/inclusion_effects.rs"),
    include_str!("../../src/db/sqlite/zoning_store.rs"),
    include_str!("../../src/db/sqlite/pattern_store.rs"),
    include_str!("../../src/db/sqlite/color_variant_store.rs"),
    include_str!("../../src/db/sqlite/frosting.rs"),
    include_str!("../../src/db/sqlite/stone_choice_store.rs"),
];

/// The text of `text` after the first `from` and before the next `to`; empty when either is
/// missing, which fails the row that reads it.
fn between<'a>(text: &'a str, from: &str, to: &str) -> &'a str {
    text.find(from).map_or("", |start| {
        let rest = &text[start + from.len()..];
        rest.find(to).map_or("", |end| &rest[..end])
    })
}

/// The README's migration chain: the section from its heading to the list of transactional ones.
fn readme_chain() -> &'static str {
    between(
        README,
        "## Migrations",
        "Which migrations are transactional:",
    )
}

/// The names (without `migrate_`) the README's chain mentions.
fn readme_migration_names() -> Vec<String> {
    words_with_prefix(readme_chain(), "migrate_")
        .into_iter()
        .map(|name| name.trim_start_matches("migrate_").to_owned())
        .collect()
}

/// Every migration the README's chain names is a method of the code.
#[test]
fn the_readme_chain_names_only_migrations_that_exist() {
    let defined: Vec<String> = MIGRATION_SOURCES
        .iter()
        .flat_map(|source| values_after(source, "fn migrate_"))
        .collect();
    check(&[Fact {
        row: "README migration chain: migrate_* names",
        file: "README.md",
        stated: readme_migration_names(),
        rel: Rel::AllIn,
        code: defined,
    }]);
}

/// Every migration `Database::new` runs is named in the README's chain.
#[test]
fn the_readme_chain_names_every_migration_the_code_runs() {
    let run = between(SQLITE_MOD, "fn run_migrations", "Ok(())");
    check(&[Fact {
        row: "run_migrations: db.migrate_* calls",
        file: "src/db/sqlite/mod.rs",
        stated: values_after(run, "db.migrate_"),
        rel: Rel::AllIn,
        code: readme_migration_names(),
    }]);
}

/// The `RangeFilter` shown in the README has the fields of the struct, `has_concave` among them.
#[test]
fn the_readme_shows_every_field_of_the_range_filter() {
    let mut stated = values_after(between(README, "pub struct RangeFilter {", "}"), "pub ");
    let mut code = values_after(between(FILTER, "pub struct RangeFilter {", "\n}"), "pub ");
    stated.sort();
    code.sort();
    check(&[Fact {
        row: "README RangeFilter listing: field names",
        file: "README.md",
        stated,
        rel: Rel::Equal,
        code,
    }]);
}

/// `text` with every run of whitespace as one space, so a sentence wrapped over lines compares
/// as one.
fn flat(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The field names of the struct that `text` opens with `header`.
fn struct_fields(text: &str, header: &str) -> Vec<String> {
    values_after(between(text, header, "\n}"), "pub ")
}

/// What the README says `FullDiagramRecord` lacks and carries is what the struct has: the
/// fields it names as missing belong to `FacetingDiagramDetail` and are not in the record, the
/// ratios, symmetry, designer split, file names and shape category it lists are, and no text
/// says again that the record has no proportion ratios.
#[test]
fn the_readme_states_the_fields_of_the_full_record_as_the_code_has_them() {
    let sentence = between(
        README,
        "returns a `FullDiagramRecord`",
        "`save_diagram_detail` fully",
    );
    let lacks: Vec<String> = values_after(sentence, "but not `")
        .into_iter()
        .chain(values_after(sentence, "/`"))
        .collect();
    let detail = struct_fields(DETAIL, "pub struct FacetingDiagramDetail {");
    let record = struct_fields(ENTRY, "pub struct FullDiagramRecord {");
    check(&[Fact {
        row: "README FullDiagramRecord: the fields it lacks are detail fields",
        file: "README.md",
        stated: lacks.clone(),
        rel: Rel::AllIn,
        code: detail.clone(),
    }]);
    for name in &lacks {
        assert!(
            !record.contains(name),
            "the README says the record lacks `{name}`, the struct has it"
        );
    }
    for name in [
        "hw_ratio",
        "tw_ratio",
        "uw_ratio",
        "pw_ratio",
        "cw_ratio",
        "symmetry_order",
        "mirror_symmetry",
        "designer",
        "source_citation",
        "pdf_file",
        "gem_file",
        "shape_category",
        "frosting",
    ] {
        assert!(record.iter().any(|field| field == name), "{name}");
    }
    assert!(
        !detail.iter().any(|field| field == "frosting"),
        "the README says the record adds the frosting"
    );
    assert!(
        flat(sentence).contains(
            "the proportion ratios, symmetry, designer split, file names and shape category \
             included"
        ),
        "{sentence}"
    );
    assert!(
        !README.contains("fields at all"),
        "the claim that the record has no proportion fields is back"
    );
}

/// The README tells a new migration to go before `migrate_blob_columns_last`, and that
/// migration is the last call of `run_migrations`, so every migration of the chain, the
/// column-adding ones included, runs before it.
#[test]
fn the_readme_names_the_blob_rebuild_as_the_end_of_the_migration_chain() {
    let paragraph = flat(between(
        README,
        "**Adding a new migration**",
        "also raises `WRITER_GENERATION`",
    ));
    let run = between(SQLITE_MOD, "fn run_migrations", "Ok(())");
    let calls = values_after(run, "db.migrate_");
    let last: Vec<String> = calls.last().cloned().into_iter().collect();
    let stated: Vec<String> = words_with_prefix(&paragraph, "migrate_blob")
        .into_iter()
        .map(|name| name.trim_start_matches("migrate_").to_owned())
        .collect();
    check(&[Fact {
        row: "README `Adding a new migration`: the rebuild every column-add goes before",
        file: "README.md",
        stated,
        rel: Rel::Equal,
        code: last,
    }]);
    assert!(
        paragraph.contains("BEFORE `migrate_blob_columns_last`"),
        "{paragraph}"
    );
    assert!(calls.len() > 10, "the chain was read: {calls:?}");
}

/// The README's test paragraph says some tests use `:memory:` and the others a temporary
/// file in the operating system's temp folder that a guard removes: both are so.
#[test]
fn the_readme_test_paragraph_matches_how_the_tests_open_libraries() {
    let paragraph = flat(between(README, "## Testing", "workspace root."));
    let says_memory = paragraph.contains("`:memory:`");
    let uses_memory = MEMORY_TESTS
        .iter()
        .any(|source| source.contains("\":memory:\""));
    check(&[Fact {
        row: "README Testing: some tests use `:memory:`",
        file: "README.md",
        stated: if says_memory {
            vec!["memory".to_owned()]
        } else {
            Vec::new()
        },
        rel: Rel::Equal,
        code: if uses_memory {
            vec!["memory".to_owned()]
        } else {
            Vec::new()
        },
    }]);
    assert!(
        paragraph.contains("temporary SQLite file in the operating system's temp folder"),
        "{paragraph}"
    );
    assert!(FIXTURES.contains("env::temp_dir()") && FIXTURES.contains("impl Drop for"));
}

/// The README does not say a performance filter is decided in SQL alone (it is narrowed in
/// SQL and decided per design in Rust, which the search code does), and does not say importing
/// `.asc` files is the only way rows get into a library (`save_design` and `save_diagram_entry`
/// write designs too, and the README names them).
#[test]
fn the_readme_states_how_filters_are_decided_and_how_rows_get_in_as_the_code_does() {
    assert!(!README.contains("filtered back in application code"));
    assert!(!README.contains("only way rows get"));
    let performance = flat(README);
    assert!(
        performance.contains("then decided per design in Rust from the stored curves"),
        "the README sentence on performance filters is gone"
    );
    check(&[
        Fact {
            row: "README: performance filters are decided per design in Rust",
            file: "README.md",
            stated: values_after(&performance, "then decided per design in "),
            rel: Rel::Equal,
            code: if SEARCH_QUERY.contains("item_satisfies_performance_filters(") {
                vec!["Rust".to_owned()]
            } else {
                Vec::new()
            },
        },
        Fact {
            row: "README: the writers it names for designs exist",
            file: "README.md",
            stated: words_with_prefix(
                between(README, "## Saving a design atomically", "## Mirror-state"),
                "save_",
            ),
            rel: Rel::AllIn,
            code: values_after(ENTRIES_MOD, "pub fn ")
                .into_iter()
                .chain(values_after(ENTRIES_DETAIL, "pub fn "))
                .chain(values_after(ENTRIES_IMPORT, "pub fn "))
                .collect(),
        },
    ]);
}
