# pleochroma-vault

Plain data models, a SQLite-backed store, and local import/export for the user's own
faceting-design library.

Entirely local and offline: the whole dependency list is `anyhow`, `rusqlite`,
`serde`, `tracing`, and `pleochroma-formats` (for reading and writing `.asc` files). There is
no network client here and nothing that reaches outside the process. A library is
built by importing your own `.asc` files and by the callers that save into it (the desktop
app's Save write-back and its mirror sync both write designs through this crate).

## Quick start

```rust
use pleochroma_vault::db::sqlite::Database;
use pleochroma_vault::model::filter::RangeFilter;

let db = Database::new(Some("facet_diagrams.sqlite"))?;

let total = db.get_total_count()?;
let shapes = db.get_unique_shapes()?;

let results = db.search_diagrams("emerald", None, None, &RangeFilter::default())?;
for item in results {
    println!("{}: {}", item.id, item.title);
}
# Ok::<(), anyhow::Error>(())
```

`Database::new(None)` opens (creating if necessary) `facet_diagrams.sqlite` in the
process's current working directory — there is no fixed config-directory location;
the caller decides where the database file lives.

## Architecture

SQLite via `rusqlite` (the workspace-pinned version with the `bundled` feature, so
there is no system SQLite dependency, plus the `functions` feature for the `fold()`
search function below). `Database` (`db::sqlite::Database`) wraps one
`rusqlite::Connection`, opened with `PRAGMA foreign_keys = ON`, WAL journal mode, a 5s
`busy_timeout`, every transaction started with `BEGIN IMMEDIATE`, and -- only when WAL was
actually obtained, since `NORMAL` is crash-safe only under WAL -- `synchronous = NORMAL`.
`Database::path()` names the file a handle opened (`None` for `:memory:`);
`Database::with_read_connection_for(path, &shared, read)` runs a read on a second read-only
connection to that file, and falls back to the shared handle when there is no file or it cannot be
opened. Tables:

| Table | Purpose |
|---|---|
| `diagram_entries` | One row per design: `title`, `url` (**unique** — the dedup key within one source), `design_id`, `source_id`, `ignored`, `created_at`/`updated_at` (a revision stamp: every write strictly advances it, even within one second), `derived_from_entry_id`, `hand_edits` and `file_fields` (two `FieldSet` bit sets a re-import reads: the fields edited by hand, and the fields the last imported file supplied) |
| `diagram_details` | One row per entry (1:1, cascade-deleted with it): shape, refractive index, gear, ratios, volume, facet counts, symmetry, designer split, PDF/GEM attachment names, `concave_tiers`/`concave_facets` counts (`0` for a planar design; `facets_count` keeps its two-component `"55+6"` text), etc. Blob column (`diagram_image_data`) declared last — see "Blob columns last" below |
| `angle_settings` | The cutting-instructions rows for one detail: facet, angle, index, notes, plus nullable `tool`/`tool_line` (the concave tool and its formatted second line; `NULL` for a flat tier) — ordered |
| `attached_files` | Raw file bytes attached to one detail (an original `.asc`, an image, a PDF) — indexed on `detail_id` |
| `custom_gem_materials` | User-defined materials (name, RI, dispersion, birefringence, absorption, crystal system/optical character, per-axis dispersion, specific gravity) |
| `shape_vocabulary` | The canonical shape picker list (`name`, `sort_order`) — seeded from `DEFAULT_SHAPES`, see below |
| `diagram_previews` | Cached preview renders, keyed by `entry_id` (survives a `diagram_details` re-sync), with a `params_fingerprint` naming what they were rendered with (`NULL` on rows that predate it); blob columns last |
| `diagram_tilt_curves` | Cached tilt-performance curves plus 6 precomputed global-min/max columns, keyed by `entry_id`, with a `params_fingerprint` naming what the sweep was computed with (`NULL` on rows that predate it) and `figure_model`, the number of the figure model of the curves (`NULL` for a row of an older model; see "Figure model of the tilt curves"); blob columns last |
| `diagram_solid_extents` | Cached finished-solid extents (widths, length, height, volume) for the Rough Planner, keyed by `entry_id`, with the measurement `source` and an `extents_version`; cascade-deleted with the entry |
| `diagram_solid_hull` | Cached finished-solid convex hull (packed little-endian `f32` vertex triples, BLOB last) for the Rough Planner, keyed by `entry_id`, with a `hull_version`; cascade-deleted with the entry |
| `saved_rough_plans` | Saved Rough Planner plans: `name`, `created_at`/`updated_at`, and a versioned text `payload`; not tied to any entry |
| `diagram_planner_exclusions` | The designs the Rough Planner leaves out of its candidate set: one row per excluded `entry_id`, so the mark is the row's presence, cascade-deleted with the entry. Written by `set_planner_excluded` without touching `diagram_entries.updated_at`, and read back with `planner_excluded_ids` and `planner_excluded_among`; independent of the library's `ignored` flag |
| `design_variants` | Saved variants of a design: `name`, optional `parent_variant_id` (`ON DELETE SET NULL`, so deleting a variant detaches its children), `created_at`, `note`, the design as its `.psdd` text, and an optional PNG preview (BLOB last). Keyed by `design_uuid`, indexed on it, with **no** foreign key to `diagram_entries` — see "Per-design side data" below. Written by `save_variant`, read with `list_variants` (no text, no preview), `load_variant` and `variant_thumbnail`, edited with `rename_variant`/`set_variant_note`/`delete_variant` |
| `design_cut_progress` | The cutting steps a cutter marked done: `(design_uuid, step_key)` is the primary key, `step_signature` fingerprints the step's cutting values when it was marked (so a screen can show a stale mark), `done_at` is Unix seconds. `mark_step_done`, `unmark_step`, `cut_progress`, `clear_cut_progress` |
| `design_lighting` | At most one row per design: `preset_name`, an opaque `settings_json` text the application writes (this crate does not know the lighting model) and `updated_at`. `set_design_lighting`, `design_lighting`, `clear_design_lighting` |
| `tags` / `diagram_tag_links` | A flat, case-insensitive tag set and its many-to-many join table |
| `library_mirror_state` | Pull-mirror sync bookkeeping, keyed by `url`, including the `deleted_locally` tombstone — see "Mirror-state semantics" below |
| `library_writer` | One row (`id = 1`): the lowest writer generation a build must have to write this library — see "Writer generation" below |
| `diagram_frosting` | The frosted tiers and facets of a library design: one row per frosted tier (`entry_id`, `tier`, `facet_slots`); cascade-deleted with the entry |
| `diagram_preview_axes` | The crystal axis a design's own file sets, for the cached-render fingerprints; cascade-deleted with the entry |
| `diagram_surface_finish` / `diagram_edge_abrasion` | The surface finish of a tier (or single facets) and the edge abrasion a design's own file states, for the cached renders and the batch views; cascade-deleted with the entry |
| `diagram_inclusion_effects` | The inclusion and play-of-color choice a design's own file states; cascade-deleted with the entry |
| `library_meta` | Key/value facts of the library: its stable catalogue identity (a UUID written once, kept by every copy of the file) |
| `library_repairs` | The names of the one-time data repairs this library has had (a repair that needs no row left to repair is recorded too, so the next open reads no design file) |
| `ri_ranges` | The traced refractive-index range per design, with the `threshold_version`, a hash of the facet planes and the index it was traced at; cascade-deleted with the entry |
| `render_jobs` | The desktop render queue: a frozen copy of what to render (`snapshot`), its state and progress, and `revision`, the count of edits (last, so a migrated table has the same columns). No foreign key: a job outlives its design |
| `rough_colour` / `rough_colour_photo` | The fitted color of a saved rough plan (zoned absorption and fit report, keyed by `plan_id`) and the working-resolution photos it was fitted from (BLOB last). Plain keyed rows without foreign keys |
| `stone_pose_choice` / `material_zoning` / `render_job_zoning` | The cutter's stone choice of a saved rough plan (pose, free pose, lock, Reason), the resolved color zones of a material, and the zones an older build kept for a render job (read and deleted, no longer written). Plain keyed rows without foreign keys, so an older build opens the file unchanged |
| `best_color_plan` | The saved rough plans whose Stone Orientation is Best Color, keyed by `plan_id`. Plain keyed rows without foreign keys |
| `material_pattern` / `color_pattern_presets` | The Color Pattern of a custom material and the saved pattern presets (application-owned JSON) |
| `material_color_variants` | The color variants a cutter saved for a material (application-owned JSON) |

### Per-design side data

`design_variants`, `design_cut_progress` and `design_lighting` hold data about a design
that the design file itself deliberately does not carry. They are keyed by the design's
**UUID** (`[meta].id` of the `.psdd` file), not by `entry_id`: a design opened from
disk that was never catalogued has no entry, but every design has a UUID, and the UUID is
the same on every machine and across Save As. A copy of a design therefore keeps its side
data. There is no foreign key to `diagram_entries`: deleting an entry does not delete the
side data of a design that lives on as a file, and none of these writes touches
`diagram_entries.updated_at` (the revision stamp the caches key on).

`model::design_key` is the single place the key is defined: `normalize_design_uuid` (trim,
lowercase, require `8-4-4-4-12` hexadecimal) is applied by every function that takes a
UUID, which refuses anything else, and `catalogue_design_uuid(url)` derives a stable
version-5 UUID (RFC 4122, URL namespace, so `uuid5(NAMESPACE_URL, url)` in any tool) for a
design that exists only as a catalogue entry. Once such a design is saved to a file, the
UUID is written to the file's `[meta].id` and the file's own id wins from then on.

All of it is local to the computer holding the database file.

### Blob columns last

`diagram_details`/`diagram_previews`/`diagram_tilt_curves` all declare their BLOB
column(s) after every other column, both in `create_tables_if_not_exist` and (for a
database created before this convention existed) via the idempotent
`migrate_blob_columns_last` rebuild of `diagram_details` and `diagram_tilt_curves`, which runs
whenever a BLOB column is not behind every other column (a column added later by
`ALTER TABLE ... ADD COLUMN` lands behind the BLOB, so a migration that adds a column to one of
these tables runs before that rebuild and the table definition lists it before the BLOB).
`diagram_previews` reaches its final order through the rebuilds that add `params_fingerprint`
and the material provenance pair. The same rebuild runs for a `diagram_tilt_curves` without
`figure_model`. SQLite reads a row's columns in physical storage
order, so a query that never touches a BLOB still pays to skip its bytes if it sits
earlier — measured: a `diagram_details` text search took 40.9 ms with `diagram_image_data` at
column 5 and 16.5 ms with it last.

### Figure model of the tilt curves

`diagram_tilt_curves.figure_model` says which figure model a row's curves belong to; the number
for current curves is `model::tilt_curves::TILT_FIGURE_MODEL`. A library without the column
gains it through `migrate_blob_columns_last`, which copies a stamp that is there and leaves
`NULL` otherwise: nothing is inferred from the values or the times of a row. The same step
installs the trigger `TILT_FIGURE_MODEL_TRIGGER_SQL`, which sets `figure_model` to `NULL`
whenever `curves` is updated, so a program that writes the file without knowing the column
leaves no stamp on its curves. `save_tilt_curves` stamps the row in a second statement of the
same savepoint, only when the first one wrote it.

A row counts as tilt curves only when its stamp is `TILT_FIGURE_MODEL`. The performance
filters, their count of excluded designs, `get_tilt_curves`, `tilt_curves_match` and the scan
for designs to sweep all take a row that is missing, `NULL` or of another number for a design
without curves. A library that is opened read-only and has no column counts every row that way
and still opens, lists and searches.

### Search indexes

`idx_angle_settings_detail_id`, `idx_angle_settings_detail_notes` (a partial index over the
rows whose `notes` are not empty, which the notes match's `a.notes <> ''` lets the planner use),
`idx_diagram_tag_links_tag_id`, and `idx_attached_files_detail_id` back the library search
predicate's notes/tag-chip/attachment lookups — see `SEARCH_INDEXES_SQL`'s own doc comment for
why each exists. `create_tables_if_not_exist` is their one place (`CREATE INDEX IF NOT
EXISTS`), so a second open creates nothing. `idx_diagram_details_designer`
is dropped by `migrate_drop_unused_designer_index`, since nothing in this workspace calls the
lookup it served.

## Migrations

There is no separate schema-version table and no external migration framework: the
`library_writer` row below is the one stored marker, and it says which builds may write the
file, not which migrations ran. `Database::new` first reads that row, then runs a fixed,
ordered sequence of private migration methods on every open — `create_tables_if_not_exist`,
then (in order) `migrate_numeric_columns`, `migrate_source_id_column`,
`migrate_proportions_columns`, `migrate_designer_and_attachment_columns`,
`migrate_drop_unused_designer_index`, `migrate_crystal_optics_columns`,
`migrate_per_axis_dispersion_column`, `migrate_custom_material_specific_gravity`,
`migrate_custom_material_color_recipe`, `migrate_custom_material_dispersion_model`,
`migrate_custom_material_absorption_bands`, `migrate_custom_material_crystal_axis`,
`migrate_custom_material_inclusions`, `migrate_custom_material_gem_data`,
`migrate_custom_material_name_nocase`,
`migrate_shape_vocabulary`, `migrate_ignored_column`, `migrate_diagram_entries_timestamps`,
`migrate_diagram_entries_provenance`, `migrate_stored_design_files` (stores embedded
attachments and images in their own rows or columns and removes the duplicate payloads
from readable design files), `migrate_diagram_previews_table`,
`migrate_diagram_tilt_curves_table`, `migrate_preview_material_provenance`,
`migrate_saved_rough_plans_table`, `migrate_preview_axis_table`,
`migrate_surface_finish_tables`, `migrate_inclusion_effects_table` (these three share
`migrate_design_file_tables`: one transaction that creates whichever of the three side tables
is missing and fills the new ones from the stored design files),
`migrate_inclusion_effects_text` (rewrites the rows an older build stored in a different text
form as the canonical `v1|` text, from the stored design files),
`migrate_gear_twin_facets` (repairs finish and frosting rows that still match the old
mapping of equivalent gear positions, preserving later edits),
`migrate_render_jobs_table` (which also runs
`add_render_job_revision`, gated on the column), `migrate_ri_ranges_table`,
`migrate_zoning_tables` (which also runs `migrate_stone_choice_columns`, the nullable pose,
lock and Reason columns of `stone_pose_choice`, each gated on `column_exists`), `migrate_pattern_tables`,
`migrate_color_variant_tables`,
`migrate_mirror_state_tombstone_column`, `migrate_prune_tilt_curve_aggregate_columns`,
`migrate_concave_columns` (the four concave columns above, each gated on its own
`column_exists`, one transaction; it precedes the rebuild so that the rebuild puts the
columns ahead of the image BLOB in the same pass), `migrate_import_identity_columns` (the
`hand_edits` and `file_fields` columns of `diagram_entries`, `INTEGER NOT NULL DEFAULT 0`, each
gated on its own `column_exists`, one transaction; it also precedes the rebuild),
`migrate_catalogue_identity` (the `library_meta` table and the library's stable catalogue
identity; a library that has its identity is not written to), `migrate_name_key_index` (the
index over the local file name keys, rebuilt when it is missing or was made with another
edition of the key), `migrate_derived_from_verified`
(the nullable `derived_from_verified` column of `diagram_entries`), `migrate_material_override_hash`
(the nullable `material_override_hash` column of `diagram_entries`),
`migrate_blob_columns_last` (see
`db/sqlite/migrations/mod.rs` and `db/sqlite/mod.rs` for the list in code and why the order
matters). After them, the `library_writer` row is recorded. Most are
self-gating: they check `PRAGMA table_info` for a column that would already exist if
they had already run, and return immediately if so. On a brand-new database,
`create_tables_if_not_exist` creates the base tables and every side table whose SQL
text is shared with a migration (previews, tilt curves, saved plans, render jobs, RI ranges)
in its final shape, so each of those migrations is a no-op the very first time. It is also
the only place of the tables that need no migration (the solid caches, planner exclusions,
frosting, per-design variants/progress/lighting, tags) and of the search indexes: a library
that lacks one gets it there, on the same open. The other side tables (crystal axis, surface finish, inclusion effects, the
zoning, pattern and color-variant tables) exist only because their own migration creates
them, on a fresh database and an old one alike. On an older database file, each migration
actually runs its `ALTER TABLE`/backfill exactly once.
Which migrations are transactional:

- Each of the stored-file and gear-twin repairs commits its changes and its completion
  record in `library_repairs` together. Later writable opens skip the completed repair.

- One transaction each, so a crash partway through rolls back cleanly: the numeric
  retype plus `facets_count` split (`migrate_numeric_columns`), the table rebuild
  (`migrate_blob_columns_last`), the tilt-curve column prune, the mirror-state
  tombstone column plus its backfill, and every multi-column `ADD COLUMN` batch —
  `migrate_proportions_columns` (7 columns), `migrate_designer_and_attachment_columns`
  (5), `migrate_crystal_optics_columns` (3) and `migrate_diagram_entries_timestamps`
  (2). The batches run through one helper that skips a column that already exists and
  are gated on the LAST column of the batch, so a table an older build left with only
  the first few columns is completed on the next open instead of skipped.
- Single statement, atomic by nature: the one-column `ALTER TABLE ... ADD COLUMN`
  migrations (`source_id`, `ignored`, per-axis dispersion, specific gravity,
  provenance).
- Idempotent but not wrapped in a transaction: the `CREATE TABLE IF NOT EXISTS`
  migrations for the side tables (previews, tilt curves, saved plans),
  `migrate_drop_unused_designer_index` (`CREATE/DROP INDEX IF EXISTS`), and
  `migrate_shape_vocabulary` (creates the table when it is missing, then seeds the names
  it lacks in one transaction, and writes nothing when none is missing) — see
  "Shape vocabulary" below.

`diagram_planner_exclusions` has no migration: `create_tables_if_not_exist` creates it on every
open, adds no column to an existing table, and leaves every pre-existing design unexcluded.

The numeric retype turns text that does not begin with a number (`'n/a'`, `'?'`, empty)
into `NULL` rather than a fabricated `0`; text that does begin with one (`'96 index'`)
keeps the parsed leading number.

A table rebuild (`migrate_blob_columns_last`) that must survive a mid-crash and never
cascade-drop a child table (e.g. `diagram_details` is the FK parent of
`angle_settings`/`attached_files`) follows SQLite's documented 12-step procedure:
`PRAGMA foreign_keys = OFF` OUTSIDE any transaction, then inside one transaction —
create a `__reordered` staging table, `INSERT INTO ... SELECT` naming every column
explicitly (the columns the staging table and the old table share), `DROP TABLE`,
`ALTER TABLE ... RENAME TO`, and a closing `PRAGMA foreign_key_check` before committing —
with `foreign_keys` restored unconditionally afterward, even on failure. SQLite ignores
`PRAGMA foreign_keys = OFF` inside a transaction without an error, so the rebuild reads the
pragma back before it drops the parent table, and it compares the number of
`angle_settings` and `attached_files` rows before and after (the foreign-key check reports
orphans, not rows that vanished). The check refuses only a violation the rebuild made: an
orphan row that was in the file before (made by a tool that ran with foreign keys off) does
not stop the migration. The rebuilds that give `diagram_previews`/`diagram_tilt_curves` a
column copy only the rows whose design still exists.

**Adding a new migration**: write a new `migrate_*` method following the same
"check the last new column via `column_exists`, then add the missing columns in one
transaction" pattern (`Database::add_missing_columns`). A migration that adds a column to
`diagram_details`, `diagram_previews` or `diagram_tilt_curves` goes in the chain BEFORE
`migrate_blob_columns_last` (and the new column is listed before the BLOB in the table
definition in `base_schema.rs` or `migrations/schema.rs`); any other migration goes after the
migrations whose tables or columns it depends on. A change after which an older build would
lose data by saving a design again (a new column on `diagram_details` or `angle_settings`)
also raises `WRITER_GENERATION`, see below.
`migrate_shape_vocabulary` (below) is the one exception to the `column_exists`
gate — a data-seeding migration rather than a schema-altering one, so it's
idempotent by comparing the names the table holds with `DEFAULT_SHAPES`.

### Writer generation

`library_writer` holds one row, `min_generation`: the lowest `WRITER_GENERATION` a build must
have to write the library without losing data. `Database::new` reads it right after it
configures the connection and before any schema statement; a value above the build's own makes
it return a `LibraryTooNew { file_generation, own_generation }` error (an `anyhow::Error` that
`downcast_ref::<LibraryTooNew>()` finds) and leave the file untouched, and its message tells the
user to update the app. Refusing is chosen over opening read-only: a half-working library is
worse than a clear message. After the migrations the row is created if it is missing and raised
if it is lower; a library without the table (written before it existed) and an in-memory
database pass. The constant is raised, in the same change, whenever an older build would lose
data by saving a design again — `save_diagram_detail` deletes the detail row and inserts it
again with the columns the running build names, so a new column on `diagram_details` or
`angle_settings` is the standing case. A change an older build ignores harmlessly (a new side
table, a new index) does not raise it. Builds released before the table existed cannot be
protected.

### Shape vocabulary

```rust
pub const DEFAULT_SHAPES: &[&str] = &[
    "Round", "Oval", "Square", "Rectangle", "Emerald", "Pear", "Marquise",
    "Heart", "Triangle", "Hexagon", "Octagon", "Pentagon", "Kite", "Shield",
    "Star", "Freeform",
];
```

The seed list omits `"Cushion"`, `"Trillion"`, `"Barion"`, `"Briolette"` and `"Rhombus"`: the
shape filter (`build_search_predicate`) matches `dd.shape` with a plain `=`, and none of
these appears as an exact scraped `shape` string, so offering one in a picker silently
returns zero results. A row already seeded for one of them is left in place.

A shape picker needs a vocabulary even before any design is imported, so
`migrate_shape_vocabulary` seeds a `shape_vocabulary` table (`name TEXT PRIMARY KEY`,
`sort_order INTEGER`) from `DEFAULT_SHAPES` on every open, fresh database included, and
`get_unique_shapes` returns the **union** of that seeded vocabulary with whatever `shape` values
actually appear in `diagram_details`, deduplicated and sorted alphabetically. Plain
alphabetical (not canonical-list-first) is deliberate: the real catalogue holds
scraped shape strings `DEFAULT_SHAPES` doesn't and never will exhaustively cover
(e.g. `"Portuguese Round"`), so there's no principled way to split "seeded" from
"discovered" entries in the output — alphabetical is the one ordering a dropdown
reader can always predict regardless of which side of the union an entry came from.

`shape_vocabulary` is a plain lookup list, not a foreign-key target for
`diagram_details.shape` — a FK constraint would either reject the catalogue's
free-text scraped shapes or force a lossy migration of real data, so `shape` stays
free text and `shape_vocabulary` stays purely additive. `DEFAULT_SHAPES` is `pub`
specifically so another crate (e.g. `apps/pleochroma-cut`'s import flow) can offer the
same list as a picker without a round trip through the database — there is exactly
one definition of this list.

## Local `.asc` import / export (`local` module)

```rust
pub const LOCAL_SOURCE_ID: &str = "local-import";

pub struct ImportedAsc {
    pub entry: FacetingDiagramEntry,
    pub detail: FacetingDiagramDetail,
    pub derived_from_entry_id: Option<i64>,
}

pub fn import_asc(
    file_name: &str,
    content: &str,
    design_file: Option<(&str, &[u8])>,
) -> Result<ImportedAsc, String>;

pub fn reconstruct_asc_schedule_checked(
    input: &ReconstructInput<'_>,
) -> Result<Option<ReconstructedSchedule>, String>;
```

`import_asc` parses raw `.asc` text via `pleochroma_formats::asc::parse_asc`, derives a title
from the file's first `H` header line (falling back to the filename with `.asc`
stripped), and synthesizes `url: "local://{file_name}"` — this is what the
`diagram_entries.url` uniqueness constraint dedupes a repeat import of the same
file against. The parsed tiers become `angle_settings` rows, and the raw file
bytes are stored as received (`import_asc_bytes` keeps the file's raw bytes, not a re-encoded
UTF-8 copy) as an `attached_files` entry, so the original can be re-exported exactly later.
Rows stored before raw bytes were kept hold decoded UTF-8 text instead; readers
decode either form with `decode_asc_bytes`. `design_file`, when the caller found a
`.psdd` design file
beside the `.asc` on disk, is attached as a second `attached_files` entry, so a
design round-tripped through Save and back through Import doesn't lose the fields
only the design file carries. `derived_from_entry_id` recovers the
catalogue row id an exported `.asc` recorded itself as derived from (a
`Pleochroma-Source-Entry-Id:` footnote written by `gui::editor::native_io`), so an
export-then-reimport can be linked back to its source row instead of landing as an
unrelated duplicate — the caller is responsible for verifying that id still names a
real row before recording it via `Database::set_derived_from_entry_id`; this crate
never guesses provenance from a title/filename match.

`reconstruct_asc_schedule_checked` is the inverse: for a design that has an
`angle_settings` table but no attached original `.asc` file, it rebuilds an
`AscSchedule` from those stored rows alone (`ReconstructInput` carries the row's columns,
including its symmetry order and mirror flag; `ReconstructedSchedule` carries the schedule).
Mast (depth) distances are left at `0.0` — that
information genuinely does not exist anywhere except a real `.asc` file — and the
result always gets `pleochroma_formats::asc::mark_reconstructed` called on it before being
returned, so a reconstructed export can never be mistaken for original,
mast-accurate data. Returns `Ok(None)` if there are no angle-settings rows to
work with; returns `Err` naming the offending tier if a tier's angle text fails to
parse, or naming the offending text if a *present* refractive index fails to parse
(never a silent `0.0` for either). It refuses a gear outside 1 to 720 and a refractive index
that is not finite and above 1. A *missing* refractive index is a genuinely unknown value on
some designs, not unparsable text: the schedule takes the caller's stand-in index and says so
(`refractive_index_missing`), so the caller can tell the user.
The index-wheel text separator set includes `-` alongside `,`/` `/`;`, matching the
real catalogue's scraped format (`"96-08-16-24-32-40-48-56-64-72-80-88"`).

## Querying and filtering

```rust
pub struct RangeFilter {
    pub ri_min: Option<f64>, pub ri_max: Option<f64>,
    pub lw_min: Option<f64>, pub lw_max: Option<f64>,
    pub volume_min: Option<f64>, pub volume_max: Option<f64>,
    pub facets_min: Option<i64>, pub facets_max: Option<i64>,
    pub ri_tolerance: Option<(f64, f64)>,     // (center, tolerance) band, ANDed with the above
    pub include_ignored: bool,                // false: ignored designs are excluded
    pub has_concave: Option<bool>,            // Some(true): only designs with a concave tier
    pub performance: Vec<PerformanceFilter>,  // tilt-performance predicates, ANDed
}
```

`Database::search_diagrams(query, shape_filter, gear_filter, range)` builds one
dynamic, parameterized SQL query: free-text `LIKE` match against title/designer/
design-id/notes, optional exact shape/gear equality, and the numeric range bounds
below — the query is capped at `SEARCH_RESULT_CAP` rows. `shape_filter` and `gear_filter`
are `Option<&str>`: `None` is "no filter". A front end that holds the text of a choice
(where blank text and the literal "All", after trimming, mean no filter) passes
`filter_text(text)`, the one function that maps them to `None` and trims every other text.
Everything but the tilt-performance
filters is decided in that one query; a performance filter is narrowed in SQL (the
precomputed global min/max columns) and then decided per design in Rust from the stored
curves, which is why a search with performance filters pages through the query until a page
is full. A caller that needs every matching
row, not just the first page — e.g. `apps/pleochroma-cut`'s `bridge::library_mirror` —
uses `Database::search_diagrams_page(.., after_id, limit)` instead: the same
filters plus a keyset cursor (`id > after_id`, over `diagram_entries.id`'s unique,
strictly-increasing `INTEGER PRIMARY KEY AUTOINCREMENT`), walked page by page until
a short page signals the end. `search_diagrams` is exactly
`search_diagrams_page(.., None, SEARCH_RESULT_CAP)` — one query-building path, so the
two can never disagree. `Database::get_attribute_ranges()`
computes each numeric column's real minimum alongside a **99th-percentile** (not
the raw maximum) as the usable upper bound, so a single outlier row can't compress
a UI slider's whole usable range — it logs a warning if the raw maximum is more
than 5x the derived bound, since that's a sign worth investigating rather than
silently absorbing.

The title/designer-name match is wrapped in a registered `fold(text)` SQL function
(lowercased Unicode-aware, plus a small fixed map of curly-quote/dash punctuation —
U+2018/U+2019/U+201C/U+201D/U+2013/U+2014 — to their plain ASCII equivalents), applied
to both the column and the bound pattern: SQLite's own `LIKE` only case-folds ASCII,
so `"TORBJÖRN"` wouldn't otherwise match `"torbjörn"`, and a plain typed `"Cam's"`
wouldn't match a scraped `"Cam's"` (typographic apostrophe). Both `dd.designer_info`
(the free-text field) and the machine-split `dd.designer` column are matched, so a
query that only appears in the split column doesn't silently return nothing. Every
`LIKE` pattern is also escaped (`\`, `%`, `_`) with `ESCAPE '\'`, so a literal `%`/`_`
typed by a user is matched as text, not read as a SQL wildcard.

`entry_ids_missing_previews`/`entry_ids_missing_tilt_curves_with` return every
non-ignored entry id with no cached preview render / tilt curve yet, via a
`LEFT JOIN` that never selects a BLOB column, so a startup batch pass does not load both
cached images for every entry just to test one timestamp. Each takes a
fingerprint closure (material in, current `params_fingerprint` out; the `_with` forms also
hand the entry id to it) and also lists a row
whose stored fingerprint differs, so a changed renderer or setting marks old results
outdated.

`save_preview_images`/`save_tilt_curves` take the caller's `params_fingerprint` and an
`expected_updated_at` (read with `Database::entry_updated_at` together with the record that
was rendered) and return `Ok(false)` without writing when the entry changed in between.
`Database::tags_for_entries(ids)` is `tags_by_entry` restricted to the given entries.

`Database::diagram_entry_id_for_url(url)` looks up an entry's id by its dedup `url`
alone, without touching `diagram_details` or committing to
`save_diagram_entry`'s upsert-and-report-id shape — for a caller (e.g. a mirror sync)
that only needs to know whether a row already exists. `Database::diagram_entry_for_url`
returns the owner's `(id, title)` instead, for a caller that declines to write over a
row it does not own and wants to name it (Save's catalogue write-back does). `Database::get_preview_material
(entry_id)` is the plain read half of the preview-material
pair: it returns `entry_id`'s persisted `preview_material`, if any, without running
`ensure_preview_material`'s RNG/candidate-selection logic — for a caller (e.g. a batch
preview scan) that only wants to know what's already on file.

## Narrow metadata edits (`update_diagram_metadata`)

`Database::apply_metadata_patch(conn, entry_id, &MetadataPatch)` changes single fields inside a
transaction of the caller; `update_diagram_metadata` uses it too, so the marks of a hand edit are
set in one place.

```rust
pub struct MetadataUpdate {
    pub designer_info: Option<String>,
    pub shape: Option<String>,
    pub refractive_index: Option<String>,
    pub index_gear: Option<String>,
    pub facets_count: Option<String>,
    pub symmetry_order: Option<String>,
    pub mirror_symmetry: Option<bool>,
    pub lw_ratio: Option<String>,
    pub hw_ratio: Option<String>,
    pub cw_ratio: Option<String>,
    pub pw_ratio: Option<String>,
    pub volume: Option<String>,
}

db.update_diagram_metadata(entry_id, &update)?;
```

`Database::get_diagram_full` returns a `FullDiagramRecord`, which carries nearly every
`FacetingDiagramDetail` field (the proportion ratios, symmetry, designer split, file names and
shape category included) but not `concave_tiers`/`concave_facets`, and it adds the frosting.
`save_diagram_detail` fully *replaces* a design's detail
row (delete, then reinsert, including every `angle_settings`/`attached_files` child
row), so building a fresh `FacetingDiagramDetail` from a record and saving it
back would start every field the record does not carry at its default on every edit, and any
conversion that drops one more field would erase it — for a locally
imported design that means erasing the very proportions its own import step measured.

`update_diagram_metadata` is the real fix for editing metadata a user might legitimately
hand-correct (title, designer, shape, refractive index, index gear, facet count,
symmetry order, mirror symmetry, and the proportion ratios): it writes only those fields of
`MetadataUpdate` whose stored value differs (plus `facets`/`girdle_facets`, kept in sync with
`facets_count` as a deterministic re-parse of the same string — not the geometry
recomputation this crate otherwise never does) and nothing else. Every other
`diagram_details` column, and `angle_settings`/`attached_files` in their entirety, are
never touched — there is no delete, so a child row's own id and an attachment's bytes
survive a metadata edit completely unchanged. Title lives in `diagram_entries`, not
`diagram_details`, and already has its own narrow setter, `rename_diagram_entry`, with
none of this trap to begin with — it isn't part of `MetadataUpdate`. A caller that
edits the title and the metadata together uses `Database::rename_and_update_metadata`,
which does both in one transaction, so a rejected numeric field leaves the old title
in place.

## Saving a design atomically (`save_design`)

`Database::save_design(entry, detail, source_id) -> Result<i64>` runs
`save_diagram_entry` and `save_diagram_detail` in a single transaction, returning the
saved `diagram_entries.id`. Calling the two separately risked leaving a new entry
row with no matching detail row if the process died in between; `save_design` is the atomic replacement for that pattern, and the
desktop app's three catalogue writers (Save's write-back, the mirror sync and
the `.asc` import) all use it.

The tilt curves of a design are computed from its angle table, so `save_diagram_detail` deletes
them in the same transaction when the table it stores differs from the one it replaces (a change
of the notes alone keeps them). The other caches keyed by the entry (preview images, solid
extents and hull) are removed in the same transaction by the writers that replace a design:
`Database::store_import` (an import that brings another design) and
`Database::save_design_with_frosting` (a sync over a url that existed).

`save_diagram_entry` is a `url`-keyed upsert: a different design saved under a taken
`url` lands on the owner's row and renames it, and the detail save then replaces that
row's angle table and attachments. A caller that must not do that checks
`diagram_entry_for_url` first and declines to write.

## Mirror-state semantics: "local delete wins"

`library_mirror_state` is keyed by `url`, not `entry_id`, and has no `FOREIGN KEY`
back to `diagram_entries`. `Database::delete_diagram_entry` deliberately keeps a
deleted design's `library_mirror_state` row and sets its `deleted_locally` flag (a
tombstone) in the same transaction as the delete: if a later sync saw no mirror-state
row at all for that url, it would treat the design as never seen before and
re-download it, silently undoing the deletion. The tombstone, not the stored hashes,
is what holds the deletion — a mirror pass skips every tombstoned url whatever the
remote hashes are, so a later change to the remote design cannot bring it back. A
database that predates the column has its already-orphaned rows tombstoned by the
migration. The cost is a permanently orphaned mirror-state row (no `diagram_entries`
row will ever match its `url` again unless the exact design is re-imported) —
invisible to a sync UI unless it asks, via
`Database::count_mirror_states_without_entry() -> Result<u64>`.

A stored hash that is not exactly 32 bytes makes `get_mirror_state` return an error
rather than a zero-padded state that could compare equal to a real hash.

## No network code

This crate has none — no HTTP client, no `Read`/`Write` over a socket. Grepping the
source for anything network-shaped turns up only `url`-shaped string data that gets
stored, never fetched: `diagram_entries.url` exists as a dedup key and provenance
field, not as something this crate ever dereferences.

## Testing

```
cargo test -p pleochroma-vault
```

Almost all coverage is inline `#[cfg(test)]` code, concentrated in `db/sqlite/`, plus the
integration targets in `tests/` (the source rules, the doc facts that compare this README with
the code, and `model_api.rs`). The inline tests cover schema creation; the main migrations' correctness *and* idempotency
across two opens, using hand-seeded "pre-migration" fixture schemas, a comparison of a
fresh schema with a migrated one, and the orphan-row, rollback and half-applied cases of the
rebuilds; the writer generation and the read connections; entry/detail
save-and-search round trips; custom-material CRUD; `update_diagram_metadata` proven, column by column, to leave every field
outside `MetadataUpdate` — including every field `FullDiagramRecord` can't even see —
byte-for-byte unchanged), plus `local/` (`import_asc`/`reconstruct_asc_schedule_checked`), and `model/facets.rs` (parsing a packed `"55+6"`-style
facet-count string). Most tests open their own temporary SQLite file in the operating
system's temp folder (a guard removes it, and its WAL files, when the test ends, after a failed
assertion too), and some use `:memory:`; none of
them touch the real `facet_diagrams.sqlite` working database that lives at the
workspace root.
