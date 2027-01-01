//! The import plan: what a pick would import, fixed once and then used by every later step.
//!
//! The plan is built off the UI thread. It holds the files the scan found, a digest of each
//! file's content and of the design file beside it, and the catalogue rows of each file name
//! with their revisions (what the cutter is asked about). The import then runs on exactly this
//! plan: it does not scan again, so a file added after the question is not imported, one whose
//! content changed is reported and left alone, and a name whose catalogue rows changed is not
//! written under an approval that never covered them.

use super::{
    file_read::{HEAD_BYTES, Refused, digest_file, size_text},
    listing::ScannedFile,
    scan::{ImportScan, scan_import},
};
use pleochroma_formats::native::design::{FileKind, detect_kind_of_head};
use pleochroma_vault::{
    db::sqlite::{Database, FamilyRow},
    local::{self, ImportKind},
};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::SystemTime,
};

/// The SHA-256 of a file's bytes.
pub(super) type ContentDigest = [u8; 32];

/// The digest of `bytes`.
pub(super) fn digest(bytes: &[u8]) -> ContentDigest {
    Sha256::digest(bytes).into()
}

/// Whether the first bytes of `bytes` are those of a design file.
#[must_use]
pub(super) fn starts_a_design(bytes: &[u8]) -> bool {
    detect_kind_of_head(&bytes[..bytes.len().min(HEAD_BYTES)]) == FileKind::Design
}

/// What the plan made of the design file beside a schedule.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Verdict {
    /// There is none, or it is attached.
    Fine,
    /// It is not a design file, or too large to be one: the line that names it.
    Invalid(String),
    /// It cannot be read: the line that names it.
    Unread(String),
}

/// The design file beside a schedule, as the plan saw it. It is attached to the row and is what
/// the editor opens, so a change to it after the question is as much a change of the import as
/// one to the schedule itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Companion {
    /// The name of its real directory entry.
    pub(super) name: String,
    /// Where it lay.
    pub(super) path: PathBuf,
    pub(super) content: ContentDigest,
}

/// What the plan could make of the content of a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Checked {
    /// The digest of its bytes.
    Content(ContentDigest),
    /// It could not be read.
    Unreadable,
    /// It is longer than a file of its kind may be, so it was not read.
    TooLarge { bytes: u64 },
}

impl Checked {
    /// The digest, when the file was read.
    pub(super) const fn digest(self) -> Option<ContentDigest> {
        match self {
            Self::Content(content) => Some(content),
            Self::Unreadable | Self::TooLarge { .. } => None,
        }
    }
}

/// The words that name a file of `bytes` bytes which is too large to be read.
pub(super) fn too_large_line(named: &str, bytes: u64) -> String {
    format!(
        "{named} ({}: too large to be a design file)",
        size_text(bytes)
    )
}

/// One file of a plan.
#[derive(Debug, Clone)]
pub(super) struct PlannedFile {
    /// The design file beside the schedule when the plan was made; `None` when there was
    /// none, so one that appears later is a change too.
    pub(super) companion: Option<Companion>,
    pub(super) path: PathBuf,
    /// The bare file name, the key the catalogue stores the design under.
    pub(super) name: String,
    /// The content as the plan saw it.
    pub(super) content: Checked,
    /// The catalogue rows of this file name when the cutter was asked, which is what the
    /// approval covers; `None` when they could not be read or were not looked up.
    pub(super) approved: Option<Vec<FamilyRow>>,
    /// When the file that states the design was last changed: the design file beside a
    /// schedule when there is one, else the file itself.
    pub(super) modified: Option<SystemTime>,
}

impl PlannedFile {
    /// Whether the cutter has to be asked about this file.
    fn collides(&self) -> bool {
        // A file that is too large is never written, so there is nothing to ask.
        !matches!(self.content, Checked::TooLarge { .. })
            && needs_question(self.approved.as_deref())
    }
}

/// Whether a name with the rows `family` has to be asked about: it has rows, or they could not
/// be read.
pub(super) fn needs_question(family: Option<&[FamilyRow]>) -> bool {
    family.is_none_or(|rows| !rows.is_empty())
}

/// What a pick imports: the files, the collisions among them, and what the scan missed.
#[derive(Debug)]
pub(super) struct ImportPlan {
    /// The picked file or folder, named in the summary.
    pub(super) origin: PathBuf,
    /// The identity of the catalogue the question was asked about.
    pub(super) vault: Option<String>,
    pub(super) files: Vec<PlannedFile>,
    /// Folders and entries the scan could not read, and folders it did not enter.
    pub(super) problems: Vec<String>,
    /// Schedules left out because another schedule of the same design stands for it.
    pub(super) notes: Vec<String>,
    /// Design files beside a schedule that are not design files; they are not attached.
    pub(super) invalid: Vec<String>,
}

impl ImportPlan {
    /// How many files share a name with a catalogue row.
    pub(super) fn collisions(&self) -> usize {
        self.files.iter().filter(|file| file.collides()).count()
    }

    /// The names that occur more than once in the pick with different content, each once.
    pub(super) fn repeated(&self) -> Vec<String> {
        repeated_groups(&self.files)
            .into_iter()
            .filter_map(|places| places.first().map(|&first| self.files[first].name.clone()))
            .collect()
    }
}

/// The positions in `files` of each name that occurs more than once with different content,
/// in file order. A name is its stem compared by `file_name_key`; files that could not be read
/// are left out.
fn repeated_groups(files: &[PlannedFile]) -> Vec<Vec<usize>> {
    let mut groups: Vec<Vec<usize>> = Vec::new();
    let mut of_stem: HashMap<String, usize> = HashMap::new();
    for (position, file) in files.iter().enumerate() {
        if file.content.digest().is_none() {
            continue;
        }
        let stem = file
            .name
            .rfind('.')
            .map_or(file.name.as_str(), |dot| &file.name[..dot]);
        let group = *of_stem
            .entry(local::file_name_key(stem))
            .or_insert_with(|| {
                groups.push(Vec::new());
                groups.len() - 1
            });
        groups[group].push(position);
    }
    let stated = |position: usize| {
        let file = &files[position];
        (
            file.content.digest(),
            file.companion.as_ref().map(|c| c.content),
        )
    };
    groups.retain(|places| {
        places
            .split_first()
            .is_some_and(|(&first, rest)| rest.iter().any(|&other| stated(other) != stated(first)))
    });
    groups
}

/// Sorts the files of each repeated name, in the places the name holds: first the plain
/// schedules the library holds (`held`), so that the import finds them unchanged and protects
/// their rows, then the others, oldest first, so that the newest version is written last.
fn order_versions(files: &mut [PlannedFile], held: impl Fn(&PlannedFile) -> bool) {
    for places in repeated_groups(files) {
        let mut versions: Vec<((bool, Option<SystemTime>), PlannedFile)> = places
            .iter()
            .map(|&place| {
                let file = files[place].clone();
                let plain = file.companion.is_none() && !local::is_native_design_name(&file.name);
                let key = if plain && held(&file) {
                    (false, None)
                } else {
                    (true, file.modified)
                };
                (key, file)
            })
            .collect();
        versions.sort_by_key(|(key, _)| *key);
        for (&place, (_, file)) in places.iter().zip(versions) {
            files[place] = file;
        }
    }
}

/// Whether a row of the file's name holds exactly this file, by the digest of its stored design
/// files.
fn held_by_library(db: &Arc<Mutex<Database>>, file: &PlannedFile) -> bool {
    let (Some(content), Some(rows)) = (file.content.digest(), file.approved.as_deref()) else {
        return false;
    };
    let db = db.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    rows.iter().any(|row| {
        db.get_diagram_with_design_files(row.id)
            .inspect_err(|e| tracing::warn!("Import: entry #{} cannot be read: {e}", row.id))
            .ok()
            .flatten()
            .is_some_and(|record| {
                record.attached_files.iter().any(|attached| {
                    local::is_design_file_name(&attached.name)
                        && digest(&attached.content) == content
                })
            })
    })
}

/// The bare file name of `path`, with the placeholder the save step has always used.
pub(super) fn file_name_of(path: &Path) -> String {
    path.file_name().map_or_else(
        || "unknown.asc".to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}

/// The catalogue rows of the name family of `file_name`; `None` (logged) when they cannot be
/// read, which counts as a collision: the safe side is to ask. The database lock is held for
/// this one lookup only.
pub(super) fn family_of(db: &Arc<Mutex<Database>>, file_name: &str) -> Option<Vec<FamilyRow>> {
    let db = db.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    db.local_family_revisions(file_name)
        .inspect_err(|e| tracing::warn!("Import: collision check for '{file_name}' failed: {e}"))
        .ok()
}

/// The identity of the catalogue behind `db`.
fn vault_identity(db: &Arc<Mutex<Database>>) -> Option<String> {
    let db = db.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    db.catalogue_id()
        .inspect_err(|e| tracing::warn!("Import: the vault identity cannot be read: {e}"))
        .ok()
        .flatten()
}

/// Judges the design file at `design` beside the `.asc` file named `listed`.
fn companion_of(design: &Path, listed: &str) -> (Option<Companion>, Verdict) {
    let name = file_name_of(design);
    match digest_file(design, ImportKind::Design.size_limit()) {
        Ok(read) if starts_a_design(&read.head) => {
            let companion = Companion {
                name,
                path: design.to_path_buf(),
                content: read.content,
            };
            (Some(companion), Verdict::Fine)
        }
        Ok(_) => (None, Verdict::Invalid(format!("{name} beside {listed}"))),
        Err(Refused::TooLarge { bytes }) => {
            tracing::warn!("Import: '{name}' is too large to be a design file");
            let line = too_large_line(&format!("{name} beside {listed}"), bytes);
            (None, Verdict::Invalid(line))
        }
        Err(Refused::Io(error)) => {
            tracing::warn!("Import: '{name}' cannot be read: {error}");
            let line = format!("design file '{name}' beside '{listed}' could not be read");
            (None, Verdict::Unread(line))
        }
    }
}

/// Plans one scanned file: digests it and its design file and notes the rows of its name.
fn planned_file(db: &Arc<Mutex<Database>>, scanned: ScannedFile) -> (PlannedFile, Verdict) {
    let ScannedFile { path, design_file } = scanned;
    let name = file_name_of(&path);
    let limit = ImportKind::from_file_name(&name).size_limit();
    let content = match digest_file(&path, limit) {
        Ok(read) => Checked::Content(read.content),
        Err(Refused::TooLarge { bytes }) => {
            tracing::warn!("Import: '{name}' is too large to be a design file");
            Checked::TooLarge { bytes }
        }
        Err(Refused::Io(e)) => {
            tracing::warn!("Import: '{name}' cannot be read: {e}");
            Checked::Unreadable
        }
    };
    let (companion, verdict) =
        design_file.map_or((None, Verdict::Fine), |design| companion_of(&design, &name));
    let stating = companion
        .as_ref()
        .map_or(path.as_path(), |found| found.path.as_path());
    let modified = std::fs::metadata(stating)
        .and_then(|metadata| metadata.modified())
        .ok();
    let planned = PlannedFile {
        companion,
        content,
        approved: match content {
            Checked::TooLarge { .. } => None,
            Checked::Content(_) | Checked::Unreadable => family_of(db, &name),
        },
        modified,
        path,
        name,
    };
    (planned, verdict)
}

/// The planned files of a pick and what was wrong with their design files.
#[derive(Debug, Default)]
pub(super) struct PlannedFiles {
    pub(super) files: Vec<PlannedFile>,
    /// Design files that are not design files.
    pub(super) invalid: Vec<String>,
    /// Design files that cannot be read.
    pub(super) unread: Vec<String>,
}

/// Why there is no plan.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum PlanRefusal {
    /// The check was cancelled.
    Stopped,
    /// The scan's user-facing message.
    Message(String),
}

/// Plans each of `files`, asking `stop` before each one.
///
/// # Errors
///
/// [`PlanRefusal::Stopped`] when the flag is raised.
pub(super) fn plan_files(
    db: &Arc<Mutex<Database>>,
    files: impl Iterator<Item = ScannedFile>,
    stop: &AtomicBool,
) -> Result<PlannedFiles, PlanRefusal> {
    let mut planned = PlannedFiles::default();
    for file in files {
        if stop.load(Ordering::Relaxed) {
            return Err(PlanRefusal::Stopped);
        }
        let (file, verdict) = planned_file(db, file);
        planned.files.push(file);
        match verdict {
            Verdict::Fine => {}
            Verdict::Invalid(line) => planned.invalid.push(line),
            Verdict::Unread(line) => planned.unread.push(line),
        }
    }
    Ok(planned)
}

/// Builds the plan for `path`: scans it, digests every file and looks up each name.
///
/// The database lock is taken once per name, so the UI thread (or another worker) never waits
/// behind the whole batch.
///
/// # Errors
///
/// [`PlanRefusal::Stopped`] when `stop` is raised; else the scan's user-facing message for an
/// unreadable folder, a path that is neither file nor folder, or a folder with no design file.
pub(super) fn plan_import(
    db: &Arc<Mutex<Database>>,
    path: &Path,
    recurse: bool,
    stop: &AtomicBool,
) -> Result<ImportPlan, PlanRefusal> {
    let ImportScan {
        files,
        mut problems,
        notes,
    } = scan_import(path, recurse, stop).map_err(PlanRefusal::Message)?;
    if stop.load(Ordering::Relaxed) {
        return Err(PlanRefusal::Stopped);
    }
    let PlannedFiles {
        mut files,
        invalid,
        unread,
    } = plan_files(db, files.into_iter(), stop)?;
    problems.extend(unread);
    order_versions(&mut files, |file| held_by_library(db, file));
    Ok(ImportPlan {
        origin: path.to_path_buf(),
        vault: vault_identity(db),
        files,
        problems,
        notes,
        invalid,
    })
}

#[cfg(test)]
mod tests;
