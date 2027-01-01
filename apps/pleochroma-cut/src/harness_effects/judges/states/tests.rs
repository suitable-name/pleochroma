use super::*;
use std::cell::{Cell, RefCell};

const NOT_REACHED: &str = "\"View\" is on screen: not reached within 30000 ms";
const NO_CONTROL: &str = "no visible, enabled control \"View\"";

/// What one call of `to_mark` did.
struct Run {
    answer: Result<(), String>,
    ran: u32,
    waited: bool,
}

/// Calls `to_mark` on a screen that starts as `before`; the steps answer `steps` and set the
/// screen to `sets`.
fn run(before: bool, sets: bool, steps: Result<(), String>) -> Run {
    let there = Cell::new(before);
    let ran = Cell::new(0);
    let waited = Cell::new(false);
    let answer = to_mark(
        "View",
        || there.get(),
        || {
            ran.set(ran.get() + 1);
            if sets {
                there.set(true);
            }
            steps
        },
        || {
            waited.set(true);
            there
                .get()
                .then_some(())
                .ok_or_else(|| NOT_REACHED.to_owned())
        },
    );
    Run {
        answer,
        ran: ran.get(),
        waited: waited.get(),
    }
}

#[test]
fn a_state_needs_a_mark_that_its_own_steps_bring() {
    let reached = run(false, true, Ok(()));
    assert_eq!((reached.answer, reached.ran), (Ok(()), 1));

    let nothing = run(false, false, Ok(()));
    assert_eq!((nothing.answer, nothing.ran), (Err(NOT_REACHED.to_owned()), 1));

    let before = run(true, true, Ok(()));
    let proves_nothing = "its mark \"View\" shows before the state is opened, so it proves nothing";
    assert_eq!((before.answer, before.ran), (Err(proves_nothing.to_owned()), 0));

    let failed = run(false, false, Err(NO_CONTROL.to_owned()));
    assert_eq!(failed.answer, Err(NO_CONTROL.to_owned()));
    assert!(!failed.waited);
}

#[test]
fn a_press_without_its_effect_ends_failed() {
    let not_reached = "the menu is open: not reached within 200 ms";
    for (press, waited, expected, ended, waits) in [
        (Ok(7), Ok(()), Ok(()), &[(7, true)][..], 1),
        (
            Ok(7),
            Err(not_reached.to_owned()),
            Err(not_reached.to_owned()),
            &[(7, false)][..],
            1,
        ),
        (
            Err(NO_CONTROL.to_owned()),
            Ok(()),
            Err(NO_CONTROL.to_owned()),
            &[][..],
            0,
        ),
    ] {
        let list = RefCell::new(Vec::new());
        let calls = Cell::new(0);
        let answer = press_ends(
            press,
            || {
                calls.set(calls.get() + 1);
                waited
            },
            |credit: i32, seen| list.borrow_mut().push((credit, seen)),
        );
        assert_eq!(answer, expected);
        assert_eq!(list.borrow().as_slice(), ended);
        assert_eq!(calls.get(), waits);
    }
}

#[test]
fn the_entry_beside_the_open_one_is_found_or_its_absence_is_told() {
    let none = |count: usize| {
        format!(
            "the library lists {count} designs and none beside the open one, although two or \
             more were seeded"
        )
    };
    for (rows, expected) in [
        (&[(1, "Round"), (2, "Oval")][..], Ok(1)),
        (&[(2, "Round"), (3, "Oval")][..], Ok(1)),
        (&[(1, "Oval"), (3, "Pear")][..], Ok(1)),
        (&[(1, "Round")][..], Err(none(1))),
        (&[][..], Err(none(0))),
    ] {
        let rows: Vec<(i32, String)> = rows
            .iter()
            .map(|&(id, title)| (id, title.to_owned()))
            .collect();
        assert_eq!(other_entry(&rows, 1, "Round"), expected, "{rows:?}");
    }
}

#[test]
fn one_whole_entry_of_a_list_is_replaced() {
    for (list, expected) in [
        ("0, 12, 24", Some("0, 12.4, 24")),
        ("12,24", Some("12.4, 24")),
        ("0, 112, 120, 12.5", None),
        ("", None),
    ] {
        assert_eq!(
            replaced_entry(list, "12", "12.4").as_deref(),
            expected,
            "{list:?}"
        );
    }
}

#[test]
fn the_first_wanted_material_is_chosen() {
    let wanted = ["tanzanite", "topaz"];
    for (names, wanted, expected) in [
        (
            &["Quartz", "Topaz", "Tanzanite (Zoisite)"][..],
            &wanted[..],
            Some(2),
        ),
        (&["Quartz", "Topaz"][..], &wanted[..], Some(1)),
        (&["Quartz", "Sapphire"][..], &wanted[..], None),
        (&[][..], &wanted[..1], None),
        (&["Topaz"][..], &[][..], None),
    ] {
        let names: Vec<String> = names.iter().map(|&name| name.to_owned()).collect();
        assert_eq!(first_listed(&names, wanted), expected, "{names:?} {wanted:?}");
    }
}
