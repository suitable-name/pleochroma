//! Integration tests for [`super::Database`], split by topic:
//!
//! - [`fixtures`]: the temp-DB path helper and pre-migration schema seeder shared by
//!   more than one topic below.
//! - [`migrations`]: column-retype/add migrations against `diagram_entries`/
//!   `diagram_details` (numeric retype, `source_id`, designer/attachment columns).
//! - [`migrations_blob_order`]: the blob-columns-last rebuilds of `diagram_details` and
//!   `diagram_tilt_curves`, the blob-first `diagram_previews` rebuilt by its own migrations, the
//!   orphan, rollback and unknown-column cases.
//! - [`fingerprint_migration`]: the `params_fingerprint` column of `diagram_previews` and
//!   `diagram_tilt_curves`, including a cache row whose design is gone.
//! - [`schema_compare`]: a migrated library has the columns, order and indexes of a fresh one.
//! - [`shape_vocabulary_seed`]: the shape vocabulary seed writes only the names it lacks.
//! - [`schema_migrations`]: table/index/vocabulary-level migrations (shape vocabulary,
//!   `ignored` plus its side tables, tilt-curve aggregate pruning, the solid-extent,
//!   solid-hull, rough-plan and planner-exclusion tables, `sql_identifier`).
//! - [`materials`]: `custom_gem_materials` column migrations and the
//!   `save_custom_material` round trip.
//! - [`materials_inclusions`]: the same for the default crystal-axis columns, the per-axis
//!   dispersion text and the inclusion columns.
//! - [`materials_name_case`]: one custom material per name, whatever its letter case (save,
//!   delete, and the merge of rows an earlier build stored twice).
//! - [`detail`][]: `save_diagram_detail`/`update_diagram_metadata`/
//!   `get_derived_from_title`.
//! - [`entries`]: rename, `updated_at` bump semantics, `url`
//!   rewrite, delete cascade, and the `ignored` flag.
//! - [`search`]: the library search/filter surface and attribute-range stats.
//! - [`performance`]: tilt-performance filtering, including the SQL-narrowing
//!   soundness property against a brute-force scan.
//! - [`connection`]: WAL/`open_read_only`/`:memory:` connection behaviour, the read connection
//!   of a shared handle, and the writer generation.
//! - [`planner_exclusions`]: the Rough Planner exclusion mark -- toggling, the sorted
//!   readers, and its independence from `updated_at`, re-saves, deletes and `ignored`.
//! - [`design_side_data`]: saved variants, cutting progress and the lighting choice,
//!   keyed by the design's UUID rather than by a catalogue entry.
//! - [`design_side_migrations`]: those three tables on a fresh database, on one that
//!   lacks them, and across repeated opens.
//! - [`frosting`]: the frosting of a library design (`diagram_frosting`) -- round trip,
//!   replacing, cascade, migration of an old database and the read-only reader.
//! - [`surface_finish`]: the surface finish of a library design (`diagram_surface_finish`,
//!   `diagram_edge_abrasion`) -- round trip, replacing, cascade, migration and backfill.
//! - [`provenance_migration`]: the `diagram_previews` material size and source columns,
//!   and the one-off marking of design-file designs' cached results as outdated.
//! - [`render_job_guards`]: the revision, state and type guards on a render job's writes.
//! - [`render_job_revision_migration`]: the `render_jobs.revision` column, fresh and migrated.
//! - [`render_job_update`]: the guarded render-job update and its refusals.
//! - [`ri_ranges`]: the stored RI ranges, the "Mine" list and the stale-version list.
//! - [`pattern_store`]: the color pattern side tables (material pattern, zoning, presets).
//! - [`color_variant_store`]: the color variant table.
//! - [`stone_choice_store`]: the stone choice table (`stone_pose_choice`).
//! - [`zoning_store`]: the rough-colour and material-zoning side tables.
//! - [`import_identity`]: the hand-edit and file-field sets of an entry, the one-transaction
//!   import, and the lookup of a local file name.
//! - [`saved_rough_plans_replace`]: replacing a saved rough plan by name, in place.

mod color_variant_store;
mod connection;
mod design_side_data;
mod design_side_migrations;
mod detail;
mod entries;
mod fingerprint_migration;
pub(in crate::db::sqlite) mod fixtures;
mod frosting;
mod import_identity;
mod materials;
mod materials_inclusions;
mod materials_name_case;
mod migrations;
mod migrations_blob_order;
mod pattern_store;
mod performance;
mod planner_exclusions;
mod provenance_migration;
mod render_job_guards;
mod render_job_revision_migration;
mod render_job_update;
mod ri_ranges;
mod saved_rough_plans_children;
mod saved_rough_plans_replace;
mod schema_compare;
mod schema_migrations;
mod search;
mod shape_vocabulary_seed;
mod stone_choice_store;
mod surface_finish;
mod timing_text_search;
mod zoning_store;
