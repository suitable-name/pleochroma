//! Variants in the library database: the calls the view makes, with plain-English errors.
//!
//! These take a `&Database` and no window, so the tests run them on an in-memory database.
//! The glue in [`super`] calls them on a worker thread, with the database's lock held only for
//! the call.

use super::pictures::PictureKey;
use crate::gui::editor::{native_io::library_snapshot, state::DesignFileExtras};
use pleochroma_cut_core::{Design, built_in_refractive_index, native::CustomMaterialSnapshot};
use pleochroma_editor::variants::{
    capture::{stored_design_with_notes, stored_text},
    rows::{self, SavedVariant, VariantEntry},
    texts,
};
use pleochroma_vault::{
    db::sqlite::Database,
    model::{
        design_key::normalize_design_uuid,
        design_variant::{NewVariant, VariantSummary},
    },
};
use std::{collections::HashMap, fmt};

/// The name of a new variant.
#[derive(Debug, Clone, Copy)]
pub(super) enum VariantName<'a> {
    /// Typed by the cutter: used as it is.
    Typed(&'a str),
    /// Offered by another view: the next free "Variant N" when it is taken.
    Preferred(&'a str),
}

/// What a new variant is made of.
pub(super) struct SaveRequest<'a> {
    /// The design's UUID.
    pub(super) uuid: &'a str,
    /// The name, already cleaned (see `rows::clean_name`).
    pub(super) name: VariantName<'a>,
    /// The note, already cleaned; `None` for none.
    pub(super) note: Option<&'a str>,
    /// The `.psdd` text of the design.
    pub(super) design_text: &'a str,
    /// The PNG picture, if one could be drawn.
    pub(super) picture_png: Option<&'a [u8]>,
    /// The variant the design came from, if the cutter knows one. Dropped when it is gone.
    pub(super) parent: Option<i64>,
    /// The time in Unix seconds.
    pub(super) now: i64,
}

/// A library error as one sentence.
fn plain(error: &anyhow::Error) -> String {
    format!("The library could not be used. {error:#}")
}

/// A stored variant as the shared list takes it.
pub(super) fn entry(summary: &VariantSummary) -> VariantEntry {
    VariantEntry {
        variant_id: summary.variant_id,
        name: summary.name.clone(),
        parent_variant_id: summary.parent_variant_id,
        created_at: summary.created_at,
        note: summary.note.clone(),
    }
}

/// The stored variants as the shared list takes them.
pub(super) fn entries(list: &[VariantSummary]) -> Vec<VariantEntry> {
    list.iter().map(entry).collect()
}

/// The variants of the design `uuid`, oldest first.
///
/// # Errors
///
/// A plain sentence when the library cannot be read.
pub(super) fn list(db: &Database, uuid: &str) -> Result<Vec<VariantSummary>, String> {
    db.list_variants(uuid).map_err(|error| plain(&error))
}

/// The cache key of `summary`'s picture: its id and the time it was saved.
pub(super) const fn picture_key(summary: &VariantSummary) -> PictureKey {
    PictureKey {
        id: summary.variant_id,
        revision: summary.created_at,
    }
}

/// A variant's picture key and its stored picture, `None` when it has none.
pub(super) type StoredPicture = (PictureKey, Option<Vec<u8>>);

/// The stored pictures of `keys`, one answer per key in the order asked: `None` for a variant
/// without one.
///
/// # Errors
///
/// A plain sentence when the library cannot be read.
pub(super) fn read_pictures(
    db: &Database,
    keys: &[PictureKey],
) -> Result<Vec<StoredPicture>, String> {
    let ids: Vec<i64> = keys.iter().map(|key| key.id).collect();
    let mut stored: HashMap<i64, Vec<u8>> = db
        .variant_thumbnails(&ids)
        .map_err(|error| plain(&error))?
        .into_iter()
        .collect();
    Ok(keys
        .iter()
        .map(|&key| (key, stored.remove(&key.id)))
        .collect())
}

/// Saves a new variant and returns its id and the name it got.
///
/// The list is read once, in the same call as the insert, and decides both the parent and the
/// free name.
///
/// # Errors
///
/// A plain sentence when the library cannot be read or refuses it.
pub(super) fn save(db: &Database, request: &SaveRequest<'_>) -> Result<SavedVariant, String> {
    let listed = list(db, request.uuid)?;
    // A parent that was deleted in the meantime would be refused, so it is dropped here.
    let parent = request
        .parent
        .filter(|id| listed.iter().any(|variant| variant.variant_id == *id));
    let name = match request.name {
        VariantName::Typed(name) => name.to_owned(),
        VariantName::Preferred(preferred) => rows::name_not_taken(&entries(&listed), preferred),
    };
    let id = db
        .save_variant(
            request.uuid,
            &NewVariant {
                name: &name,
                parent_variant_id: parent,
                note: request.note,
                design_text: request.design_text,
                thumbnail_png: request.picture_png,
                created_at: request.now,
            },
        )
        .map_err(|error| plain(&error))?;
    Ok(SavedVariant { id, name })
}

/// A variant read from the library, ready to be opened or compared.
#[derive(Debug)]
pub(super) struct Loaded {
    /// Its row in the list.
    pub(super) summary: VariantSummary,
    /// The design it keeps.
    pub(super) design: Design,
    /// The material data it carries that the library does not hold: the open document then
    /// has to hold it itself.
    pub(super) material: Option<CustomMaterialSnapshot>,
    /// What the loader set aside or repaired; empty when there is nothing.
    pub(super) notes: String,
}

/// Why a variant could not be opened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum LoadProblem {
    /// There is no such variant any more (it was deleted in another window).
    Missing,
    /// The variant belongs to another design.
    OtherDesign,
    /// The variant could not be read.
    Unreadable(String),
}

impl fmt::Display for LoadProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing => f.write_str(texts::VARIANT_GONE_TEXT),
            Self::OtherDesign => f.write_str("That variant belongs to another design."),
            Self::Unreadable(reason) => f.write_str(reason),
        }
    }
}

/// The variant `id` of the design `uuid` with the design it keeps, the material data the
/// variant carries when the library does not hold that material with the very same data, and
/// what the loader set aside.
///
/// # Errors
///
/// [`LoadProblem`] when it does not exist, belongs to another design or cannot be read.
pub(super) fn load_stored(
    db: &Database,
    uuid: &str,
    id: i64,
) -> Result<Loaded, LoadProblem> {
    let loaded = db
        .load_variant(id)
        .map_err(|error| LoadProblem::Unreadable(plain(&error)))?
        .ok_or(LoadProblem::Missing)?;
    if normalize_design_uuid(uuid).as_deref() != Some(loaded.summary.design_uuid.as_str()) {
        return Err(LoadProblem::OtherDesign);
    }
    let (design, data, notes) =
        stored_design_with_notes(&loaded.design_text).map_err(LoadProblem::Unreadable)?;
    // A library row that cannot be read does not hold the data either.
    let held = match (design.material.name.as_deref(), &data) {
        (Some(name), Some(data)) => library_snapshot(db, name)
            .ok()
            .flatten()
            .is_some_and(|row| row == *data),
        _ => true,
    };
    Ok(Loaded {
        summary: loaded.summary,
        design,
        material: data.filter(|_| !held),
        notes,
    })
}

/// The `.psdd` text a variant of `design` keeps: a file like any other, naming its material
/// as files do and carrying that material's data (the document's private material, else the
/// library's as it is now).
///
/// # Errors
///
/// The library's data cannot be read, or the design cannot be written.
pub(super) fn variant_text(
    design: &Design,
    extras: &DesignFileExtras,
    db: &Database,
) -> Result<String, String> {
    let data = match extras.embedded_material_for(design) {
        Some(embedded) => Some(embedded.snapshot.as_ref().clone()),
        None => match design.material.name.as_deref() {
            Some(name) if built_in_refractive_index(name).is_none() => library_snapshot(db, name)?,
            _ => None,
        },
    };
    let mut written = design.clone();
    extras.restore_native_material_name(&mut written);
    stored_text(&written, data.as_ref())
}

/// Renames variant `id`.
///
/// # Errors
///
/// A plain sentence when the variant is gone or the library refuses.
pub(super) fn rename(db: &Database, id: i64, name: &str) -> Result<(), String> {
    match db.rename_variant(id, name) {
        Ok(0) => Err(LoadProblem::Missing.to_string()),
        Ok(_) => Ok(()),
        Err(error) => Err(plain(&error)),
    }
}

/// Sets (or, with `None`, clears) the note of variant `id`.
///
/// # Errors
///
/// A plain sentence when the variant is gone or the library refuses.
pub(super) fn set_note(db: &Database, id: i64, note: Option<&str>) -> Result<(), String> {
    match db.set_variant_note(id, note) {
        Ok(0) => Err(LoadProblem::Missing.to_string()),
        Ok(_) => Ok(()),
        Err(error) => Err(plain(&error)),
    }
}

/// Deletes variant `id`. A variant that is already gone is not an error.
///
/// # Errors
///
/// A plain sentence when the library refuses.
pub(super) fn delete(db: &Database, id: i64) -> Result<(), String> {
    db.delete_variant(id)
        .map(|_| ())
        .map_err(|error| plain(&error))
}
