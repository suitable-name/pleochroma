//! The same fixtures through the SQLite `Database` search and this engine, comparing ids and
//! order (and the totals and exclusion counts).

use super::*;
use crate::{
    db::sqlite::{Database, DisplayFilters, SEARCH_RESULT_CAP as SQL_CAP, filter_text},
    local::LOCAL_SOURCE_ID,
    model::performance::{
        PerformanceAggregate, PerformanceBound, PerformanceFilter, PerformanceMetric,
    },
};
use std::{
    path::PathBuf,
    sync::atomic::{AtomicU32, Ordering},
};

/// A fresh temp database path, removed (with its WAL files) on drop.
struct TempDb(PathBuf);

impl TempDb {
    fn new() -> Self {
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "pleochroma_vault_search_parity_{n}_{}.sqlite",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&path);
        Self(path)
    }

    fn path(&self) -> &str {
        self.0.to_str().expect("a UTF-8 temp path")
    }
}

impl Drop for TempDb {
    fn drop(&mut self) {
        for suffix in ["", "-wal", "-shm"] {
            let mut name = self.0.clone().into_os_string();
            name.push(suffix);
            let _ = std::fs::remove_file(PathBuf::from(name));
        }
    }
}

/// One fixture design: the rows saved to the database and the side data around them.
struct Row {
    title: &'static str,
    url: &'static str,
    design_id: &'static str,
    detail: Option<FacetingDiagramDetail>,
    ignored: bool,
    tags: &'static [&'static str],
    created_at: Option<i64>,
    updated_at: Option<i64>,
}

fn detail(
    shape: &str,
    gear: &str,
    ri: &str,
    lw: &str,
    volume: &str,
    facets: &str,
) -> FacetingDiagramDetail {
    FacetingDiagramDetail {
        shape: Some(shape.to_owned()),
        index_gear: Some(gear.to_owned()),
        refractive_index: Some(ri.to_owned()),
        lw_ratio: Some(lw.to_owned()),
        volume: Some(volume.to_owned()),
        facets_count: Some(facets.to_owned()),
        ..FacetingDiagramDetail::default()
    }
}

/// Two tiers with notes, one holding `%` and one a word to search for.
fn noted_detail() -> FacetingDiagramDetail {
    FacetingDiagramDetail {
        angle_settings_table: vec![
            AngleSetting {
                facet: "P1".to_owned(),
                notes: "Polish at 50% speed".to_owned(),
                ..AngleSetting::default()
            },
            AngleSetting {
                facet: "C1".to_owned(),
                notes: "client heirloom".to_owned(),
                ..AngleSetting::default()
            },
        ],
        ..detail("Round", "64", "1.62", "1.0", "0.6", "33+1")
    }
}

/// Two concave tiers, the tool name of one standing apart from its notes.
fn concave_detail() -> FacetingDiagramDetail {
    FacetingDiagramDetail {
        concave_tiers: 2,
        concave_facets: 4,
        angle_settings_table: vec![AngleSetting {
            facet: "D1".to_owned(),
            tool: Some("Ball 6mm".to_owned()),
            notes: "dimple".to_owned(),
            ..AngleSetting::default()
        }],
        ..detail("Heart", "96", "1.5", "1.2", "0.8", "40+0")
    }
}

fn rows() -> Vec<Row> {
    let mut rows = first_rows();
    rows.extend(more_rows());
    rows
}

fn first_rows() -> Vec<Row> {
    let torbjorn = FacetingDiagramDetail {
        designer_info: Some("Torbj\u{f6}rn \u{c5}kesson; JGD 2001".to_owned()),
        designer: Some("\u{c5}kesson, Torbj\u{f6}rn".to_owned()),
        ..detail("Round", "96", "1.54", "1.0", "0.45", "57+8")
    };
    let cams = FacetingDiagramDetail {
        designer_info: Some("Cam\u{2019}s Designs; Facet Journal".to_owned()),
        ..detail("Oval", "96", "1.76", "1.35", "0.5", "49+8")
    };
    let noted = noted_detail();
    let dashes = FacetingDiagramDetail {
        designer: Some("Smith - Jones".to_owned()),
        ..detail("Round", "96", "1.54", "1.05", "0.5", "57+8")
    };
    let concave = concave_detail();
    vec![
        Row {
            title: "Torbj\u{f6}rn Round",
            url: "local://torb.asc",
            design_id: "",
            detail: Some(torbjorn),
            ignored: false,
            tags: &["Favorite"],
            created_at: Some(100),
            updated_at: Some(900),
        },
        Row {
            title: "Cam\u{2019}s Oval",
            url: "https://example.test/cams",
            design_id: "FD-0042",
            detail: Some(cams),
            ignored: false,
            tags: &["Competition"],
            created_at: Some(300),
            updated_at: Some(100),
        },
        Row {
            title: "Round_Brilliant",
            url: "local://rb.asc",
            design_id: "",
            detail: Some(noted),
            ignored: false,
            tags: &["Favorite"],
            created_at: Some(200),
            updated_at: Some(100),
        },
        Row {
            title: "50% Off Design",
            url: "https://example.test/off",
            design_id: "",
            detail: Some(detail("Cushion", "96", "2.42", "1.1", "0.9", "58")),
            ignored: false,
            tags: &["Competition"],
            created_at: None,
            updated_at: Some(500),
        },
        Row {
            title: "Em\u{2014}Dash Design",
            url: "local://dash.asc",
            design_id: "",
            detail: Some(dashes),
            ignored: false,
            tags: &[],
            created_at: Some(300),
            updated_at: None,
        },
        Row {
            title: "Plain",
            url: "local://plain.asc",
            design_id: "",
            detail: None,
            ignored: false,
            tags: &[],
            created_at: Some(50),
            updated_at: Some(50),
        },
        Row {
            title: "Concave Heart",
            url: "local://heart.asc",
            design_id: "",
            detail: Some(concave),
            ignored: false,
            tags: &[],
            created_at: Some(400),
            updated_at: Some(400),
        },
    ]
}

fn more_rows() -> Vec<Row> {
    vec![
        Row {
            title: "Hidden Round",
            url: "https://example.test/hidden",
            design_id: "",
            detail: Some(detail("Round", "96", "1.54", "1.0", "0.45", "57+8")),
            ignored: true,
            tags: &["Favorite"],
            created_at: Some(10),
            updated_at: Some(10),
        },
        Row {
            title: "ZEBRA star",
            url: "https://example.test/zebra",
            design_id: "",
            detail: Some(detail("Star", "80", "1.9", "0.8", "0.3", "80+FC")),
            ignored: false,
            tags: &["Competition"],
            created_at: Some(500),
            updated_at: Some(600),
        },
        Row {
            title: "alpha emerald",
            url: "local://emerald.asc",
            design_id: "",
            detail: Some(detail("Emerald", "96", "1.58", "1.5", "0.7", "44+4")),
            ignored: false,
            tags: &["Favorite"],
            created_at: Some(200),
            updated_at: Some(700),
        },
        Row {
            title: "Alpha Emerald",
            url: "https://example.test/emerald",
            design_id: "",
            detail: Some(detail("Emerald", "96", "1.58", "1.5", "0.7", "44+4")),
            ignored: false,
            tags: &[],
            created_at: Some(200),
            updated_at: Some(700),
        },
        Row {
            title: "\u{c9}clat",
            url: "https://example.test/eclat",
            design_id: "",
            detail: Some(detail("Round", "64", "1.48", "1.0", "0.2", "17")),
            ignored: false,
            tags: &[],
            created_at: Some(600),
            updated_at: Some(800),
        },
        Row {
            title: "Upper Url",
            url: "LOCAL://Upper.asc",
            design_id: "",
            detail: Some(detail("Oval", "96", "1.5", "1.4", "0.5", "49+8")),
            ignored: false,
            tags: &[],
            created_at: Some(700),
            updated_at: Some(200),
        },
    ]
}

struct Fixture {
    _file: TempDb,
    db: Database,
    records: Vec<SearchRecord>,
    ids: Vec<i64>,
}

fn fixture() -> Fixture {
    let file = TempDb::new();
    let db = Database::new(Some(file.path())).expect("create migrated db");
    let mut records = Vec::new();
    let mut ids = Vec::new();
    for row in rows() {
        let entry = FacetingDiagramEntry {
            title: row.title.to_owned(),
            url: row.url.to_owned(),
            design_id: row.design_id.to_owned(),
        };
        let detail = row.detail.clone().unwrap_or_default();
        let id = if row.detail.is_some() {
            db.save_design(&entry, &detail, LOCAL_SOURCE_ID)
                .expect("save design")
        } else {
            db.save_diagram_entry(&entry, LOCAL_SOURCE_ID)
                .expect("save entry")
        };
        if row.ignored {
            db.set_diagram_ignored(id, true).expect("ignore");
        }
        for tag in row.tags {
            db.add_tag_to_entry(id, tag).expect("tag");
        }
        records.push(
            SearchRecord::from_parts(id, &entry, &detail)
                .with_ignored(row.ignored)
                .with_tags(row.tags)
                .with_timestamps(row.created_at, row.updated_at),
        );
        ids.push(id);
    }
    // The store stamps both times with "now"; give them the fixture's distinct values
    // (and NULLs) through a second connection so the date sorts have something to order.
    let conn = rusqlite::Connection::open(file.path()).expect("second connection");
    for record in &records {
        conn.execute(
            "UPDATE diagram_entries SET created_at = ?1, updated_at = ?2 WHERE id = ?3",
            rusqlite::params![record.created_at, record.updated_at, record.id],
        )
        .expect("set timestamps");
    }
    drop(conn);
    Fixture {
        _file: file,
        db,
        records,
        ids,
    }
}

#[derive(Default)]
struct Case {
    name: &'static str,
    query: &'static str,
    shape: &'static str,
    gear: &'static str,
    range: RangeFilter,
    order: SortOrder,
    local_only: bool,
    tag: Option<&'static str>,
    ids: Option<Vec<i64>>,
}

fn named(name: &'static str, query: &'static str) -> Case {
    Case {
        name,
        query,
        ..Case::default()
    }
}

/// A default range filter with `update` applied.
fn ranged(update: impl FnOnce(&mut RangeFilter)) -> RangeFilter {
    let mut range = RangeFilter::default();
    update(&mut range);
    range
}

/// Runs `case` through both and asserts the same ids in the same order, total and
/// exclusion count; also the uncapped id walk.
fn assert_parity(fixture: &Fixture, case: &Case) {
    let tag_id = case.tag.map(|name| {
        fixture
            .db
            .tag_id_by_name(name)
            .expect("tag lookup")
            .expect("the fixture carries this tag")
    });
    let (sql, sql_total) = fixture
        .db
        .search_diagrams_display_with_count(
            case.query,
            filter_text(case.shape),
            filter_text(case.gear),
            &case.range,
            DisplayFilters {
                order: case.order,
                local_only: case.local_only,
                tag_filter: tag_id,
                id_filter: case.ids.as_deref(),
            },
        )
        .expect("sql search");
    let options = SearchOptions {
        order: case.order,
        local_only: case.local_only,
        tag_filter: case.tag,
        id_filter: case.ids.as_deref(),
    };
    let mine = search(
        &fixture.records,
        case.query,
        case.shape,
        case.gear,
        &case.range,
        options,
    );
    let sql_ids: Vec<i64> = sql.items.iter().map(|i| i.id).collect();
    let my_ids: Vec<i64> = mine.items.iter().map(|r| r.id).collect();
    assert_eq!(my_ids, sql_ids, "case '{}': ids and order", case.name);
    assert_eq!(mine.total, sql_total, "case '{}': total", case.name);
    assert_eq!(
        mine.excluded_for_missing_curves, sql.excluded_for_missing_curves,
        "case '{}': performance exclusions",
        case.name
    );

    let sql_walk = fixture
        .db
        .matching_entry_ids(
            case.query,
            filter_text(case.shape),
            filter_text(case.gear),
            &case.range,
            DisplayFilters {
                order: SortOrder::CatalogueOrder,
                local_only: case.local_only,
                tag_filter: tag_id,
                id_filter: case.ids.as_deref(),
            },
        )
        .expect("sql id walk");
    let my_walk = matching_ids(
        &fixture.records,
        case.query,
        case.shape,
        case.gear,
        &case.range,
        options,
    );
    assert_eq!(my_walk, sql_walk, "case '{}': id walk", case.name);
}

fn text_cases() -> Vec<Case> {
    vec![
        named("empty", ""),
        named("blank", "   "),
        named("ascii title", "round"),
        named("upper title", "ROUND"),
        named("padded", "  round  "),
        named("accented upper", "TORBJ\u{d6}RN"),
        named("accented lower", "torbj\u{f6}rn"),
        named("split designer", "\u{e5}kesson"),
        named("plain apostrophe", "cam's"),
        named("curly apostrophe", "Cam\u{2019}s"),
        named("em dash query", "\u{2014}"),
        named("hyphen query", "-"),
        named("designer dash", "smith \u{2014} jones"),
        named("underscore", "_"),
        named("percent", "%"),
        named("50 percent", "50%"),
        named("backslash", "\\"),
        named("design id", "fd-0042"),
        named("design id upper", "FD-"),
        named("note", "heirloom"),
        named("note upper", "HEIRLOOM"),
        named("note with percent", "50% speed"),
        named("tool text is not notes", "Ball"),
        named("accented title only", "\u{e9}clat"),
        named("no match", "zzzzqq"),
    ]
}

#[test]
fn free_text_matches_the_sql_search() {
    let fixture = fixture();
    for case in text_cases() {
        assert_parity(&fixture, &case);
    }
    // The cases above must actually discriminate: a few have to hit and a few to miss.
    let hit = search(
        &fixture.records,
        "TORBJ\u{d6}RN",
        "All",
        "All",
        &RangeFilter::default(),
        SearchOptions::default(),
    );
    assert_eq!(hit.total, 1);
}

#[test]
fn attribute_and_range_filters_match_the_sql_search() {
    let fixture = fixture();
    let mut cases = vec![
        Case {
            name: "shape Round",
            shape: "Round",
            ..Case::default()
        },
        Case {
            name: "shape lowercase is exact",
            shape: "round",
            ..Case::default()
        },
        Case {
            name: "shape All",
            shape: "All",
            ..Case::default()
        },
        Case {
            name: "gear 96",
            gear: "96",
            ..Case::default()
        },
        Case {
            name: "gear 64",
            gear: "64",
            ..Case::default()
        },
        Case {
            name: "gear text",
            gear: "abc",
            ..Case::default()
        },
        Case {
            name: "shape and gear and text",
            query: "round",
            shape: "Round",
            gear: "96",
            ..Case::default()
        },
    ];
    let ranges: Vec<(&'static str, RangeFilter)> = vec![
        ("ri min", ranged(|r| r.ri_min = Some(1.54))),
        ("ri max", ranged(|r| r.ri_max = Some(1.54))),
        (
            "ri band",
            ranged(|r| (r.ri_min, r.ri_max) = (Some(1.5), Some(1.6))),
        ),
        (
            "lw band",
            ranged(|r| (r.lw_min, r.lw_max) = (Some(1.0), Some(1.2))),
        ),
        (
            "volume band",
            ranged(|r| (r.volume_min, r.volume_max) = (Some(0.45), Some(0.7))),
        ),
        (
            "facets band",
            ranged(|r| (r.facets_min, r.facets_max) = (Some(44), Some(57))),
        ),
        ("facets min only", ranged(|r| r.facets_min = Some(58))),
        (
            "ri tolerance",
            ranged(|r| r.ri_tolerance = Some((1.54, 0.01))),
        ),
        (
            "ri tolerance and min",
            ranged(|r| {
                r.ri_min = Some(1.55);
                r.ri_tolerance = Some((1.58, 0.1));
            }),
        ),
        ("concave", ranged(|r| r.has_concave = Some(true))),
        ("planar", ranged(|r| r.has_concave = Some(false))),
        ("include ignored", ranged(|r| r.include_ignored = true)),
        (
            "include ignored and ri",
            ranged(|r| {
                r.include_ignored = true;
                r.ri_max = Some(1.54);
            }),
        ),
    ];
    for (name, range) in ranges {
        cases.push(Case {
            name,
            range,
            ..Case::default()
        });
    }
    for case in &cases {
        assert_parity(&fixture, case);
    }
}

#[test]
fn restrictions_and_sort_orders_match_the_sql_search() {
    let fixture = fixture();
    let some_ids: Vec<i64> = fixture.ids.iter().copied().step_by(2).collect();
    let mut cases = vec![
        Case {
            name: "mine",
            local_only: true,
            ..Case::default()
        },
        Case {
            name: "mine and text",
            local_only: true,
            query: "round",
            ..Case::default()
        },
        Case {
            name: "tag lowercase",
            tag: Some("competition"),
            ..Case::default()
        },
        Case {
            name: "tag with ignored",
            tag: Some("Favorite"),
            range: RangeFilter {
                include_ignored: true,
                ..RangeFilter::default()
            },
            ..Case::default()
        },
        Case {
            name: "id set",
            ids: Some(some_ids),
            ..Case::default()
        },
        Case {
            name: "empty id set",
            ids: Some(Vec::new()),
            ..Case::default()
        },
    ];
    for (name, order) in [
        ("catalogue", SortOrder::CatalogueOrder),
        ("title", SortOrder::Title),
        ("newest", SortOrder::Newest),
        ("edited", SortOrder::RecentlyEdited),
    ] {
        cases.push(Case {
            name,
            order,
            range: RangeFilter {
                include_ignored: true,
                ..RangeFilter::default()
            },
            ..Case::default()
        });
        cases.push(Case {
            name,
            order,
            local_only: true,
            ..Case::default()
        });
        cases.push(Case {
            name,
            order,
            query: "e",
            ..Case::default()
        });
    }
    for case in &cases {
        assert_parity(&fixture, case);
    }
}

#[test]
fn a_performance_filter_matches_the_sql_search_without_curves() {
    let fixture = fixture();
    let filter = PerformanceFilter::new(
        PerformanceMetric::Windowing,
        PerformanceBound::AtMost(20.0),
        45.0,
        PerformanceAggregate::Worst,
    )
    .expect("a valid radius");
    for query in ["", "round"] {
        let case = Case {
            name: "performance",
            query,
            range: RangeFilter {
                performance: vec![filter],
                ..RangeFilter::default()
            },
            ..Case::default()
        };
        assert_parity(&fixture, &case);
    }
}

#[test]
fn the_result_cap_matches_the_sql_search() {
    assert_eq!(i64::try_from(SEARCH_RESULT_CAP).ok(), Some(SQL_CAP));

    let db = Database::new(Some(":memory:")).expect("in-memory db");
    let mut records = Vec::new();
    for n in 0..(SEARCH_RESULT_CAP + 12) {
        let entry = FacetingDiagramEntry {
            title: format!("Design {n}"),
            url: format!("local://design-{n}.asc"),
            design_id: String::new(),
        };
        let detail = FacetingDiagramDetail::default();
        let id = db
            .save_design(&entry, &detail, LOCAL_SOURCE_ID)
            .expect("save design");
        records.push(SearchRecord::from_parts(id, &entry, &detail));
    }
    let (sql, sql_total) = db
        .search_diagrams_display_with_count(
            "design",
            None,
            None,
            &RangeFilter::default(),
            DisplayFilters::default(),
        )
        .expect("sql search");
    let mine = search(
        &records,
        "design",
        "All",
        "All",
        &RangeFilter::default(),
        SearchOptions::default(),
    );
    assert_eq!(sql.items.len(), SEARCH_RESULT_CAP);
    assert_eq!(mine.items.len(), SEARCH_RESULT_CAP);
    assert_eq!(sql_total, SEARCH_RESULT_CAP + 12);
    assert_eq!(mine.total, sql_total);
    let sql_ids: Vec<i64> = sql.items.iter().map(|i| i.id).collect();
    let my_ids: Vec<i64> = mine.items.iter().map(|r| r.id).collect();
    assert_eq!(my_ids, sql_ids);
}
