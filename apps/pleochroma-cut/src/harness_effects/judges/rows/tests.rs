use super::*;
use std::cell::Cell;

#[test]
fn the_exact_name_beats_a_name_that_contains_it() {
    let list = [
        "Diamond",
        "Harness Sapphire Copy",
        "Sapphire",
        "Precious Opal",
    ]
    .map(String::from);
    for (wanted, expected) in [
        ("sapphire", Some(2)),
        ("SAPPHIRE", Some(2)),
        ("opal", Some(3)),
        ("harness", Some(1)),
        ("copy", Some(1)),
        ("No Such Stone", None),
        ("", None),
    ] {
        assert_eq!(option_named(&list, wanted), expected, "{wanted:?}");
    }
    assert_eq!(option_named(&[], "sapphire"), None);
}

#[test]
fn a_held_back_click_is_no_failure_and_an_unsolved_design_is_one() {
    let calls = Cell::new(0_u32);
    let counted = &calls;
    let shown = |answer: Result<(), String>| {
        move || {
            counted.set(counted.get() + 1);
            answer
        }
    };
    let unsolved = "the solve of the loaded design has ended: not reached within 45000 ms";

    assert_eq!(
        click_answer(false, shown(Err(unsolved.to_owned()))),
        Ok(false)
    );
    assert_eq!(calls.get(), 0);
    assert_eq!(click_answer(true, shown(Ok(()))), Ok(true));
    assert_eq!(calls.get(), 1);
    assert_eq!(
        click_answer(true, shown(Err(unsolved.to_owned()))),
        Err(unsolved.to_owned())
    );
}

#[test]
fn a_refused_zoning_is_an_answer_and_a_running_one_is_none() {
    let message = |kind: &str, text: &str| (kind.to_owned(), text.to_owned());
    let info = message("info", "Saved.");
    let no = message("warning", "The stone changed.");
    let bad = message("error", "No memory.");
    let answer = |busy: bool, shown: i32, messages: &[(String, String)]| {
        ZoningPress {
            busy,
            wanted: 0,
            shown,
            messages,
        }
        .answer()
    };
    let refused = |text: &str| Some(Err(text.to_owned()));

    assert_eq!(answer(true, -1, &[]), None);
    assert_eq!(answer(true, 0, std::slice::from_ref(&no)), None);
    assert_eq!(answer(false, -1, &[]), None);
    assert_eq!(answer(false, 1, &[]), None);
    assert_eq!(answer(false, 0, &[]), Some(Ok(())));
    assert_eq!(answer(false, 0, std::slice::from_ref(&info)), Some(Ok(())));
    assert_eq!(answer(false, -1, std::slice::from_ref(&info)), None);
    assert_eq!(
        answer(false, -1, std::slice::from_ref(&no)),
        refused("The stone changed.")
    );
    assert_eq!(
        answer(false, 0, std::slice::from_ref(&no)),
        refused("The stone changed.")
    );
    assert_eq!(answer(false, -1, &[info, bad, no]), refused("No memory."));
}

#[test]
fn a_row_counts_as_held_only_with_all_four_facts() {
    let held = HeldRow {
        wanted: 7,
        selected: 7,
        view_only_reason: 1,
        view_owner: 2,
        geometry_ready: true,
    };
    assert_eq!(held.problem(), None);
    assert!(HeldRow { selected: 3, ..held }.problem().is_some());
    assert_eq!(
        HeldRow {
            view_only_reason: 0,
            ..held
        }
        .problem()
        .as_deref(),
        Some(
            "library row 7 is not held view-only: selected 7, view_only_reason 0, view_owner 2, \
             geometry ready true"
        )
    );
    for wrong in [
        HeldRow {
            view_only_reason: 2,
            ..held
        },
        HeldRow {
            view_owner: 1,
            ..held
        },
        HeldRow {
            geometry_ready: false,
            ..held
        },
    ] {
        assert!(wrong.problem().is_some(), "{wrong:?}");
    }
}

#[test]
fn a_click_that_reaches_nobody_is_a_problem() {
    assert_eq!(click_problem(0, 0), None);
    assert_eq!(
        click_problem(0, -1).as_deref(),
        Some("the click on design 0 asked the library for -1")
    );
    assert_eq!(
        click_problem(7, 3).as_deref(),
        Some("the click on design 7 asked the library for 3")
    );
}

#[test]
fn a_changed_selection_or_design_is_named() {
    let before = OnScreen {
        selected: -1,
        has_design: false,
        design: "",
    };
    let selection = "the click changed the selection from -1 to 4";
    for (after, expected) in [
        (before, None),
        (OnScreen { selected: 4, ..before }, Some(selection)),
        (
            OnScreen {
                has_design: true,
                ..before
            },
            Some("the click opened or closed a design"),
        ),
        (
            OnScreen {
                design: "Oval",
                ..before
            },
            Some("the click changed the open design from \"\" to \"Oval\""),
        ),
        (
            OnScreen {
                selected: 4,
                design: "Oval",
                ..before
            },
            Some(selection),
        ),
    ] {
        assert_eq!(
            before.problem_after(&after).as_deref(),
            expected,
            "{after:?}"
        );
    }
}

#[test]
fn an_empty_measure_is_never_a_pass() {
    let none = Some("the app has no measure, so nothing can be checked");
    for (text, on_screen, wanted, expected) in [
        ("4.69 mm", true, true, None),
        (
            "4.69 mm",
            false,
            true,
            Some("the measure \"4.69 mm\" is not on screen"),
        ),
        ("4.69 mm", false, false, None),
        (
            "4.69 mm",
            true,
            false,
            Some("the stale measure \"4.69 mm\" is on screen"),
        ),
        ("", false, false, none),
        ("", false, true, none),
        ("", true, true, none),
    ] {
        let seen = MeasureSeen { text, on_screen };
        assert_eq!(
            seen.problem(wanted).as_deref(),
            expected,
            "{seen:?} wanted {wanted}"
        );
    }
}

#[test]
fn an_old_color_needs_its_row_and_its_note() {
    let no_row = Some("the popup lists no old single color");
    for (index, note, expected) in [
        (5, "This is one color", None),
        (0, "x", None),
        (-1, "x", no_row),
        (-1, "", no_row),
        (
            5,
            "",
            Some("the popup does not say that the old color is a single one"),
        ),
    ] {
        assert_eq!(legacy_problem(index, note), expected, "{index} {note:?}");
    }
}

#[test]
fn an_old_index_in_the_picture_is_a_problem() {
    let off = |shown: &str| {
        Some(format!(
            "the picture traces the refractive index {shown}, not 1.600"
        ))
    };
    for (traced, expected) in [
        (Some(1.60), None),
        (Some(1.604), None),
        (Some(1.596), None),
        (Some(1.606), off("1.606")),
        (Some(1.77), off("1.770")),
        (Some(f64::NAN), off("NaN")),
        (None, Some("the picture traces no material".to_owned())),
    ] {
        assert_eq!(traced_index_problem(1.60, traced), expected, "{traced:?}");
    }
}

#[test]
fn a_changed_or_missing_design_is_named() {
    let changed = Some("the zoning changed the open design".to_owned());
    let none = Some("the zoning: no design is open, so the check proves nothing".to_owned());
    for (before, after, expected) in [
        (Some("a"), Some("a"), None),
        (Some("a"), Some("b"), changed.clone()),
        (Some("a"), None, changed),
        (None, Some("a"), none.clone()),
        (None, None, none),
    ] {
        assert_eq!(
            design_problem("the zoning", before, after),
            expected,
            "{before:?} {after:?}"
        );
    }
}
