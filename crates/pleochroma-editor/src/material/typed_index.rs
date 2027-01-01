//! The index typed in an RI field.

use pleochroma_cut_core::MaterialSelection;

use crate::loading::number_expr::eval_number;

/// `current` with the index typed in an RI field: blank uses the material's own index, arithmetic
/// is allowed. Everything else of `current` stays.
///
/// # Errors
///
/// A sentence when the text is not a finite number greater than 1.0.
pub fn with_typed_index(
    current: &MaterialSelection,
    text: &str,
) -> Result<MaterialSelection, String> {
    let refractive_index_override = if text.trim().is_empty() {
        None
    } else {
        let value = eval_number(text, None)
            .map_err(|error| error.message("Refractive index", text))?;
        if !value.is_finite() || value <= 1.0 {
            return Err(
                "Refractive index override must be a finite number greater than 1.0.".to_string(),
            );
        }
        Some(value)
    };
    Ok(MaterialSelection {
        refractive_index_override,
        ..current.clone()
    })
}
