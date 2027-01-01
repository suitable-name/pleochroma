//! Doc facts of `pleochroma-net`: the texts that state a value or a name the code decides.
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
//! file (`../../README.md`, `../../src/...`). A lane adds its module line and its rows; it never
//! edits another area's file.

pub use pleochroma_rules::{Fact, Rel, check_facts as check, doc_before, values_after};

// areas: lanes add one mod line below this line
mod crate_docs;
mod handshake;
mod messages;
mod protocol_ladder;
mod readme_versions;
mod scene_and_client;
mod shader_cache_state;
