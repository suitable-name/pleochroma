//! The inclusion and play-of-color choice a design file states, as the library stores it.
//!
//! It is the text of the two `[render_effects]` tables (`diagram_inclusion_effects`), which
//! the cached-render fingerprints hash. A file that states neither reads as `None`.

use super::native_design::parse_document;
use pleochroma_formats::native::design::DesignFile;

/// The text of the `[render_effects.inclusions]` and `[render_effects.structure]` tables `file`
/// states; `None` when it states neither.
///
/// The text is the two tables' `Debug` form, kept only to be compared with the text of another
/// parse (the cached-render fingerprints hash it); it is never parsed. A field added to either
/// table changes the text of every design that states one.
#[must_use]
pub fn inclusion_effects_of(file: &DesignFile) -> Option<String> {
    let effects = file.render_effects.as_ref()?;
    if effects.inclusions.is_none() && effects.structure.is_none() {
        return None;
    }
    Some(format!("{:?}|{:?}", effects.inclusions, effects.structure))
}

/// [`inclusion_effects_of`] for a stored design file's bytes.
///
/// The bytes are a `.psdd` file; `None` for bytes that are not a readable design file.
/// Used to backfill the table for existing rows and to follow a mirrored design's attached
/// file.
#[must_use]
pub fn inclusion_effects_of_bytes(bytes: &[u8]) -> Option<String> {
    inclusion_effects_of(&parse_document(bytes)?)
}
