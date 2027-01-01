//! What typed text and filled forms mean for the next action.

use pleochroma::geometry::stone_metrics::ExternalProportions;
use pleochroma_cut_core::{Design, Edit};
use pleochroma_editor::{
    files::{join_title, split_title},
    index_offset::index_offset_from_text,
    loading::{NumberExprError, eval_number},
    printed_proportions::PrintedFigure,
    unapplied,
};

pub use pleochroma_editor::view_model::yield_report::y_offset_mm;

/// A tier form: the row it shows (below 0: a new tier) and whether it differs from the design.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FormState {
    /// The row the form has loaded.
    pub loaded: i32,
    /// Whether the fields differ from what was loaded.
    pub dirty: bool,
}

impl FormState {
    /// The next action saves this form first: it changes a tier that exists.
    #[must_use]
    pub const fn settles(self) -> bool {
        self.loaded >= 0 && self.dirty
    }

    /// A form for a new tier is filled in. Only its own button adds the tier.
    #[must_use]
    pub const fn new_tier_started(self) -> bool {
        self.loaded < 0 && self.dirty
    }
}

/// `text` as a finite number, else the sentence of the shared reader with `what` in front.
fn number(what: &str, text: &str) -> Result<f64, String> {
    let value = eval_number(text, None).map_err(|error| error.message(what, text))?;
    if value.is_finite() {
        Ok(value)
    } else {
        Err(NumberExprError::NotANumber.message(what, text))
    }
}

/// The cheater offset a text stands for; a blank text is none.
///
/// # Errors
/// "Cheater offset 'abc' is not a number." for a text that is no finite number, or why a
/// calculation cannot be done.
pub fn cheater_offset(text: &str) -> Result<Option<f64>, String> {
    if text.trim().is_empty() {
        return Ok(None);
    }
    number("Cheater offset", text).map(Some)
}

/// How many teeth Rotate by turns the tier.
///
/// # Errors
/// "Rotation 'abc' is not a number.", for a blank text too, or why a calculation cannot be done.
pub fn rotation_teeth(text: &str) -> Result<f64, String> {
    number("Rotation", text)
}

/// The note a text stands for: trimmed, `None` when nothing is left.
#[must_use]
pub fn tier_note(text: &str) -> Option<String> {
    let note = text.trim();
    (!note.is_empty()).then(|| note.to_owned())
}

/// The value of a typed number printed in one way, else the trimmed text.
///
/// So `1.54` and `1.540` are one input, and `1,54` too.
#[must_use]
pub fn same_number_text(text: &str) -> String {
    let trimmed = text.trim();
    eval_number(trimmed, None).map_or_else(|_| trimmed.to_owned(), |value| value.to_string())
}

/// The four texts of "Title, Headers and Footnotes" in Design Settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DetailsTexts {
    /// The first header line that is no marker.
    pub title: String,
    /// The other header lines, joined with ";".
    pub headers: String,
    /// The footnotes, joined with ";".
    pub footnotes: String,
    /// The gear index offset in teeth.
    pub offset: String,
}

/// What the fields show for `design`.
#[must_use]
pub fn details_texts(design: &Design) -> DetailsTexts {
    let (title, extra) = split_title(&design.meta.headers);
    DetailsTexts {
        title,
        headers: extra.join(";"),
        footnotes: design.meta.footnotes.join(";"),
        offset: design.meta.gear_index_offset.to_string(),
    }
}

/// `text` split on `;` into trimmed, non-empty lines.
fn split_lines(text: &str) -> Vec<String> {
    text.split(';')
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_string)
        .collect()
}

/// The header lines for the typed title and the typed further lines: the markers that lead the
/// further lines stay in front of the title.
fn typed_headers(title: &str, extra: &str) -> Vec<String> {
    join_title(title.trim(), split_lines(extra))
}

/// The edit the typed texts stand for; `None` when they are the design's own.
///
/// A list whose text was not typed keeps its stored lines, also a line that holds a ";".
///
/// # Errors
/// The message of [`index_offset_from_text`].
pub fn details_edit(design: &Design, typed: &DetailsTexts) -> Result<Option<Edit>, String> {
    let shown = details_texts(design);
    let headers = if typed.title == shown.title && typed.headers == shown.headers {
        design.meta.headers.clone()
    } else {
        typed_headers(&typed.title, &typed.headers)
    };
    let footnotes = if typed.footnotes == shown.footnotes {
        design.meta.footnotes.clone()
    } else {
        split_lines(&typed.footnotes)
    };
    let offset = if typed.offset == shown.offset {
        design.meta.gear_index_offset
    } else {
        index_offset_from_text(&typed.offset)?
    };
    Ok(design.details_edit(headers, footnotes, offset))
}

/// What the five printed fields show, in the order Vol/W^3, L/W, C/W, P/W, H/W.
#[must_use]
pub fn printed_texts(printed: Option<&ExternalProportions>) -> [String; 5] {
    PrintedFigure::ALL.map(|figure| figure.text(printed))
}

/// The forms of the page that wait for their own button.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Unapplied {
    /// The Preform tab's sizes.
    pub preform: bool,
    /// The form for a new tier.
    pub new_tier: bool,
    /// The gear or the symmetry in Design Settings.
    pub schedule: bool,
}

impl Unapplied {
    /// The sentence of the first form that is filled in.
    #[must_use]
    pub const fn sentence(self) -> Option<&'static str> {
        if self.preform {
            Some(unapplied::PREFORM)
        } else if self.new_tier {
            Some(unapplied::NEW_TIER)
        } else if self.schedule {
            Some(unapplied::SCHEDULE)
        } else {
            None
        }
    }
}

/// The question before the design goes: `name` when it has unsaved changes, `form` when one is
/// filled in.
#[must_use]
pub fn unsaved_message(name: Option<&str>, form: Option<&str>) -> Option<String> {
    match (name, form) {
        (Some(name), None) => Some(format!(
            "\"{name}\" has unsaved changes. Save them (downloads a .psdd file), discard them, \
             or cancel?"
        )),
        (Some(name), Some(form)) => Some(format!(
            "\"{name}\" has unsaved changes. {form} Save the design (downloads a .psdd file), \
             discard everything, or cancel?"
        )),
        (None, Some(form)) => Some(format!("{form} Go on without it?")),
        (None, None) => None,
    }
}

#[cfg(test)]
mod tests {
    use pleochroma::geometry::stone_metrics::ExternalProportions;
    use pleochroma_cut_core::{Design, Edit, PreformSpec};
    use pleochroma_editor::{
        index_offset::INDEX_OFFSET_ERROR, printed_proportions::parse_printed_proportions_form,
        unapplied,
    };

    use super::{
        DetailsTexts, FormState, Unapplied, cheater_offset, details_edit, details_texts,
        printed_texts, rotation_teeth, same_number_text, tier_note, typed_headers,
        unsaved_message, y_offset_mm,
    };

    fn lines(list: &[&str]) -> Vec<String> {
        list.iter().map(|line| (*line).to_owned()).collect()
    }

    #[test]
    fn a_tier_form_is_saved_first_only_for_a_tier_that_exists() {
        for (loaded, dirty, settles, new_tier) in [
            (0, true, true, false),
            (4, true, true, false),
            (0, false, false, false),
            (-1, true, false, true),
            (-1, false, false, false),
        ] {
            let form = FormState { loaded, dirty };
            assert_eq!(form.settles(), settles, "{form:?}");
            assert_eq!(form.new_tier_started(), new_tier, "{form:?}");
        }
    }

    #[test]
    fn an_offset_and_a_note_are_read_from_their_texts() {
        assert_eq!(cheater_offset("1.5"), Ok(Some(1.5)));
        assert_eq!(cheater_offset(" -0.25 "), Ok(Some(-0.25)));
        assert_eq!(cheater_offset(""), Ok(None));
        assert_eq!(cheater_offset("  "), Ok(None));
        for text in ["abc", "inf"] {
            assert_eq!(
                cheater_offset(text),
                Err(format!("Cheater offset '{text}' is not a number."))
            );
        }
        assert_eq!(tier_note(" check meet "), Some("check meet".to_owned()));
        assert_eq!(tier_note(""), None);
        assert_eq!(tier_note("  "), None);
    }

    #[test]
    fn a_typed_number_of_the_inspector_takes_a_decimal_comma() {
        for (text, value) in [
            ("0,25", 0.25),
            ("0.25", 0.25),
            (" -0,25 ", -0.25),
            ("1 + 0,5", 1.5),
        ] {
            assert_eq!(cheater_offset(text), Ok(Some(value)), "{text}");
            assert_eq!(rotation_teeth(text), Ok(value), "{text}");
            assert_eq!(y_offset_mm(text), Ok(value), "{text}");
        }
        for text in ["abc", "inf", "1,234.5"] {
            let said = |what: &str| format!("{what} '{text}' is not a number.");
            assert_eq!(cheater_offset(text), Err(said("Cheater offset")));
            assert_eq!(rotation_teeth(text), Err(said("Rotation")));
            assert_eq!(y_offset_mm(text), Err(said("Y-offset")));
        }
        let comma = |what: &str| {
            format!("{what} '1,5 + 0.5' uses a comma as the decimal mark: type 1.5 + 0.5.")
        };
        assert_eq!(cheater_offset("1,5 + 0.5"), Err(comma("Cheater offset")));
        assert_eq!(rotation_teeth("1,5 + 0.5"), Err(comma("Rotation")));
        assert_eq!(y_offset_mm("1,5 + 0.5"), Err(comma("Y-offset")));
        for (what, answer) in [
            ("Cheater offset", cheater_offset("1 / 0").map(|_| ())),
            ("Rotation", rotation_teeth("1 / 0").map(|_| ())),
            ("Y-offset", y_offset_mm("1 / 0").map(|_| ())),
        ] {
            let said = answer.expect_err("a division by zero");
            let wanted = format!("{what} '1 / 0' cannot be calculated: ");
            assert!(said.starts_with(&wanted), "{said}");
        }
        assert_eq!(cheater_offset(""), Ok(None));
        assert_eq!(
            rotation_teeth(""),
            Err("Rotation '' is not a number.".to_owned())
        );
        assert_eq!(
            y_offset_mm(""),
            Err("Y-offset '' is not a number.".to_owned())
        );
    }

    #[test]
    fn one_number_in_two_spellings_is_one_input() {
        for text in ["1.54", "1.540", "1,54", " 1.54 ", "1.5 + 0.04"] {
            assert_eq!(same_number_text(text), "1.54", "{text}");
        }
        assert_eq!(same_number_text("abc"), "abc");
        assert_eq!(same_number_text(" abc "), "abc");
        assert_eq!(same_number_text("1,5 + 0.04"), "1,5 + 0.04");
        assert_eq!(same_number_text(""), "");
    }

    #[test]
    fn the_details_edit_holds_only_what_was_typed() {
        let mut design = Design::fresh(PreformSpec::block(1.0, 1.0, 2.0), 96, 4, 1.62);
        design.meta.headers = lines(&["Star", "by A; B", "2020"]);
        design.meta.footnotes = lines(&["one", "two; three"]);
        design.meta.gear_index_offset = 0.1 + 0.2;
        let shown = details_texts(&design);
        assert_eq!(
            shown,
            DetailsTexts {
                title: "Star".to_owned(),
                headers: "by A; B;2020".to_owned(),
                footnotes: "one;two; three".to_owned(),
                offset: "0.30000000000000004".to_owned(),
            }
        );
        let typed = |change: fn(&mut DetailsTexts)| {
            let mut texts = shown.clone();
            change(&mut texts);
            details_edit(&design, &texts)
        };
        let text_edit = |headers: &[&str], footnotes: &[&str]| {
            Some(Edit::SetDesignText {
                headers: lines(headers),
                footnotes: lines(footnotes),
            })
        };
        let kept_notes = ["one", "two; three"];
        assert_eq!(details_edit(&design, &shown), Ok(None));
        assert_eq!(
            typed(|t| t.title = "Moon".to_owned()),
            Ok(text_edit(&["Moon", "by A", "B", "2020"], &kept_notes))
        );
        // A blank title keeps its line, so the next one does not become the title.
        assert_eq!(
            typed(|t| t.title = String::new()),
            Ok(text_edit(&["", "by A", "B", "2020"], &kept_notes))
        );
        assert_eq!(
            typed(|t| t.headers = "x; y".to_owned()),
            Ok(text_edit(&["Star", "x", "y"], &kept_notes))
        );
        assert_eq!(
            typed(|t| t.footnotes = "one".to_owned()),
            Ok(text_edit(&["Star", "by A; B", "2020"], &["one"]))
        );
        assert_eq!(
            typed(|t| t.offset = "2.5".to_owned()),
            Ok(Some(Edit::SetGearIndexOffset { teeth: 2.5 }))
        );
        let refused = Err(INDEX_OFFSET_ERROR.to_owned());
        assert_eq!(typed(|t| t.offset = String::new()), refused);
        assert_eq!(typed(|t| t.offset = "abc".to_owned()), refused);

        design.meta.headers = Vec::new();
        design.meta.footnotes = Vec::new();
        design.meta.gear_index_offset = 0.0;
        let mut texts = details_texts(&design);
        assert_eq!(texts.title, "");
        assert_eq!(details_edit(&design, &texts), Ok(None));
        texts.title = "New".to_owned();
        assert_eq!(details_edit(&design, &texts), Ok(text_edit(&["New"], &[])));
        texts = details_texts(&design);
        texts.offset = "1,5".to_owned();
        assert_eq!(
            details_edit(&design, &texts),
            Ok(Some(Edit::SetGearIndexOffset { teeth: 1.5 }))
        );
    }

    #[test]
    fn the_browser_puts_the_title_behind_the_marker() {
        assert_eq!(
            typed_headers(" New ", "RECONSTRUCTED -- a;x"),
            ["RECONSTRUCTED -- a", "New", "x"]
        );
        assert_eq!(typed_headers("", "x"), ["", "x"]);
        assert_eq!(typed_headers("T", ""), ["T"]);
    }

    #[test]
    fn the_printed_fields_show_the_stored_figures() {
        assert_eq!(printed_texts(None), ["", "", "", "", ""]);
        let printed = ExternalProportions {
            vol_w3: Some(0.2175),
            lw: Some(1.0),
            cw: None,
            pw: Some(0.431),
            hw: None,
        };
        let texts = printed_texts(Some(&printed));
        assert_eq!(texts, ["0.2175", "1", "", "0.431", ""]);
        let [volume, length, crown, pavilion, height] = &texts;
        let read = parse_printed_proportions_form(volume, length, crown, pavilion, height)
            .expect("the shown figures read back");
        assert_eq!(printed_texts(Some(&read)), texts);
    }

    #[test]
    fn the_question_names_what_would_be_lost() {
        let sentence = |preform, new_tier, schedule| {
            Unapplied {
                preform,
                new_tier,
                schedule,
            }
            .sentence()
        };
        assert_eq!(sentence(false, false, false), None);
        assert_eq!(sentence(true, false, false), Some(unapplied::PREFORM));
        assert_eq!(sentence(false, true, false), Some(unapplied::NEW_TIER));
        assert_eq!(sentence(false, false, true), Some(unapplied::SCHEDULE));
        assert_eq!(sentence(true, true, true), Some(unapplied::PREFORM));
        assert_eq!(sentence(false, true, true), Some(unapplied::NEW_TIER));

        assert_eq!(unsaved_message(None, None), None);
        assert_eq!(
            unsaved_message(Some("Star"), None).as_deref(),
            Some(
                "\"Star\" has unsaved changes. Save them (downloads a .psdd file), discard \
                 them, or cancel?"
            )
        );
        assert_eq!(
            unsaved_message(None, Some(unapplied::NEW_TIER)).as_deref(),
            Some(
                "The form for a new tier is filled in, but the tier was not added. Go on \
                 without it?"
            )
        );
        assert_eq!(
            unsaved_message(Some("Star"), Some(unapplied::PREFORM)).as_deref(),
            Some(
                "\"Star\" has unsaved changes. The Preform tab holds sizes that were not \
                 applied. Save the design (downloads a .psdd file), discard everything, or \
                 cancel?"
            )
        );
    }
}
