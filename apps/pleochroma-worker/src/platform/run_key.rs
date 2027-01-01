//! The Windows login entry: one value of the current user's `Run` key, read and written through
//! the registry API (through `windows-sys`), not through the text of `reg.exe`.
//!
//! The API gives the exact UTF-16 string, so a path with non-ASCII characters compares as it is,
//! and it tells "the value is not there" (`ERROR_FILE_NOT_FOUND`) from "it could not be read or
//! changed" (any other code). `reg.exe` run under a time limit could not: a timeout or a start
//! failure looked like an absent entry, and `disable` then left the entry in place with the
//! switch off. The pure parts (the string conversion, the codes, the verdicts) are compiled for
//! the tests on every platform.

/// The value's name under the `Run` key.
pub const RUN_VALUE: &str = "PleochromaCoordinator";

/// The `Run` key below `HKEY_CURRENT_USER`.
pub const RUN_SUBKEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

const ERROR_SUCCESS: u32 = 0;
const ERROR_FILE_NOT_FOUND: u32 = 2;

/// What the registry said about one call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RegistryStatus {
    /// The call worked.
    Done,
    /// The value (or its key) is not there.
    NotFound,
    /// The call failed with this system code.
    Failed(u32),
}

/// The status of a system error code.
pub const fn status_of(code: u32) -> RegistryStatus {
    match code {
        ERROR_SUCCESS => RegistryStatus::Done,
        ERROR_FILE_NOT_FOUND => RegistryStatus::NotFound,
        other => RegistryStatus::Failed(other),
    }
}

/// The text as the registry API wants it: UTF-16 with the closing zero.
pub fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

/// A string value read into `units`: everything before the first zero.
pub fn decode_value(units: &[u16]) -> String {
    let end = units
        .iter()
        .position(|&unit| unit == 0)
        .unwrap_or(units.len());
    String::from_utf16_lossy(&units[..end])
}

/// Whether the value read is exactly the command a new entry would carry. Exact: the same
/// characters, not the same shape.
pub fn is_current_value(value: Option<&str>, command: &str) -> bool {
    value == Some(command)
}

/// The result of removing the value: a value that is already gone is success; any other failure
/// is an error, so a caller never takes "could not tell" for "removed".
pub fn removal_result(status: RegistryStatus) -> Result<(), String> {
    match status {
        RegistryStatus::Done | RegistryStatus::NotFound => Ok(()),
        RegistryStatus::Failed(code) => Err(format!(
            "could not remove the login entry from the registry (error {code})"
        )),
    }
}

/// The result of writing the value.
pub fn write_result(status: RegistryStatus) -> Result<(), String> {
    match status {
        RegistryStatus::Done => Ok(()),
        RegistryStatus::NotFound => {
            Err("could not add the login entry to the registry (the key is missing)".to_owned())
        }
        RegistryStatus::Failed(code) => Err(format!(
            "could not add the login entry to the registry (error {code})"
        )),
    }
}

#[cfg(windows)]
mod api {
    // The registry calls and constants of the system's own headers (`HKEY_CURRENT_USER`,
    // `RRF_RT_REG_SZ` only a string value is accepted, `REG_SZ`, `ERROR_MORE_DATA` the buffer
    // was too small); each call answers with the system error code (`ERROR_SUCCESS` is 0).
    pub(super) use windows_sys::Win32::{
        Foundation::ERROR_MORE_DATA,
        System::Registry::{
            HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegGetValueW,
            RegSetKeyValueW,
        },
    };
}

/// The value as it stands: `Ok(None)` when it is not there, `Err(code)` when the registry could
/// not be read.
#[cfg(windows)]
pub fn read() -> Result<Option<String>, u32> {
    use std::ptr::null_mut;
    let key = wide(RUN_SUBKEY);
    let name = wide(RUN_VALUE);
    let mut bytes: u32 = 0;
    // SAFETY: both strings are zero-terminated and outlive the call; a null data pointer asks
    // only for the size, which is written to `bytes`.
    let code = unsafe {
        api::RegGetValueW(
            api::HKEY_CURRENT_USER,
            key.as_ptr(),
            name.as_ptr(),
            api::RRF_RT_REG_SZ,
            null_mut(),
            null_mut(),
            &raw mut bytes,
        )
    };
    match status_of(code) {
        RegistryStatus::Done => {}
        RegistryStatus::NotFound => return Ok(None),
        RegistryStatus::Failed(code) => return Err(code),
    }
    // The value can grow between the two calls: ask again with the size the system names.
    for _ in 0..4 {
        let units = usize::try_from(bytes).unwrap_or(0).div_ceil(2).max(1);
        let mut buffer = vec![0_u16; units];
        let mut size = u32::try_from(units * 2).unwrap_or(u32::MAX);
        // SAFETY: the strings are zero-terminated and outlive the call; `buffer` holds `size`
        // bytes, which is what the call may write.
        let code = unsafe {
            api::RegGetValueW(
                api::HKEY_CURRENT_USER,
                key.as_ptr(),
                name.as_ptr(),
                api::RRF_RT_REG_SZ,
                null_mut(),
                buffer.as_mut_ptr().cast::<std::ffi::c_void>(),
                &raw mut size,
            )
        };
        if code == api::ERROR_MORE_DATA {
            bytes = size;
            continue;
        }
        return match status_of(code) {
            RegistryStatus::Done => Ok(Some(decode_value(&buffer))),
            RegistryStatus::NotFound => Ok(None),
            RegistryStatus::Failed(code) => Err(code),
        };
    }
    Err(api::ERROR_MORE_DATA)
}

/// Writes the value (creating the key's value, replacing an older one).
#[cfg(windows)]
pub fn write(command: &str) -> RegistryStatus {
    let key = wide(RUN_SUBKEY);
    let name = wide(RUN_VALUE);
    let data = wide(command);
    let size = u32::try_from(data.len() * 2).unwrap_or(u32::MAX);
    // SAFETY: the strings are zero-terminated and outlive the call; `data` holds `size` bytes.
    let code = unsafe {
        api::RegSetKeyValueW(
            api::HKEY_CURRENT_USER,
            key.as_ptr(),
            name.as_ptr(),
            api::REG_SZ,
            data.as_ptr().cast::<std::ffi::c_void>(),
            size,
        )
    };
    status_of(code)
}

/// Deletes the value.
#[cfg(windows)]
pub fn delete() -> RegistryStatus {
    let key = wide(RUN_SUBKEY);
    let name = wide(RUN_VALUE);
    // SAFETY: both strings are zero-terminated and outlive the call.
    let code =
        unsafe { api::RegDeleteKeyValueW(api::HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr()) };
    status_of(code)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_value_and_key_have_their_own_names() {
        assert_eq!(RUN_VALUE, "PleochromaCoordinator");
        assert_eq!(RUN_SUBKEY, r"Software\Microsoft\Windows\CurrentVersion\Run");
    }

    #[test]
    fn system_codes_become_their_status() {
        assert_eq!(status_of(0), RegistryStatus::Done);
        assert_eq!(status_of(2), RegistryStatus::NotFound);
        assert_eq!(status_of(5), RegistryStatus::Failed(5));
    }

    #[test]
    fn text_goes_to_the_registry_as_utf16_with_a_closing_zero_and_back() {
        let path = "\"C:\\Users\\Ren\u{e9}e \u{d6}\\pleochroma-worker.exe\" --minimized";
        let units = wide(path);
        assert_eq!(units.last(), Some(&0));
        assert_eq!(decode_value(&units), path);
        // Only what comes before the first zero belongs to the value.
        assert_eq!(decode_value(&[104, 105, 0, 120, 0]), "hi");
        assert_eq!(decode_value(&[]), "");
    }

    #[test]
    fn a_value_is_current_only_when_every_character_matches() {
        let command = "\"C:\\Users\\Ren\u{e9}e\\worker.exe\" --minimized";
        assert!(is_current_value(Some(command), command));
        // Two install paths that differ only in a non-ASCII character are two paths.
        let other = "\"C:\\Users\\Ren\u{e8}e\\worker.exe\" --minimized";
        assert!(!is_current_value(Some(other), command));
        assert!(!is_current_value(None, command));
    }

    #[test]
    fn removing_an_absent_value_succeeds_and_a_failure_is_an_error() {
        assert_eq!(removal_result(RegistryStatus::Done), Ok(()));
        assert_eq!(removal_result(RegistryStatus::NotFound), Ok(()));
        let error = removal_result(RegistryStatus::Failed(5)).unwrap_err();
        assert!(error.contains("error 5"), "{error}");
    }

    #[test]
    fn writing_reports_every_failure() {
        assert_eq!(write_result(RegistryStatus::Done), Ok(()));
        assert!(write_result(RegistryStatus::Failed(5)).is_err());
        assert!(write_result(RegistryStatus::NotFound).is_err());
    }
}
