//! Shared help data for every Pleochroma front end: the user manual's Markdown block
//! parser and the glossary's pure term functions.
//!
//! The manual itself (its embedded chapter files, topic registry and stored glossary
//! list) belongs to the desktop app. This module carries the parts that are pure
//! standard-library code so the browser and the desktop read the same manual text and
//! the same glossary entries in the same way.
//!
//! - [`markdown`]: the block parser (headings and anchors, lists, tables, code, quotes)
//!   and the plain-text helpers;
//! - [`glossary`]: Appendix A as terms -- parsing, aliases, lookup, ranking -- and
//!   [`glossary::without_chapter_references`] for a front end without the manual.

pub mod glossary;
pub mod markdown;
