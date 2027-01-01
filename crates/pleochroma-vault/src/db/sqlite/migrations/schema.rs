//! The raw `CREATE TABLE`/`CREATE INDEX` SQL text shared verbatim between a migration and
//! `create_tables_if_not_exist`.
//!
//! Also the frozen list of old columns that
//! [`crate::db::sqlite::Database::migrate_prune_tilt_curve_aggregate_columns`] drops.

use crate::model::performance::global_extreme_column_name;
use std::fmt::Write as _;

/// The indexes the library search predicate needs, created in one place,
/// `create_tables_if_not_exist`, on every open.
///
/// SQLite does not index a `FOREIGN KEY` column by itself, and none of these is the leading
/// column of a primary key, so without them each lookup below scans its table once per
/// candidate design:
///
/// - `angle_settings (detail_id)`: the notes match `EXISTS (... a.detail_id = dd.id AND
///   a.notes LIKE ?)`. That table holds one row per cutting-instruction line of every design.
/// - `angle_settings (detail_id) WHERE notes <> ''`: the same notes match, which says
///   `a.notes <> ''` so the planner can use this partial index. Only the few lines that carry a
///   note are in it, so the notes search walks those instead of every line of the design.
/// - `diagram_tag_links (tag_id)`: the tag-chip filter's `WHERE tag_id = ?`. `tag_id` is the
///   second column of the composite primary key, so its automatic index cannot serve it.
/// - `attached_files (detail_id)`: every "load this design's attachments" fetch
///   ([`crate::db::sqlite::Database::get_diagram_full`] and `get_diagram_full_meta`), and the
///   `ON DELETE CASCADE` sweep that a `diagram_details` delete or re-sync triggers.
pub(in crate::db::sqlite) const SEARCH_INDEXES_SQL: &str = "
    CREATE INDEX IF NOT EXISTS idx_angle_settings_detail_id
        ON angle_settings (detail_id);

    CREATE INDEX IF NOT EXISTS idx_angle_settings_detail_notes
        ON angle_settings (detail_id) WHERE notes <> '';

    CREATE INDEX IF NOT EXISTS idx_diagram_tag_links_tag_id
        ON diagram_tag_links (tag_id);

    CREATE INDEX IF NOT EXISTS idx_attached_files_detail_id
        ON attached_files (detail_id);
";

/// The `CREATE TABLE` text of `diagram_previews` under the table head `$head` (the name, with
/// `IF NOT EXISTS` before it where wanted): the one place its column list is written, for
/// [`DIAGRAM_PREVIEWS_TABLE_SQL`] and [`DIAGRAM_PREVIEWS_REORDERED_TABLE_SQL`].
macro_rules! diagram_previews_table_sql {
    ($head:literal) => {
        concat!(
            "
    CREATE TABLE ",
            $head,
            " (
        entry_id INTEGER PRIMARY KEY,
        preview_material TEXT,
        preview_generated_at INTEGER,
        params_fingerprint TEXT,
        preview_girdle_mm REAL,
        preview_material_source TEXT,
        preview_front BLOB,
        preview_top BLOB,
        FOREIGN KEY (entry_id) REFERENCES diagram_entries (id) ON DELETE CASCADE
    );
"
        )
    };
}

/// `diagram_previews`' full `CREATE TABLE IF NOT EXISTS` text, shared verbatim between
/// [`crate::db::sqlite::Database::migrate_diagram_previews_table`] and
/// `create_tables_if_not_exist` so the two can never define this table differently.
///
/// `preview_material`/`preview_generated_at`/`params_fingerprint` are declared BEFORE the two
/// PNG blobs (`preview_front`/`preview_top`), so a scan that reads them never walks the blob
/// bytes. See [`crate::db::sqlite::Database::migrate_blob_columns_last`].
///
/// `params_fingerprint` is an opaque caller-built string naming what the stored images
/// were rendered with (renderer build, image size, sample count, bounce cap, lighting,
/// material); `NULL` on a row written before the column existed.
/// [`crate::db::sqlite::Database::entry_ids_missing_previews`] compares it with the
/// fingerprint a render made now would carry, so a changed renderer or setting marks the
/// old images outdated instead of leaving them indistinguishable from current ones.
///
/// `preview_girdle_mm` and `preview_material_source` record how `preview_material` was
/// decided (`crate::model::preview::PreviewMaterialState`): the girdle width the
/// material was sized with (`NULL` = not set) and whether the name came from the design's
/// own file (`'design'`) or from the refractive-index pick (`'ri'` or `NULL`).
/// With `'unresolved'` the name records a refused material and the fingerprint records the
/// inputs to that decision. These columns precede the PNG blobs for the staleness scans.
pub(in crate::db::sqlite) const DIAGRAM_PREVIEWS_TABLE_SQL: &str =
    diagram_previews_table_sql!("IF NOT EXISTS diagram_previews");

/// [`DIAGRAM_PREVIEWS_TABLE_SQL`], but naming a `__reordered` staging table (no
/// `IF NOT EXISTS`, since the staging table must never already exist) -- the rebuild target of
/// [`crate::db::sqlite::Database::migrate_diagram_previews_table`] for a table that predates
/// `params_fingerprint` and of
/// [`crate::db::sqlite::Database::migrate_preview_material_provenance`] for one that predates
/// the material provenance pair.
pub(in crate::db::sqlite) const DIAGRAM_PREVIEWS_REORDERED_TABLE_SQL: &str =
    diagram_previews_table_sql!("diagram_previews__reordered");

/// `diagram_solid_extents`' full `CREATE TABLE IF NOT EXISTS` text. Its one place is
/// `create_tables_if_not_exist`, which runs on every open, so a library that lacks the
/// table gets it there; there is no migration of its own.
///
/// No BLOB column, so unlike `diagram_previews`/`diagram_tilt_curves` there is no
/// `__reordered` staging variant and no entry in
/// [`crate::db::sqlite::Database::migrate_blob_columns_last`]. The six extents columns
/// are all NULL for a "measured, unusable" row; `measured_at` is Unix seconds, like
/// `diagram_tilt_curves.generated_at`.
pub(in crate::db::sqlite) const DIAGRAM_SOLID_EXTENTS_TABLE_SQL: &str = "
    CREATE TABLE IF NOT EXISTS diagram_solid_extents (
        entry_id INTEGER PRIMARY KEY,
        width_caliper REAL,
        length_caliper REAL,
        width_axis REAL,
        length_axis REAL,
        height REAL,
        volume REAL,
        source TEXT NOT NULL,
        measured_at INTEGER NOT NULL,
        extents_version INTEGER NOT NULL,
        FOREIGN KEY (entry_id) REFERENCES diagram_entries (id) ON DELETE CASCADE
    );
";

/// `diagram_solid_hull`'s full `CREATE TABLE IF NOT EXISTS` text. Its one place is
/// `create_tables_if_not_exist`, which runs on every open; there is no migration of its own.
///
/// `vertices` is a packed BLOB of little-endian `[f32; 3]` triples, declared LAST per
/// the house convention (see [`crate::db::sqlite::Database::migrate_blob_columns_last`]).
/// A new table created with the BLOB last from the start needs no `__reordered` staging
/// variant.
pub(in crate::db::sqlite) const DIAGRAM_SOLID_HULL_TABLE_SQL: &str = "
    CREATE TABLE IF NOT EXISTS diagram_solid_hull (
        entry_id INTEGER PRIMARY KEY,
        hull_version INTEGER NOT NULL,
        vertex_count INTEGER NOT NULL,
        measured_at INTEGER NOT NULL,
        vertices BLOB NOT NULL,
        FOREIGN KEY (entry_id) REFERENCES diagram_entries (id) ON DELETE CASCADE
    );
";

/// `saved_rough_plans`' full `CREATE TABLE IF NOT EXISTS` text, shared verbatim
/// between [`crate::db::sqlite::Database::migrate_saved_rough_plans_table`] and
/// `create_tables_if_not_exist`.
///
/// `summary` (the one-line list description, see
/// [`crate::model::saved_rough_plan::SavedRoughPlanMeta::summary`]) sits before the
/// large `payload` text so reading it never walks the payload's overflow pages; a table
/// that predates it gets the column appended by the migration instead.
pub(in crate::db::sqlite) const SAVED_ROUGH_PLANS_TABLE_SQL: &str = "
    CREATE TABLE IF NOT EXISTS saved_rough_plans (
        plan_id INTEGER PRIMARY KEY AUTOINCREMENT,
        name TEXT NOT NULL,
        created_at INTEGER NOT NULL,
        updated_at INTEGER NOT NULL,
        payload_version INTEGER NOT NULL,
        summary TEXT,
        payload TEXT NOT NULL
    );
";

/// The `saved_rough_plans` column a table created before list summaries lacks.
pub(in crate::db::sqlite) const SAVED_ROUGH_PLANS_SUMMARY_COLUMN: &str = "summary";

/// `render_jobs`' full `CREATE TABLE IF NOT EXISTS` text (plus its queue-order index),
/// shared verbatim between [`crate::db::sqlite::Database::migrate_render_jobs_table`] and
/// `create_tables_if_not_exist`.
///
/// `summary` is the one-line list description written when a job is added, so a list
/// never reads a snapshot. `snapshot` (the job file as opaque JSON text) is the large column,
/// declared after every column a list reads. There is no foreign key: a job outlives its
/// design.
///
/// `revision` counts the edits of a job: it starts at 0 and every edit raises it by one, so a
/// writer that read a row can tell that another edit landed in between. It is declared before
/// `snapshot_version` and `snapshot`, because a list reads it and a column behind the snapshot
/// is reached only through the snapshot's overflow pages. A table that predates it gets it
/// appended by `ALTER TABLE ... ADD COLUMN`
/// ([`crate::db::sqlite::Database::add_render_job_revision`]) and is then rebuilt into this order
/// ([`crate::db::sqlite::Database::move_render_job_revision_before_snapshot`]).
pub(in crate::db::sqlite) const RENDER_JOBS_TABLE_SQL: &str = "
    CREATE TABLE IF NOT EXISTS render_jobs (
        job_id INTEGER PRIMARY KEY AUTOINCREMENT,
        position INTEGER NOT NULL,
        kind TEXT NOT NULL CHECK (kind IN ('still', 'tilt_video')),
        label TEXT NOT NULL,
        summary TEXT NOT NULL DEFAULT '',
        state TEXT NOT NULL DEFAULT 'queued'
            CHECK (state IN ('queued', 'running', 'paused', 'done', 'failed', 'cancelled')),
        frames_done INTEGER NOT NULL DEFAULT 0,
        frames_total INTEGER NOT NULL,
        output_path TEXT NOT NULL,
        result_path TEXT,
        error_text TEXT,
        created_at INTEGER NOT NULL,
        updated_at INTEGER NOT NULL,
        started_at INTEGER,
        finished_at INTEGER,
        revision INTEGER NOT NULL DEFAULT 0,
        snapshot_version INTEGER NOT NULL,
        snapshot TEXT NOT NULL
    );

    CREATE INDEX IF NOT EXISTS idx_render_jobs_position ON render_jobs (position, job_id);
";
/// `ri_ranges`' full `CREATE TABLE IF NOT EXISTS` text, shared verbatim between
/// [`crate::db::sqlite::Database::migrate_ri_ranges_table`] and `create_tables_if_not_exist`.
///
/// One row per design: the traced refractive-index range, with the `threshold_version` it was
/// computed with and a hash of the design's facet planes. A side table cascading off
/// `diagram_entries`, like [`DIAGRAM_PLANNER_EXCLUSIONS_TABLE_SQL`]; no BLOB column. `n_low`
/// and `n_high` are `NULL` when that end is not bounded. `n0_e4` is the design's own refractive
/// index the range was traced at, in ten-thousandths (the range depends on it, so a design shown
/// in another material is traced again); `NULL` in a row stored before the column existed, which
/// matches no index and is therefore traced again once. The column is declared in this text for a
/// fresh database and added by [`crate::db::sqlite::Database::migrate_ri_ranges_table`] to an
/// older one.
pub(in crate::db::sqlite) const RI_RANGES_TABLE_SQL: &str = "
    CREATE TABLE IF NOT EXISTS ri_ranges (
        entry_id INTEGER PRIMARY KEY,
        planes_hash INTEGER NOT NULL,
        threshold_version INTEGER NOT NULL,
        n_low REAL,
        n_high REAL,
        n0_e4 INTEGER,
        FOREIGN KEY (entry_id) REFERENCES diagram_entries (id) ON DELETE CASCADE
    );
";

/// `diagram_planner_exclusions`' full `CREATE TABLE IF NOT EXISTS` text. Its one place is
/// `create_tables_if_not_exist`, which runs on every open; there is no migration of its own.
///
/// One row per design the Rough Planner must leave out of its candidate set; the mere
/// presence of the row is the flag, so the table carries no other column and no BLOB. It
/// is a side table rather than a column on `diagram_entries` so that setting or clearing
/// the flag never touches the entry row (see
/// [`crate::db::sqlite::Database::set_planner_excluded`] for why that matters).
pub(in crate::db::sqlite) const DIAGRAM_PLANNER_EXCLUSIONS_TABLE_SQL: &str = "
    CREATE TABLE IF NOT EXISTS diagram_planner_exclusions (
        entry_id INTEGER PRIMARY KEY,
        FOREIGN KEY (entry_id) REFERENCES diagram_entries (id) ON DELETE CASCADE
    );
";

/// `diagram_frosting`'s full `CREATE TABLE IF NOT EXISTS` text. Its one place is
/// `create_tables_if_not_exist`, which runs on every open; there is no migration of its own.
///
/// One row per frosted tier of a library design, keyed by `entry_id` and the tier's position
/// in the design's schedule. `facet_slots` is the comma-separated, ascending list of the
/// frosted facets' slots in the tier's index list, or the empty text for a tier frosted as a
/// whole. A design without frosting has no row, which is also what every design that
/// predates the table reads as. A side table cascading off `diagram_entries` (not
/// `diagram_details`, which a re-sync deletes and reinserts), like
/// [`DIAGRAM_PLANNER_EXCLUSIONS_TABLE_SQL`]: no BLOB column, so no `__reordered` variant.
pub(in crate::db::sqlite) const DIAGRAM_FROSTING_TABLE_SQL: &str = "
    CREATE TABLE IF NOT EXISTS diagram_frosting (
        entry_id INTEGER NOT NULL,
        tier INTEGER NOT NULL,
        facet_slots TEXT NOT NULL DEFAULT '',
        PRIMARY KEY (entry_id, tier),
        FOREIGN KEY (entry_id) REFERENCES diagram_entries (id) ON DELETE CASCADE
    );
";

/// `design_variants`' full `CREATE TABLE`/`CREATE INDEX IF NOT EXISTS` text. Its one place is
/// `create_tables_if_not_exist`, which runs on every open; there is no migration of its own.
///
/// Keyed by the design's UUID (`design_uuid`), NOT by `entry_id`: a design opened from a
/// file that was never in the catalogue has no entry, and the UUID is the one identity
/// every design has (see [`crate::model::design_key`]). So there is no `FOREIGN KEY` to
/// `diagram_entries`, and deleting an entry leaves its variants alone.
///
/// `parent_variant_id` points back into this table with `ON DELETE SET NULL`: deleting a
/// variant detaches its children instead of deleting them. `design_text` is the large
/// column of a row, so the preview BLOB is declared after it and the columns a list
/// reads come before both.
pub(in crate::db::sqlite) const DESIGN_VARIANTS_TABLE_SQL: &str = "
    CREATE TABLE IF NOT EXISTS design_variants (
        variant_id INTEGER PRIMARY KEY AUTOINCREMENT,
        design_uuid TEXT NOT NULL,
        name TEXT NOT NULL,
        parent_variant_id INTEGER REFERENCES design_variants (variant_id) ON DELETE SET NULL,
        created_at INTEGER NOT NULL,
        note TEXT,
        design_text TEXT NOT NULL,
        thumbnail_png BLOB
    );

    CREATE INDEX IF NOT EXISTS idx_design_variants_design_uuid
        ON design_variants (design_uuid);
";

/// `design_cut_progress`' full `CREATE TABLE IF NOT EXISTS` text; its one place is
/// `create_tables_if_not_exist`.
///
/// One row per step a cutter marked done, keyed by the design's UUID and the step's key
/// (a tier id). `step_signature` fingerprints the step's cutting values at the time, so a
/// screen can show a mark as out of date once the design changed. Like
/// [`DESIGN_VARIANTS_TABLE_SQL`] it has no `FOREIGN KEY` to `diagram_entries`.
pub(in crate::db::sqlite) const DESIGN_CUT_PROGRESS_TABLE_SQL: &str = "
    CREATE TABLE IF NOT EXISTS design_cut_progress (
        design_uuid TEXT NOT NULL,
        step_key TEXT NOT NULL,
        step_signature TEXT NOT NULL,
        done_at INTEGER NOT NULL,
        PRIMARY KEY (design_uuid, step_key)
    );
";

/// `design_lighting`'s full `CREATE TABLE IF NOT EXISTS` text; its one place is
/// `create_tables_if_not_exist`.
///
/// At most one row per design: the lighting preset it was last shown under. The settings
/// are an opaque JSON text the application writes (this crate does not know the lighting
/// model), so a change to that model needs no migration here. Like
/// [`DESIGN_VARIANTS_TABLE_SQL`] it has no `FOREIGN KEY` to `diagram_entries`.
pub(in crate::db::sqlite) const DESIGN_LIGHTING_TABLE_SQL: &str = "
    CREATE TABLE IF NOT EXISTS design_lighting (
        design_uuid TEXT PRIMARY KEY,
        preset_name TEXT NOT NULL,
        settings_json TEXT NOT NULL,
        updated_at INTEGER NOT NULL
    );
";

/// `tags`/`diagram_tag_links`' full `CREATE TABLE IF NOT EXISTS` text; its one place is
/// `create_tables_if_not_exist`, which runs on every open.
pub(in crate::db::sqlite) const TAG_TABLES_SQL: &str = "
    CREATE TABLE IF NOT EXISTS tags (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        name TEXT NOT NULL UNIQUE COLLATE NOCASE
    );

    CREATE TABLE IF NOT EXISTS diagram_tag_links (
        entry_id INTEGER NOT NULL,
        tag_id INTEGER NOT NULL,
        PRIMARY KEY (entry_id, tag_id),
        FOREIGN KEY (entry_id) REFERENCES diagram_entries (id) ON DELETE CASCADE,
        FOREIGN KEY (tag_id) REFERENCES tags (id) ON DELETE CASCADE
    );
";

/// Builds `diagram_tilt_curves`' full `CREATE TABLE IF NOT EXISTS` text, including its
/// 6 derived global-extreme columns generated from
/// [`crate::model::performance::all_global_extreme_columns`] (not hand-listed), shared
/// verbatim between the migration path and `create_tables_if_not_exist`. A function,
/// not a `const` like [`DIAGRAM_PREVIEWS_TABLE_SQL`], since the derived-column tail
/// needs iterating `all_global_extreme_columns` at runtime.
///
/// `generated_at`/`params_fingerprint`/`figure_model`/the 6 `perf_*` columns are declared BEFORE the two
/// BLOB columns (`curves`/`curve_image`). See
/// [`crate::db::sqlite::Database::migrate_blob_columns_last`].
///
/// `params_fingerprint` is an opaque caller-built string naming what the stored sweep
/// was computed with (renderer build, lighting pose, material); `NULL` on a row written
/// before the column existed. See [`DIAGRAM_PREVIEWS_TABLE_SQL`] for how it is used.
/// `figure_model` is the number of the figure model the curves were computed with; `NULL` is a
/// row of an older model (see [`TILT_FIGURE_MODEL_TRIGGER_SQL`]).
/// `curve_image` is never written (nothing renders a stored graph); the column stays so
/// that an existing database needs no rebuild to drop it.
pub(in crate::db::sqlite) fn diagram_tilt_curves_table_sql() -> String {
    diagram_tilt_curves_table_sql_named("diagram_tilt_curves", true)
}

/// [`diagram_tilt_curves_table_sql`], but naming a `__reordered` staging table (no
/// `IF NOT EXISTS`, since the staging table must never already exist) --
/// [`crate::db::sqlite::Database::migrate_blob_columns_last`]'s rebuild target for an
/// existing `diagram_tilt_curves` still in its pre-fix, blob-first column order.
/// Shares [`diagram_tilt_curves_table_sql_named`] with [`diagram_tilt_curves_table_sql`]
/// so the two column lists -- in particular the 6 generated `perf_*` names -- can never
/// drift apart.
pub(in crate::db::sqlite) fn diagram_tilt_curves_reordered_table_sql() -> String {
    diagram_tilt_curves_table_sql_named("diagram_tilt_curves__reordered", false)
}

/// Shared by [`diagram_tilt_curves_table_sql`]/[`diagram_tilt_curves_reordered_table_sql`]:
/// builds `CREATE TABLE [IF NOT EXISTS] {table_name} (...)` with `entry_id`,
/// `generated_at`, `params_fingerprint`, `figure_model` and the 6 derived `perf_*` REAL columns
/// first and the `curves`/`curve_image` BLOBs last.
fn diagram_tilt_curves_table_sql_named(table_name: &str, if_not_exists: bool) -> String {
    let if_not_exists = if if_not_exists { "IF NOT EXISTS " } else { "" };
    let mut sql = format!(
        "CREATE TABLE {if_not_exists}{table_name} (
    entry_id INTEGER PRIMARY KEY,
    generated_at INTEGER,
    params_fingerprint TEXT,
    figure_model INTEGER,\n"
    );
    for (metric, extreme) in crate::model::performance::all_global_extreme_columns() {
        let _ = writeln!(
            sql,
            "    {} REAL,",
            global_extreme_column_name(metric, extreme)
        );
    }
    sql.push_str(
        "    curves BLOB,
    curve_image BLOB,
    FOREIGN KEY (entry_id) REFERENCES diagram_entries (id) ON DELETE CASCADE\n);",
    );
    sql
}

/// The name of the trigger of [`TILT_FIGURE_MODEL_TRIGGER_SQL`].
pub(in crate::db::sqlite) const TILT_FIGURE_MODEL_TRIGGER: &str = "clear_tilt_figure_model";

/// The trigger that clears a row's `figure_model` whenever its `curves` are written.
///
/// A library file can be written by a program that does not know the column: its upsert names
/// the columns it knows, so the stamp of the curves it replaces would stay. The writer of this
/// crate sets the stamp again in a second statement of the same transaction
/// ([`crate::db::sqlite::Database::save_tilt_curves`]). Without `IF NOT EXISTS`, so that the
/// text SQLite stores is this one: a program that refuses foreign triggers on a table compares
/// with it.
pub const TILT_FIGURE_MODEL_TRIGGER_SQL: &str = "CREATE TRIGGER clear_tilt_figure_model
AFTER UPDATE OF curves ON diagram_tilt_curves
BEGIN
    UPDATE diagram_tilt_curves SET figure_model = NULL WHERE entry_id = NEW.entry_id;
END";

/// The `diagram_tilt_curves` columns that the current table does not have. They are dropped by
/// [`crate::db::sqlite::Database::migrate_prune_tilt_curve_aggregate_columns`]. A frozen
/// literal list, because the code that once generated these names is gone.
pub(super) const OBSOLETE_TILT_CURVE_AGGREGATE_COLUMNS: &[&str] = &[
    "perf_brilliance_15_min",
    "perf_brilliance_15_max",
    "perf_brilliance_15_mean",
    "perf_extinction_15_min",
    "perf_extinction_15_max",
    "perf_extinction_15_mean",
    "perf_windowing_15_min",
    "perf_windowing_15_max",
    "perf_windowing_15_mean",
    "perf_brilliance_30_min",
    "perf_brilliance_30_max",
    "perf_brilliance_30_mean",
    "perf_extinction_30_min",
    "perf_extinction_30_max",
    "perf_extinction_30_mean",
    "perf_windowing_30_min",
    "perf_windowing_30_max",
    "perf_windowing_30_mean",
    "perf_brilliance_45_min",
    "perf_brilliance_45_max",
    "perf_brilliance_45_mean",
    "perf_extinction_45_min",
    "perf_extinction_45_max",
    "perf_extinction_45_mean",
    "perf_windowing_45_min",
    "perf_windowing_45_max",
    "perf_windowing_45_mean",
    "perf_brilliance_90_mean",
    "perf_extinction_90_mean",
    "perf_windowing_90_mean",
];
