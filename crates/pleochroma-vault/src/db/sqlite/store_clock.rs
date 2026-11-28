//! The timestamp conventions of the library tables, named in one place.
//!
//! A table keeps one convention, and every writer of that table goes through the one helper of
//! the convention:
//!
//! - **Unix seconds from the caller.** The writer takes `now` (or the time of the event) as a
//!   parameter, so a test pins the time and one clock serves a whole user action. Tables:
//!   `render_jobs` (`created_at`, `updated_at`, `started_at`, `finished_at`), `saved_rough_plans`
//!   (`created_at`, `updated_at`), `design_lighting` (`updated_at`), `design_variants`
//!   (`created_at`), `diagram_previews` (`preview_generated_at`) and the solid extents and hull
//!   (`measured_at`).
//! - **Unix seconds from the vault's own clock.** `diagram_entries.updated_at`, which is also the
//!   revision stamp the preview write compares; it is advanced by the entry writers in
//!   `entries` through one function, `unix_now`.
//! - **UTC text from the database clock.** `material_color_variants` (`created_utc`,
//!   `updated_utc`), through [`NOW_UTC`] only. The text is `YYYY-MM-DDTHH:MM:SSZ`, so it sorts
//!   in time order.
//!
//! The stale-write guards differ for a reason of their own and are described where they are
//! written: `Database::save_preview_images` and `Database::solid_extents_epoch`.

/// The SQLite expression for "now" as UTC text (`YYYY-MM-DDTHH:MM:SSZ`).
pub(super) const NOW_UTC: &str = "strftime('%Y-%m-%dT%H:%M:%SZ', 'now')";
