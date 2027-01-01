//! Recoverable file-set writes inside an existing folder.

use std::{
    fs::{self, FileType, Metadata, OpenOptions},
    io,
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
};

/// Files that belong together, such as a certificate and its key.
///
/// `name` reserves the three staging directories `.<name>.new`, `.<name>.ready` and
/// `.<name>.old`. Names use ASCII letters, digits, dots, underscores and hyphens, and
/// each file name must be a distinct portable file name.
#[derive(Clone, Copy, Debug)]
pub struct FileSet {
    pub name: &'static str,
    pub files: &'static [&'static str],
}

static SETS: Mutex<()> = Mutex::new(());

type Rename<'a> = dyn Fn(&Path, &Path) -> io::Result<()> + 'a;

struct Staging {
    new: PathBuf,
    ready: PathBuf,
    old: PathBuf,
}

impl Staging {
    fn new(folder: &Path, set: FileSet) -> io::Result<Self> {
        fn portable_name(name: &str) -> bool {
            !name.is_empty()
                && !name.ends_with('.')
                && name
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_'))
        }

        let staging = Self {
            new: folder.join(format!(".{}.new", set.name)),
            ready: folder.join(format!(".{}.ready", set.name)),
            old: folder.join(format!(".{}.old", set.name)),
        };
        let invalid = |message| io::Error::new(io::ErrorKind::InvalidInput, message);
        if !portable_name(set.name) || set.files.is_empty() {
            return Err(invalid("The file set needs a name and at least one file."));
        }
        for (index, &name) in set.files.iter().enumerate() {
            if !portable_name(name)
                || windows_device(name)
                || set.files[..index]
                    .iter()
                    .any(|file| file.eq_ignore_ascii_case(name))
                || [".new", ".ready", ".old"]
                    .iter()
                    .any(|suffix| name.eq_ignore_ascii_case(&format!(".{}{suffix}", set.name)))
            {
                return Err(invalid(
                    "The file set contains an invalid or repeated file name.",
                ));
            }
        }
        Ok(staging)
    }
}

/// Device names are reserved even when they have an extension.
fn windows_device(name: &str) -> bool {
    let stem = name
        .split('.')
        .next()
        .unwrap_or_default()
        .to_ascii_uppercase();
    matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.as_bytes()[3].is_ascii_digit())
}

fn metadata(path: &Path) -> io::Result<Option<Metadata>> {
    match fs::symlink_metadata(path) {
        Ok(meta) => Ok(Some(meta)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

#[cfg(windows)]
fn is_reparse_point(meta: &Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

#[cfg(not(windows))]
const fn is_reparse_point(_meta: &Metadata) -> bool {
    // Unix directories and regular files are distinguished from links by symlink_metadata.
    false
}

fn collision(path: &Path) -> io::Error {
    io::Error::new(
        io::ErrorKind::AlreadyExists,
        format!(
            "{} contains an unexpected entry. Move it before saving the file set.",
            path.display()
        ),
    )
}

fn directory_exists(path: &Path) -> io::Result<bool> {
    let Some(meta) = metadata(path)? else {
        return Ok(false);
    };
    if !meta.is_dir() || is_reparse_point(&meta) {
        return Err(collision(path));
    }
    Ok(true)
}

/// Whether `folder` exists as a directory or resolves to one through a link.
fn folder_exists(folder: &Path) -> io::Result<bool> {
    let folder = if folder.as_os_str().is_empty() {
        Path::new(".")
    } else {
        folder
    };
    let (found, meta) = super::stage::ancestor_metadata(folder, |missing| {
        // A dangling link is occupied even when its destination is missing.
        if metadata(missing)?.is_some() {
            Err(collision(missing))
        } else {
            Ok(())
        }
    })?;
    if meta.is_dir() {
        Ok(found == folder)
    } else {
        Err(collision(&found))
    }
}

/// Creates the final directory separately so cleanup owns only a folder this write created.
fn create_folder(folder: &Path) -> io::Result<bool> {
    if folder_exists(folder)? {
        return Ok(false);
    }
    fs::create_dir_all(super::parent_of(folder))?;
    match fs::create_dir(folder) {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists && folder_exists(folder)? => {
            Ok(false)
        }
        Err(error) => Err(error),
    }
}

fn file_exists(path: &Path) -> io::Result<bool> {
    let Some(meta) = metadata(path)? else {
        return Ok(false);
    };
    if meta.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!("{} is a folder", path.display()),
        ));
    }
    if !is_regular(&meta) && !meta.file_type().is_symlink() {
        return Err(collision(path));
    }
    Ok(true)
}

fn is_regular(meta: &Metadata) -> bool {
    meta.is_file() && !is_reparse_point(meta)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum StageContents {
    Undecided,
    Decided,
    Backup,
}

/// Validates an existing staging folder before any of its entries are moved or removed.
fn staging_entries(
    folder: &Path,
    set: FileSet,
    contents: StageContents,
) -> io::Result<Option<usize>> {
    if !directory_exists(folder)? {
        return Ok(None);
    }
    let mut count = 0;
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let meta = fs::symlink_metadata(entry.path())?;
        let name = entry.file_name();
        let temporary = contents == StageContents::Undecided
            && name
                .to_str()
                .and_then(|name| name.strip_suffix(".tmp"))
                .is_some_and(|stem| set.files.contains(&stem));
        let known = set.files.iter().any(|file| name == *file) || temporary;
        let allow_link = contents == StageContents::Backup || temporary;
        if !known || !(is_regular(&meta) || allow_link && meta.file_type().is_symlink()) {
            return Err(collision(&entry.path()));
        }
        count += 1;
    }
    Ok(Some(count))
}

#[cfg(windows)]
fn remove_entry(path: &Path, kind: FileType) -> io::Result<()> {
    use std::os::windows::fs::FileTypeExt;
    if kind.is_symlink_dir() {
        fs::remove_dir(path)
    } else {
        fs::remove_file(path)
    }
}

#[cfg(not(windows))]
fn remove_entry(path: &Path, _kind: FileType) -> io::Result<()> {
    fs::remove_file(path)
}

fn remove_staging(folder: &Path, set: FileSet, contents: StageContents) -> io::Result<()> {
    if staging_entries(folder, set, contents)?.is_some() {
        for &name in set.files {
            remove_staged_entry(&folder.join(name))?;
            if contents == StageContents::Undecided {
                remove_staged_entry(&folder.join(format!("{name}.tmp")))?;
            }
        }
        fs::remove_dir(folder)?;
    }
    Ok(())
}

fn remove_staged_entry(path: &Path) -> io::Result<()> {
    if let Some(meta) = metadata(path)? {
        remove_entry(path, meta.file_type())?;
    }
    Ok(())
}

fn warn_failure(path: &Path, result: io::Result<()>) {
    if let Err(error) = result {
        tracing::warn!(path = %path.display(), %error, "could not sync or clean up the file set");
    }
}

/// Checks the destination and recovery layout of a file set without creating or changing files.
///
/// Recoverable interrupted writes are accepted and left in place. The check is serialized
/// with file-set operations in this process. It observes the current layout and cannot
/// guarantee that a later write or filesystem operation will succeed.
///
/// # Errors
///
/// Returns an error for an invalid set, a conflicting folder or entry, an unrecoverable
/// interrupted layout, or a failure to inspect the filesystem.
pub fn check_file_set(folder: &Path, set: FileSet) -> io::Result<()> {
    let _guard = SETS.lock().unwrap_or_else(PoisonError::into_inner);
    let staging = Staging::new(folder, set)?;
    if folder_exists(folder)? {
        check_existing_set(folder, set, &staging)?;
    }
    Ok(())
}

/// Puts the complete set from `build` into `folder`, which is created if needed.
///
/// The folder itself and its other entries are kept in place. If the operation is interrupted
/// after deciding the set, call [`recover_file_set`] before reading its files. File-set
/// operations are serialized within this process. Callers must serialize independent processes
/// using the same set and folder.
///
/// # Errors
///
/// Returns an error for an invalid set, a conflicting entry, or a failure to build or move
/// the files. If moving the files and rolling back both fail, the staged set remains for recovery.
pub fn replace_file_set(
    folder: &Path,
    set: FileSet,
    build: impl FnOnce(&Path) -> io::Result<()>,
) -> io::Result<()> {
    let _guard = SETS.lock().unwrap_or_else(PoisonError::into_inner);
    replace_file_set_with(folder, set, build, &|from, to| fs::rename(from, to))
}

fn replace_file_set_with(
    folder: &Path,
    set: FileSet,
    build: impl FnOnce(&Path) -> io::Result<()>,
    rename: &Rename<'_>,
) -> io::Result<()> {
    let staging = Staging::new(folder, set)?;
    let created_folder = create_folder(folder)?;
    let mut created_new = false;
    let mut created_old = false;
    let decided = (|| {
        if let Some(layout) = check_existing_set(folder, set, &staging)? {
            finish(folder, set, &staging, layout, rename)?;
        }
        remove_staging(&staging.new, set, StageContents::Undecided)?;
        fs::create_dir(&staging.new)?;
        created_new = true;
        build(&staging.new)?;
        sync_staged(&staging.new, set)?;
        fs::create_dir(&staging.old)?;
        created_old = true;
        rename(&staging.new, &staging.ready)
    })();

    if let Err(error) = decided {
        if created_new {
            warn_failure(&staging.new, super::remove_dir_if_present(&staging.new));
        }
        if created_old {
            warn_failure(&staging.old, fs::remove_dir(&staging.old));
        }
        if created_folder {
            warn_failure(folder, fs::remove_dir(folder));
        }
        return Err(error);
    }

    warn_failure(folder, super::sync_dir(folder));
    if let Err(error) = place(folder, set, &staging, rename) {
        match take_back(folder, set, &staging, rename) {
            Ok(()) => {
                clean(folder, set, &staging, true);
                return Err(error);
            }
            Err(rollback) => {
                tracing::warn!(path = %folder.display(), %rollback, "could not restore the previous file set");
                if let Err(retry) = place(folder, set, &staging, rename) {
                    tracing::warn!(path = %folder.display(), %retry, "could not finish placing the file set");
                    return Err(error);
                }
            }
        }
    }
    clean(folder, set, &staging, true);
    Ok(())
}

fn sync_staged(folder: &Path, set: FileSet) -> io::Result<()> {
    let incomplete = || {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("the set {} is not complete", set.name),
        )
    };
    let count = staging_entries(folder, set, StageContents::Decided).map_err(|error| {
        if error.kind() == io::ErrorKind::AlreadyExists {
            incomplete()
        } else {
            error
        }
    })?;
    if count != Some(set.files.len()) {
        return Err(incomplete());
    }
    for &name in set.files {
        OpenOptions::new()
            .read(true)
            .write(cfg!(windows))
            .open(folder.join(name))?
            .sync_all()?;
    }
    super::sync_dir(folder)
}

fn place(folder: &Path, set: FileSet, staging: &Staging, rename: &Rename<'_>) -> io::Result<()> {
    for &name in set.files {
        let ready = staging.ready.join(name);
        if metadata(&ready)?.is_none() {
            continue;
        }
        let target = folder.join(name);
        if file_exists(&target)? {
            let aside = staging.old.join(name);
            if metadata(&aside)?.is_some() {
                return Err(collision(&aside));
            }
            rename(&target, &aside)?;
        }
        rename(&ready, &target)?;
    }
    Ok(())
}

fn take_back(
    folder: &Path,
    set: FileSet,
    staging: &Staging,
    rename: &Rename<'_>,
) -> io::Result<()> {
    for &name in set.files.iter().rev() {
        let target = folder.join(name);
        let ready = staging.ready.join(name);
        let aside = staging.old.join(name);
        if metadata(&ready)?.is_none() {
            rename(&target, &ready)?;
        }
        if metadata(&aside)?.is_some() {
            rename(&aside, &target)?;
        }
    }
    rename(&staging.ready, &staging.new)
}

/// Keep recovery information if the new placement or the restored old set cannot be synced.
fn clean(folder: &Path, set: FileSet, staging: &Staging, clear_new: bool) {
    if let Err(error) = super::sync_dir(folder) {
        warn_failure(folder, Err(error));
        return;
    }
    let removed_ready = directory_exists(&staging.ready).and_then(|present| {
        if present {
            super::sync_dir(&staging.ready)?;
            fs::remove_dir(&staging.ready)?;
        }
        Ok(())
    });
    if let Err(error) = removed_ready {
        warn_failure(&staging.ready, Err(error));
    } else {
        warn_failure(
            &staging.old,
            remove_staging(&staging.old, set, StageContents::Backup),
        );
    }
    if clear_new {
        warn_failure(
            &staging.new,
            remove_staging(&staging.new, set, StageContents::Decided),
        );
    }
    warn_failure(folder, super::sync_dir(folder));
}

/// Finishes a set that an interruption left half in place. When there is nothing to finish,
/// leaves the folder alone, including any staging folder that is still being built.
///
/// # Errors
///
/// Returns an error for an invalid set, a conflicting entry or a failure to finish moving the set.
pub fn recover_file_set(folder: &Path, set: FileSet) -> io::Result<()> {
    let _guard = SETS.lock().unwrap_or_else(PoisonError::into_inner);
    let staging = Staging::new(folder, set)?;
    if folder_exists(folder)?
        && let Some(layout) = finish_layout(folder, set, &staging)?
    {
        finish(folder, set, &staging, layout, &|from, to| {
            fs::rename(from, to)
        })?;
    }
    Ok(())
}

#[derive(Clone, Copy)]
struct FinishLayout {
    ready: bool,
    old: bool,
}

fn check_existing_set(
    folder: &Path,
    set: FileSet,
    staging: &Staging,
) -> io::Result<Option<FinishLayout>> {
    staging_entries(&staging.new, set, StageContents::Undecided)?;
    let layout = finish_layout(folder, set, staging)?;
    if layout.is_none() {
        for &name in set.files {
            file_exists(&folder.join(name))?;
        }
    }
    Ok(layout)
}

fn finish_layout(
    folder: &Path,
    set: FileSet,
    staging: &Staging,
) -> io::Result<Option<FinishLayout>> {
    let ready = staging_entries(&staging.ready, set, StageContents::Decided)?.is_some();
    let old = staging_entries(&staging.old, set, StageContents::Backup)?.is_some();
    if !ready && !old {
        return Ok(None);
    }

    // Check the whole layout before the first move. A missing target must either be in the
    // decided set or, if there is no decided set, have never been moved aside.
    for &name in set.files {
        let target = file_exists(&folder.join(name))?;
        let pending = ready && metadata(&staging.ready.join(name))?.is_some();
        let backed_up = old && metadata(&staging.old.join(name))?.is_some();
        let missing = !target && if ready { !pending } else { backed_up };
        if missing || (pending && backed_up && target) {
            return Err(collision(&folder.join(name)));
        }
    }
    Ok(Some(FinishLayout { ready, old }))
}

fn finish(
    folder: &Path,
    set: FileSet,
    staging: &Staging,
    layout: FinishLayout,
    rename: &Rename<'_>,
) -> io::Result<()> {
    if layout.ready {
        if !layout.old {
            fs::create_dir(&staging.old)?;
        }
        place(folder, set, staging, rename)?;
    }
    clean(folder, set, staging, false);
    Ok(())
}

#[cfg(test)]
mod tests;
