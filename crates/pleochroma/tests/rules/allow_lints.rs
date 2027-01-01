//! The one lint attribute that `pleochroma` keeps.
//!
//! The hard rules forbid `allow` and `expect` attributes. The list
//! holds the one owner-approved exception: the Android-only expectation at the top of
//! `src/lib.rs`. An entry covers exactly one breach, by its exact text, and an entry that
//! matches no breach fails the test.

use pleochroma_rules::{Allow, LINT_ATTRIBUTE};

/// The breach text of the Android attribute in `src/lib.rs`: its lines, each trimmed and joined
/// by one space.
const ANDROID_EXPECT: &str = "#![cfg_attr( target_os = \"android\", expect( clippy::missing_const_for_thread_local, reason = \"clippy false alarm on Android: the thread-local initializers are const already; the desktop steps check this lint\" ) )]";

/// The allowed breaches of the crate.
pub const ALLOW: &[Allow] = &[Allow {
    path: "src/lib.rs",
    rule: LINT_ATTRIBUTE,
    text: ANDROID_EXPECT,
    reason: "clippy::missing_const_for_thread_local is a false alarm on Android only; the desktop steps check the lint (owner-approved exception).",
}];
