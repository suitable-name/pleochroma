//! The stored RI ranges (`ri_ranges`): the round trip, replacing a row, the library list, the
//! entries missing a range or holding one of another threshold version, and the cascade on
//! delete.

use super::super::*;
use crate::model::ri_range::StoredRiRange;

fn in_memory_db() -> Database {
    Database::new(Some(":memory:")).expect("create in-memory db")
}

/// Saves one entry at `url` with an (empty) detail row and returns its id.
fn save_entry(db: &Database, title: &str, url: &str) -> i64 {
    db.save_design(
        &FacetingDiagramEntry {
            title: title.to_string(),
            url: url.to_string(),
            design_id: String::new(),
        },
        &FacetingDiagramDetail::default(),
        "local-import",
    )
    .expect("save design")
}

/// Saves a "Mine" entry (a `local://` url) and returns its id.
fn save_mine(db: &Database, title: &str) -> i64 {
    save_entry(
        db,
        title,
        &format!("local://{}.asc", title.to_lowercase().replace(' ', "-")),
    )
}

fn range(entry_id: i64, version: i64, low: Option<f64>, high: Option<f64>) -> StoredRiRange {
    StoredRiRange {
        entry_id,
        planes_hash: 1000 + entry_id,
        threshold_version: version,
        n_low: low,
        n_high: high,
        n0_e4: Some(17700),
    }
}

#[test]
fn a_design_without_a_range_reads_as_none() {
    let db = in_memory_db();
    let id = save_mine(&db, "Plain");
    assert_eq!(db.ri_range(id).unwrap(), None);
    assert_eq!(db.ri_range(id + 1000).unwrap(), None);
}

#[test]
fn put_then_get_round_trips_bounded_and_open_ranges() {
    let db = in_memory_db();
    let a = save_mine(&db, "Alpha");
    let b = save_mine(&db, "Beta");
    let bounded = range(a, 1, Some(1.55), Some(1.9));
    let low_only = range(b, 1, Some(1.6), None);
    db.put_ri_range(&bounded).unwrap();
    db.put_ri_range(&low_only).unwrap();

    assert_eq!(db.ri_range(a).unwrap(), Some(bounded));
    assert_eq!(db.ri_range(b).unwrap(), Some(low_only));
}

#[test]
fn put_replaces_the_row_of_the_same_design() {
    let db = in_memory_db();
    let id = save_mine(&db, "Alpha");
    db.put_ri_range(&range(id, 1, Some(1.5), Some(1.8)))
        .unwrap();
    let newer = StoredRiRange {
        entry_id: id,
        planes_hash: 99,
        threshold_version: 2,
        n_low: Some(1.52),
        n_high: None,
        n0_e4: None,
    };
    db.put_ri_range(&newer).unwrap();

    assert_eq!(db.ri_range(id).unwrap(), Some(newer));
    let rows: i64 = db
        .conn
        .query_row("SELECT COUNT(*) FROM ri_ranges", [], |r| r.get(0))
        .unwrap();
    assert_eq!(rows, 1, "one row per design");
}

#[test]
fn put_for_a_missing_entry_is_refused() {
    let db = in_memory_db();
    assert!(db.put_ri_range(&range(4242, 1, Some(1.5), None)).is_err());
}

/// A range is stored only while the design's revision stamp is the
/// one it was traced against; a moved stamp, a missing design or a `NULL` stamp compared with a
/// value store nothing, and a `NULL` stamp matches `None` (`IS`, not `=`).
#[test]
fn put_ri_range_at_stamp_stores_only_at_the_matching_stamp() {
    let db = in_memory_db();
    let id = save_mine(&db, "Alpha");
    let stamp = db.entry_updated_at(id).unwrap();
    assert!(stamp.is_some(), "a saved design carries a stamp");

    // Stale: the stamp moved on since the range was traced.
    let stale = range(id, 1, Some(1.5), Some(1.8));
    assert!(
        !db.put_ri_range_at_stamp(&stale, stamp.map(|s| s - 1))
            .unwrap()
    );
    assert!(!db.put_ri_range_at_stamp(&stale, None).unwrap());
    assert_eq!(db.ri_range(id).unwrap(), None, "nothing was written");

    // Missing design: no row, no error.
    let missing = range(4242, 1, Some(1.5), None);
    assert!(!db.put_ri_range_at_stamp(&missing, stamp).unwrap());
    assert_eq!(db.ri_range(4242).unwrap(), None);

    // Current stamp: stored, and a second store replaces the row.
    assert!(db.put_ri_range_at_stamp(&stale, stamp).unwrap());
    assert_eq!(db.ri_range(id).unwrap(), Some(stale));
    let newer = range(id, 2, Some(1.6), None);
    assert!(db.put_ri_range_at_stamp(&newer, stamp).unwrap());
    assert_eq!(db.ri_range(id).unwrap(), Some(newer));

    // A NULL stamp matches `None` only.
    db.conn
        .execute(
            "UPDATE diagram_entries SET updated_at = NULL WHERE id = ?1",
            rusqlite::params![id],
        )
        .unwrap();
    let after_null = range(id, 3, Some(1.7), None);
    assert!(!db.put_ri_range_at_stamp(&after_null, stamp).unwrap());
    assert!(db.put_ri_range_at_stamp(&after_null, None).unwrap());
    assert_eq!(db.ri_range(id).unwrap(), Some(after_null));
}

#[test]
fn the_library_list_covers_catalog_and_mine_with_mine_first() {
    let db = in_memory_db();
    let beta = save_mine(&db, "beta");
    let alpha = save_mine(&db, "Alpha");
    let catalogue = save_entry(&db, "Catalog", "https://example.org/catalogue");
    let another = save_entry(&db, "Aardvark", "https://example.org/aardvark");
    let stale = save_mine(&db, "Stale");
    let hidden = save_mine(&db, "Hidden");
    for (id, version) in [
        (beta, 3),
        (alpha, 3),
        (catalogue, 3),
        (another, 3),
        (stale, 2),
        (hidden, 3),
    ] {
        db.put_ri_range(&range(id, version, Some(1.5), Some(1.9)))
            .unwrap();
    }
    db.set_diagram_ignored(hidden, true).unwrap();

    let all = db.library_ri_ranges(3).unwrap();
    let listed: Vec<(i64, &str)> = all
        .iter()
        .map(|(id, name, _)| (*id, name.as_str()))
        .collect();
    assert_eq!(
        listed,
        vec![
            (alpha, "Alpha"),
            (beta, "beta"),
            (another, "Aardvark"),
            (catalogue, "Catalog")
        ],
        "current version, not ignored; Mine first, then the catalog, each ordered by name"
    );
    for (id, _, stored) in &all {
        assert_eq!(stored.entry_id, *id);
        assert_eq!(stored.threshold_version, 3);
        assert_eq!(*stored, db.ri_range(*id).unwrap().unwrap());
    }
    assert_eq!(
        db.library_ri_ranges(9).unwrap(),
        [] as [(i64, String, StoredRiRange); 0]
    );
}

#[test]
fn the_ranges_that_hold_an_index_follow_the_library_list() {
    let db = in_memory_db();
    for i in 1..=90_i64 {
        let url = if i % 3 == 0 {
            format!("local://{i}.asc")
        } else {
            format!("https://example.org/{i}")
        };
        let id = save_entry(&db, &format!("Design {:03}", i % 17), &url);
        let low = (i % 8 != 0).then_some(1.50);
        let high = (i % 11 == 0).then_some(1.65);
        let version = if i == 5 { 2 } else { 3 };
        db.put_ri_range(&range(id, version, low, high)).unwrap();
        if i % 13 == 0 {
            db.set_diagram_ignored(id, true).unwrap();
        }
    }
    let at_most = 1.77 + 1e-9;
    for at_least in [None, Some(1.77 - 1e-9)] {
        let expected: Vec<_> = db
            .library_ri_ranges(3)
            .unwrap()
            .into_iter()
            .filter(|(_, _, stored)| {
                stored.n_low.is_some_and(|low| low <= at_most)
                    && at_least
                        .is_none_or(|bound| stored.n_high.is_none_or(|high| high >= bound))
            })
            .collect();
        assert!(expected.len() > 50, "the limit is reached");
        let found = db
            .library_ranges_holding(&RangeQuery {
                threshold_version: 3,
                at_most,
                at_least,
                limit: 50,
            })
            .unwrap();
        assert!(found.any_computed);
        assert_eq!(found.total, expected.len());
        assert_eq!(found.first, expected[..50]);
    }
}

#[test]
fn the_count_says_whether_anything_was_computed() {
    let db = in_memory_db();
    let ids = [
        save_mine(&db, "One"),
        save_mine(&db, "Two"),
        save_mine(&db, "Three"),
    ];
    let ask = |at_most: f64, at_least: Option<f64>, limit: usize| {
        db.library_ranges_holding(&RangeQuery {
            threshold_version: 3,
            at_most,
            at_least,
            limit,
        })
    };
    let summary = |at_most: f64, at_least: Option<f64>, limit: usize| {
        let found = ask(at_most, at_least, limit).unwrap();
        (found.any_computed, found.total, found.first.len())
    };
    assert_eq!(summary(1.70, None, 2), (false, 0, 0), "nothing stored");
    db.put_ri_range(&range(ids[0], 2, Some(1.50), None)).unwrap();
    assert_eq!(summary(1.70, None, 2), (false, 0, 0), "another version");
    for (id, low) in ids.into_iter().zip([1.50, 1.60, 1.70]) {
        db.put_ri_range(&range(id, 3, Some(low), None)).unwrap();
    }
    assert_eq!(summary(1.40, None, 2), (true, 0, 0));
    assert_eq!(summary(1.50, None, 2), (true, 1, 1));
    assert_eq!(summary(1.70, None, 2), (true, 3, 2));
    assert_eq!(summary(1.70, None, 0), (true, 3, 0));
    db.put_ri_range(&range(ids[0], 3, Some(1.50), Some(1.60)))
        .unwrap();
    assert_eq!(summary(1.50, Some(1.60), 2), (true, 1, 1));
    assert_eq!(summary(1.50, Some(1.61), 2), (true, 0, 0));
    assert!(ask(f64::NAN, None, 2).is_err());
    assert!(ask(1.70, Some(f64::INFINITY), 2).is_err());
    db.conn.execute("DROP TABLE ri_ranges", []).unwrap();
    assert_eq!(summary(1.70, None, 2), (false, 0, 0), "no table");
}

#[test]
fn entries_missing_a_range_cover_no_row_and_another_version() {
    let db = in_memory_db();
    let current = save_mine(&db, "Current");
    let none = save_mine(&db, "None");
    let stale = save_mine(&db, "Stale");
    let catalogue = save_entry(&db, "Catalog", "https://example.org/catalogue");
    let catalogue_done = save_entry(&db, "Catalog Done", "https://example.org/done");
    let catalogue_hidden = save_entry(&db, "Catalog Hidden", "https://example.org/hidden");
    let hidden = save_mine(&db, "Hidden");
    db.put_ri_range(&range(current, 5, Some(1.5), None))
        .unwrap();
    db.put_ri_range(&range(stale, 4, Some(1.5), None)).unwrap();
    db.put_ri_range(&range(catalogue_done, 5, Some(1.5), None))
        .unwrap();
    db.set_diagram_ignored(hidden, true).unwrap();
    db.set_diagram_ignored(catalogue_hidden, true).unwrap();

    assert_eq!(
        db.entries_missing_ri_range(5).unwrap(),
        vec![none, stale, catalogue],
        "no row, or a row of another version; a catalog entry counts, an ignored one never; \
         Mine first"
    );

    // Recomputing the stale row at the current version removes it from the list.
    db.put_ri_range(&range(stale, 5, Some(1.6), None)).unwrap();
    assert_eq!(
        db.entries_missing_ri_range(5).unwrap(),
        vec![none, catalogue]
    );
    // A new threshold version makes every row stale again.
    assert_eq!(
        db.entries_missing_ri_range(6).unwrap(),
        vec![current, none, stale, catalogue, catalogue_done]
    );
}

/// SQLite stores a bound NaN as `NULL`, which reads as "no limit": a bound that is not a
/// finite number is refused instead, and the earlier row stays.
#[test]
fn a_bound_that_is_not_finite_is_refused() {
    let db = in_memory_db();
    let id = save_mine(&db, "Alpha");
    let kept = range(id, 1, Some(1.5), Some(1.9));
    db.put_ri_range(&kept).unwrap();
    for (low, high) in [
        (Some(f64::NAN), Some(1.9)),
        (Some(1.5), Some(f64::INFINITY)),
        (None, Some(f64::NEG_INFINITY)),
    ] {
        assert!(db.put_ri_range(&range(id, 2, low, high)).is_err());
    }
    assert_eq!(db.ri_range(id).unwrap(), Some(kept));
}

#[test]
fn a_range_goes_with_its_entry() {
    let db = in_memory_db();
    let id = save_mine(&db, "Alpha");
    db.put_ri_range(&range(id, 1, Some(1.5), None)).unwrap();
    db.delete_diagram_entry(id).unwrap();

    assert_eq!(db.ri_range(id).unwrap(), None);
    assert_eq!(
        db.library_ri_ranges(1).unwrap(),
        [] as [(i64, String, StoredRiRange); 0]
    );
}
