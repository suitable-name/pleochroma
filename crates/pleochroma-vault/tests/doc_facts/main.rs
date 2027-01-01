//! Doc facts of `pleochroma-vault`: the texts that state a value or a name the code decides.
//!
//! This file is the hub. A row ([`Fact`]) names the text it reads (`file`), the values the text
//! states (`stated`, read out of the text with the helpers below) and the values the code has
//! (`code`). [`check`] fails a row whose pattern found nothing, so a text that drifts away from
//! the pattern cannot pass unnoticed, and a row whose stated and code values differ.
//!
//! The rows live in area modules, one file per area in `tests/doc_facts/<area>.rs`. An
//! integration test target is one crate whose root is this file (`tests/doc_facts/main.rs`), so
//! each area module is declared here with `mod <area>;` below the marker line and its file
//! stands beside this one; the text of a row is read with `include_str!`, relative to the area
//! file (`../../README.md`, `../../src/...`). A new area adds its module line and its rows; no
//! area edits another area's file.

pub use pleochroma_rules::{Fact, Rel, check_facts as check, doc_before, try_check_facts as try_check, values_after, words_with_prefix};

// One mod line per area.
mod head_shadow;
mod test_modules;
mod schema;
mod tool_line;
mod file_lengths;
mod readme_migrations;
mod readme;
mod stores;
