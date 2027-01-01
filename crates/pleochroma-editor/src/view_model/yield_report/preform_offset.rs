//! The girdle offset of the preform in millimeters: the text a field shows and the edit a typed
//! text asks for.

use pleochroma_cut_core::{Design, Edit};

use crate::loading::{NumberExprError, eval_number};

/// The Y-offset of the preform in millimeters, as a typed text gives it.
///
/// # Errors
///
/// "Y-offset 'abc' is not a number.", or why a calculation cannot be done.
pub fn y_offset_mm(text: &str) -> Result<f64, String> {
    let value = eval_number(text, None).map_err(|error| error.message("Y-offset", text))?;
    if value.is_finite() {
        Ok(value)
    } else {
        Err(NumberExprError::NotANumber.message("Y-offset", text))
    }
}

/// The seed text for the preform's Y offset field in millimetres: `design.preform_y_offset`
/// (mast units) in millimetres, via the same `mm_per_unit` anchor as
/// [`super::preform_mm_texts`].
///
/// Pure, with no internal solve. The caller passes `mm_per_unit` from a solved mast list, or
/// `None` on the stale path, which gives `""`.
///
/// At most four decimals, like the girdle width. It is a readout: a caller sends an offset back
/// only when the cutter typed one, so the design's value is not rounded. Either sign of zero
/// reads `0`.
#[must_use]
pub fn preform_y_offset_mm_text(preform_y_offset: f64, mm_per_unit: Option<f64>) -> String {
    mm_per_unit.map_or_else(String::new, |scale| {
        let text = format!("{:.4}", preform_y_offset * scale);
        let text = text.trim_end_matches('0').trim_end_matches('.');
        // Rounding a small negative value leaves a negative zero.
        if text == "-0" { "0" } else { text }.to_owned()
    })
}

/// The `SetPreformYOffset` edit for the typed millimeters; `None` (nothing to apply) when the
/// field is blank or still shows what the design has.
///
/// # Errors
///
/// The sentence of [`y_offset_mm`], or the one for a missing millimeter scale.
pub fn preform_y_offset_edit(
    design: &Design,
    mm_per_unit: Option<f64>,
    typed: &str,
) -> Result<Option<Edit>, String> {
    let trimmed = typed.trim();
    if trimmed.is_empty()
        || trimmed == preform_y_offset_mm_text(design.preform_y_offset, mm_per_unit)
    {
        return Ok(None);
    }
    let mm = y_offset_mm(trimmed)?;
    let mm_per_unit = mm_per_unit.ok_or_else(|| {
        "Set a girdle width and let the design solve before setting a Y-offset in millimeters."
            .to_string()
    })?;
    Ok(Some(Edit::SetPreformYOffset {
        y_offset: mm / mm_per_unit,
    }))
}
