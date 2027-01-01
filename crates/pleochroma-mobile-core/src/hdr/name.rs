//! The file name of the imported map, kept beside the stored copy as `current.name`.
//!
//! The caption of the figures names the map they were scored under, also after a restart. A
//! stored copy without this file has no name. A name is removed before the stored copy is
//! replaced, so it is never the name of another map.

use std::{io, path::Path, sync::Arc};

/// The name's file inside `<files>/hdr/`.
pub(super) const NAME_FILE: &str = "current.name";

/// `display_name` as a caption writes it: one line without surrounding space, `None` when
/// nothing is left.
pub(super) fn shown(display_name: &str) -> Option<Arc<str>> {
    let line: String = display_name
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let line = line.trim();
    (!line.is_empty()).then(|| Arc::from(line))
}

/// The stored name, `None` when there is none. A name that cannot be read is logged and
/// counts as none.
pub(super) fn read(dir: &Path) -> Option<Arc<str>> {
    match std::fs::read_to_string(dir.join(NAME_FILE)) {
        Ok(text) => shown(&text),
        Err(error) => {
            if error.kind() != io::ErrorKind::NotFound {
                tracing::warn!(%error, "the HDR map's name could not be read");
            }
            None
        }
    }
}

/// Removes the stored name; there being none is no error.
pub(super) fn remove(dir: &Path) -> io::Result<()> {
    match std::fs::remove_file(dir.join(NAME_FILE)) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// Stores `name` (temporary file, then rename). A failure is logged: the map then has no
/// name after a restart. The name itself is never logged.
pub(super) fn keep(dir: &Path, name: &str) {
    let temporary = dir.join("current.name.tmp");
    let written = std::fs::write(&temporary, name)
        .and_then(|()| std::fs::rename(&temporary, dir.join(NAME_FILE)));
    if let Err(error) = written {
        tracing::warn!(%error, "the HDR map's name could not be saved");
    }
}
