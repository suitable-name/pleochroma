//! The picture cache, the reading of the pictures the cards ask for, and the list that changes
//! in place.

use super::{
    super::{
        capture::{self, Pixels},
        pictures::{CAPACITY, Lookup, PictureCache, PictureKey, Pictures},
        rows_model::{ListedRow, RowsModel},
        store::{self, SaveRequest, VariantName},
    },
    UUID_A, memory_db, round_brilliant, summary,
};
use crate::gui::model_sync::{RowSync, watch::watch};
use pleochroma_editor::variants::{capture::design_text, rows};
use pleochroma_vault::model::design_variant::VariantSummary;
use slint::{Model, ModelRc};
use std::{cell::Cell, collections::BTreeSet, rc::Rc};

const fn key(id: i64, revision: i64) -> PictureKey {
    PictureKey { id, revision }
}

/// `summaries` as the list shows them, newest first, `branch` marked.
pub(super) fn listed(summaries: &[VariantSummary], branch: Option<i64>) -> Vec<ListedRow> {
    rows::build_rows(&store::entries(summaries), branch, 2_000, &|seconds| seconds)
        .into_iter()
        .filter_map(|row| {
            summaries
                .iter()
                .find(|summary| summary.variant_id == row.id)
                .map(|summary| ListedRow {
                    picture: store::picture_key(summary),
                    row,
                })
        })
        .collect()
}

/// The variants 1 to `count`, each saved a second after the one before.
fn variants(count: i64) -> Vec<VariantSummary> {
    (1..=count)
        .map(|id| summary(id, &format!("V{id}"), 1_000 + id, None, None))
        .collect()
}

/// What a list was told by one update of thirty rows with variant 30 marked.
struct Told {
    sync: RowSync,
    changed: Vec<usize>,
    added: usize,
    removed: usize,
    resets: usize,
    calls: usize,
}

fn told(wanted: Vec<ListedRow>) -> Told {
    let model = Rc::new(RowsModel::new(Rc::new(Pictures::new(CAPACITY))));
    model.update(listed(&variants(30), Some(30)));
    let list = ModelRc::from(Rc::clone(&model));
    let notes = watch(&list);
    let names: Vec<String> = wanted.iter().map(|listed| listed.row.name.clone()).collect();
    let sync = model.update(wanted);
    assert_eq!(list.row_count(), names.len());
    let shown: Vec<String> = list.iter().map(|row| row.name.to_string()).collect();
    assert_eq!(shown, names);
    Told {
        sync,
        changed: notes.changed.borrow().clone(),
        added: notes.added.get(),
        removed: notes.removed.get(),
        resets: notes.resets.get(),
        calls: notes.calls.get(),
    }
}

#[test]
fn a_change_of_one_variant_touches_one_row() {
    let base = variants(30);
    let written = |count: usize| RowSync {
        written: count,
        ..RowSync::default()
    };

    // Row 5 is variant 25, row 3 is variant 27, row 10 is variant 20.
    let mut renamed = base.clone();
    renamed[24].name = "Renamed".to_owned();
    let one = told(listed(&renamed, Some(30)));
    assert_eq!((one.sync, one.changed), (written(1), vec![5]));

    let mut noted = base.clone();
    noted[26].note = Some("Crown 37".to_owned());
    let one = told(listed(&noted, Some(30)));
    assert_eq!((one.sync, one.changed), (written(1), vec![3]));

    let moved = told(listed(&base, Some(23)));
    assert_eq!((moved.sync, moved.changed), (written(2), vec![0, 7]));

    let mut more = base.clone();
    more.push(summary(31, "V31", 1_031, None, None));
    let new = told(listed(&more, Some(30)));
    let inserted = RowSync {
        inserted: 1,
        ..RowSync::default()
    };
    assert_eq!((new.sync, new.added), (inserted, 1));

    let mut fewer = base.clone();
    fewer.retain(|summary| summary.variant_id != 20);
    let gone = told(listed(&fewer, Some(30)));
    let removed = RowSync {
        removed: 1,
        ..RowSync::default()
    };
    assert_eq!((gone.sync, gone.removed), (removed, 1));

    let same = told(listed(&base, Some(30)));
    assert_eq!((same.sync, same.calls), (RowSync::default(), 0));

    let none = told(Vec::new());
    let all = RowSync {
        removed: 30,
        ..RowSync::default()
    };
    assert_eq!((none.sync, none.removed), (all, 30));

    let mut exchanged = listed(&base, Some(30));
    exchanged.swap(2, 3);
    let other = told(exchanged);
    assert!(other.sync.refilled);
    assert_eq!(other.resets, 1);
}

/// The cache of decoded pictures is bounded, drops the least recently
/// used one first, and keeps what is read again.
#[test]
fn the_picture_cache_is_bounded_and_drops_the_least_recently_used() {
    let mut cache = PictureCache::new(3);
    for id in 1..=3 {
        cache.insert(key(id, 10), Some(Pixels::new(1, 1)));
    }
    // Reading 1 makes 2 the least recently used.
    assert!(matches!(cache.get(key(1, 10)), Lookup::Hit(_)));
    cache.insert(key(4, 10), None);
    assert_eq!(cache.len(), 3);
    assert!(
        matches!(cache.get(key(2, 10)), Lookup::Miss),
        "the least recently used went"
    );
    assert!(matches!(cache.get(key(1, 10)), Lookup::Hit(Some(_))));
    assert!(
        matches!(cache.get(key(4, 10)), Lookup::Hit(None)),
        "a variant with no picture is remembered as having none"
    );
}

/// Forgetting empties the cache, and a read that was out before brings nothing into it.
#[test]
fn forgotten_pictures_are_asked_for_again() {
    let pictures = Pictures::new(8);
    assert!(matches!(pictures.look(key(1, 10)), Lookup::Miss));
    assert_eq!(pictures.take_wanted(), Some(vec![key(1, 10)]));
    let drawn = || Ok(vec![(key(1, 10), Some(Pixels::new(1, 1)))]);
    assert_eq!(pictures.landed(drawn()), [key(1, 10)]);
    assert_eq!(pictures.kept(), 1);

    pictures.forget();
    assert_eq!(pictures.kept(), 0);
    assert!(matches!(pictures.look(key(1, 10)), Lookup::Miss));
    assert_eq!(pictures.take_wanted(), Some(vec![key(1, 10)]));
    pictures.forget();
    assert_eq!(pictures.landed(drawn()), [key(1, 10)]);
    assert_eq!(pictures.kept(), 0, "a picture of before is not kept");
    assert_eq!(pictures.landed(drawn()), [key(1, 10)]);
    assert_eq!(pictures.kept(), 1);
}

/// The cache is keyed by id and revision, so a variant that comes back
/// under the same id with another save time shows no picture of the old one.
#[test]
fn a_picture_belongs_to_its_variants_id_and_revision() {
    let mut cache = PictureCache::new(8);
    cache.insert(key(7, 100), Some(Pixels::new(2, 2)));
    assert!(matches!(cache.get(key(7, 100)), Lookup::Hit(_)));
    assert!(matches!(cache.get(key(7, 101)), Lookup::Miss));
    assert!(matches!(cache.get(key(8, 100)), Lookup::Miss));
}

/// The newest variant is deleted and another is saved in the same second.
/// The library never hands out the deleted id again (`AUTOINCREMENT`), so the new variant's
/// cache key is new and its own picture is read, not the deleted one's.
#[test]
fn a_variant_saved_after_a_delete_in_the_same_second_gets_its_own_picture() {
    let db = memory_db();
    let design = round_brilliant();
    let text = design_text(&design).expect("written");
    let png = capture::picture_png(&design).expect("drawn");
    let save_one = |name: &str| {
        store::save(
            &db,
            &SaveRequest {
                uuid: UUID_A,
                name: VariantName::Typed(name),
                note: None,
                design_text: &text,
                picture_png: Some(png.as_slice()),
                parent: None,
                now: 500,
            },
        )
        .expect("saved")
        .id
    };
    let old = save_one("Old");
    let pictures = Rc::new(Pictures::new(16));
    let model = RowsModel::new(Rc::clone(&pictures));
    let list = || listed(&store::list(&db, UUID_A).expect("listed"), None);
    model.update(list());
    assert!(model.row_data(0).expect("a row").picture_loading);
    let keys = pictures.take_wanted().expect("wanted");
    let read = store::read_pictures(&db, &keys)
        .expect("read")
        .into_iter()
        .map(|(key, png)| (key, png.as_deref().and_then(capture::decode_png)))
        .collect();
    pictures.landed(Ok(read));
    assert!(model.row_data(0).expect("a row").has_picture);

    store::delete(&db, old).expect("deleted");
    let new = save_one("New");
    assert_ne!(new, old, "a deleted id is not handed out again");
    model.update(list());
    let row = model.row_data(0).expect("a row");
    assert!(row.picture_loading, "not the deleted one's picture");
    assert_eq!(pictures.take_wanted(), Some(vec![key(new, 500)]));
}

/// One picture for every key.
fn answered(keys: &[PictureKey]) -> Vec<(PictureKey, Option<Pixels>)> {
    keys.iter()
        .map(|&key| (key, Some(Pixels::new(1, 1))))
        .collect()
}

/// A counter of how often a picture was asked for.
fn counting(pictures: &Pictures) -> Rc<Cell<usize>> {
    let asked = Rc::new(Cell::new(0));
    let count = Rc::clone(&asked);
    pictures.set_ask(move || count.set(count.get() + 1));
    asked
}

#[test]
fn only_the_pictures_of_the_cards_on_screen_are_read() {
    let pictures = Rc::new(Pictures::new(CAPACITY));
    let asked = counting(&pictures);
    let model = RowsModel::new(Rc::clone(&pictures));
    model.update(listed(&variants(600), None));

    for index in 0..4 {
        let row = model.row_data(index).expect("a row");
        assert!(row.picture_loading && !row.has_picture);
    }
    assert!(asked.get() > 0);
    let keys = pictures.take_wanted().expect("four are wanted");
    assert_eq!(keys.len(), 4);
    assert_eq!(pictures.take_wanted(), None);
    assert_eq!(pictures.landed(Ok(answered(&keys))), keys);
    for index in 0..4 {
        let row = model.row_data(index).expect("a row");
        assert!(row.has_picture && !row.picture_loading);
    }
    assert_eq!(pictures.take_wanted(), None);

    let mut seen: BTreeSet<PictureKey> = keys.into_iter().collect();
    for top in (4..600).step_by(4) {
        for index in top..top + 4 {
            model.row_data(index).expect("a row");
        }
        let keys = pictures.take_wanted().expect("wanted");
        for &key in &keys {
            assert!(seen.insert(key), "wanted once");
        }
        pictures.landed(Ok(answered(&keys)));
        assert!(pictures.kept() <= CAPACITY);
    }
    assert_eq!(seen.len(), 600);

    // The first row was dropped from the cache meanwhile.
    assert!(model.row_data(0).expect("a row").picture_loading);
    assert_eq!(pictures.take_wanted().map(|keys| keys.len()), Some(1));
    assert!(model.row_data(600).is_none());
}

#[test]
fn a_picture_read_ends_in_every_case() {
    let pictures = Rc::new(Pictures::new(CAPACITY));
    let asked = counting(&pictures);
    let (a, b) = (key(1, 10), key(2, 10));
    assert_eq!(pictures.take_wanted(), None);

    assert!(matches!(pictures.look(a), Lookup::Miss));
    assert_eq!(pictures.take_wanted(), Some(vec![a]));
    assert!(matches!(pictures.look(a), Lookup::Miss));
    assert!(matches!(pictures.look(b), Lookup::Miss));
    assert_eq!(pictures.take_wanted(), None, "a read is out");
    assert_eq!(pictures.landed(Ok(vec![(a, None)])), vec![a]);
    assert!(matches!(pictures.look(a), Lookup::Hit(None)));
    assert_eq!(pictures.take_wanted(), Some(vec![b]));

    let lost = Err("The pictures of the variants could not be read".into());
    assert_eq!(pictures.landed(lost), Vec::new());
    assert!(matches!(pictures.look(b), Lookup::Miss));
    assert_eq!(pictures.take_wanted(), Some(vec![b]));
    assert_eq!(asked.get(), 3);

    // A row whose picture is known to be missing says so.
    let model = Rc::new(RowsModel::new(Rc::clone(&pictures)));
    model.update(listed(&[summary(1, "One", 10, None, None)], None));
    let row = model.row_data(0).expect("a row");
    assert!(!row.picture_loading && !row.has_picture);

    // Pictures that arrive tell only the rows that show them.
    let shown_rows = ModelRc::from(Rc::clone(&model));
    let notes = watch(&shown_rows);
    model.pictures_arrived(&[a]);
    assert_eq!(*notes.changed.borrow(), [0]);
    model.update(listed(&[summary(2, "Two", 10, None, None)], None));
    let before = notes.calls.get();
    model.pictures_arrived(&[a]);
    assert_eq!(notes.calls.get(), before, "the key is not listed any more");
}
