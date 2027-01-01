//! What the cutter's answer covers, checked against what is there when the import writes.
//!
//! The answer covers the catalogue rows of a file name exactly as the plan saw them, and the
//! file and design file with exactly the content the plan saw.

use super::{
    file_read::{Refused, read_limited},
    listing::Listings,
    plan::{Checked, PlannedFile, digest, file_name_of, starts_a_design, too_large_line},
};
use pleochroma_formats::native::design::{FileKind, detect_kind};
use pleochroma_vault::{db::sqlite::FamilyRow, local::ImportKind};
use std::{collections::HashMap, path::Path};

/// The approval of one file's write.
pub(super) struct Approval<'a> {
    /// The identity of the catalogue the question was asked about.
    pub(super) vault: Option<&'a str>,
    /// The rows of the file name at the question; `None` when they could not be read.
    pub(super) approved: Option<&'a [FamilyRow]>,
    /// The rows this import has written, as it left them. A later file of the same name may
    /// meet them; `Batch::claimed` decides whether it may replace them.
    pub(super) written: &'a HashMap<i64, FamilyRow>,
}

impl Approval<'_> {
    /// Whether writing a file whose name now has the rows `current` is covered: every row is
    /// as approved or as this import left it, and no approved row is gone.
    pub(super) fn covers(&self, current: &[FamilyRow]) -> bool {
        let Some(approved) = self.approved else {
            return false;
        };
        current
            .iter()
            .all(|row| self.expected(row.id) == Some(*row))
            && approved
                .iter()
                .all(|seen| current.iter().any(|row| row.id == seen.id))
    }

    /// Row `id` as the write may find it: as this import left it, else as approved.
    fn expected(&self, id: i64) -> Option<FamilyRow> {
        self.written
            .get(&id)
            .copied()
            .or_else(|| self.approved?.iter().find(|seen| seen.id == id).copied())
    }

    /// What differs between the approval and `current`, in words.
    pub(super) fn change_to(&self, current: &[FamilyRow]) -> String {
        let approved = self.approved.unwrap_or_default();
        let added = current
            .iter()
            .filter(|row| self.expected(row.id).is_none())
            .count();
        let removed = approved
            .iter()
            .filter(|seen| current.iter().all(|row| row.id != seen.id))
            .count();
        let edited = current
            .iter()
            .filter(|row| self.expected(row.id).is_some_and(|seen| seen != **row))
            .count();
        let parts: Vec<String> = [(added, "added"), (removed, "removed"), (edited, "edited")]
            .into_iter()
            .filter(|(count, _)| *count > 0)
            .map(|(count, what)| {
                let noun = if count == 1 { "design" } else { "designs" };
                format!("{count} {noun} {what}")
            })
            .collect();
        if parts.is_empty() {
            "the designs of this name could not be compared".to_string()
        } else {
            parts.join(", ")
        }
    }
}

/// The approved bytes of one file and of the design file it attaches.
pub(super) struct ApprovedInput {
    pub(super) bytes: Vec<u8>,
    pub(super) design_file: Option<(String, Vec<u8>)>,
    /// The line for a design file that is not attached because it turned out to be broken
    /// behind its first bytes.
    pub(super) invalid: Option<String>,
}

/// The design file at `path`, its name and bytes, when it can be read and starts like one.
fn usable_design_file(path: &Path) -> Option<(String, Vec<u8>)> {
    let bytes = read_limited(path, ImportKind::Design.size_limit()).ok()?;
    starts_a_design(&bytes).then(|| (file_name_of(path), bytes))
}

/// Reads the file of `planned` and its design file once, and compares both with what the plan
/// saw. Everything that is parsed and stored comes from the bytes returned here.
///
/// # Errors
///
/// A ready-to-list line naming the file: it was too large or could not be read at the
/// question or now, its content changed, or its design file changed, appeared or went away.
pub(super) fn read_approved(
    planned: &PlannedFile,
    listings: &mut Listings,
) -> Result<ApprovedInput, String> {
    let PlannedFile {
        path,
        name,
        content,
        companion,
        ..
    } = planned;
    let content = match content {
        Checked::Content(content) => content,
        Checked::Unreadable => {
            return Err(format!(
                "{name} (could not be read when it was checked; import it again)"
            ));
        }
        Checked::TooLarge { bytes } => return Err(too_large_line(name, *bytes)),
    };
    let changed = || format!("{name} (changed or removed after the check; import it again)");
    let limit = ImportKind::from_file_name(name).size_limit();
    let bytes = read_limited(path, limit).map_err(|refused| match refused {
        Refused::TooLarge { .. } => changed(),
        Refused::Io(e) => {
            format!("{name} (changed or removed after the check: {e}; import it again)")
        }
    })?;
    if digest(&bytes) != *content {
        return Err(changed());
    }
    // The folder is listed again: the question may have been open for minutes.
    let design_file = listings
        .of(path)
        .and_then(|listing| listing.design_file_of(path))
        .and_then(usable_design_file);
    let same = match (&design_file, companion) {
        (None, None) => true,
        (Some((found, bytes)), Some(planned)) => {
            *found == planned.name && digest(bytes) == planned.content
        }
        _ => false,
    };
    if !same {
        return Err(format!(
            "{name} (its design file changed, appeared, was removed or cannot be read after the \
             check; import it again)"
        ));
    }
    let (design_file, invalid) = match design_file {
        Some((found, bytes)) if detect_kind(&bytes) != FileKind::Design => {
            (None, Some(format!("{found} beside {name}")))
        }
        other => (other, None),
    };
    Ok(ApprovedInput {
        bytes,
        design_file,
        invalid,
    })
}
