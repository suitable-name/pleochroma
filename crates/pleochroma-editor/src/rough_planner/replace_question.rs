//! The text of "Replace Saved Plan?", the same in both apps.

use std::fmt::Write as _;

/// What a save replaces and what goes with it.
pub struct Replacement<'a> {
    /// The name of the save.
    pub name: &'a str,
    /// The date of the replaced plan.
    pub date: &'a str,
    /// How many other plans have the name.
    pub namesakes: usize,
    /// How many layouts the save stores.
    pub saved: usize,
    /// How many layouts of the replaced plan the save leaves out.
    pub left_out: usize,
    /// The replaced plan's color fit and photos go.
    pub loses_color: bool,
    /// Stone choices of the replaced plan go.
    pub loses_choices: bool,
}

/// The whole question, in sentences.
#[must_use]
pub fn replace_question(replacement: &Replacement<'_>) -> String {
    let Replacement {
        name,
        date,
        namesakes,
        saved,
        left_out,
        loses_color,
        loses_choices,
    } = *replacement;
    let with = if saved == 1 {
        "this layout".to_owned()
    } else {
        format!("these {saved} layouts")
    };
    let mut text = if namesakes == 0 {
        format!("A saved plan called \"{name}\" already exists. Saving replaces it with {with}.")
    } else {
        let others = if namesakes == 1 {
            "the other one stays"
        } else {
            "the others stay"
        };
        format!(
            "{} saved plans are called \"{name}\". Saving replaces the one from {date} with {with}; {others}.",
            namesakes + 1
        )
    };
    match left_out {
        0 => {}
        1 => text.push_str(" The layout without a star is removed from it."),
        // Writing into a `String` cannot fail.
        count => {
            let _ = write!(
                text,
                " The {count} layouts without a star are removed from it."
            );
        }
    }
    if loses_color {
        text.push_str(" Existing color fits and cached photos will be discarded.");
    }
    if loses_choices {
        text.push_str(" Existing stone orientations, locks and reasons will be replaced by the choices in this save.");
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: Replacement<'static> = Replacement {
        name: "Aqua",
        date: "2026-12-24",
        namesakes: 0,
        saved: 3,
        left_out: 0,
        loses_color: false,
        loses_choices: false,
    };

    #[test]
    fn the_question_counts_what_is_replaced() {
        const ONE: &str = "A saved plan called \"Aqua\" already exists. Saving replaces it with these 3 layouts.";
        const COLOR: &str = " Existing color fits and cached photos will be discarded.";
        const CHOICES: &str = " Existing stone orientations, locks and reasons will be replaced by the choices in this save.";
        const LEFT: &str = " The 3 layouts without a star are removed from it.";
        let rows: [(Replacement<'static>, String); 9] = [
            (BASE, ONE.to_owned()),
            (
                Replacement { saved: 1, ..BASE },
                "A saved plan called \"Aqua\" already exists. Saving replaces it with this layout.".to_owned(),
            ),
            (
                Replacement { namesakes: 1, ..BASE },
                "2 saved plans are called \"Aqua\". Saving replaces the one from 2026-12-24 with these 3 layouts; the other one stays.".to_owned(),
            ),
            (
                Replacement {
                    namesakes: 2,
                    saved: 1,
                    ..BASE
                },
                "3 saved plans are called \"Aqua\". Saving replaces the one from 2026-12-24 with this layout; the others stay.".to_owned(),
            ),
            (Replacement { left_out: 3, ..BASE }, format!("{ONE}{LEFT}")),
            (
                Replacement { left_out: 1, ..BASE },
                format!("{ONE} The layout without a star is removed from it."),
            ),
            (
                Replacement {
                    loses_color: true,
                    ..BASE
                },
                format!("{ONE}{COLOR}"),
            ),
            (
                Replacement {
                    loses_choices: true,
                    ..BASE
                },
                format!("{ONE}{CHOICES}"),
            ),
            (
                Replacement {
                    left_out: 3,
                    loses_color: true,
                    loses_choices: true,
                    ..BASE
                },
                format!("{ONE}{LEFT}{COLOR}{CHOICES}"),
            ),
        ];
        for (replacement, expected) in rows {
            assert_eq!(replace_question(&replacement), expected);
        }
    }
}
