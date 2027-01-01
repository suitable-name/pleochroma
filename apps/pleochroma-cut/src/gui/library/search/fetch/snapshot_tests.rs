//! One answer of the list is read from one state of the library, and a mark that cannot be read
//! is said.

use super::*;
use pleochroma_vault::{
    local::LOCAL_SOURCE_ID,
    model::{detail::FacetingDiagramDetail, entry::FacetingDiagramEntry, filter::RangeFilter},
};
use std::path::Path;

fn everything() -> FilterSnapshot {
    FilterSnapshot {
        search: String::new(),
        clean_shape: "All".into(),
        clean_gear: "All".into(),
        range: RangeFilter::default(),
        local_only: false,
        tag_filter_name: None,
        id_filter: None,
    }
}

fn store(db: &Database, title: &str, gear: &str) -> i64 {
    let entry = FacetingDiagramEntry {
        title: title.to_owned(),
        url: format!("local://{title}.asc"),
        design_id: String::new(),
    };
    let detail = FacetingDiagramDetail {
        index_gear: Some(gear.to_owned()),
        ..FacetingDiagramDetail::default()
    };
    db.save_design(&entry, &detail, LOCAL_SOURCE_ID)
        .expect("the design is stored")
}

fn library(path: &Path) -> Database {
    Database::new(path.to_str()).expect("the library opens")
}

fn reader(path: &Path) -> Database {
    Database::open_read_only(path.to_str().expect("a UTF-8 path")).expect("a reader")
}

/// "Alpha" (Lozenge, gear 96) and "Bravo" (Oval, gear 80), with their ids.
fn two_designs() -> (Database, [i64; 2]) {
    let db = Database::new(Some(":memory:")).expect("a library");
    let ids = [
        ("Alpha", "local://a.asc", "Lozenge", "96"),
        ("Bravo", "local://b.asc", "Oval", "80"),
    ]
    .map(|(title, url, shape, gear)| {
        let entry = FacetingDiagramEntry {
            title: title.to_owned(),
            url: url.to_owned(),
            design_id: String::new(),
        };
        let id = db
            .save_diagram_entry(&entry, LOCAL_SOURCE_ID)
            .expect("an entry");
        let detail = FacetingDiagramDetail {
            shape: Some(shape.to_owned()),
            index_gear: Some(gear.to_owned()),
            ..FacetingDiagramDetail::default()
        };
        db.save_diagram_detail(&detail, id).expect("a detail");
        id
    });
    (db, ids)
}

#[test]
fn the_list_query_takes_the_whole_snapshot() {
    let (db, ids) = two_designs();
    db.add_tag_to_entry(ids[0], "keep").expect("a tag");
    let db = Arc::new(Mutex::new(db));
    let plain = everything();
    let gears = |filters: &FilterSnapshot| {
        with_read_db(&db, |db| {
            fetch_diagram_list_from_db(db, filters, SortOrder::default())
        })
        .map(|list| {
            list.rows
                .into_iter()
                .filter_map(|row| row.item.index_gear)
                .collect::<Vec<String>>()
        })
    };
    let with = |change: fn(&mut FilterSnapshot)| {
        let mut filters = plain.clone();
        change(&mut filters);
        filters
    };

    assert_eq!(gears(&plain).expect("a list").len(), 2);
    for (filters, expected) in [
        (with(|f| f.clean_shape = "Oval".into()), "80"),
        (with(|f| f.clean_gear = "96".into()), "96"),
        (with(|f| f.tag_filter_name = Some("keep".into())), "96"),
        (with(|f| f.search = "Alpha".into()), "96"),
        (
            FilterSnapshot {
                id_filter: Some(vec![ids[1]]),
                ..plain.clone()
            },
            "80",
        ),
    ] {
        assert_eq!(gears(&filters).expect("a list"), [expected], "{filters:?}");
    }
    let error = gears(&with(|f| f.tag_filter_name = Some("gone".into())))
        .expect_err("the tag is gone");
    assert!(error.to_string().contains("gone"), "{error}");
}

#[test]
fn a_refresh_reads_the_choices_and_the_list_together() {
    let (db, _) = two_designs();
    let db = Arc::new(Mutex::new(db));
    let mut filters = FilterSnapshot {
        clean_gear: "96".into(),
        ..everything()
    };
    let gears = Some(vec!["80".to_owned(), "96".to_owned()]);

    let (choices, list) = fetch_list_and_choices(&db, &filters, SortOrder::default());
    assert_eq!(choices.gears, gears);
    let list = list.expect("a list");
    assert_eq!(list.rows.len(), 1);
    assert_eq!(list.rows[0].item.index_gear.as_deref(), Some("96"));

    filters.clean_gear = "All".into();
    let (choices, list) = fetch_list_and_choices(&db, &filters, SortOrder::default());
    assert_eq!(choices.gears, gears);
    assert_eq!(list.expect("a list").rows.len(), 2);
}

#[test]
fn a_write_during_the_read_does_not_mix_into_a_card() {
    let folder = tempfile::tempdir().expect("a folder");
    let path = folder.path().join("snapshot.db");
    let writer = library(&path);
    let id = store(&writer, "Alpha", "96");
    let old = writer.add_tag_to_entry(id, "Old").expect("a tag");
    let stamp = writer.entry_updated_at(id).expect("the stamp");
    let reader = reader(&path);

    let during = fetch_in_snapshot(&reader, &everything(), SortOrder::CatalogueOrder, || {
        writer.rename_diagram_entry(id, "Renamed").expect("renamed");
        writer.remove_tag_from_entry(id, old.id).expect("untagged");
        writer.add_tag_to_entry(id, "New").expect("tagged");
        writer.set_planner_excluded(id, true).expect("excluded");
    })
    .expect("a list");

    let row = &during.rows[0];
    assert_eq!(row.item.title, "Alpha");
    assert_eq!(row.item.updated_at, stamp);
    assert_eq!(row.tags, ["Old"]);
    assert!(!row.planner_excluded);

    let after = fetch_diagram_list_from_db(&reader, &everything(), SortOrder::CatalogueOrder)
        .expect("a list");
    let row = &after.rows[0];
    assert_eq!(row.item.title, "Renamed");
    assert_eq!(
        row.item.updated_at,
        writer.entry_updated_at(id).expect("the new stamp")
    );
    assert_eq!(row.tags, ["New"]);
    assert!(row.planner_excluded);
}

/// A library of two designs, the first tagged and the second left out of the planner.
fn marked(path: &Path) -> [i64; 2] {
    let db = library(path);
    let ids = [store(&db, "Tagged", "96"), store(&db, "Excluded", "80")];
    db.add_tag_to_entry(ids[0], "keep").expect("a tag");
    db.set_planner_excluded(ids[1], true).expect("excluded");
    ids
}

fn damage(path: &Path, sql: &str) {
    rusqlite::Connection::open(path)
        .expect("a plain connection")
        .execute_batch(sql)
        .expect("the library is damaged");
}

/// The tags and the planner mark of each of `ids`, and whether a mark was lost.
fn marks_of(path: &Path, ids: [i64; 2]) -> ([(Vec<String>, bool); 2], bool) {
    let list = fetch_diagram_list_from_db(&reader(path), &everything(), SortOrder::CatalogueOrder)
        .expect("the rows stay");
    assert_eq!(list.rows.len(), 2);
    let marks = ids.map(|id| {
        let row = list
            .rows
            .iter()
            .find(|row| row.item.id == id)
            .expect("the row is listed");
        (row.tags.clone(), row.planner_excluded)
    });
    (marks, list.marks_lost)
}

#[test]
fn a_failed_tag_or_planner_read_keeps_the_rows() {
    let folder = tempfile::tempdir().expect("a folder");
    let tags_gone = folder.path().join("tags.db");
    let ids = marked(&tags_gone);
    let whole = [(vec!["keep".to_owned()], false), (Vec::new(), true)];
    assert_eq!(marks_of(&tags_gone, ids), (whole, false));
    damage(&tags_gone, "DROP TABLE diagram_tag_links;");
    let without_tags = [(Vec::new(), false), (Vec::new(), true)];
    assert_eq!(marks_of(&tags_gone, ids), (without_tags, true));

    let planner_broken = folder.path().join("planner.db");
    let ids = marked(&planner_broken);
    damage(
        &planner_broken,
        "DROP TABLE diagram_planner_exclusions;
         CREATE TABLE diagram_planner_exclusions (other INTEGER);",
    );
    let without_marks = [(vec!["keep".to_owned()], false), (Vec::new(), false)];
    assert_eq!(marks_of(&planner_broken, ids), (without_marks, true));

    let nothing = FilterSnapshot {
        search: "no such design".into(),
        ..everything()
    };
    let list = fetch_diagram_list_from_db(
        &reader(&planner_broken),
        &nothing,
        SortOrder::CatalogueOrder,
    )
    .expect("an empty list");
    assert!(list.rows.is_empty() && !list.marks_lost);
    let marks = read_marks(&reader(&planner_broken), &[]);
    assert!(marks.tags.is_empty() && marks.planner_excluded.is_empty() && !marks.lost);
}

#[test]
fn a_page_asks_for_the_tags_of_its_own_rows() {
    let db = Database::new(Some(":memory:")).expect("a library");
    let ids = ["Round A", "Round B", "Oval"].map(|title| store(&db, title, "96"));
    for (id, tag) in ids.into_iter().zip(["One", "Two", "Three"]) {
        db.add_tag_to_entry(id, tag).expect("a tag");
    }
    let marks = read_marks(&db, &ids[..2]);
    assert_eq!(marks.tags.len(), 2);
    assert_eq!(marks.tags[&ids[0]], ["One"]);
    assert_eq!(marks.tags[&ids[1]], ["Two"]);
    assert!(!marks.tags.contains_key(&ids[2]));
}

#[test]
fn the_choices_and_the_list_are_of_one_moment() {
    let folder = tempfile::tempdir().expect("a folder");
    let path = folder.path().join("choices.db");
    let writer = library(&path);
    store(&writer, "First", "96");
    let reader = reader(&path);
    let gears = |choices: &FilterChoices| choices.gears.clone().expect("the gears");
    let listed = |list: Result<FetchedDiagramList>| list.expect("a list").rows.len();

    let (choices, list) = choices_and_list(
        &reader,
        &everything(),
        SortOrder::CatalogueOrder,
        || {
            store(&writer, "Late", "77");
        },
    );
    assert_eq!(gears(&choices), ["96"]);
    assert_eq!(listed(list), 1);

    let (choices, list) =
        choices_and_list(&reader, &everything(), SortOrder::CatalogueOrder, || ());
    assert_eq!(gears(&choices), ["77", "96"]);
    assert_eq!(listed(list), 2);
}
