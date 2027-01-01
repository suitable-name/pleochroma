//! Native file identities and path comparisons used by CLI recovery.

use std::{
    fs::{self, File, OpenOptions},
    io,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct FileId(u64, [u8; 16]);

#[cfg(unix)]
pub(super) fn opened_id(file: &File) -> io::Result<FileId> {
    use std::os::unix::fs::MetadataExt;
    let metadata = file.metadata()?;
    Ok(FileId(
        metadata.dev(),
        u128::from(metadata.ino()).to_le_bytes(),
    ))
}

#[cfg(windows)]
pub(super) fn opened_id(file: &File) -> io::Result<FileId> {
    use std::{ffi::c_void, os::windows::io::AsRawHandle};
    #[repr(C)]
    struct FileIdInfo {
        volume: u64,
        id: [u8; 16],
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetFileInformationByHandleEx(
            handle: *mut c_void,
            class: i32,
            info: *mut c_void,
            bytes: u32,
        ) -> i32;
    }
    let mut info = FileIdInfo {
        volume: 0,
        id: [0; 16],
    };
    // Class FileIdInfo writes exactly one FILE_ID_INFO to this writable buffer.
    let result = unsafe {
        GetFileInformationByHandleEx(file.as_raw_handle(), 18, (&raw mut info).cast(), 24)
    };
    if result == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(FileId(info.volume, info.id))
}

pub fn file_id(path: &Path) -> io::Result<FileId> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // FILE_FLAG_BACKUP_SEMANTICS permits opening directories for their native identity.
        options.custom_flags(0x0200_0000);
    }
    opened_id(&options.open(path)?)
}

/// Resolve the existing ancestor using the filesystem. Preserve a missing leaf as a path
/// component, and apply parent components only after resolving any preceding native link.
pub(super) fn resolve(path: &Path) -> io::Result<PathBuf> {
    use std::path::Component;
    let absolute = std::path::absolute(path)?;
    let mut resolved = PathBuf::new();
    for component in absolute.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                resolved.pop();
            }
            Component::Prefix(_) | Component::RootDir => resolved.push(component.as_os_str()),
            Component::Normal(name) => {
                #[cfg(windows)]
                validate_component(name)?;
                resolved.push(name);
                match fs::symlink_metadata(&resolved) {
                    Ok(_) => resolved = resolved.canonicalize()?,
                    Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                    Err(error) => return Err(error),
                }
            }
        }
    }
    Ok(resolved)
}

#[cfg(windows)]
fn validate_component(name: &std::ffi::OsStr) -> io::Result<()> {
    let name = name.to_string_lossy();
    let stem = name
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end()
        .to_ascii_uppercase();
    let port = stem
        .strip_prefix("COM")
        .or_else(|| stem.strip_prefix("LPT"));
    if name.ends_with(['.', ' '])
        || name.contains(':')
        || ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"].contains(&stem.as_str())
        || port.is_some_and(|n| {
            ["1", "2", "3", "4", "5", "6", "7", "8", "9", "¹", "²", "³"].contains(&n)
        })
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "ambiguous Windows output path component",
        ));
    }
    Ok(())
}

pub(super) fn key(path: &Path) -> PathBuf {
    if cfg!(windows) {
        PathBuf::from(path.as_os_str().to_string_lossy().to_uppercase())
    } else {
        path.to_owned()
    }
}

/// Reject external hard-link destinations before replacing them. Recovery generations
/// have separate verification for older pairs which historically shared links.
pub fn check_single_link(path: &Path) -> io::Result<()> {
    if link_count(path)? != 1 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("output has multiple hard links at {}", path.display()),
        ));
    }
    Ok(())
}

#[cfg(unix)]
fn link_count(path: &Path) -> io::Result<u64> {
    use std::os::unix::fs::MetadataExt;
    Ok(fs::metadata(path)?.nlink())
}

#[cfg(windows)]
fn link_count(path: &Path) -> io::Result<u64> {
    use std::{ffi::c_void, os::windows::io::AsRawHandle};
    #[repr(C)]
    struct HandleInfo {
        attributes: u32,
        timestamps: [u32; 6],
        volume: u32,
        file_size: [u32; 2],
        links: u32,
        index: [u32; 2],
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetFileInformationByHandle(handle: *mut c_void, info: *mut HandleInfo) -> i32;
    }
    let file = File::open(path)?;
    let mut info = std::mem::MaybeUninit::<HandleInfo>::uninit();
    // The writable buffer has the layout of BY_HANDLE_FILE_INFORMATION.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), info.as_mut_ptr()) } == 0 {
        return Err(io::Error::last_os_error());
    }
    // A successful call initializes the entire structure.
    Ok(u64::from(unsafe { info.assume_init() }.links))
}
