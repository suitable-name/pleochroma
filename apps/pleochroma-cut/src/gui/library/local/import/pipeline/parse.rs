//! Reading one candidate from its approved bytes, and the summary line of its warnings.

use super::super::measure::{apply_concave_rows, measure_flat};
use crate::gui::background::guarded;
use pleochroma_vault::local;

/// How many of one file's reader/converter warnings the import summary quotes
/// before it says "+N more" (the log always gets every one).
const WARNINGS_PER_FILE: usize = 3;

/// One summary line for a converted file's warnings: the file name, the first
/// [`WARNINGS_PER_FILE`] warnings, and how many more there were.
pub(super) fn warning_line(file_name: &str, warnings: &[String]) -> String {
    let shown = warnings
        .iter()
        .take(WARNINGS_PER_FILE)
        .cloned()
        .collect::<Vec<_>>()
        .join("; ");
    let rest = warnings.len().saturating_sub(WARNINGS_PER_FILE);
    if rest > 0 {
        format!("{file_name}: {shown} (+{rest} more)")
    } else {
        format!("{file_name}: {shown}")
    }
}

/// Parses one candidate with [`local::import_bytes`], from the approved bytes.
///
/// A `.gem`/`.gcs` is converted to `.asc` cutting instructions and keeps the original file
/// beside it, a stand-alone `.psdd` imports as it is, and anything else is `.asc` text. A
/// `<stem>.psdd` beside a `.asc`/`.gem`/`.gcs` is attached to it and is what the editor opens.
///
/// The raw bytes go to the vault, which decodes them for parsing (Windows-1252 and
/// byte-order marks included) and stores the file exactly as received. The `.psdd` carries
/// what the bare `.asc` cannot (meet constraints, preform, detached facets, material and RI
/// override; see `pleochroma_formats::native`), so importing only the `.asc` would discard
/// it. The plan and the import pair that file with the schedule from the listing of its folder;
/// `gui::editor::loading::design_from_full_record` prefers the design file when opening.
///
/// Runs outside the database lock and inside [`guarded`], so one malformed file
/// cannot take down a folder import.
///
/// # Errors
///
/// A ready-to-list failure line (parse or internal error) naming the file.
pub(super) fn parse_candidate(
    file_name: &str,
    bytes: &[u8],
    design_file: Option<&(String, Vec<u8>)>,
) -> Result<(local::ImportedAsc, Vec<String>), String> {
    let kind = local::ImportKind::from_file_name(file_name);
    let imported = guarded("reading an imported file", || {
        #[cfg(test)]
        {
            let armed = super::PANIC_ON.with_borrow(|name| name.as_deref() == Some(file_name));
            assert!(!armed, "deliberate");
        }
        local::import_bytes(
            file_name,
            kind,
            bytes,
            design_file.map(|(name, bytes)| (name.as_str(), bytes.as_slice())),
            measure_flat,
            apply_concave_rows,
        )
    });
    match imported {
        Ok(Ok(imported)) => Ok((imported.parsed, imported.warnings)),
        Ok(Err(failure)) => Err(format!("{file_name} (parse error: {})", failure.message)),
        Err(panic_msg) => Err(format!("{file_name} (internal error: {panic_msg})")),
    }
}
