//! File-name arithmetic for the self-contained `.psdd` design file: the name a
//! design is offered for saving under, the schedule name recorded for it, and the
//! autosave naming. Pure path logic, no file access. The design-file names end in `.psdd`; the
//! schedule name ends in `.asc`. [`ensure_extension`] works for every format.

use super::recovery::ContentRevision;
use pleochroma_formats::native::design::{
    DESIGN_EXTENSION, DESIGN_EXTENSION_DOTTED, design_path_for, is_design_path, is_uuid,
};
use std::{
    ffi::{OsStr, OsString},
    path::{Path, PathBuf},
};

/// The infix that marks a recovery snapshot: `<name>.autosave.psdd`.
pub(super) const AUTOSAVE_INFIX: &str = ".autosave";

/// `name` without its extension: `foo.asc` and `foo.psdd` both give `foo`. A name without
/// an extension is returned unchanged.
fn stem_of(name: &str) -> &str {
    Path::new(name)
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or(name)
}

/// The file name a design recorded as `schedule_name` (`foo.asc`) is offered for
/// saving under: `foo.psdd`.
pub(super) fn design_file_name_for(schedule_name: &str) -> String {
    design_path_for(stem_of(schedule_name))
        .to_string_lossy()
        .into_owned()
}

/// `path` with `.extension` added, unless it ends in it already (any case). A save dialog on
/// some platforms returns the name exactly as typed, and a dot in a name is no extension.
pub(in crate::gui::editor) fn ensure_extension(path: PathBuf, extension: &str) -> PathBuf {
    if path
        .extension()
        .is_some_and(|found| found.eq_ignore_ascii_case(extension))
    {
        return path;
    }
    let mut name = path
        .file_name()
        .map_or_else(|| OsString::from("design"), OsStr::to_os_string);
    name.push(".");
    name.push(extension);
    path.with_file_name(name)
}

/// `path` as a design file path to write: [`ensure_extension`] with `.psdd`.
pub(super) fn ensure_design_extension(path: PathBuf) -> PathBuf {
    ensure_extension(path, DESIGN_EXTENSION)
}

/// `true` when `path` names a recovery snapshot: a design file whose stem ends in
/// `.autosave`.
pub(super) fn is_autosave_design_path(path: &Path) -> bool {
    is_design_path(path)
        && path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .is_some_and(|stem| stem.to_ascii_lowercase().ends_with(AUTOSAVE_INFIX))
}

/// The design name a design file at `path` stands for: its file stem, minus the
/// `.autosave` infix of a recovery snapshot (so a recovered `foo.autosave.psdd`
/// is offered for saving as `foo.psdd`).
pub(super) fn design_stem_of_path(path: &Path) -> Option<String> {
    let stem = path.file_stem()?.to_str()?;
    let trimmed = if stem.to_ascii_lowercase().ends_with(AUTOSAVE_INFIX) {
        &stem[..stem.len() - AUTOSAVE_INFIX.len()]
    } else {
        stem
    };
    let display = if trimmed == stem {
        trimmed
    } else {
        versioned_autosave(trimmed).map_or(trimmed, |versioned| versioned.name)
    };
    Some(display.to_string())
}

/// The schedule name (`foo.asc`) recorded for a design opened from the design file at
/// `path`: its stem plus `.asc`. The editor keys its window title, catalogue write-back
/// and "Export Edited .asc" default name on this, though no `.asc` exists on disk.
pub(super) fn schedule_name_for_design_path(path: &Path) -> String {
    format!(
        "{}.asc",
        design_stem_of_path(path).unwrap_or_else(|| "design".to_string())
    )
}

pub(super) fn versioned_autosave_file_name(
    schedule_name: Option<&str>,
    document_id: &str,
    epoch_id: &str,
    revision: ContentRevision,
    materials_edition: u64,
) -> String {
    let component = schedule_name
        .and_then(|name| name.rsplit(['/', '\\']).next())
        .filter(|name| !name.is_empty())
        .map_or("untitled", stem_of);
    let name: String = component
        .chars()
        .map(|character| {
            if character.is_control()
                || matches!(character, '<' | '>' | ':' | '"' | '|' | '?' | '*')
            {
                '_'
            } else {
                character
            }
        })
        .collect();
    let name = name.trim_matches([' ', '.']);
    let name = if name.is_empty() { "untitled" } else { name };
    // Leave room for the durable identity and the largest temporary suffix.
    let mut end = name.len().min(72);
    while !name.is_char_boundary(end) {
        end -= 1;
    }
    // The materials edition follows the metadata revision when a material has been stored.
    let materials = if materials_edition == 0 {
        String::new()
    } else {
        format!("-{materials_edition}")
    };
    format!(
        "recovery-{}.{document_id}.{epoch_id}.{}.{}{materials}{AUTOSAVE_INFIX}{DESIGN_EXTENSION_DOTTED}",
        &name[..end],
        revision.geometry,
        revision.metadata,
    )
}

/// The parts of a versioned recovery name that are read back.
struct VersionedStem<'a> {
    name: &'a str,
    epoch_id: &'a str,
}

/// Reads `recovery-<name>.<document id>.<epoch id>.<geometry>.<metadata>[-<materials>]`.
fn versioned_autosave(stem: &str) -> Option<VersionedStem<'_>> {
    let mut parts = stem.strip_prefix("recovery-")?.rsplitn(5, '.');
    // The metadata revision, with or without a materials edition behind it.
    for number in parts.next()?.split('-') {
        number.parse::<u64>().ok()?;
    }
    parts.next()?.parse::<u64>().ok()?;
    let epoch_id = parts.next()?;
    let document_id = parts.next()?;
    if !is_uuid(epoch_id) || !is_uuid(document_id) {
        return None;
    }
    Some(VersionedStem {
        name: parts.next()?,
        epoch_id,
    })
}

/// The epoch id in the name of a recovery snapshot; `None` for a name without one.
pub(super) fn epoch_id_of_snapshot(path: &Path) -> Option<&str> {
    if !is_autosave_design_path(path) {
        return None;
    }
    let stem = path.file_stem()?.to_str()?;
    let trimmed = &stem[..stem.len() - AUTOSAVE_INFIX.len()];
    versioned_autosave(trimmed).map(|versioned| versioned.epoch_id)
}

/// `true` when `file_name` is a recovery snapshot: `<name>.autosave.psdd`.
pub(super) fn is_autosave_file_name(file_name: &str) -> bool {
    file_name
        .to_ascii_lowercase()
        .ends_with(&format!("{AUTOSAVE_INFIX}{DESIGN_EXTENSION_DOTTED}"))
}
