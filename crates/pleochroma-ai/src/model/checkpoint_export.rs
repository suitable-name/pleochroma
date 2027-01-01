//! Durable publication for validated checkpoint artifacts.

use super::{Checkpoint, WeightError};
use crate::env::OBS_LAYOUT_VERSION;
use std::{
    fs::{self, File, OpenOptions},
    io::{self, BufWriter, Read, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

const RESERVED_PREFIX: &[u8] = b".checkpoint-export-";
static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);

/// An unpublished file that was created exclusively by this save.
struct StagedExport {
    path: Option<PathBuf>,
    original: File,
}

impl StagedExport {
    fn create(parent: &Path) -> Result<Self, WeightError> {
        loop {
            let sequence = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
            let name = format!(".checkpoint-export-{}-{sequence}.tmp", std::process::id());
            let path = parent.join(name);
            match OpenOptions::new()
                .read(true)
                .write(true)
                .create_new(true)
                .open(&path)
            {
                Ok(original) => {
                    return Ok(Self {
                        path: Some(path),
                        original,
                    });
                }
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error.into()),
            }
        }
    }

    fn path(&self) -> &Path {
        self.path.as_deref().expect("unpublished export")
    }

    fn reopen(&self) -> Result<File, WeightError> {
        self.verify_path()?;
        let current = File::open(self.path())?;
        if !same_file(&self.original, &current)? {
            return Err(wrong_scratch_identity());
        }
        Ok(current)
    }

    fn verify_path(&self) -> Result<(), WeightError> {
        if owns_path(&self.original, self.path())? {
            Ok(())
        } else {
            Err(wrong_scratch_identity())
        }
    }

    fn replaced(&mut self) {
        self.path = None;
    }
}

impl Drop for StagedExport {
    fn drop(&mut self) {
        if let Some(path) = &self.path
            && self.verify_path().is_ok()
        {
            let _ = fs::remove_file(path);
        }
    }
}

pub(super) fn publish(
    checkpoint: &Checkpoint,
    path: &Path,
    before_replace: impl FnOnce(&File) -> io::Result<()>,
) -> Result<(), WeightError> {
    stage_and_publish(
        checkpoint,
        path,
        |file| {
            let writer = encode_and_flush(BufWriter::new(file), checkpoint)?;
            writer.get_ref().sync_all()?;
            Ok(())
        },
        before_replace,
    )
}

fn encode_and_flush<W: Write>(mut writer: W, checkpoint: &Checkpoint) -> Result<W, WeightError> {
    serde_json::to_writer(&mut writer, checkpoint)?;
    writer.flush()?;
    Ok(writer)
}

fn stage_and_publish(
    checkpoint: &Checkpoint,
    path: &Path,
    write: impl FnOnce(&File) -> Result<(), WeightError>,
    before_replace: impl FnOnce(&File) -> io::Result<()>,
) -> Result<(), WeightError> {
    let name = path
        .file_name()
        .ok_or_else(|| WeightError::Invalid("checkpoint path has no file name".into()))?;
    if is_reserved_name(name) {
        return Err(WeightError::Invalid(
            "checkpoint destination uses the reserved .checkpoint-export- prefix".into(),
        ));
    }
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let parent = parent.canonicalize()?;
    let destination = parent.join(name);
    let mut staged = StagedExport::create(&parent)?;
    write(&staged.original)?;

    let file = staged.reopen()?;
    let mut bytes = Vec::new();
    (&file).read_to_end(&mut bytes)?;
    let reopened = Checkpoint::load_bytes(&bytes, OBS_LAYOUT_VERSION)?;
    if reopened != *checkpoint {
        return Err(WeightError::Invalid(
            "checkpoint reloaded with different metadata or weights".into(),
        ));
    }
    replace(&mut staged, &destination, &parent, || before_replace(&file))
}

fn wrong_scratch_identity() -> WeightError {
    WeightError::Invalid("checkpoint scratch path changed identity".into())
}

fn is_reserved_name(name: &std::ffi::OsStr) -> bool {
    name.as_encoded_bytes()
        .get(..RESERVED_PREFIX.len())
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case(RESERVED_PREFIX))
}

#[cfg(unix)]
fn owns_path(original: &File, path: &Path) -> io::Result<bool> {
    let candidate = fs::symlink_metadata(path)?;
    Ok(candidate.is_file() && same_inode(&original.metadata()?, &candidate))
}

#[cfg(unix)]
fn same_file(original: &File, current: &File) -> io::Result<bool> {
    Ok(same_inode(&original.metadata()?, &current.metadata()?))
}

#[cfg(unix)]
fn same_inode(original: &fs::Metadata, current: &fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;

    original.dev() == current.dev() && original.ino() == current.ino()
}

#[cfg(windows)]
fn owns_path(original: &File, path: &Path) -> io::Result<bool> {
    use std::os::windows::fs::OpenOptionsExt;

    const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
    let current = OpenOptions::new()
        .read(true)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)?;
    Ok(current.metadata()?.is_file() && same_file(original, &current)?)
}

#[cfg(windows)]
fn same_file(original: &File, current: &File) -> io::Result<bool> {
    use std::os::windows::io::{AsRawHandle, RawHandle};

    const FILE_ID_INFO_CLASS: i32 = 18;

    #[repr(C)]
    #[derive(PartialEq, Eq)]
    struct FileIdInfo {
        volume_serial_number: u64,
        file_id: [u8; 16],
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        #[link_name = "GetFileInformationByHandleEx"]
        fn get_file_information_by_handle_ex(
            file: RawHandle,
            info_class: i32,
            info: *mut FileIdInfo,
            size: u32,
        ) -> i32;
    }

    let identity = |file: &File| -> io::Result<FileIdInfo> {
        let mut info = FileIdInfo {
            volume_serial_number: 0,
            file_id: [0; 16],
        };
        // SAFETY: The file remains open, and info points to a writable FILE_ID_INFO of the
        // specified length for the lifetime of the call.
        let result = unsafe {
            get_file_information_by_handle_ex(
                file.as_raw_handle(),
                FILE_ID_INFO_CLASS,
                &raw mut info,
                size_of::<FileIdInfo>() as u32,
            )
        };
        if result == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(info)
    };

    Ok(identity(original)? == identity(current)?)
}

#[cfg(not(any(unix, windows)))]
fn owns_path(_original: &File, _path: &Path) -> io::Result<bool> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "checkpoint file identity is unsupported",
    ))
}

#[cfg(not(any(unix, windows)))]
fn same_file(_original: &File, _current: &File) -> io::Result<bool> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "checkpoint file identity is unsupported",
    ))
}

#[cfg(unix)]
fn replace(
    staged: &mut StagedExport,
    path: &Path,
    parent: &Path,
    before_replace: impl FnOnce() -> io::Result<()>,
) -> Result<(), WeightError> {
    replace_and_sync(staged, path, parent, before_replace, File::sync_all)
}

#[cfg(unix)]
fn replace_and_sync(
    staged: &mut StagedExport,
    path: &Path,
    parent: &Path,
    before_replace: impl FnOnce() -> io::Result<()>,
    sync_directory: impl FnOnce(&File) -> io::Result<()>,
) -> Result<(), WeightError> {
    // All publications within this directory serialize on the same inode. The lock is released
    // by the OS even if a process exits between rename and the directory sync.
    let directory = File::open(parent)?;
    directory.lock()?;
    before_replace()?;
    staged.verify_path()?;
    fs::rename(staged.path(), path)?;
    staged.replaced();
    sync_directory(&directory).map_err(WeightError::PublicationUncertain)
}

#[cfg(windows)]
fn replace(
    staged: &mut StagedExport,
    path: &Path,
    parent: &Path,
    before_replace: impl FnOnce() -> io::Result<()>,
) -> Result<(), WeightError> {
    use std::os::windows::{ffi::OsStrExt, fs::OpenOptionsExt};

    const DELETE: u32 = 0x0001_0000;
    const FILE_FLAG_DELETE_ON_CLOSE: u32 = 0x0400_0000;
    const MOVEFILE_REPLACE_EXISTING: u32 = 0x1;
    const MOVEFILE_WRITE_THROUGH: u32 = 0x8;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        #[link_name = "MoveFileExW"]
        fn move_file_ex_w(from: *const u16, to: *const u16, flags: u32) -> i32;
    }

    let reservation = parent.join(".checkpoint-export-lock");
    let mut options = OpenOptions::new();
    options
        .write(true)
        .access_mode(DELETE)
        .share_mode(0)
        .custom_flags(FILE_FLAG_DELETE_ON_CLOSE)
        .create_new(true);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    let lease = loop {
        match options.open(&reservation) {
            Ok(lease) => break lease,
            Err(error) if matches!(error.raw_os_error(), Some(5 | 32 | 80 | 183)) => {
                if std::time::Instant::now() >= deadline {
                    return Err(WeightError::PublicationBusy(path.to_owned()));
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            Err(error) => return Err(error.into()),
        }
    };
    let wide = |path: &Path| -> io::Result<Vec<u16>> {
        let mut units: Vec<_> = path.as_os_str().encode_wide().collect();
        if units.contains(&0) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "NUL in checkpoint path",
            ));
        }
        units.push(0);
        Ok(units)
    };
    // Resolve any existing short-name alias before it can address scratch or the reservation.
    if let Ok(existing) = path.canonicalize()
        && existing.file_name().is_some_and(is_reserved_name)
    {
        return Err(WeightError::Invalid(
            "checkpoint destination aliases a reserved file".into(),
        ));
    }
    let from = wide(staged.path())?;
    let to = wide(path)?;
    before_replace()?;
    staged.verify_path()?;
    // SAFETY: Both pointers address valid, nul-terminated UTF-16 paths and remain live through
    // the call. A same-directory replacement uses a rename, with write-through requested.
    let result = unsafe {
        move_file_ex_w(
            from.as_ptr(),
            to.as_ptr(),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    };
    if result == 0 {
        let error = io::Error::last_os_error();
        if !matches!(staged.path().try_exists(), Ok(true)) {
            staged.replaced();
            return Err(WeightError::PublicationUncertain(error));
        }
        return Err(error.into());
    }
    staged.replaced();
    drop(lease);
    Ok(())
}

#[cfg(not(any(unix, windows)))]
fn replace(
    _staged: &mut StagedExport,
    _path: &Path,
    _parent: &Path,
    _before_replace: impl FnOnce() -> io::Result<()>,
) -> Result<(), WeightError> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "checkpoint publishing is unsupported",
    )
    .into())
}

#[cfg(test)]
#[path = "checkpoint_export_tests.rs"]
mod tests;
