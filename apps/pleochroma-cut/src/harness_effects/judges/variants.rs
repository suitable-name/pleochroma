//! What the scenarios of the Variants view must see.

use pleochroma_editor::variants::texts::saved_text;

/// Whether the library holds `change` more variants than `before`.
///
/// An unreadable library is never "equal".
///
/// # Errors
///
/// The text of the failed read of the library.
pub fn stored_changed(
    before: i64,
    now: &Result<i64, String>,
    change: i64,
) -> Result<bool, String> {
    now.as_ref()
        .map(|&now| now == before + change)
        .map_err(Clone::clone)
}

/// Why the messages since the trial save are wrong; `None` when only the marker's save was said.
#[must_use]
pub fn late_save_problem(texts: &[String], marker: &str) -> Option<String> {
    let wanted = saved_text(marker);
    let mut said = false;
    for text in texts.iter().filter(|text| text.starts_with("Saved \"")) {
        if *text != wanted {
            return Some(format!("a late answer was said: {text:?}"));
        }
        said = true;
    }
    (!said).then(|| format!("the marker {marker:?} was never said to be saved"))
}

/// What is wrong with a long list that built `cards` cards for `total` variants.
#[must_use]
pub fn virtualised_problem(cards: usize, total: usize) -> Option<String> {
    if cards == 0 {
        Some(format!("no card was built for {total} variants"))
    } else if cards >= total {
        Some(format!(
            "{cards} cards were built for {total} variants: the list is not virtualised"
        ))
    } else {
        None
    }
}

/// `None` when the working mark went from another variant to the one the card shows.
#[must_use]
pub fn opened_problem(
    before: Option<&str>,
    wanted: Option<&str>,
    now: Option<&str>,
) -> Option<String> {
    if wanted.is_none() {
        Some("the focused card shows no listed variant".to_owned())
    } else if now == before {
        Some(format!("Enter opened no variant (still {before:?})"))
    } else if now != wanted {
        Some(format!("Enter on the card of {wanted:?} opened {now:?}"))
    } else {
        None
    }
}

/// What the Variants view of a window that was opened again shows.
#[derive(Clone, Copy, Debug)]
pub struct Reopened<'a> {
    pub busy: bool,
    pub form_mode: i32,
    /// The listed variants, in the order shown.
    pub names: &'a [String],
    /// The messages sent since the window before was closed.
    pub texts: &'a [String],
}

/// The first thing wrong with a window that was opened again, which must list `wanted`.
#[must_use]
pub fn reopened_problem(seen: &Reopened<'_>, wanted: &[&str]) -> Option<String> {
    if seen.busy {
        return Some("the page is busy".to_owned());
    }
    if seen.form_mode != 0 {
        return Some(format!("a form is open (mode {})", seen.form_mode));
    }
    if seen.names != wanted {
        return Some(format!("the page lists {:?}, not {wanted:?}", seen.names));
    }
    seen.texts
        .iter()
        .find(|text| text.starts_with("Saved \""))
        .map(|text| format!("a late message was shown: {text:?}"))
}

#[cfg(test)]
mod tests {
    use super::{
        Reopened, late_save_problem, opened_problem, reopened_problem, stored_changed,
        virtualised_problem,
    };
    use pleochroma_editor::variants::texts::saved_text;

    #[test]
    fn an_unreadable_library_is_never_an_equal_count() {
        const GONE: &str = "no such table: design_variants";
        let cases = [
            (Ok(6), 1, Ok(true)),
            (Ok(5), 1, Ok(false)),
            (Ok(7), 1, Ok(false)),
            (Ok(4), -1, Ok(true)),
            (Ok(5), 0, Ok(true)),
            (Err(GONE.to_owned()), 0, Err(GONE.to_owned())),
        ];
        for (now, change, wanted) in cases {
            assert_eq!(stored_changed(5, &now, change), wanted, "{now:?} {change}");
        }
    }

    #[test]
    fn only_the_marker_may_be_said_after_the_switch() {
        const LATE: &str = "a late answer was said: \"Saved \\\"Trial 1\\\" as a variant.\"";
        const MISSING: &str = "the marker \"Marker\" was never said to be saved";
        let marker = saved_text("Marker");
        let trial = saved_text("Trial 1");
        let deleted = "Deleted the variant.".to_owned();
        let cases = [
            (vec![marker.clone()], None),
            (vec![deleted.clone(), marker.clone()], None),
            (vec![marker.clone(), marker.clone()], None),
            (vec![trial.clone(), marker.clone()], Some(LATE)),
            (vec![marker, trial], Some(LATE)),
            (Vec::new(), Some(MISSING)),
            (vec![deleted], Some(MISSING)),
        ];
        for (said, wanted) in cases {
            assert_eq!(
                late_save_problem(&said, "Marker").as_deref(),
                wanted,
                "{said:?}"
            );
        }
    }

    #[test]
    fn a_list_without_cards_is_not_virtualised() {
        let cases = [
            (0, Some("no card was built for 30 variants")),
            (1, None),
            (29, None),
            (
                30,
                Some("30 cards were built for 30 variants: the list is not virtualised"),
            ),
            (
                31,
                Some("31 cards were built for 30 variants: the list is not virtualised"),
            ),
        ];
        for (cards, expected) in cases {
            assert_eq!(
                virtualised_problem(cards, 30).as_deref(),
                expected,
                "{cards}"
            );
        }
    }

    struct Opening {
        before: Option<&'static str>,
        wanted: Option<&'static str>,
        now: Option<&'static str>,
        problem: Option<&'static str>,
    }

    const fn opening(
        before: Option<&'static str>,
        wanted: Option<&'static str>,
        now: Option<&'static str>,
        problem: Option<&'static str>,
    ) -> Opening {
        Opening {
            before,
            wanted,
            now,
            problem,
        }
    }

    #[test]
    fn enter_opens_the_variant_of_the_focused_card() {
        let (a, b, c) = (Some("a"), Some("b"), Some("c"));
        let cases = [
            opening(a, b, b, None),
            opening(None, b, b, None),
            opening(a, None, b, Some("the focused card shows no listed variant")),
            opening(a, b, a, Some("Enter opened no variant (still Some(\"a\"))")),
            opening(None, b, None, Some("Enter opened no variant (still None)")),
            opening(
                a,
                b,
                c,
                Some("Enter on the card of Some(\"b\") opened Some(\"c\")"),
            ),
        ];
        for case in cases {
            let found = opened_problem(case.before, case.wanted, case.now);
            assert_eq!(
                found.as_deref(),
                case.problem,
                "{:?} {:?} {:?}",
                case.before,
                case.wanted,
                case.now
            );
        }
    }

    const WANTED: [&str; 2] = ["Mid-gesture", "Key 0"];

    fn texts(values: &[&str]) -> Vec<String> {
        values.iter().map(|&value| value.to_owned()).collect()
    }

    #[test]
    fn a_window_opened_again_shows_only_what_is_stored() {
        let stored = texts(&WANTED);
        let none = Vec::new();
        let ready = texts(&["The library is ready."]);
        let late = texts(&["Saved \"Mid-gesture\" as a variant."]);
        let reversed = texts(&["Key 0", "Mid-gesture"]);
        let empty = Vec::new();
        let clean = Reopened {
            busy: false,
            form_mode: 0,
            names: &stored,
            texts: &none,
        };
        let cases = [
            (clean, None),
            (
                Reopened {
                    texts: &ready,
                    ..clean
                },
                None,
            ),
            (
                Reopened {
                    busy: true,
                    ..clean
                },
                Some("the page is busy"),
            ),
            (
                Reopened {
                    form_mode: 1,
                    ..clean
                },
                Some("a form is open (mode 1)"),
            ),
            (
                Reopened {
                    names: &empty,
                    ..clean
                },
                Some("the page lists [], not [\"Mid-gesture\", \"Key 0\"]"),
            ),
            (
                Reopened {
                    names: &reversed,
                    ..clean
                },
                Some(
                    "the page lists [\"Key 0\", \"Mid-gesture\"], not [\"Mid-gesture\", \"Key 0\"]",
                ),
            ),
            (
                Reopened {
                    texts: &late,
                    ..clean
                },
                Some("a late message was shown: \"Saved \\\"Mid-gesture\\\" as a variant.\""),
            ),
            (
                Reopened {
                    busy: true,
                    form_mode: 1,
                    names: &empty,
                    texts: &late,
                },
                Some("the page is busy"),
            ),
        ];
        for (seen, expected) in cases {
            assert_eq!(
                reopened_problem(&seen, &WANTED).as_deref(),
                expected,
                "{seen:?}"
            );
        }
    }
}
