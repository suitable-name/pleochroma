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
//! - [`render_job_guarded`]: the writes that look at the rows they write over, and the batches.
//! - [`render_job_guards`]: the revision, state and type guards on a render job's writes.
//! - [`render_job_revision_migration`]: the `render_jobs.revision` column, fresh and migrated.
//! - [`render_job_update`]: the guarded render-job update and its refusals.
//! - [`ri_ranges`]: the stored RI ranges, the "Mine" list and the stale-version list.
//! - [`pattern_store`]: the color pattern side tables (material pattern, zoning, presets).
//! - [`color_variant_store`]: the color variant table.
//! - [`stone_choice_store`]: the stone choice table (`stone_pose_choice`).
//! - [`zoning_store`]: the rough-color and material-zoning side tables.
//! - [`import_identity`]: the hand-edit and file-field sets of an entry, the one-transaction
//!   import, and the lookup of a local file name.
//! - [`import_store`]: `store_import`, which writes everything of one import in one
//!   transaction.
//! - [`unresolved_material`]: the mark of a design without a usable preview material, and the
//!   one-time removal of stand-in previews.
//! - [`saved_rough_plans_children`]: the rough color and stone choices of a deleted saved
//!   rough plan, and the rollback of a failed delete.
//! - [`inclusion_effects_text`]: the stored inclusion-effects text an older build wrote in
//!   another form, rewritten when the library is opened for writing.
//! - [`design_file_storage`]: a stored `.psdd` without the payloads its rows hold -- the save
//!   chokepoint, the one-time repair of an older library and the `library_repairs` markers.
//! - [`adopted_mark`]: the `adopted` mark of a material's zones, on a library from before it.
//! - [`guarded_material`]: the checked writer of everything stored under a material's name.
//! - [`blob_order_wiring`]: the child row count check that refuses a blob-last rebuild.
//! - [`record_loaders`]: the record loaders of the entries, details and previews.
//! - [`statement_trace`]: the statements the zoning, render-job and stone-choice readers run.
//! - [`readme_tables`]: the README's table list against the tables a library really has.
//! - [`small_costs`]: the small per-call costs of the read paths, pinned by mechanism.
//! - [`timing_text_search`]: the timing tool for the library text search (what the `fold`
//!   callback and the notes subquery cost per design), on synthetic in-memory libraries.

mod adopted_mark;
mod blob_order_wiring;
mod color_variant_store;
mod connection;
mod design_file_storage;
mod design_side_data;
mod design_side_migrations;
mod detail;
mod entries;
mod fingerprint_migration;
pub mod fixtures;
mod frosting;
mod guarded_material;
mod import_identity;
mod import_store;
mod inclusion_effects_text;
mod materials;
mod materials_inclusions;
mod materials_name_case;
mod migrations;
mod migrations_blob_order;
mod pattern_store;
mod performance;
mod planner_exclusions;
mod provenance_migration;
mod readme_tables;
mod record_loaders;
mod render_job_guarded;
mod render_job_guards;
mod render_job_revision_migration;
mod render_job_update;
mod ri_ranges;
mod saved_rough_plans_children;
mod schema_compare;
mod schema_migrations;
mod search;
mod shape_vocabulary_seed;
mod small_costs;
mod statement_trace;
mod stone_choice_store;
mod surface_finish;
mod timing_text_search;
mod unresolved_material;
mod zoning_store;
