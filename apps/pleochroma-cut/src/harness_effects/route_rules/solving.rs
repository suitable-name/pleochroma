//! What the solving and stone routes decide from the values they read: whether their own press
//! had its effect.

use pleochroma_editor::{baseline_view::set_text, trials::trial_side_label};

/// How far an angle of the crystal axis has to move to count as turned, in degrees.
const AXIS_STEP_DEG: f32 = 0.01;

/// The key of the one row called `name`, of `rows` of (name, key).
///
/// # Errors
///
/// No row or several rows have that name.
pub fn one_named<K>(rows: impl IntoIterator<Item = (String, K)>, name: &str) -> Result<K, String> {
    let mut keys = rows
        .into_iter()
        .filter_map(|(own, key)| (own == name).then_some(key));
    match (keys.next(), keys.count()) {
        (Some(key), 0) => Ok(key),
        (first, rest) => Err(format!(
            "expected one variant {name:?}, found {}",
            usize::from(first.is_some()) + rest
        )),
    }
}

/// Whether the app said that trial `number` became the Baseline; `said` are the messages since
/// the press.
///
/// # Errors
///
/// The sentence a route fails with: the trial that was wanted and what the app said instead.
pub fn trial_became_baseline(number: u32, said: &[String]) -> Result<(), String> {
    let trial = trial_side_label(number);
    if said.contains(&set_text(&trial)) {
        return Ok(());
    }
    let heard = if said.is_empty() {
        "the app said nothing".to_owned()
    } else {
        format!("the app said: {}", said.join(" / "))
    };
    Err(format!(
        "Set as Baseline did not make {trial} the Baseline; {heard}"
    ))
}

/// Whether the row of trial `number` has to be pressed: a press on the picked row would clear
/// the selection.
///
/// # Errors
///
/// `number` is no number a trial can have.
pub fn trial_needs_press(selected: i32, number: u32) -> Result<bool, String> {
    i32::try_from(number)
        .map(|wanted| selected != wanted)
        .map_err(|_| format!("there is no trial {number}"))
}

/// What a press on the row of trial `number` that did not pick it is called; `selected` is
/// negative for none.
#[must_use]
pub fn trial_not_picked(selected: i32, number: u32) -> String {
    let picked = u32::try_from(selected).map_or_else(
        |_| "no trial is picked".to_owned(),
        |other| format!("{} is picked", trial_side_label(other)),
    );
    format!(
        "the press on the row of {} did not pick it; {picked}",
        trial_side_label(number)
    )
}

/// Whether the Tune view's title names the tier `name`: `CROWN MAIN (C1) 34.50°`, or `P1 41.25°`
/// for a tier without a code of its own.
#[must_use]
pub fn title_names_tier(title: &str, name: &str) -> bool {
    title
        .strip_prefix(&name.to_uppercase())
        .and_then(|rest| rest.strip_prefix(' '))
        .is_some_and(|rest| rest.starts_with('(') || !rest.contains(' '))
}

/// Whether an axis turned between two readings of (tilt, azimuth) in degrees: one differs by
/// more than 0.01.
#[must_use]
pub const fn axis_turned(from: (f32, f32), to: (f32, f32)) -> bool {
    (from.0 - to.0).abs() > AXIS_STEP_DEG || (from.1 - to.1).abs() > AXIS_STEP_DEG
}

/// What a route saw of a drag that Escape took back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CancelledDrag {
    /// The press grabbed the handle.
    pub grabbed: bool,
    /// The value changed while the handle was held.
    pub changed: bool,
    /// Escape brought the value back.
    pub back: bool,
}

/// The first thing such a drag did not do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DragFault {
    /// The press did not grab the handle.
    NotGrabbed,
    /// The drag changed nothing, so Escape had nothing to take back.
    NothingChanged,
    /// Escape did not put the value back.
    NotBack,
}

/// The first fault of `drag`; `None` when it did all it had to.
#[must_use]
pub const fn cancel_fault(drag: CancelledDrag) -> Option<DragFault> {
    if !drag.grabbed {
        Some(DragFault::NotGrabbed)
    } else if !drag.changed {
        Some(DragFault::NothingChanged)
    } else if !drag.back {
        Some(DragFault::NotBack)
    } else {
        None
    }
}

/// The presses that bring the list of variants on screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VariantsPresses {
    /// The segment "Variants".
    pub segment: bool,
    /// "Back to Variants", which closes a text comparison.
    pub back: bool,
}

/// `view` is `VariantsModel.view` (1: the Variants view), `diff_open` whether a text comparison
/// covers its list.
#[must_use]
pub const fn variants_presses(view: i32, diff_open: bool) -> VariantsPresses {
    VariantsPresses {
        segment: view != 1,
        back: diff_open,
    }
}

/// Where a word stands in a text: its byte offset, its line and its column in characters, all
/// from 0, and its length in bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Token {
    /// The byte offset in the text.
    pub offset: usize,
    /// The line.
    pub line: usize,
    /// The column, in characters.
    pub column: usize,
    /// The length in bytes.
    pub len: usize,
}

/// The angle of the tier `name` in .asc instructions: where it is when it reads `old`, `None`
/// when it already reads `new`.
///
/// # Errors
///
/// No line cuts a tier of that name, or its angle is neither of the two.
pub fn angle_token(text: &str, name: &str, old: f64, new: f64) -> Result<Option<Token>, String> {
    let mut offset = 0;
    for (line_no, line) in text.split_inclusive('\n').enumerate() {
        let cuts = line.split_whitespace().next() == Some("a")
            && line.split_whitespace().any(|word| word == name);
        if !cuts {
            offset += line.len();
            continue;
        }
        let angle = line.split_whitespace().nth(1).unwrap_or_default();
        let reads = |wanted: f64| {
            angle
                .parse::<f64>()
                .is_ok_and(|value| (value - wanted).abs() < 1e-9)
        };
        if reads(new) {
            return Ok(None);
        }
        if !reads(old) {
            return Err(format!(
                "the angle of {name} reads {angle:?}, expected {old} or {new}"
            ));
        }
        let after_a = line.trim_start().strip_prefix('a').unwrap_or_default();
        let start = line.len() - after_a.trim_start().len();
        return Ok(Some(Token {
            offset: offset + start,
            line: line_no,
            column: line[..start].chars().count(),
            len: angle.len(),
        }));
    }
    Err(format!("there is no line of the tier {name}"))
}

#[cfg(test)]
mod tests {
    use super::{
        CancelledDrag, DragFault, Token, VariantsPresses, angle_token, axis_turned, cancel_fault,
        one_named, title_names_tier, trial_became_baseline, trial_needs_press, trial_not_picked,
        variants_presses,
    };

    #[test]
    fn one_row_of_a_name_gives_its_key() {
        let rows = |named: &[(&str, i32)]| -> Vec<(String, i32)> {
            named
                .iter()
                .map(|&(name, key)| (name.to_owned(), key))
                .collect()
        };
        let name = "Steeper crown";
        let failed = "expected one variant \"Steeper crown\", found ";
        assert_eq!(
            one_named(rows(&[("Variant 1", 7), (name, 9)]), name),
            Ok(9)
        );
        assert_eq!(
            one_named(rows(&[("Variant 1", 7)]), name),
            Err(format!("{failed}0"))
        );
        assert_eq!(
            one_named(rows(&[(name, 8), (name, 9)]), name),
            Err(format!("{failed}2"))
        );
    }

    fn said(texts: &[&str]) -> Vec<String> {
        texts.iter().map(|&text| text.to_owned()).collect()
    }

    #[test]
    fn the_message_names_the_trial_that_became_the_baseline() {
        let wanted = "Baseline set: \"Trial 2\".";
        assert_eq!(trial_became_baseline(2, &said(&[wanted])), Ok(()));
        let restored = "Restored Trial 1. Undo takes it back in one step.";
        assert_eq!(trial_became_baseline(2, &said(&[restored, wanted])), Ok(()));
        let failed = "Set as Baseline did not make Trial 2 the Baseline; ";
        assert_eq!(
            trial_became_baseline(2, &[]),
            Err(format!("{failed}the app said nothing"))
        );
        assert_eq!(
            trial_became_baseline(2, &said(&["Baseline set: \"Trial 1\"."])),
            Err(format!(
                "{failed}the app said: Baseline set: \"Trial 1\"."
            ))
        );
        let others = said(&["Baseline set: \"Trial 12\".", "Pick a trial first."]);
        let answer = trial_became_baseline(2, &others);
        assert!(
            answer.as_ref().is_err_and(|why| {
                why.ends_with("Baseline set: \"Trial 12\". / Pick a trial first.")
            }),
            "{answer:?}"
        );
    }

    #[test]
    fn a_picked_trial_is_not_pressed_again() {
        assert_eq!(trial_needs_press(2, 2), Ok(false));
        assert_eq!(trial_needs_press(1, 2), Ok(true));
        assert_eq!(trial_needs_press(-1, 2), Ok(true));
        assert_eq!(
            trial_needs_press(0, 4_294_967_295),
            Err("there is no trial 4294967295".to_owned())
        );
        assert_eq!(
            trial_not_picked(1, 2),
            "the press on the row of Trial 2 did not pick it; Trial 1 is picked"
        );
        assert_eq!(
            trial_not_picked(-1, 2),
            "the press on the row of Trial 2 did not pick it; no trial is picked"
        );
    }

    #[test]
    fn the_tune_title_names_one_tier() {
        for (title, names) in [
            ("CROWN MAIN (C1) 34.50\u{b0}", true),
            ("CROWN MAIN 34.50\u{b0}", true),
            ("CROWN MAIN 2 (C2) 30.00\u{b0}", false),
            ("TABLE (T) 0.00\u{b0}", false),
            ("CROWN MAINS (C1) 34.50\u{b0}", false),
            ("", false),
        ] {
            assert_eq!(title_names_tier(title, "Crown Main"), names, "{title:?}");
        }
    }

    #[test]
    fn a_drag_that_changed_nothing_is_no_cancelled_drag() {
        for (grabbed, changed, back, fault) in [
            (true, true, true, None),
            (true, false, true, Some(DragFault::NothingChanged)),
            (true, true, false, Some(DragFault::NotBack)),
            (false, false, true, Some(DragFault::NotGrabbed)),
            (true, false, false, Some(DragFault::NothingChanged)),
        ] {
            let drag = CancelledDrag {
                grabbed,
                changed,
                back,
            };
            assert_eq!(cancel_fault(drag), fault, "{drag:?}");
        }
    }

    #[test]
    fn an_axis_turned_when_one_angle_moved() {
        for (to, turned) in [
            ((30.0, 90.0), false),
            ((30.005, 90.0), false),
            ((30.02, 90.0), true),
            ((30.0, 89.98), true),
            ((12.0, 200.0), true),
        ] {
            assert_eq!(axis_turned((30.0, 90.0), to), turned, "{to:?}");
        }
    }

    #[test]
    fn an_open_comparison_is_closed_before_the_list_is_used() {
        for (view, diff_open, segment, back) in [
            (1, false, false, false),
            (1, true, false, true),
            (0, false, true, false),
            (2, true, true, true),
        ] {
            assert_eq!(
                variants_presses(view, diff_open),
                VariantsPresses { segment, back },
                "{view} {diff_open}"
            );
        }
    }

    /// Instructions whose only crown line is `crown`.
    fn text(crown: &str) -> String {
        format!(
            "GemCad 5.0\ng 96 0.0\ny 8 y\nI 1.54\na -40 0.7 0 12 24 n Pavilion_Main\n{crown}\n"
        )
    }

    /// [`angle_token`] as the route asks it.
    fn crown_angle(text: &str) -> Result<Option<Token>, String> {
        angle_token(text, "Crown_Main", 34.5, 36.0)
    }

    #[test]
    fn the_index_36_is_not_the_angle_36() {
        let old = text("a 34.5 0.6 0 12 24 36 n Crown_Main");
        let found = |offset| Token {
            offset,
            line: 5,
            column: 2,
            len: 4,
        };
        assert_eq!(crown_angle(&old), Ok(Some(found(69))));
        assert_eq!(
            crown_angle(&old.replace('\n', "\r\n")),
            Ok(Some(found(74)))
        );
        assert_eq!(
            crown_angle(&text("a 36 0.6 0 12 24 36 n Crown_Main")),
            Ok(None)
        );
        for word in ["35", "x"] {
            let line = format!("a {word} 0.6 0 12 24 36 n Crown_Main");
            assert_eq!(
                crown_angle(&text(&line)),
                Err(format!(
                    "the angle of Crown_Main reads \"{word}\", expected 34.5 or 36"
                ))
            );
        }
        let none = Err("there is no line of the tier Crown_Main".to_owned());
        for other in [
            text("a 34.5 0.6 0 12 24 36 n Crown_Main_2"),
            text("H Crown_Main 34.5"),
            String::new(),
        ] {
            assert_eq!(crown_angle(&other), none, "{other:?}");
        }
    }
}
