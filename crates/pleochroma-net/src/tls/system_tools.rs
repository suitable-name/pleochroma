//! Where the Windows helper programs of the key-file code live: by full path under the system
//! directory the operating system reports, never by a bare name the search path could resolve
//! to another program.

#[cfg(windows)]
use std::io;
#[cfg(any(windows, test))]
use std::path::{Component, Path, PathBuf};

/// The full path of the helper program `tool` under `dir`: `<dir>/<tool>.exe`, or `<dir>/<tool>`
/// when the name already has an extension.
///
/// # Errors
///
/// A message when `tool` is empty or holds a path separator or a drive colon: the program is
/// always one file directly under `dir`.
#[cfg(any(windows, test))]
pub(super) fn system_tool_path(dir: &Path, tool: &str) -> Result<PathBuf, String> {
    let mut parts = Path::new(tool).components();
    let one_plain_name =
        matches!(parts.next(), Some(Component::Normal(_))) && parts.next().is_none();
    if !one_plain_name || tool.contains(['/', '\\', ':']) {
        return Err(format!("`{tool}` is not a plain program name"));
    }
    let mut path = dir.join(tool);
    if path.extension().is_none() {
        path.set_extension("exe");
    }
    Ok(path)
}

#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetSystemDirectoryW(buffer: *mut u16, size: u32) -> u32;
}

/// The Windows system directory (`C:\Windows\System32`), from the operating system call, not
/// from an environment variable a user can change.
///
/// # Errors
///
/// The operating system's error when the call fails.
#[cfg(windows)]
pub(super) fn system_directory() -> io::Result<PathBuf> {
    use std::{ffi::OsString, os::windows::ffi::OsStringExt};

    const MAX_PATH: usize = 260;
    let mut buffer = vec![0u16; MAX_PATH];
    // The second round only runs when the first buffer was too small.
    for _ in 0..2 {
        let size = u32::try_from(buffer.len()).map_err(io::Error::other)?;
        // SAFETY: the pointer and `size` describe the live, writable buffer `buffer`, of exactly
        // `size` `u16` values; the call writes at most `size` of them.
        let returned = unsafe { GetSystemDirectoryW(buffer.as_mut_ptr(), size) };
        if returned == 0 {
            return Err(io::Error::last_os_error());
        }
        let length = usize::try_from(returned).map_err(io::Error::other)?;
        if length > buffer.len() {
            // Too small: `returned` is the length needed, including the terminating zero.
            buffer.resize(length, 0);
            continue;
        }
        return Ok(PathBuf::from(OsString::from_wide(&buffer[..length])));
    }
    Err(io::Error::other(
        "the system directory changed length while it was read",
    ))
}

/// The full path of the Windows helper program `tool` under the system directory.
///
/// # Errors
///
/// A message with the operating system's reason when the system directory cannot be found, or
/// when `tool` is not a plain program name. There is no fallback to the bare name.
#[cfg(windows)]
pub(super) fn system_tool(tool: &str) -> Result<PathBuf, String> {
    let dir = system_directory()
        .map_err(|e| format!("could not find the Windows system directory: {e}"))?;
    system_tool_path(&dir, tool)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tool_lands_directly_under_the_given_directory() {
        let dir = Path::new("system-dir");
        let path = system_tool_path(dir, "icacls").unwrap();
        assert_eq!(path.parent(), Some(dir));
        assert_eq!(path.file_name().unwrap(), "icacls.exe");
    }

    #[test]
    fn the_extension_is_added_once() {
        let dir = Path::new("system-dir");
        assert_eq!(
            system_tool_path(dir, "whoami")
                .unwrap()
                .file_name()
                .unwrap(),
            "whoami.exe"
        );
        assert_eq!(
            system_tool_path(dir, "whoami.exe")
                .unwrap()
                .file_name()
                .unwrap(),
            "whoami.exe"
        );
    }

    #[test]
    fn a_tool_name_that_is_not_one_plain_file_is_refused() {
        let dir = Path::new("system-dir");
        for bad in [
            "..\\evil",
            "sub/icacls",
            "C:icacls",
            "/abs",
            "\\\\host\\x",
            "",
            ".",
            "..",
        ] {
            assert!(system_tool_path(dir, bad).is_err(), "{bad:?} was accepted");
        }
    }

    /// The system directory comes from the operating system and holds both helpers.
    #[cfg(windows)]
    #[test]
    fn the_system_directory_holds_icacls_and_whoami() {
        let dir = system_directory().unwrap();
        assert!(dir.is_absolute(), "{}", dir.display());
        assert!(system_tool_path(&dir, "icacls").unwrap().is_file());
        assert!(system_tool_path(&dir, "whoami").unwrap().is_file());
        assert_eq!(system_tool("icacls").unwrap(), dir.join("icacls.exe"));
    }
}
