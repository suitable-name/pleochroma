//! The crate `pleochroma-vault` owns the job table: the window crate holds no statement on it
//! and calls none of the writes that do not look at the row they write over.

use pleochroma_cut_test_support::app_source::production_sources;
use pleochroma_rules::{SourceText, flat};

use super::hits;

/// The statements on the job table that only the vault holds.
const STATEMENTS: &[&str] = &[
    "UPDATE main.render_jobs",
    "UPDATE render_jobs",
    "CREATE TABLE render_jobs",
];

/// The writes of the vault that do not look at the row they write over.
const UNGUARDED: &[&str] = &[
    "set_render_job_state(",
    "set_render_job_progress(",
    "set_render_job_result(",
];

/// The statements on the job table and the unguarded writes in `source`.
fn places(source: &SourceText) -> Vec<String> {
    let mut found = Vec::new();
    for literal in source.literals() {
        let text = flat(&literal.text);
        for statement in STATEMENTS {
            if text.contains(statement) {
                found.push(format!("{}: {statement}", source.path()));
            }
        }
    }
    found.extend(
        hits("render_job_writes", source, UNGUARDED)
            .into_iter()
            .map(|hit| format!("{}: {}", hit.path, hit.text)),
    );
    found
}

#[test]
fn the_queue_writes_its_rows_through_the_library() {
    let found: Vec<String> = production_sources()
        .iter()
        .flat_map(|source| places(&source.without_test_items(&[])))
        .collect();
    assert_eq!(found, [] as [String; 0]);

    let sample = SourceText::new(
        "a.rs",
        "fn f() {\n    let update = \"UPDATE main.render_jobs SET label = ?1\";\n    \
         let table = \"CREATE TABLE render_jobs (job_id INTEGER)\";\n    \
         db.set_render_job_state(1, state, None, 2);\n}\n",
    )
    .unwrap_or_else(|| panic!("read sample"));
    assert_eq!(places(&sample).len(), 3);
}
