//! The members of a workspace, read from its root manifest.

use std::{fs, io, path::Path};

/// The entries of the `members` list of the `[workspace]` table of a manifest, in its order.
///
/// `None` when the text is not TOML (an unclosed list among other faults), has no such list, or
/// the list holds something other than strings.
#[must_use]
pub fn members_of(manifest: &str) -> Option<Vec<String>> {
    let manifest: toml::Table = toml::from_str(manifest).ok()?;
    manifest
        .get("workspace")?
        .get("members")?
        .as_array()?
        .iter()
        .map(|member| member.as_str().map(str::to_owned))
        .collect()
}

/// The members of the workspace whose root manifest is `Cargo.toml` under `workspace`.
///
/// # Errors
///
/// The error of the read when the manifest cannot be read; [`io::ErrorKind::InvalidData`] when
/// it has no member list ([`members_of`]).
pub fn workspace_members(workspace: &Path) -> io::Result<Vec<String>> {
    let path = workspace.join("Cargo.toml");
    let manifest = fs::read_to_string(&path)?;
    members_of(&manifest).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "{}: no `[workspace]` `members` list of strings",
                path.display()
            ),
        )
    })
}
