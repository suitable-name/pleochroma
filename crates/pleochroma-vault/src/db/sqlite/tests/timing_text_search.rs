//! Timing tool for the library text search: what the `fold` callback and the notes subquery
//! cost per design, and what stored folded text would save at most.
//!
//! The libraries are synthetic and built here, in memory. The "stored folded text" libraries
//! get three extra columns that exist only in this tool's own database; the schema of the
//! crate is never touched.

use super::super::*;
use crate::{local::search::fold, model::filter::RangeFilter};
use std::{
    hint::black_box,
    time::{Duration, Instant},
};

/// Library sizes the tool measures, in designs.
const LIBRARY_SIZES: [usize; 2] = [2_000, 20_000];

/// Angle rows per design; every tenth angle row of the library carries a note.
const ANGLE_ROWS_PER_DESIGN: usize = 8;

/// A word that only three titles of every library contain.
const RARE_WORD: &str = "Quetzalcoatl";

/// A word no title, designer or note contains.
const MISSING_WORD: &str = "Qqxxzzvv";

/// The least time one measurement runs for.
const MIN_TIME: Duration = Duration::from_millis(200);

/// The most repetitions one measurement runs.
const MAX_REPS: u32 = 2_000;

/// Words the synthetic titles are built from (accents included, so `fold` has work to do).
const TITLE_WORDS: [&str; 12] = [
    "Brilliant",
    "Émeraude",
    "Step",
    "Cushion",
    "Oval",
    "Zircon",
    "Fancy",
    "Barion",
    "Radiant",
    "Trillion",
    "Océan",
    "Star",
];

/// Designer names (a typographic apostrophe and accents included).
const DESIGNERS: [&str; 8] = [
    "Jean-Pierre Müller",
    "O\u{2019}Brien",
    "Maria Núñez",
    "Kim Lee",
    "Åsa Berg",
    "Tom Wright",
    "Léa Dubois",
    "Hiro Tanaka",
];

/// Notes a tier may carry.
const NOTES: [&str; 6] = [
    "polish with tin lap",
    "pre-form before the pavilion mains",
    "keep the girdle thin",
    "check the meet points",
    "use the 3000 grit first",
    "re-cut if the table drifts",
];

/// The select list of a display query, as the vault's list queries write it.
const LIST_COLUMNS: &str = "de.id, de.title, de.url, de.design_id,
                dd.shape, CAST(dd.index_gear AS TEXT), dd.facets_count, dd.designer_info,
                CAST(dd.lw_ratio AS TEXT), CAST(dd.refractive_index AS TEXT),
                CAST(dd.volume AS TEXT), dd.competition_diagram,
                de.ignored";

/// The notes alternative of the text clause.
const NOTES_CLAUSE: &str = "OR EXISTS (
                       SELECT 1 FROM angle_settings a
                       WHERE a.detail_id = dd.id AND a.notes <> ''
                         AND a.notes LIKE ?1 ESCAPE '\\'
                   )";

/// Which text clause a hand-written query uses.
#[derive(Clone, Copy)]
enum Variant {
    /// The production clause: `fold(column)` on every title and designer column.
    FoldSql,
    /// The folded text read from stored columns, notes subquery kept.
    Stored,
    /// The folded text read from stored columns, notes subquery left out (an upper bound of
    /// what the notes subquery costs on top of the stored columns).
    StoredNoNotes,
}

/// Which query a measurement runs.
#[derive(Clone, Copy)]
enum Kind {
    /// The capped display page.
    Search,
    /// The exact count.
    Count,
}

/// One timed result: the mean time of a repetition in milliseconds and the result size
/// (rows of a page, or the count).
type Timed = (f64, usize);

/// `n` as an `f64`, exact for every size this tool uses.
fn to_f64(n: usize) -> f64 {
    f64::from(u32::try_from(n).unwrap_or(u32::MAX))
}

/// Runs `run` once to warm up, then repeatedly until [`MIN_TIME`] has passed (at most
/// [`MAX_REPS`] times); returns the mean milliseconds per repetition and the last result.
fn timed<T>(mut run: impl FnMut() -> T) -> (f64, T) {
    let mut last = black_box(run());
    let start = Instant::now();
    let mut reps = 0u32;
    while reps == 0 || (reps < MAX_REPS && start.elapsed() < MIN_TIME) {
        last = black_box(run());
        reps += 1;
    }
    (
        start.elapsed().as_secs_f64() * 1000.0 / f64::from(reps),
        last,
    )
}

/// The title of design `i` of a library of `designs` designs: three titles carry
/// [`RARE_WORD`].
fn title_of(i: usize, designs: usize) -> String {
    let mut title = format!(
        "{} {} {i}",
        TITLE_WORDS[i % TITLE_WORDS.len()],
        TITLE_WORDS[(i / TITLE_WORDS.len()) % TITLE_WORDS.len()]
    );
    if [designs / 7, designs / 3, designs / 2].contains(&i) {
        title.push(' ');
        title.push_str(RARE_WORD);
    }
    title
}

/// Fills `db` with `designs` designs: an entry, a detail with designer text and
/// [`ANGLE_ROWS_PER_DESIGN`] angle rows each, in one transaction.
fn seed_library(db: &Database, designs: usize) {
    db.conn.execute_batch("BEGIN").expect("begin");
    {
        let mut entry = db
            .conn
            .prepare(
                "INSERT INTO diagram_entries (title, url, design_id, source_id, created_at, updated_at)
                 VALUES (?1, ?2, ?3, 'local-import', ?4, ?4)",
            )
            .expect("prepare entry insert");
        let mut detail = db
            .conn
            .prepare(
                "INSERT INTO diagram_details (entry_id, page_url, shape, designer_info, designer)
                 VALUES (?1, '', 'Round', ?2, ?2)",
            )
            .expect("prepare detail insert");
        let mut angle = db
            .conn
            .prepare(
                "INSERT INTO angle_settings (order_idx, detail_id, facet, angle, index_val, notes)
                 VALUES (?1, ?2, ?3, '41', '0', ?4)",
            )
            .expect("prepare angle insert");
        for i in 0..designs {
            let id = i64::try_from(i).expect("small index");
            entry
                .execute(params![
                    title_of(i, designs),
                    format!("local://d{i}.asc"),
                    format!("DS{i}"),
                    id
                ])
                .expect("insert entry");
            let entry_id = db.conn.last_insert_rowid();
            detail
                .execute(params![entry_id, DESIGNERS[i % DESIGNERS.len()]])
                .expect("insert detail");
            let detail_id = db.conn.last_insert_rowid();
            for k in 0..ANGLE_ROWS_PER_DESIGN {
                let n = i * ANGLE_ROWS_PER_DESIGN + k;
                let notes = if n % 10 == 0 {
                    NOTES[(n / 10) % NOTES.len()]
                } else {
                    ""
                };
                angle
                    .execute(params![
                        i64::try_from(k).expect("small index"),
                        detail_id,
                        format!("P{k}"),
                        notes
                    ])
                    .expect("insert angle row");
            }
        }
    }
    db.conn.execute_batch("COMMIT").expect("commit");
}

/// Adds the folded-text columns to this tool's own database and fills them with [`fold`] of
/// the title and the two designer columns. Returns the fill time in milliseconds and the
/// bytes of folded text stored.
fn add_folded_columns(db: &Database) -> (f64, usize) {
    let start = Instant::now();
    db.conn
        .execute_batch(
            "ALTER TABLE diagram_entries ADD COLUMN title_folded TEXT;
             ALTER TABLE diagram_details ADD COLUMN designer_info_folded TEXT;
             ALTER TABLE diagram_details ADD COLUMN designer_folded TEXT;",
        )
        .expect("add folded columns");
    let titles: Vec<(i64, String)> = {
        let mut stmt = db
            .conn
            .prepare("SELECT id, title FROM diagram_entries")
            .expect("prepare title read");
        stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .expect("read titles")
            .map(|row| row.expect("title row"))
            .collect()
    };
    let designers: Vec<(i64, Option<String>, Option<String>)> = {
        let mut stmt = db
            .conn
            .prepare("SELECT id, designer_info, designer FROM diagram_details")
            .expect("prepare designer read");
        stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
            .expect("read designers")
            .map(|row| row.expect("designer row"))
            .collect()
    };
    let mut bytes = 0usize;
    db.conn.execute_batch("BEGIN").expect("begin");
    for (id, title) in &titles {
        let folded = fold(title);
        bytes += folded.len();
        db.conn
            .execute(
                "UPDATE diagram_entries SET title_folded = ?1 WHERE id = ?2",
                params![folded, id],
            )
            .expect("store folded title");
    }
    for (id, info, designer) in &designers {
        let info_folded = info.as_deref().map(fold);
        let designer_folded = designer.as_deref().map(fold);
        bytes += info_folded.as_ref().map_or(0, String::len);
        bytes += designer_folded.as_ref().map_or(0, String::len);
        db.conn
            .execute(
                "UPDATE diagram_details SET designer_info_folded = ?1, designer_folded = ?2
                 WHERE id = ?3",
                params![info_folded, designer_folded, id],
            )
            .expect("store folded designer text");
    }
    db.conn.execute_batch("COMMIT").expect("commit");
    (start.elapsed().as_secs_f64() * 1000.0, bytes)
}

/// The text clause of a hand-written query for `variant`; the pattern is bound as `?1`.
fn text_clause(variant: Variant, has_text: bool) -> String {
    if !has_text {
        return " AND (1=1 OR ?1 IS NULL) ".to_string();
    }
    match variant {
        Variant::FoldSql => format!(
            " AND (fold(de.title) LIKE fold(?1) ESCAPE '\\'
                   OR fold(dd.designer_info) LIKE fold(?1) ESCAPE '\\'
                   OR fold(dd.designer) LIKE fold(?1) ESCAPE '\\'
                   OR de.design_id LIKE ?1 ESCAPE '\\'
                   {NOTES_CLAUSE}) "
        ),
        Variant::Stored => format!(
            " AND (de.title_folded LIKE ?1 ESCAPE '\\'
                   OR dd.designer_info_folded LIKE ?1 ESCAPE '\\'
                   OR dd.designer_folded LIKE ?1 ESCAPE '\\'
                   OR de.design_id LIKE ?1 ESCAPE '\\'
                   {NOTES_CLAUSE}) "
        ),
        Variant::StoredNoNotes => " AND (de.title_folded LIKE ?1 ESCAPE '\\'
                   OR dd.designer_info_folded LIKE ?1 ESCAPE '\\'
                   OR dd.designer_folded LIKE ?1 ESCAPE '\\'
                   OR de.design_id LIKE ?1 ESCAPE '\\') "
            .to_string(),
    }
}

/// The full SQL of a hand-written query: the predicate of the library search, then either
/// the capped page or the count over it.
fn query_sql(kind: Kind, variant: Variant, has_text: bool) -> String {
    let predicate = format!(
        "SELECT {LIST_COLUMNS}
         FROM diagram_entries de
         LEFT JOIN diagram_details dd ON de.id = dd.entry_id
         LEFT JOIN diagram_tilt_curves tc ON de.id = tc.entry_id
         WHERE 1=1 {} AND de.ignored = 0 ",
        text_clause(variant, has_text)
    );
    match kind {
        Kind::Search => format!("{predicate} ORDER BY de.id ASC LIMIT {SEARCH_RESULT_CAP} "),
        Kind::Count => format!("SELECT COUNT(*) FROM ({predicate}) AS matching"),
    }
}

/// Times one hand-written query for `word` (empty is "no text") on `conn`.
fn measure_sql(conn: &Connection, kind: Kind, variant: Variant, word: &str) -> Timed {
    let sql = query_sql(kind, variant, !word.is_empty());
    let pattern = match variant {
        Variant::FoldSql => format!("%{word}%"),
        Variant::Stored | Variant::StoredNoNotes => format!("%{}%", fold(word)),
    };
    timed(|| {
        let mut stmt = conn
            .prepare_cached(&sql)
            .expect("prepare hand-written query");
        match kind {
            Kind::Search => {
                let mut rows = stmt.query([pattern.as_str()]).expect("run page query");
                let mut seen = 0usize;
                while let Some(row) = rows.next().expect("next row") {
                    // Touch every selected column, as the row decoder does.
                    for column in 0..13 {
                        black_box(row.get_ref(column).expect("column"));
                    }
                    seen += 1;
                }
                seen
            }
            Kind::Count => {
                let count: i64 = stmt
                    .query_row([pattern.as_str()], |row| row.get(0))
                    .expect("run count query");
                usize::try_from(count).unwrap_or_default()
            }
        }
    })
}

/// Times the public call a front end makes: the display page or the exact count.
fn measure_api(db: &Database, kind: Kind, word: &str) -> Timed {
    let range = RangeFilter::default();
    timed(|| match kind {
        Kind::Search => db
            .search_diagrams_display(word, None, None, &range, DisplayFilters::default())
            .expect("display search")
            .items
            .len(),
        Kind::Count => db
            .count_matching_diagrams(word, None, None, &range, DisplayFilters::default())
            .expect("count"),
    })
}

/// Designs the query read: the whole library, unless a full page ended the walk early.
fn scanned_designs(kind: Kind, rows: usize, designs: usize) -> usize {
    let cap = usize::try_from(SEARCH_RESULT_CAP).unwrap_or(0);
    match kind {
        Kind::Search if rows >= cap => rows,
        _ => designs,
    }
}

/// Prints the `MEASURE text_search` line of one case.
fn print_case(case: &str, designs: usize, results: [Timed; 4], kind: Kind) {
    let [api, fold_sql, stored, no_notes] = results;
    let scanned = to_f64(scanned_designs(kind, api.1, designs));
    let saved = (fold_sql.0 - stored.0) / fold_sql.0;
    let saved_without_notes = (fold_sql.0 - no_notes.0) / fold_sql.0;
    println!(
        "MEASURE text_search case={case} designs={designs} angle_rows={} result={} api_ms={:.3} \
         fold_sql_ms={:.3} stored_ms={:.3} stored_no_notes_ms={:.3} api_rows_per_ms={:.1} \
         stored_rows_per_ms={:.1} share_saved_by_stored={saved:.2} \
         share_saved_by_stored_no_notes={saved_without_notes:.2}",
        designs * ANGLE_ROWS_PER_DESIGN,
        api.1,
        api.0,
        fold_sql.0,
        stored.0,
        no_notes.0,
        scanned / api.0,
        scanned / stored.0,
    );
}

/// Measures the three words, for the page and the count, on one library size.
fn measure_library(designs: usize) {
    let plain = Database::new(Some(":memory:")).expect("create in-memory db");
    seed_library(&plain, designs);
    let stored = Database::new(Some(":memory:")).expect("create in-memory db");
    seed_library(&stored, designs);
    let (fill_ms, bytes) = add_folded_columns(&stored);
    println!(
        "MEASURE text_search case=fill_stored_columns designs={designs} fill_ms={fill_ms:.3} \
         folded_bytes={bytes}"
    );

    let words = [
        ("none", ""),
        ("rare_word", RARE_WORD),
        ("no_match", MISSING_WORD),
    ];
    for (kind, kind_name) in [(Kind::Search, "search"), (Kind::Count, "count")] {
        for (word_name, word) in words {
            let api = measure_api(&plain, kind, word);
            let fold_sql = measure_sql(&plain.conn, kind, Variant::FoldSql, word);
            let kept = measure_sql(&stored.conn, kind, Variant::Stored, word);
            let no_notes = measure_sql(&stored.conn, kind, Variant::StoredNoNotes, word);
            assert_eq!(
                api.1, fold_sql.1,
                "{kind_name} {word_name}: api and hand-written fold query disagree"
            );
            assert_eq!(
                api.1, kept.1,
                "{kind_name} {word_name}: stored folded text changes the result"
            );
            if word.is_empty() || word == RARE_WORD {
                assert_eq!(
                    api.1, no_notes.1,
                    "{kind_name} {word_name}: dropping the notes subquery changes the result"
                );
            }
            if word == RARE_WORD && matches!(kind, Kind::Count) {
                assert_eq!(api.1, 3, "the rare word is in exactly three titles");
            }
            print_case(
                &format!("{kind_name}_{word_name}"),
                designs,
                [api, fold_sql, kept, no_notes],
                kind,
            );
        }
    }
}

/// Measures the text search and its count on synthetic libraries of 2,000 and 20,000
/// designs, with the production `fold` callback and with stored folded text.
#[test]
#[ignore = "timing tool: measures the library text search and its count, with fold() and with stored folded text; run with --release -- --ignored --nocapture"]
fn timing_text_search_with_and_without_stored_folded_text() {
    println!(
        "MEASURE text_search columns: designs=library size, angle_rows=angle rows (a tenth carry a note), \
         result=rows of the page (at most {SEARCH_RESULT_CAP}) or the count, api_ms=the public call \
         (search_diagrams_display / count_matching_diagrams), fold_sql_ms=the same predicate \
         written by hand on the same database, stored_ms=that predicate on stored folded \
         columns (this tool's own database, columns after the empty image blob), \
         stored_no_notes_ms=stored without the notes subquery, *_rows_per_ms=designs read per \
         millisecond (a full page ends the walk early), share_saved_by_stored=(fold_sql-stored)/\
         fold_sql, fill_stored_columns=one-off time and bytes to fill the stored columns"
    );
    for designs in LIBRARY_SIZES {
        measure_library(designs);
    }
}
