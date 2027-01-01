//! Builds the shared `WHERE`-clause predicate every search/count/display query in [`super`] uses.
//!
//! Sharing it means free-text, shape/gear, range, tag, and tilt-performance
//! filtering can never drift apart between the queries.

use super::types::DisplayFilters;
use crate::{
    db::sqlite::tilt_curves::CurveStamp,
    local::{
        file_name_key,
        search::{fold, sort_key},
    },
    model::filter::RangeFilter,
};
use rusqlite::functions::FunctionFlags;
use std::fmt::Write as _;

/// Registers the SQL scalar functions `fold(text)`, `sort_key(text)` and `name_key(text)`.
///
/// `name_key` is the local file name key, see `crate::local::file_name_key`. `fold` is what
/// `build_search_predicate`'s title and designer `LIKE` clauses wrap both sides in (see
/// [`fold`]: none of its substitutions touches `%`, `_` or `\`, which the `LIKE` wildcards and
/// the `ESCAPE '\'` character of `escape_like_pattern` rely on, so it is applied to both the
/// column and the bound pattern), and `sort_key` is what the title sort and the tag lists order
/// by (see [`sort_key`]). Both are the functions of `crate::local::search`, so the SQL search
/// and the in-memory one fold and order text alike. Called on every connection right after it is opened, read-only ones
/// included: [`crate::db::sqlite::Database::new`] and
/// [`crate::db::sqlite::Database::open_read_only`] both do. A connection without them
/// fails a search with "no such function: fold" rather than silently comparing unfolded
/// text.
///
/// The library has an index over `name_key`: SQLite refuses a connection without these
/// functions that writes a design row or copies the file (`VACUUM`). A schema change that
/// computes no key, such as renaming a table, is not refused.
///
/// # Errors
///
/// Returns an error if `rusqlite::Connection::create_scalar_function` fails.
pub fn register_sql_functions(conn: &rusqlite::Connection) -> anyhow::Result<()> {
    let flags = FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC;
    conn.create_scalar_function("fold", 1, flags, |ctx| {
        // `dd.designer_info`/`dd.designer` are nullable, and the `LEFT JOIN` can yield
        // a NULL row, so `fold` takes SQL NULL as input. A `String` argument would
        // fail on NULL and abort the whole search, not just that row. NULL folds to
        // NULL, which `LIKE` treats as "no match".
        // The argument is read as borrowed text: the folded result is the only allocation.
        let text = ctx.get_raw(0).as_str_or_null()?;
        Ok(text.map(fold))
    })
    .map_err(|e| anyhow::anyhow!("Failed to register the fold() SQL function: {e}"))?;
    conn.create_scalar_function("sort_key", 1, flags, |ctx| {
        let text = ctx.get_raw(0).as_str_or_null()?;
        Ok(text.map(sort_key))
    })
    .map_err(|e| anyhow::anyhow!("Failed to register the sort_key() SQL function: {e}"))?;
    // The key a local file name is looked up by (see
    // `crate::db::sqlite::Database::local_entry_id_for_file_name`). It stands in an index of the
    // schema, which a connection that does not trust schemas runs only when marked innocuous.
    let key_flags = flags | FunctionFlags::SQLITE_INNOCUOUS;
    conn.create_scalar_function("name_key", 1, key_flags, |ctx| {
        let text = ctx.get_raw(0).as_str_or_null()?;
        Ok(text.map(file_name_key))
    })
    .map_err(|e| anyhow::anyhow!("Failed to register the name_key() SQL function: {e}"))
}

/// Builds the `SELECT ... WHERE ...` predicate (everything through the last filter
/// clause, not `ORDER BY`/`LIMIT`) shared by
/// [`crate::db::sqlite::Database::search_diagrams_page_raw`] and
/// [`crate::db::sqlite::Database::search_diagrams_with_performance_exclusions`], plus
/// the bound parameters its `?` placeholders need, in SQL-text order.
///
/// `index_gear`/`lw_ratio`/`refractive_index`/`volume` are stored as REAL/INTEGER (see
/// `migrate_numeric_columns`) and cast back to TEXT so `DiagramListItem`'s
/// display-string fields stay unchanged.
///
/// # Tilt-performance filters: SQL narrows, Rust decides
///
/// A [`crate::model::performance::PerformanceFilter`]'s tilt radius is any value in
/// `0.0..=90.0`, so no precomputed SQL column can answer it. This function adds only a
/// sound, incomplete narrowing predicate per active filter
/// ([`crate::model::performance::PerformanceFilter::sound_sql_narrowing`], built from
/// `diagram_tilt_curves`'s 6 precomputed global-min/max columns): it can exclude a row
/// with certainty, but a row it lets through isn't yet confirmed. Every caller
/// re-checks every surviving row exactly, in Rust, against the decoded curve (see
/// [`crate::db::sqlite::Database::item_satisfies_performance_filters`]) -- this
/// predicate only shrinks the candidate set, it is never the source of truth.
///
/// `include_performance` selects whether `range.performance`'s narrowing predicates
/// are appended at all: `Some` for every ordinary search, carrying which stored curves
/// count ([`CurveStamp`]), `None` only for
/// `search_diagrams_with_performance_exclusions`'s second query, which counts designs
/// excluded *for lack of curves* and so must apply every other filter but not these.
///
/// `local_only` restricts the predicate to the user's own designs: those whose
/// `diagram_entries.url` starts with the `local://` scheme that every local import writes
/// (see [`crate::local::import_asc`]), as opposed to scraped catalogue pages. `false`
/// applies no such restriction.
///
/// The returned `SELECT` always `LEFT JOIN`s `diagram_tilt_curves AS tc` regardless of
/// `include_performance`: both are 1:1 joins on `diagram_entries.id`, so it is cheap.
pub(in crate::db::sqlite) fn build_search_predicate(
    query: &str,
    shape_filter: Option<&str>,
    gear_filter: Option<&str>,
    range: &RangeFilter,
    include_performance: Option<CurveStamp>,
    filters: DisplayFilters<'_>,
) -> (String, SqlParams) {
    build_search_predicate_for(
        LIST_COLUMNS,
        query,
        shape_filter,
        gear_filter,
        range,
        include_performance,
        filters,
    )
}

/// The select list of a counting predicate: one constant, because a `COUNT(*)` over the
/// predicate needs no column of any row.
pub(super) const COUNT_COLUMNS: &str = "1";

/// [`build_search_predicate`] for a query that only counts the matching rows: the same `WHERE`
/// clause and parameters, with [`COUNT_COLUMNS`] as the select list instead of the 15 list
/// columns (which would be read and decoded for nothing).
pub(super) fn build_count_predicate(
    query: &str,
    shape_filter: Option<&str>,
    gear_filter: Option<&str>,
    range: &RangeFilter,
    include_performance: Option<CurveStamp>,
    filters: DisplayFilters<'_>,
) -> (String, SqlParams) {
    build_search_predicate_for(
        COUNT_COLUMNS,
        query,
        shape_filter,
        gear_filter,
        range,
        include_performance,
        filters,
    )
}

/// [`build_search_predicate`] with the select list given: `columns` is the text between
/// `SELECT` and `FROM`, a fixed literal of this crate. The `WHERE` clause and its bound
/// parameters are the same whatever `columns` is, so a walk that needs only `de.id` filters
/// exactly as the list queries do.
pub(super) fn build_search_predicate_for(
    columns: &str,
    query: &str,
    shape_filter: Option<&str>,
    gear_filter: Option<&str>,
    range: &RangeFilter,
    include_performance: Option<CurveStamp>,
    filters: DisplayFilters<'_>,
) -> (String, SqlParams) {
    let DisplayFilters {
        local_only,
        tag_filter,
        id_filter,
        order: _order,
    } = filters;
    let mut sql = format!(
        "SELECT {columns}
         FROM diagram_entries de
         LEFT JOIN diagram_details dd ON de.id = dd.entry_id
         LEFT JOIN diagram_tilt_curves tc ON de.id = tc.entry_id
         WHERE 1=1 "
    );
    let mut params: SqlParams = Vec::new();

    append_text_filter(&mut sql, &mut params, query);

    // Bound parameters, not string-interpolated literals -- `?1` above is reserved for
    // the LIKE pattern, so every parameter from here on is a plain positional `?`;
    // rusqlite/SQLite number those sequentially starting just after the highest
    // explicit index used (`?1`), so the first plain `?` here binds to position 2 and
    // each subsequent one to the next position, matching `params`' push order below.
    if let Some(shape) = shape_filter {
        sql.push_str(" AND dd.shape = ? ");
        params.push(Box::new(shape.to_owned()));
    }

    if let Some(gear) = gear_filter {
        sql.push_str(" AND dd.index_gear = ? ");
        params.push(Box::new(gear.to_owned()));
    }

    append_range_filters(&mut sql, &mut params, range);
    append_concave_filter(&mut sql, range.has_concave);

    // Ignored designs excluded unless opted back in. No bound parameter: 0/1 is a
    // fixed literal, not caller-supplied.
    if !range.include_ignored {
        sql.push_str(" AND de.ignored = 0 ");
    }

    // "My designs" restriction -- no bound parameter: the `local://` prefix is a fixed
    // literal this crate itself writes (see `crate::local::import_asc`), never
    // caller-supplied text. `GLOB` (case-sensitive, like the `url` column's BINARY
    // collation) lets SQLite answer it from the unique `url` index; `LIKE` cannot.
    if local_only {
        sql.push_str(" AND de.url GLOB 'local://*' ");
    }

    append_tag_and_id_filters(&mut sql, &mut params, tag_filter, id_filter);

    if let Some(stamp) = include_performance {
        append_performance_narrowing(&mut sql, &mut params, range, stamp);
    }

    (sql, params)
}

/// The `SELECT` list of a display/count/page query: the fixed column order
/// [`crate::model::entry::DiagramListItem`]'s decoder reads by position.
pub(in crate::db::sqlite) const LIST_COLUMNS: &str = "de.id, de.title, de.url, de.design_id,
                dd.shape, CAST(dd.index_gear AS TEXT), dd.facets_count, dd.designer_info,
                CAST(dd.lw_ratio AS TEXT), CAST(dd.refractive_index AS TEXT),
                CAST(dd.volume AS TEXT), dd.competition_diagram,
                de.ignored, de.updated_at, COALESCE(dd.concave_tiers, 0)";

#[cfg(test)]
mod tests;

/// The bound parameters of an assembled predicate, in SQL-text order.
pub(super) type SqlParams = Vec<Box<dyn rusqlite::ToSql>>;

/// Appends the free-text clause (title, designer, design id or a tier's notes) and pushes
/// the `?1` pattern parameter, which is bound whether or not the clause is present.
fn append_text_filter(sql: &mut String, params: &mut SqlParams, query: &str) {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        sql.push_str(" AND (1=1 OR ?1 IS NULL) ");
    } else {
        // Matches title, designer, design ID or a tier's notes. The search boxes of the apps say so.
        // `angle_settings.notes` is per-tier (one design has many rows), so it needs an
        // `EXISTS` subquery; a joined column would duplicate a design per matching tier.
        // A tier without notes cannot match, so the subquery skips empty ones and a
        // partial index on the non-empty notes can answer it.
        //
        // `dd.designer` (the split name, see `FacetingDiagramDetail::designer`) is matched
        // as well as `dd.designer_info`, since a name may appear only in the split column.
        //
        // `de.title`, `dd.designer_info` and `dd.designer` are wrapped in `fold(...)` on
        // both sides: SQLite's `LIKE` folds only ASCII case, and a typed ASCII apostrophe
        // must match a scraped typographic one. `de.design_id` (an exact token) and the
        // notes subquery are not folded.
        //
        // `ESCAPE '\'` on every LIKE, paired with `escape_like_pattern` above, makes a
        // typed `%` or `_` match literally instead of acting as a SQL wildcard. `fold`
        // never touches `%`/`_`/`\`, so the escape survives folding.
        sql.push_str(
            " AND (fold(de.title) LIKE fold(?1) ESCAPE '\\'
                   OR fold(dd.designer_info) LIKE fold(?1) ESCAPE '\\'
                   OR fold(dd.designer) LIKE fold(?1) ESCAPE '\\'
                   OR de.design_id LIKE ?1 ESCAPE '\\'
                   OR EXISTS (
                       SELECT 1 FROM angle_settings a
                       WHERE a.detail_id = dd.id AND a.notes <> ''
                         AND a.notes LIKE ?1 ESCAPE '\\'
                   )) ",
        );
    }
    params.push(Box::new(format!("%{}%", escape_like_pattern(trimmed))));
}

/// Appends the slider ranges, the facet-count range and the RI-tolerance band.
fn append_range_filters(sql: &mut String, params: &mut SqlParams, range: &RangeFilter) {
    // Bound parameters, same as shape/gear above: these are slider numbers.
    if let Some(min) = range.ri_min {
        sql.push_str(" AND dd.refractive_index >= ? ");
        params.push(Box::new(min));
    }
    if let Some(max) = range.ri_max {
        sql.push_str(" AND dd.refractive_index <= ? ");
        params.push(Box::new(max));
    }
    if let Some(min) = range.lw_min {
        sql.push_str(" AND dd.lw_ratio >= ? ");
        params.push(Box::new(min));
    }
    if let Some(max) = range.lw_max {
        sql.push_str(" AND dd.lw_ratio <= ? ");
        params.push(Box::new(max));
    }
    if let Some(min) = range.volume_min {
        sql.push_str(" AND dd.volume >= ? ");
        params.push(Box::new(min));
    }
    if let Some(max) = range.volume_max {
        sql.push_str(" AND dd.volume <= ? ");
        params.push(Box::new(max));
    }
    if let Some(min) = range.facets_min {
        sql.push_str(" AND dd.facets >= ? ");
        params.push(Box::new(min));
    }
    if let Some(max) = range.facets_max {
        sql.push_str(" AND dd.facets <= ? ");
        params.push(Box::new(max));
    }

    // RI-tolerance band ANDs alongside ri_min/ri_max above, not replacing them.
    if let Some((center, tolerance)) = range.ri_tolerance {
        sql.push_str(" AND dd.refractive_index >= ? AND dd.refractive_index <= ? ");
        params.push(Box::new(center - tolerance));
        params.push(Box::new(center + tolerance));
    }
}

/// Appends the tilt-performance narrowing predicates (see "SQL narrows, Rust decides" on
/// [`build_search_predicate`]). `sound_sql_narrowing`'s column name only ever comes from
/// `global_extreme_column_name`, never user-supplied text.
fn append_performance_narrowing(
    sql: &mut String,
    params: &mut SqlParams,
    range: &RangeFilter,
    stamp: CurveStamp,
) {
    if range.performance.is_empty() {
        return;
    }
    // A design without current curves can never satisfy an active filter, including a `Mean`
    // filter whose `sound_sql_narrowing()` is `None`.
    let _ = write!(
        sql,
        " AND tc.generated_at IS NOT NULL AND {} ",
        stamp.is_current()
    );
    for filter in &range.performance {
        if let Some((column, comparator, threshold)) = filter.sound_sql_narrowing() {
            let _ = write!(sql, " AND tc.{column} {comparator} ? ");
            params.push(Box::new(f64::from(threshold)));
        }
    }
}

/// Appends the `has_concave` clause: fixed literals, no bound parameter. A design with
/// no detail row (NULL after the LEFT JOIN) counts as planar, so it satisfies
/// `Some(false)`.
fn append_concave_filter(sql: &mut String, has_concave: Option<bool>) {
    match has_concave {
        Some(true) => sql.push_str(" AND COALESCE(dd.concave_tiers, 0) > 0 "),
        Some(false) => sql.push_str(" AND COALESCE(dd.concave_tiers, 0) = 0 "),
        None => {}
    }
}

/// Appends [`build_search_predicate`]'s tag-chip and "show
/// these N" restrictions -- split out purely to keep that
/// function under clippy's `too_many_lines` limit, not because these two are a
/// cohesive concept; see [`build_search_predicate`]'s own doc comment for the
/// predicate as a whole.
fn append_tag_and_id_filters(
    sql: &mut String,
    params: &mut SqlParams,
    tag_filter: Option<i64>,
    id_filter: Option<&[i64]>,
) {
    // Tag chip restriction -- bound, not interpolated, even though a tag id is
    // already an integer: consistent with every other numeric bound in
    // `build_search_predicate`.
    if let Some(tag_id) = tag_filter {
        sql.push_str(" AND de.id IN (SELECT entry_id FROM diagram_tag_links WHERE tag_id = ?) ");
        params.push(Box::new(tag_id));
    }

    // "Show these N" restriction to an explicit id set -- the whole set is ONE bound
    // JSON array read through `json_each`, not one `?` per id: a first import of tens of
    // thousands of files is the whole batch, and SQLite refuses a statement with more than
    // 32,766 variables.
    if let Some(ids) = id_filter
        && !ids.is_empty()
    {
        sql.push_str(" AND de.id IN (SELECT value FROM json_each(?)) ");
        params.push(Box::new(id_list_json(ids)));
    }
}

/// `ids` as a JSON array of integers, the form `json_each` reads.
fn id_list_json(ids: &[i64]) -> String {
    let mut json = String::with_capacity(ids.len() * 8 + 2);
    json.push('[');
    for (position, id) in ids.iter().enumerate() {
        if position > 0 {
            json.push(',');
        }
        let _ = write!(json, "{id}");
    }
    json.push(']');
    json
}

/// Escapes `\`, `%` and `_` in `raw` so it matches only as a literal substring once
/// wrapped in `%...%` -- paired with `ESCAPE '\'` on every `LIKE ?1` clause
/// [`build_search_predicate`] builds.
///
/// Without this, a character a user typed as ordinary text is silently read as a SQL
/// wildcard instead: real titles and designer names in the catalogue contain both `%`
/// and `_`, so an unescaped `_` alone matches every row's title (any single character),
/// and `50%` degrades to "contains `50` followed by anything" rather than a literal
/// percent sign. `\` itself is escaped first (into `\\`) so a literal backslash already
/// present in the query text isn't misread as the start of an escape sequence once
/// `ESCAPE '\'` is in effect.
fn escape_like_pattern(raw: &str) -> String {
    let mut escaped = String::with_capacity(raw.len());
    for ch in raw.chars() {
        if matches!(ch, '\\' | '%' | '_') {
            escaped.push('\\');
        }
        escaped.push(ch);
    }
    escaped
}
