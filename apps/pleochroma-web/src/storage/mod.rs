//! Storage that outlives the tab.
//!
//! `localStorage` holds small keys (settings, guide state, GPU admission records, cutting
//! marks). `IndexedDB` holds the autosaved current design. `sessionStorage` is the same-tab
//! reload fast path and the fallback where the other two are unavailable.
//!
//! # Layers
//!
//! - [`local`] and [`session`]: thin, error-swallowing wrappers over the two
//!   `Storage` objects.
//! - [`small_get`] / [`small_set`] / [`small_remove`]: the policy for small keys.
//!   `localStorage` is tried first. A value found only in `sessionStorage` is migrated
//!   to `localStorage` on its first read.
//! - [`idb`]: the autosaved design (bytes plus a meta record), async, and the schema of the
//!   `pleochroma` database (version 8).
//! - [`color_variants`]: the saved color variants per material (the `color_variants` store
//!   of that database; the same JSON as the desktop vault).
//! - [`custom_materials`]: the cutter's custom-material library (the `custom_materials` store
//!   of that database; one JSON record per material, encoded by
//!   `pleochroma_web_core::custom_material_store`).
//! - [`pattern_presets`]: the cutter's saved Color Pattern presets (the `pattern_presets`
//!   store of that database; the `encode_pattern` text under each preset's stored name).
//! - [`rough_plans`]: the saved Rough Planner plans (the `rough_plans` store of that
//!   database; each plan's `.psrd` text, numbered by its own counter, with what the list
//!   shows of it in the `plan_heads` store).
//! - [`still_jobs`]: the still-picture queue (the `still_*` stores of that database; one
//!   transaction per change, checked against what the stores hold).
//! - [`library`] and [`library_record`]: the design library over `IndexedDB` (entries,
//!   attachments, thumbnails, variants, lighting, quota and persistence). The
//!   record shapes are `pleochroma_web_core::library_record`, pure and tested natively.
//!   Library failures never touch the autosave.
//! - [`marks`] and [`admission`]: caller-typed JSON blobs per stone and per GPU adapter,
//!   over the small-key policy.
//! - [`keys`]: the pure key builders.
//!
//! Nothing here reports to the user; failures go back to the caller to log
//! (`app::diagnostics`) and carry on, and a custom-material record this build cannot read is
//! logged and skipped.

pub mod admission;
pub mod color_variants;
pub mod custom_materials;
pub mod idb;
pub mod keys;
pub mod library;
pub mod local;
pub mod marks;
pub mod pattern_presets;
pub mod rough_plans;
pub mod session;
pub mod still_jobs;

use std::{future::Future, pin::Pin};

/// A future of the page's one thread: it holds the page's values, so it is not `Send`.
pub type LocalFuture<'a, T> = Pin<Box<dyn Future<Output = T> + 'a>>;

/// The library's pure record shapes, keys and error classes (see `library_record`).
pub use pleochroma_web_core::library_record;

/// Reads a small key: `localStorage`, else `sessionStorage`.
///
/// A value found only in `sessionStorage` is the leftover of an earlier build (or of a
/// blocked `localStorage`); when `localStorage` accepts it, it is moved there (copied,
/// then removed from `sessionStorage`) so the migration happens once.
#[must_use]
pub fn small_get(key: &str) -> Option<String> {
    if let Some(value) = local::get(key) {
        return Some(value);
    }
    let value = session::get(key)?;
    if local::set(key, &value) {
        session::remove(key);
    }
    Some(value)
}

/// Writes a small key to `localStorage`, else to `sessionStorage`; `false` when neither
/// took it. A successful `localStorage` write drops any stale `sessionStorage` copy so a
/// later read cannot resurrect it.
pub fn small_set(key: &str, value: &str) -> bool {
    if local::set(key, value) {
        session::remove(key);
        return true;
    }
    session::set(key, value)
}

/// Removes a small key from both stores.
pub fn small_remove(key: &str) {
    local::remove(key);
    session::remove(key);
}
