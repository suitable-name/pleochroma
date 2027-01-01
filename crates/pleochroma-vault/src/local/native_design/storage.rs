//! How a `.psdd` is stored in the library, and how a complete one is put back together.
//!
//! The library keeps every attachment of a design as a row of its own (`attached_files`, and the
//! image columns), so the stored `.psdd` holds no second copy of an attachment the row holds
//! byte-identically: [`stored_document`] drops those payloads, [`store_design_files`] normalises
//! a detail for any writer, and [`assembled_design_file`] makes the complete file again where one
//! leaves the library (an export).
//!
//! An attachment the row does not hold (a second `.asc`, a name clash with other bytes, a
//! diagram image when the row had one already) stays in the stored file, and so does one whose
//! entry states more than a row can give back (a key or role this build does not know, a role,
//! media type or URL of its own), so stripping is lossless.

use super::{apply_attachments, is_native_design_name};
use crate::{
    local::ImportError,
    model::{detail::FacetingDiagramDetail, file::AttachedFile},
};
use pleochroma_formats::native::design::{
    self, AttachmentBlob, AttachmentRole, DesignFile, DesignFileError, MAX_ATTACHMENT_BYTES,
    extraction_safe_name, make_names_writable, mime_type_for_name,
};
use std::{borrow::Cow, collections::BTreeMap, fmt};
use tracing::debug;

/// The document of `file` as the library stores it: without the attachments `held` says the row
/// holds. `blobs` are the decoded attachments of `file`, in the order of `file.attachments`
/// (as [`design::parse_verified`] returns them).
///
/// `None` when no blob is held: the original bytes are kept, so a design without a held
/// attachment is stored byte for byte.
///
/// # Errors
///
/// [`ImportError::Design`] when the document cannot be written again.
pub(super) fn stored_document(
    file: &DesignFile,
    blobs: &[AttachmentBlob],
    held: impl Fn(&AttachmentBlob) -> bool,
) -> Result<Option<String>, ImportError> {
    if !blobs.iter().any(&held) {
        return Ok(None);
    }
    let mut stored = file.clone();
    let mut keep = blobs.iter().map(|blob| !held(blob));
    stored.attachments.retain(|_| keep.next().unwrap_or(true));
    design::to_string_as_read(&stored)
        .map(Some)
        .map_err(ImportError::Design)
}

/// `true` when `detail`'s own row holds all of `blob`, so that [`row_attachment_blobs`] gives
/// its entry back: the diagram image by its bytes, any other attachment by name and bytes, and
/// nothing in the entry that the row has no place for.
pub(super) fn held_by_row(detail: &FacetingDiagramDetail, blob: &AttachmentBlob) -> bool {
    if !blob.extensions.is_empty() || blob.mime_type != mime_type_for_name(&blob.name) {
        return false;
    }
    if blob.role == AttachmentRole::DiagramImage {
        return blob.source_url.is_empty()
            && detail.diagram_image_data.as_deref() == Some(blob.data.as_slice());
    }
    blob.role == role_for_name(&blob.name)
        && detail.attached_files.iter().any(|file| {
            (&file.name, &file.content) == (&blob.name, &blob.data)
                && (blob.source_url.is_empty() || file.url == blob.source_url)
        })
}

/// Replaces the content of the attached file `design_name` of `detail` with its stored form
/// (see [`stored_document`]); a file whose stored form cannot be written stays whole.
pub(super) fn store_named_design_file(
    detail: &mut FacetingDiagramDetail,
    design_name: &str,
    file: &DesignFile,
    blobs: &[AttachmentBlob],
) {
    match stored_document(file, blobs, |blob| held_by_row(detail, blob)) {
        Ok(Some(text)) => {
            if let Some(attached) = detail
                .attached_files
                .iter_mut()
                .find(|attached| attached.name == design_name)
            {
                attached.content = text.into_bytes();
            }
        }
        Ok(None) => {}
        Err(error) => debug!("the design file {design_name} is kept whole: {error}"),
    }
}

/// Brings every design file of `detail` into its stored form; whether anything changed.
///
/// Whoever wrote the detail: the attachments the row lacks are lifted into rows of their own
/// (the rules of an import), and the payloads the row holds are dropped from the file.
///
/// A file that does not read (not UTF-8, not a design file, a damaged attachment) is opaque and
/// stays whole. Idempotent: a stored file holds no attachment its row holds.
pub fn store_design_files(detail: &mut FacetingDiagramDetail) -> bool {
    let count = detail.attached_files.len();
    let mut changed = false;
    for index in 0..count {
        changed |= store_design_file_at(detail, index);
    }
    changed
}

/// [`store_design_files`] for the attached file at `index`.
fn store_design_file_at(detail: &mut FacetingDiagramDetail, index: usize) -> bool {
    let attached = &detail.attached_files[index];
    if !is_native_design_name(&attached.name) {
        return false;
    }
    let name = attached.name.clone();
    let Ok(text) = std::str::from_utf8(&attached.content) else {
        debug!("the design file {name} is not UTF-8 and is kept whole");
        return false;
    };
    let (file, blobs) = match design::parse_verified(text) {
        Ok(parsed) => parsed,
        Err(error) => {
            debug!("the design file {name} does not read and is kept whole: {error}");
            return false;
        }
    };
    let lifted = apply_attachments(detail, &blobs);
    match stored_document(&file, &blobs, |blob| held_by_row(detail, blob)) {
        Ok(Some(stored)) => {
            detail.attached_files[index].content = stored.into_bytes();
            true
        }
        Ok(None) => lifted,
        Err(error) => {
            debug!("the design file {name} is kept whole: {error}");
            lifted
        }
    }
}

/// `true` for a design file whose document embeds attachments.
#[cfg(feature = "sqlite")]
fn embeds_attachments(file: &AttachedFile) -> bool {
    is_native_design_name(&file.name)
        && std::str::from_utf8(&file.content)
            .ok()
            .and_then(|text| design::parse_structure(text).ok())
            .is_some_and(|parsed| !parsed.attachments.is_empty())
}

/// `detail` in the form the library stores: borrowed unless a design file embeds attachments and
/// [`store_design_files`] changes something, then the changed copy. The one place every write of
/// a detail passes (see `Database::save_diagram_detail_tx`).
#[cfg(feature = "sqlite")]
pub fn stored_detail_form(detail: &FacetingDiagramDetail) -> Cow<'_, FacetingDiagramDetail> {
    if !detail.attached_files.iter().any(embeds_attachments) {
        return Cow::Borrowed(detail);
    }
    let mut owned = detail.clone();
    if store_design_files(&mut owned) {
        Cow::Owned(owned)
    } else {
        Cow::Borrowed(detail)
    }
}

/// What an attached file is for, from its extension.
fn role_for_name(name: &str) -> AttachmentRole {
    let has = |ext: &str| {
        std::path::Path::new(name)
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case(ext))
    };
    if has("pdf") {
        AttachmentRole::Pdf
    } else if has("gem") {
        AttachmentRole::Gem
    } else if has("asc") {
        AttachmentRole::Asc
    } else {
        AttachmentRole::Other
    }
}

/// A row file as an attachment under the row's own name, which the caller makes portable. The
/// role and media type are those of the portable form of the name.
fn row_blob(name: &str, role: Option<AttachmentRole>, data: Vec<u8>) -> AttachmentBlob {
    let safe = extraction_safe_name(name);
    let role = role.unwrap_or_else(|| role_for_name(&safe));
    let mut blob = AttachmentBlob::new(safe, role, data);
    name.clone_into(&mut blob.name);
    blob
}

/// Whether two names are one file once portable.
fn same_file_name(a: &str, b: &str) -> bool {
    extraction_safe_name(a).to_lowercase() == extraction_safe_name(b).to_lowercase()
}

/// The row's files as attachments, plus the diagram image under its own role.
///
/// Every attached file except design files (a design file being written replaces them, so
/// nesting one would embed an older copy), with at most one `.asc`. A file that is the diagram
/// image (same name and bytes) is carried once, as the image; a file held twice (same name,
/// bytes and URL) once. Files that differ stay apart: [`make_names_writable`] numbers the
/// names that would otherwise coincide.
#[must_use]
pub fn row_attachment_blobs(
    files: &[AttachedFile],
    image: Option<(&str, &[u8])>,
) -> Vec<AttachmentBlob> {
    let mut out: Vec<AttachmentBlob> = Vec::new();
    for file in files.iter().filter(|f| !is_native_design_name(&f.name)) {
        let mut blob = row_blob(&file.name, None, file.content.clone());
        blob.source_url.clone_from(&file.url);
        let held_twice = out.iter().any(|b| {
            b.data == blob.data
                && b.source_url == blob.source_url
                && same_file_name(&b.name, &blob.name)
        });
        let second_asc =
            blob.role == AttachmentRole::Asc && out.iter().any(|b| b.role == AttachmentRole::Asc);
        if !held_twice && !second_asc {
            out.push(blob);
        }
    }
    if let Some((name, data)) = image
        && !data.is_empty()
    {
        out.retain(|b| !(b.data == data && same_file_name(&b.name, name)));
        out.push(row_blob(
            name,
            Some(AttachmentRole::DiagramImage),
            data.to_vec(),
        ));
    }
    make_names_writable(&mut out);
    out
}

/// The entry of `base` that holds the file `row` holds: the same bytes under the same name, or
/// under another name in a role that holds one file.
fn surviving_entry<'a>(
    base: &'a [AttachmentBlob],
    row: &AttachmentBlob,
) -> Option<&'a AttachmentBlob> {
    let name = row.name.to_lowercase();
    let single = matches!(row.role, AttachmentRole::Asc | AttachmentRole::DiagramImage);
    base.iter()
        .find(|b| b.data == row.data && b.name.to_lowercase() == name)
        .or_else(|| {
            base.iter()
                .find(|b| single && b.role == row.role && b.data == row.data)
        })
}

/// `entry`, whose file the row holds as `row`: what the entry states stays with its bytes. The
/// row's name, URL (when it has one) and diagram-image role apply.
fn kept_entry(entry: &AttachmentBlob, row: AttachmentBlob) -> Cow<'_, AttachmentBlob> {
    let role = if row.role == AttachmentRole::DiagramImage {
        row.role
    } else {
        entry.role
    };
    let source_url = if row.source_url.is_empty() {
        entry.source_url.clone()
    } else {
        row.source_url
    };
    if entry.name == row.name && entry.role == role && entry.source_url == source_url {
        return Cow::Borrowed(entry);
    }
    Cow::Owned(AttachmentBlob {
        name: row.name,
        role,
        mime_type: entry.mime_type.clone(),
        source_url,
        data: row.data,
        extensions: entry.extensions.clone(),
    })
}

/// The attachments to write: `base` merged with the row's, the row winning a name clash.
///
/// Names compare case-insensitively. The `.asc` and diagram-image roles hold one file each, so a
/// row's replaces the base's even under another name. A row file with the bytes of a `base`
/// entry is that entry and keeps what it states (see `kept_entry`); other bytes replace the
/// entry and take over nothing of it. Sorted by name, so the same inputs always write the same
/// bytes. Entries of `base` that stay as they are come back borrowed.
#[must_use]
pub fn merge_attachment_blobs(
    base: &[AttachmentBlob],
    row: Vec<AttachmentBlob>,
) -> Vec<Cow<'_, AttachmentBlob>> {
    let row_has = |role| row.iter().any(|b| b.role == role);
    let drop_asc = row_has(AttachmentRole::Asc);
    let drop_image = row_has(AttachmentRole::DiagramImage);
    let mut by_name: BTreeMap<String, Cow<'_, AttachmentBlob>> = base
        .iter()
        .filter(|b| {
            !(drop_asc && b.role == AttachmentRole::Asc
                || drop_image && b.role == AttachmentRole::DiagramImage)
        })
        .map(|b| (b.name.to_lowercase(), Cow::Borrowed(b)))
        .collect();
    for blob in row {
        let merged = match surviving_entry(base, &blob) {
            Some(entry) => kept_entry(entry, blob),
            None => Cow::Owned(blob),
        };
        by_name.insert(merged.name.to_lowercase(), merged);
    }
    let mut merged: Vec<_> = by_name.into_values().collect();
    merged.sort_by(|a, b| a.name.cmp(&b.name));
    merged
}

/// Why [`assembled_design_file`] could not make the complete file.
#[derive(Debug)]
#[non_exhaustive]
pub enum AssembleError {
    /// The stored bytes are not UTF-8 text.
    NotUtf8,
    /// The stored document does not read.
    Unreadable(DesignFileError),
    /// The attachments together are more than a design file holds.
    TooLarge {
        /// The summed size of the attachments, in bytes.
        total: u64,
    },
}

impl fmt::Display for AssembleError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotUtf8 => write!(f, "the stored design file is not UTF-8 text"),
            Self::Unreadable(error) => write!(f, "the stored design file does not read: {error}"),
            Self::TooLarge { total } => write!(
                f,
                "the attached files total {} MiB, more than the {} MiB a design file holds",
                total.div_ceil(1024 * 1024),
                MAX_ATTACHMENT_BYTES / (1024 * 1024),
            ),
        }
    }
}

impl std::error::Error for AssembleError {}

/// The complete `.psdd` text of a stored design file, for where a whole file leaves the library.
///
/// Its document with the attachments it still holds merged with the row's (`files` and the
/// diagram `image`, see [`row_attachment_blobs`] and [`merge_attachment_blobs`]).
///
/// # Errors
///
/// [`AssembleError`] when `stored` does not read, or the attachments exceed the file's limit.
pub fn assembled_design_file(
    stored: &[u8],
    files: &[AttachedFile],
    image: Option<(&str, &[u8])>,
) -> Result<String, AssembleError> {
    let text = std::str::from_utf8(stored).map_err(|_| AssembleError::NotUtf8)?;
    let (file, blobs) = design::parse_verified(text).map_err(AssembleError::Unreadable)?;
    let merged: Vec<AttachmentBlob> =
        merge_attachment_blobs(&blobs, row_attachment_blobs(files, image))
            .into_iter()
            .map(Cow::into_owned)
            .collect();
    let total: u64 = merged.iter().map(|blob| blob.data.len() as u64).sum();
    if total > MAX_ATTACHMENT_BYTES {
        return Err(AssembleError::TooLarge { total });
    }
    design::to_string_as_read(&file.with_attachments(&merged)).map_err(AssembleError::Unreadable)
}
