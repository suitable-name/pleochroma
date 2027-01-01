//! Fitting text into the PDF sheet's cells: a text is shrunk from its cell's size down to the
//! print minimum ([`MIN_PRINT_PT`]); when it still does not fit it is wrapped at the print
//! minimum, and a unit wider than its cell is broken between characters. Nothing is set below
//! the print minimum.

use super::{Canvas, Font, LINE_BREAK, MIN_PRINT_PT};

/// Text fitted into a cell: the size it is set at and the lines it prints on.
pub(super) struct Fitted {
    /// The size in points: the cell's own size, or smaller down to the floor.
    pub(super) size: f32,
    /// The lines the text prints on: one line when it fits above the floor, else its wrap at
    /// the floor.
    pub(super) lines: Vec<String>,
}

/// `text` fitted into `width` in `font`: shrunk from `size` down to `floor`. When the shrunk
/// size is above `floor` the text is one line at that size; at `floor` it is wrapped at the
/// floor into lines at most `width` wide, a unit wider than the width broken between
/// characters. `floor` is never below [`MIN_PRINT_PT`].
pub(super) fn fit_cell(
    canvas: &mut Canvas,
    text: &str,
    font: Font,
    size: f32,
    floor: f32,
    width: f32,
) -> Fitted {
    debug_assert!(
        floor >= MIN_PRINT_PT,
        "the print minimum is the lowest size"
    );
    let fitted = shrink_to_fit(canvas, text, font, size, floor, width);
    if fitted > floor {
        Fitted {
            size: fitted,
            lines: vec![text.to_string()],
        }
    } else {
        Fitted {
            size: floor,
            lines: wrap(canvas, text, font, floor, width),
        }
    }
}

/// `text` shrunk from `size` down to `min` (never below) to fit `width`: the size returned is
/// measured to fit, or is `min` when even `min` is too wide.
pub(super) fn shrink_to_fit(
    canvas: &mut Canvas,
    text: &str,
    font: Font,
    size: f32,
    min: f32,
    width: f32,
) -> f32 {
    let natural = canvas.width(text, font, size);
    if natural <= width || natural <= 0.0 {
        return size;
    }
    let mut fitted = (size * width / natural).max(min);
    // The ratio can leave the text a rounding step over its width; shrink until it fits or
    // the floor is reached. A ratio that rounds back to the same size moves one representable
    // size down instead, so a size returned above the floor is measured to fit.
    for _ in 0..8 {
        let held = canvas.width(text, font, fitted);
        if held <= width || fitted <= min {
            break;
        }
        let ratio = (fitted * width / held).max(min);
        let smaller = if ratio < fitted {
            ratio
        } else {
            fitted.next_down()
        };
        fitted = smaller.max(min);
    }
    fitted
}

/// The pieces `text` may be broken into: each ends after a space, or after a dash that follows
/// a letter or digit (an index list breaks after its dashes, a minus sign stays with its
/// number).
pub(super) fn break_units(text: &str) -> Vec<&str> {
    let mut units = Vec::new();
    let mut start = 0;
    let mut previous: Option<char> = None;
    for (at, c) in text.char_indices() {
        let dash_after_word = c == '-' && previous.is_some_and(|before| !before.is_whitespace());
        if c == ' ' || dash_after_word {
            let end = at + c.len_utf8();
            units.push(&text[start..end]);
            start = end;
        }
        previous = Some(c);
    }
    if start < text.len() {
        units.push(&text[start..]);
    }
    units
}

/// `unit` broken between characters into pieces at most `width` wide in `font` at `size`: each
/// piece is the longest prefix of the remainder that fits and holds at least one character, so
/// the pieces always cover `unit` and the split terminates.
pub(super) fn break_unit(
    canvas: &mut Canvas,
    unit: &str,
    font: Font,
    size: f32,
    width: f32,
) -> Vec<String> {
    let mut pieces = Vec::new();
    let mut start = 0;
    while start < unit.len() {
        let mut end = start;
        for (at, character) in unit[start..].char_indices() {
            let next = start + at + character.len_utf8();
            if end > start && canvas.width(&unit[start..next], font, size) > width {
                break;
            }
            end = next;
        }
        pieces.push(unit[start..end].to_string());
        start = end;
    }
    pieces
}

/// `text` wrapped into lines at most `width` wide in `font` at `size`: it breaks after a space
/// or after a dash that follows a word, and a unit longer than the width is broken between
/// characters. Never empty: an empty text is one empty line.
pub(super) fn wrap(
    canvas: &mut Canvas,
    text: &str,
    font: Font,
    size: f32,
    width: f32,
) -> Vec<String> {
    text.split(LINE_BREAK)
        .flat_map(|line| wrap_line(canvas, line.trim_end_matches('\r'), font, size, width))
        .collect()
}

/// Wrap one explicit line without shaping its line break as a printable glyph.
fn wrap_line(canvas: &mut Canvas, text: &str, font: Font, size: f32, width: f32) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    for unit in break_units(text) {
        let candidate = format!("{line}{unit}");
        if !line.trim().is_empty() && canvas.width(candidate.trim_end(), font, size) > width {
            lines.push(line.trim_end().to_string());
            line = unit.trim_start().to_string();
        } else {
            line = candidate;
        }
        // A unit wider than the width on its own is broken between characters: every piece but
        // the last is a line of its own, the last starts the line the next unit continues.
        if canvas.width(line.trim_end(), font, size) > width {
            let trimmed = line.trim_end().to_string();
            let trailing = line[trimmed.len()..].to_string();
            let pieces = break_unit(canvas, &trimmed, font, size, width);
            let last = pieces.len().saturating_sub(1);
            for (index, piece) in pieces.into_iter().enumerate() {
                if index == last {
                    line = piece;
                } else {
                    lines.push(piece);
                }
            }
            line.push_str(&trailing);
        }
    }
    if !line.trim().is_empty() || lines.is_empty() {
        lines.push(line.trim_end().to_string());
    }
    lines
}
