use super::watch::{Notes, watch};
use super::*;
use slint::{ModelTracker, private_unstable_api::re_exports::Property};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

/// A model that records which rows are written.
struct Recording {
    rows: VecModel<i32>,
    writes: RefCell<Vec<usize>>,
}

impl Model for Recording {
    type Data = i32;

    fn row_count(&self) -> usize {
        self.rows.row_count()
    }

    fn row_data(&self, row: usize) -> Option<i32> {
        self.rows.row_data(row)
    }

    fn set_row_data(&self, row: usize, data: i32) {
        self.writes.borrow_mut().push(row);
        self.rows.set_row_data(row, data);
    }

    fn model_tracker(&self) -> &dyn ModelTracker {
        self.rows.model_tracker()
    }
}

fn recording(rows: &[i32]) -> (Rc<Recording>, ModelRc<i32>) {
    let model = Rc::new(Recording {
        rows: VecModel::from(rows.to_vec()),
        writes: RefCell::default(),
    });
    (Rc::clone(&model), ModelRc::from(model))
}

/// An unchanged row needs no write, so the list can keep its existing display.
#[test]
fn only_a_changed_row_is_written_and_an_identical_push_writes_nothing() {
    let (model, rows) = recording(&[1, 2, 3]);
    let mut replaced = 0;
    push_rows(&rows, vec![1, 9, 3], |_| replaced += 1);
    assert_eq!(*model.writes.borrow(), [1]);
    push_rows(&rows, vec![1, 9, 3], |_| replaced += 1);
    assert_eq!(*model.writes.borrow(), [1], "nothing changed");
    assert_eq!(replaced, 0);
    assert_eq!(rows.iter().collect::<Vec<_>>(), [1, 9, 3]);
}

#[test]
fn a_typed_text_is_kept_in_its_row_as_it_was_typed() {
    let (model, rows) = recording(&[1, 2, 3]);
    assert!(change_row(&rows, 1, |number| *number += 10));
    assert_eq!(rows.row_data(1), Some(12));
    assert_eq!(*model.writes.borrow(), [1]);
    assert!(!change_row(&rows, 3, |number| *number += 10));
    assert_eq!(*model.writes.borrow(), [1], "no row 3");
    let (empty, rows) = recording(&[]);
    assert!(!change_row(&rows, 0, |number| *number += 10));
    assert!(empty.writes.borrow().is_empty());
}

type Row = (i32, &'static str);

fn list(rows: &[Row]) -> ModelRc<Row> {
    ModelRc::new(VecModel::from(rows.to_vec()))
}

const fn result(written: usize, inserted: usize, removed: usize, refilled: bool) -> RowSync {
    RowSync {
        written,
        inserted,
        removed,
        refilled,
    }
}

fn assert_notifications(notes: &Notes, answer: RowSync) {
    assert_eq!(notes.changed.borrow().len(), answer.written);
    assert_eq!(notes.added.get(), answer.inserted);
    assert_eq!(notes.removed.get(), answer.removed);
    assert_eq!(notes.resets.get(), usize::from(answer.refilled));
}

#[test]
fn a_row_keeps_its_place_in_the_model_by_its_key() {
    let old = [(1, "a"), (2, "b"), (3, "c")];
    let cases: &[(&[Row], RowSync)] = &[
        (&old, result(0, 0, 0, false)),
        (&[(1, "a"), (2, "x"), (3, "c")], result(1, 0, 0, false)),
        (&[(3, "c"), (1, "a"), (2, "b")], result(0, 1, 1, false)),
        (&[(1, "a"), (3, "c")], result(0, 0, 1, false)),
        (&[(1, "a"), (4, "d"), (3, "c")], result(0, 1, 1, false)),
        (
            &[(1, "a"), (2, "b"), (3, "c"), (4, "d"), (5, "e")],
            result(0, 2, 0, false),
        ),
        (
            &[(0, "z"), (1, "a"), (2, "b"), (3, "c")],
            result(0, 1, 0, false),
        ),
        (&[(3, "x"), (1, "a"), (2, "y")], result(1, 1, 1, false)),
        (&[], result(0, 0, 0, true)),
    ];
    for &(wanted, expected) in cases {
        let current = list(&old);
        let notes = watch(&current);
        let answer = sync_rows(
            &current,
            wanted.to_vec(),
            |row| row.0,
            |_| panic!("the model stays"),
        );
        assert_eq!(answer, expected, "{wanted:?}");
        assert_eq!(current.iter().collect::<Vec<_>>(), wanted);
        assert_notifications(&notes, answer);
        if wanted == old {
            assert_eq!(notes.calls.get(), 0);
        }
        if wanted == [(1, "a"), (2, "x"), (3, "c")] {
            assert_eq!(*notes.changed.borrow(), [1]);
        }
    }

    for wanted in [&[(1, "a")][..], &[]] {
        let current = list(&[]);
        let notes = watch(&current);
        let answer = sync_rows(
            &current,
            wanted.to_vec(),
            |row| row.0,
            |_| panic!("the model stays"),
        );
        assert_eq!(answer, result(0, 0, 0, !wanted.is_empty()));
        assert_eq!(current.iter().collect::<Vec<_>>(), wanted);
        assert_notifications(&notes, answer);
        if wanted.is_empty() {
            assert_eq!(notes.calls.get(), 0);
        }
    }

    let mut replaced = 0;
    let mut got = None;
    let answer = sync_rows(
        &ModelRc::default(),
        vec![(1, "a")],
        |row| row.0,
        |new| {
            replaced += 1;
            got = Some(new);
        },
    );
    assert_eq!(answer, result(0, 0, 0, true));
    assert_eq!(replaced, 1);
    assert_eq!(
        got.map(|model| model.iter().collect::<Vec<_>>()),
        Some(vec![(1, "a")])
    );
}

fn named(ids: impl IntoIterator<Item = i32>) -> Vec<Row> {
    ids.into_iter().map(|id| (id, "r")).collect()
}

#[test]
fn a_new_search_refills_the_same_model() {
    let thousand = named(0..1000);
    let mut edited = thousand.clone();
    edited[500].1 = "x";
    let cases = [
        (thousand.clone(), named(1000..2000), result(0, 0, 0, true)),
        (thousand.clone(), edited, result(1, 0, 0, false)),
        (named(1..=4), named([1, 2, 8, 9]), result(0, 2, 2, false)),
        (named(1..=4), named([1, 7, 8, 9]), result(0, 0, 0, true)),
        (named(1..=4), named((1..=4).rev()), result(0, 0, 0, true)),
        (thousand, named((0..1000).rev()), result(0, 0, 0, true)),
        (named(1..=2), named(1..=6), result(0, 4, 0, false)),
        (named(1..=6), named([5, 6]), result(0, 0, 4, false)),
    ];
    for (index, (old, wanted, expected)) in cases.into_iter().enumerate() {
        let current = list(&old);
        let notes = watch(&current);
        let answer = sync_rows(
            &current,
            wanted.clone(),
            |row| row.0,
            |_| panic!("the model stays"),
        );
        assert_eq!(answer, expected, "case {index}");
        assert_eq!(current.iter().collect::<Vec<_>>(), wanted);
        assert_notifications(&notes, answer);
        if index == 0 {
            assert_eq!(notes.calls.get(), 1);
        }
        if index == 1 {
            assert_eq!(*notes.changed.borrow(), [500]);
        }
    }
}

#[test]
fn equal_keys_are_paired_from_the_top() {
    let cases: &[(&[Row], RowSync)] = &[
        (&[(0, "a"), (0, "x"), (5, "c")], result(1, 0, 0, false)),
        (&[(0, "b"), (5, "c")], result(1, 0, 1, false)),
        (
            &[(0, "a"), (0, "b"), (0, "d"), (5, "c")],
            result(0, 1, 0, false),
        ),
    ];
    for &(wanted, expected) in cases {
        let current = list(&[(0, "a"), (0, "b"), (5, "c")]);
        let answer = sync_rows(
            &current,
            wanted.to_vec(),
            |row| row.0,
            |_| panic!("the model stays"),
        );
        assert_eq!(answer, expected);
        assert_eq!(current.iter().collect::<Vec<_>>(), wanted);
    }
}

#[test]
fn positions_are_written_in_place_also_when_the_count_changes() {
    let current = ModelRc::new(VecModel::from(vec![1, 2]));
    let notes = watch(&current);
    let cases = [
        (vec![4, 5, 6], result(2, 1, 0, false)),
        (vec![4], result(0, 0, 2, false)),
        (vec![], result(0, 0, 1, false)),
        (vec![7], result(0, 1, 0, false)),
        (vec![7], result(0, 0, 0, false)),
    ];
    for (wanted, expected) in cases {
        let calls = notes.calls.get();
        let answer = push_rows(&current, wanted.clone(), |_| panic!("the model stays"));
        assert_eq!(answer, expected);
        assert_eq!(current.iter().collect::<Vec<_>>(), wanted);
        assert_eq!(notes.resets.get(), 0);
        if expected == RowSync::default() {
            assert_eq!(notes.calls.get(), calls);
        }
    }

    let (model, current) = recording(&[1, 2, 3]);
    let mut replaced = 0;
    let mut got = None;
    let mut set = |new| {
        replaced += 1;
        got = Some(new);
    };
    assert_eq!(
        push_rows(&current, vec![1, 9, 3], &mut set),
        result(1, 0, 0, false)
    );
    assert_eq!(*model.writes.borrow(), [1]);
    assert_eq!(
        push_rows(&current, vec![1, 9, 3], &mut set),
        RowSync::default()
    );
    assert_eq!(*model.writes.borrow(), [1]);
    assert_eq!(
        push_rows(&current, vec![1, 9], set),
        result(0, 0, 0, true)
    );
    assert_eq!(replaced, 1);
    assert_eq!(
        got.map(|model| model.iter().collect::<Vec<_>>()),
        Some(vec![1, 9])
    );
    assert_eq!(model.iter().collect::<Vec<_>>(), [1, 9, 3]);
}

#[test]
fn drop_down_entries_are_replaced_only_when_they_differ() {
    let current = ModelRc::new(VecModel::from(vec![true, false, true, true]));
    let mut sets = 0;
    let cases: &[(&[bool], usize)] = &[
        (&[true, false, true, true], 0),
        (&[true, true, true, true], 1),
        (&[true, false], 2),
        (&[], 3),
    ];
    for &(wanted, expected) in cases {
        set_options(&current, wanted, |_| sets += 1);
        assert_eq!(sets, expected);
    }
    let empty = ModelRc::new(VecModel::<bool>::default());
    set_options(&empty, &[], |_| sets += 1);
    assert_eq!(sets, 3);
}

/// A model that counts the rows written to it.
struct Counting {
    rows: VecModel<(i32, bool)>,
    writes: Rc<Cell<usize>>,
}

impl Model for Counting {
    type Data = (i32, bool);

    fn row_count(&self) -> usize {
        self.rows.row_count()
    }

    fn row_data(&self, row: usize) -> Option<Self::Data> {
        self.rows.row_data(row)
    }

    fn set_row_data(&self, row: usize, data: Self::Data) {
        self.writes.set(self.writes.get() + 1);
        self.rows.set_row_data(row, data);
    }

    fn model_tracker(&self) -> &dyn slint::ModelTracker {
        self.rows.model_tracker()
    }
}

fn ticker() -> impl Fn(&mut (i32, bool), &bool) -> bool {
    |row, ticked| {
        let moved = row.1 != *ticked;
        row.1 = *ticked;
        moved
    }
}

/// One changed mark writes one row. Pushing those marks again writes none.
#[test]
fn a_change_of_marks_writes_only_the_rows_that_moved() {
    let writes = Rc::new(Cell::new(0));
    let model = ModelRc::new(Counting {
        rows: VecModel::from(vec![(0, false); 5]),
        writes: Rc::clone(&writes),
    });
    let wanted = [false, false, true, false, false];
    assert_eq!(patch_rows(&model, &wanted, ticker()), 1);
    assert_eq!(writes.get(), 1);
    assert_eq!(model.row_data(2), Some((0, true)));
    assert_eq!(
        patch_rows(&model, &wanted, ticker()),
        0,
        "the same marks write nothing"
    );
    assert_eq!(writes.get(), 1);
    assert_eq!(model.row_count(), 5, "the rows stay");
}

#[test]
fn the_rows_a_pure_callback_reads_are_all_of_them() {
    let model = ModelRc::new(VecModel::from(vec![1, 2, 3]));
    assert_eq!(tracked_rows(&model), [1, 2, 3]);
    assert_eq!(
        tracked_rows(&ModelRc::new(VecModel::<i32>::default())),
        [] as [i32; 0]
    );
    assert_eq!(tracked_rows(&ModelRc::<i32>::default()), [] as [i32; 0]);
    assert_eq!(tracked_rows(&recording(&[4, 5]).1), [4, 5]);

    let model = ModelRc::new(VecModel::from(vec![(0, false); 3]));
    assert_eq!(patch_rows(&model, &[true; 5], ticker()), 3);
    assert_eq!(model.iter().collect::<Vec<_>>(), [(0, true); 3]);
    assert_eq!(patch_rows(&model, &[false], ticker()), 1);
    assert_eq!(
        model.iter().collect::<Vec<_>>(),
        [(0, false), (0, true), (0, true)]
    );
}

#[test]
fn an_open_row_closes_when_its_row_is_gone() {
    let current = list(&[(3, "a"), (7, "b")]);
    let id = |row: &Row| row.0;
    assert_eq!(kept_id(7, &current, id), 7);
    assert_eq!(kept_id(8, &current, id), -1);
    assert_eq!(kept_id(-1, &current, id), -1);
    assert_eq!(kept_id(-1, &list(&[(-1, "a")]), id), -1);
    assert_eq!(kept_id(7, &list(&[]), id), -1);
}

#[test]
fn a_binding_that_reads_tracked_rows_runs_again_after_a_change_in_place() {
    let list = Rc::new(VecModel::from(vec![1, 2, 3]));
    let model = ModelRc::from(Rc::clone(&list));
    let tracked = Box::pin(Property::new(0));
    let plain = Box::pin(Property::new(0));
    tracked.set_binding({
        let model = model.clone();
        move || tracked_rows(&model).iter().sum::<i32>()
    });
    plain.set_binding(move || model.iter().sum::<i32>());
    assert_eq!(tracked.as_ref().get(), 6);
    assert_eq!(plain.as_ref().get(), 6);

    list.set_row_data(1, 10);
    assert_eq!(tracked.as_ref().get(), 14);
    list.push(1);
    assert_eq!(tracked.as_ref().get(), 15);
    list.remove(0);
    assert_eq!(tracked.as_ref().get(), 14);
    list.set_vec(Vec::new());
    assert_eq!(tracked.as_ref().get(), 0);
    assert_eq!(plain.as_ref().get(), 6);
}

#[test]
fn the_longest_run_in_order_is_kept() {
    let cases: &[(&[Option<usize>], &[bool])] = &[
        (&[], &[]),
        (&[Some(0), Some(1), Some(2)], &[true, true, true]),
        (&[Some(2), Some(0), Some(1)], &[false, true, true]),
        (&[None, Some(0), None, Some(1)], &[false, true, false, true]),
        (&[None, None], &[false, false]),
        (
            &[Some(1), Some(2), Some(0), Some(3)],
            &[true, true, false, true],
        ),
    ];
    for &(positions, expected) in cases {
        assert_eq!(kept_in_order(positions), expected);
    }
    let reversed = [Some(3), Some(2), Some(1), Some(0)];
    assert_eq!(
        kept_in_order(&reversed)
            .into_iter()
            .filter(|&keep| keep)
            .count(),
        1
    );
}

#[test]
fn the_row_helpers_belong_to_the_kit() {
    let manifest = include_str!("../../Cargo.toml");
    assert!(manifest.contains("rows = [\"dep:slint\"]"));
    let dependencies = manifest
        .split_once("\n[dependencies]")
        .and_then(|(_, rest)| rest.split("\n[").next())
        .expect("the dependencies of the kit");
    let slint = dependencies
        .lines()
        .find(|line| line.starts_with("slint "))
        .expect("the slint entry");
    assert!(slint.contains("optional = true"), "{slint}");
}
