//! The indices of a cutting row one by one: how `AngleItem::index_list` is written and read, and
//! the marks of an index wheel as Slint rows.

use crate::{CmWheelMark, CmWheelScale};
use pleochroma_editor::cutting_mode::dial::{WheelMark, WheelScale};
use slint::SharedString;

/// Stands between two indices of `AngleItem::index_list`.
const SEPARATOR: char = '\u{1f}';

/// The list of `texts`, one index each.
pub fn join<I: AsRef<str>>(texts: impl IntoIterator<Item = I>) -> SharedString {
    let mut list = String::new();
    for (position, text) in texts.into_iter().enumerate() {
        if position > 0 {
            list.push(SEPARATOR);
        }
        list.push_str(text.as_ref());
    }
    SharedString::from(list.as_str())
}

/// The indices of `list`, in order; none for an empty list.
pub fn texts(list: &str) -> Vec<SharedString> {
    if list.is_empty() {
        return Vec::new();
    }
    list.split(SEPARATOR).map(SharedString::from).collect()
}

/// The position `text` names on the wheel: digits with at most one decimal point. Anything
/// else (a word, a sign, a range) is no position.
pub fn value(text: &str) -> Option<f64> {
    let digits = text.chars().filter(char::is_ascii_digit).count();
    let points = text.matches('.').count();
    if digits == 0 || points > 1 || digits + points != text.len() {
        return None;
    }
    text.parse().ok()
}

/// The list of a library row's own text, which can come from any program.
///
/// A dashed list of three or more numbers is split at its dashes; two numbers with one dash can be
/// a range and stay one entry. Any other text is split at its commas.
pub fn of_library_text(text: &str) -> SharedString {
    let trimmed = text.trim();
    let dashed =
        trimmed.split('-').count() > 2 && trimmed.split('-').all(|part| value(part).is_some());
    join(
        trimmed
            .split(if dashed { '-' } else { ',' })
            .map(str::trim)
            .filter(|part| !part.is_empty()),
    )
}

/// The wheel's marked indices as Slint rows.
pub fn wheel_marks(marks: Vec<WheelMark>) -> Vec<CmWheelMark> {
    marks
        .into_iter()
        .map(|mark| CmWheelMark {
            x: mark.x,
            y: mark.y,
            label_x: mark.label_x,
            label_y: mark.label_y,
            label: SharedString::from(mark.label.as_str()),
            ticked: mark.ticked,
        })
        .collect()
}

/// The wheel's scale numbers as Slint rows.
pub fn wheel_scale(scale: Vec<WheelScale>) -> Vec<CmWheelScale> {
    scale
        .into_iter()
        .map(|number| CmWheelScale {
            x: number.x,
            y: number.y,
            label: SharedString::from(number.label.as_str()),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{join, of_library_text, texts, value};
    use slint::SharedString;

    /// What the program joined comes back whole.
    #[test]
    fn a_list_of_the_program_is_never_taken_for_a_range() {
        assert_eq!(texts(&join(["24", "72"])), ["24", "72"]);
        assert_eq!(texts(&join::<&str>([])), [] as [SharedString; 0]);
        assert_eq!(texts(&join(["-"])), ["-"]);
        assert_eq!(texts(&join(["24-72"])), ["24-72"]);

        let library = |text: &str| texts(&of_library_text(text));
        assert_eq!(library("4, 56 ,64,, 116"), ["4", "56", "64", "116"]);
        assert_eq!(library("96-08-16 "), ["96", "08", "16"]);
        assert_eq!(library("03.50-11.50-19.50"), ["03.50", "11.50", "19.50"]);
        assert_eq!(library("0, 3.5, 24"), ["0", "3.5", "24"]);
        for one in ["3-9", "96-08-a", "96--08", "-5", "1.5.2-3-4", "Table"] {
            assert_eq!(library(one), [one], "{one}");
        }
        assert_eq!(library(""), [] as [SharedString; 0]);

        assert_eq!(value("24"), Some(24.0));
        assert_eq!(value("03.50"), Some(3.5));
        assert_eq!(value("0"), Some(0.0));
        assert_eq!(value(".5"), Some(0.5));
        for text in ["", ".", "-5", "1e3", "inf", "3-9", "1.5.2", "Table"] {
            assert_eq!(value(text), None, "{text}");
        }
    }
}
