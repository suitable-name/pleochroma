//! The texts of the design's gear index offset, in one place for the desktop and the web page.
//!
//! The offset shifts every index of the design by a number of teeth of the index wheel (it is
//! not an angle). The label, the hint and the error are the owner's decided words; the Slint
//! files repeat the label and the hint as literals, and `tests/index_offset_texts.rs` compares
//! them with these constants. The design file keeps its stored key `gear_reference_angle`.

use crate::loading::eval_number;

/// The label of the field.
pub const INDEX_OFFSET_LABEL: &str = "Index offset (teeth)";

/// The hint of the field.
pub const INDEX_OFFSET_HINT: &str = "Shifts every index by this many teeth";

/// The error for text that is not a number of teeth (or is not finite).
pub const INDEX_OFFSET_ERROR: &str = "The index offset must be a number of teeth.";

/// The offset a field's text holds: a number or arithmetic over numbers.
///
/// The desktop and the web page read it with [`eval_number`] (`1.5 - 0.25`). `Err` is
/// [`INDEX_OFFSET_ERROR`] for anything else, `inf` and `NaN` included.
///
/// # Errors
///
/// [`INDEX_OFFSET_ERROR`] when `text` is no finite number.
pub fn index_offset_from_text(text: &str) -> Result<f64, String> {
    eval_number(text, None)
        .ok()
        .filter(|value| value.is_finite())
        .ok_or_else(|| INDEX_OFFSET_ERROR.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_number_or_a_sum_is_an_offset_and_anything_else_says_teeth() {
        assert_eq!(index_offset_from_text(" 1.5 "), Ok(1.5));
        assert_eq!(index_offset_from_text("1,5"), Ok(1.5));
        assert_eq!(index_offset_from_text("1.5 - 0.25"), Ok(1.25));
        assert_eq!(index_offset_from_text(" -3 "), Ok(-3.0));
        for text in ["", "abc", "NaN", "inf", "1 +", "1,234.5"] {
            assert_eq!(
                index_offset_from_text(text),
                Err(INDEX_OFFSET_ERROR.to_owned()),
                "{text:?}"
            );
        }
    }
}
