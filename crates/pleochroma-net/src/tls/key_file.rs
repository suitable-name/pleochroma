//! Writing a private key to disk without ever exposing or destroying it.

use std::{fs::File, io::Write, path::Path};

/// Writes a PEM-encoded private key to `path`, restricted to the current user.
///
/// The key is written to a sibling `<name>.tmp`, restricted, flushed to disk and only then
/// renamed over `path`, so an existing good key is never truncated or removed by a failed
/// write or a failed ACL step, and a crash right after the rename cannot leave an empty key;
/// on any failure only the temporary file is deleted.
///
/// A stale `<name>.tmp` (left by a crash, or planted where the directory is writable by
/// others) is removed first and the new one is created exclusively, so the file that
/// receives the key is always one this call created, with the mode or ACL set here, and a
/// symbolic link in its place is never followed. The key is written through the handle that
/// created the file, not through the path a second time.
///
/// # What "restricted" means on each platform
///
/// - **Unix**: the temporary file is `open(2)`-ed with mode `0o600` from the very first
///   syscall that creates it ([`std::os::unix::fs::OpenOptionsExt::mode`]) -- there is no
///   window at all where it exists at a looser mode, since the mode is part of creation,
///   not a separate `chmod` afterward. The rename keeps the mode.
/// - **Windows**: `std` has no equivalent "create with an ACL already attached" call, so
///   this creates the temporary file EMPTY first, restricts its ACL via `icacls`
///   ([`restrict_key_file`]), and only then writes the actual key bytes. The file's mere
///   (empty) existence is briefly visible at the parent directory's inherited
///   permissions, but the private key content itself is never written before the ACL is
///   locked down. The rename carries the restricted ACL over to `path`. The current user is
///   granted access by security identifier (from `whoami /user`), never by account name, so
///   an account whose name has characters outside the console code page works.
/// - **Any other target** (neither Unix nor Windows): writing a key fails with a message,
///   since no restriction is available there.
///
/// Shared by `apps/pleochroma-worker` and `apps/pleochroma-cut` (via
/// [`crate::enroll::claim`]'s `client.key`). Returns a plain `String` rather than
/// [`super::TlsError`] since the failure modes here (directory creation, an external
/// `icacls`/`whoami` process) aren't TLS or certificate-parsing errors.
///
/// # Errors
///
/// A human-readable message if the parent directory can't be created, the file can't be
/// created/written/renamed, or (Windows) its permissions can't be restricted.
pub fn write_private_key_pem(path: &Path, pem: &str) -> Result<(), String> {
    #[cfg(windows)]
    let restrict = restrict_key_file;
    #[cfg(not(windows))]
    let restrict = |_: &Path| -> Result<(), String> { Ok(()) };
    write_private_key_with(path, pem, restrict)
}

/// [`write_private_key_pem`] with the permission-restricting step injected, so a failing
/// step can be exercised on every platform.
fn write_private_key_with(
    path: &Path,
    pem: &str,
    restrict: impl FnOnce(&Path) -> Result<(), String>,
) -> Result<(), String> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("could not create {}: {e}", parent.display()))?;
    }
    let tmp = temp_sibling(path)?;
    let result = write_restricted(&tmp, pem, restrict).and_then(|()| {
        std::fs::rename(&tmp, path).map_err(|e| {
            format!(
                "could not move {} over {}: {e}",
                tmp.display(),
                path.display()
            )
        })
    });
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

/// `<name>.tmp` next to `path`.
fn temp_sibling(path: &Path) -> Result<std::path::PathBuf, String> {
    let mut name = path
        .file_name()
        .ok_or_else(|| format!("{} has no file name", path.display()))?
        .to_os_string();
    name.push(".tmp");
    Ok(path.with_file_name(name))
}

/// Creates `path` empty and private, runs `restrict`, writes `pem` through the creating
/// handle and flushes it to disk.
fn write_restricted(
    path: &Path,
    pem: &str,
    restrict: impl FnOnce(&Path) -> Result<(), String>,
) -> Result<(), String> {
    let mut file = create_empty_private_file(path)?;
    restrict(path).map_err(|e| {
        format!(
            "created {} but could not restrict its permissions ({e}) -- the (empty, key-less) file has been \
             removed rather than left behind world-readable; fix the underlying issue and retry",
            path.display()
        )
    })?;
    file.write_all(pem.as_bytes())
        .and_then(|()| file.sync_all())
        .map_err(|e| format!("could not write {}: {e}", path.display()))
}

/// Removes a stale file or link at `path`, if there is one, so the creation that follows is
/// exclusive.
fn remove_stale(path: &Path) -> Result<(), String> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!(
            "could not remove the stale {}: {e}",
            path.display()
        )),
    }
}

/// Unix half of the private-file creation: mode `0o600` in the same `open(2)` call that
/// creates the file (`0o600` has no group/other bits to begin with, so the process
/// `umask` -- which can only CLEAR bits -- can never widen it). The creation is exclusive
/// (`O_CREAT | O_EXCL`), which also refuses to follow a symbolic link at `path`.
#[cfg(unix)]
fn create_empty_private_file(path: &Path) -> Result<File, String> {
    use std::os::unix::fs::OpenOptionsExt;
    remove_stale(path)?;
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
        .map_err(|e| format!("could not create {}: {e}", path.display()))
}

/// Windows half: create empty and exclusively; the ACL is restricted afterwards by the
/// caller, before any key byte is written.
#[cfg(windows)]
fn create_empty_private_file(path: &Path) -> Result<File, String> {
    remove_stale(path)?;
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|e| format!("could not create {}: {e}", path.display()))
}

/// Any other target has no way to restrict a file, so no key is written.
#[cfg(not(any(unix, windows)))]
fn create_empty_private_file(path: &Path) -> Result<File, String> {
    Err(format!(
        "cannot write {}: this platform has no way to restrict a key file to its owner",
        path.display()
    ))
}

/// The process creation flag that keeps a console program from opening a console window.
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Restricts `path` to the current user (plus `SYSTEM` and `Administrators`) via
/// `icacls` -- Windows has no `chmod`, so this needs an ACL instead.
#[cfg(windows)]
fn restrict_key_file(path: &Path) -> Result<(), String> {
    use std::os::windows::process::CommandExt;

    let sid = current_user_sid()?;
    let path_str = path.to_str().ok_or_else(|| {
        format!(
            "{}: path is not valid Unicode, icacls requires a printable path",
            path.display()
        )
    })?;

    let status = std::process::Command::new("icacls")
        .arg(path_str)
        // Drop inherited ACEs (parent dirs typically grant `Users` read access) before
        // granting anything back, so the end state is exactly the three grants below.
        .arg("/inheritance:r")
        // The current user by SID (`*S-1-5-21-...`): an account name would pass through the
        // console code page and fail to map for a name with non-ASCII characters.
        .arg("/grant:r")
        .arg(format!("*{sid}:F"))
        .arg("/grant:r")
        .arg("SYSTEM:F")
        // Administrators by well-known SID: the localized group name varies by display language.
        .arg("/grant:r")
        .arg("*S-1-5-32-544:F")
        // icacls's own success chatter isn't useful; the exit status is what's checked.
        .stdout(std::process::Stdio::null())
        // A GUI process must not flash a console window.
        .creation_flags(CREATE_NO_WINDOW)
        .status()
        .map_err(|e| format!("failed to run icacls: {e}"))?;

    if !status.success() {
        return Err(format!("icacls exited with {status}"));
    }
    Ok(())
}

/// The security identifier of the current user, from `whoami /user`.
#[cfg(windows)]
fn current_user_sid() -> Result<String, String> {
    use std::os::windows::process::CommandExt;

    let output = std::process::Command::new("whoami")
        .args(["/user", "/fo", "csv", "/nh"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("failed to run whoami: {e}"))?;
    if !output.status.success() {
        return Err(format!("whoami exited with {}", output.status));
    }
    // The account name in the first field is in the console code page and may not be UTF-8;
    // only the SID in the last field is read, and that is ASCII.
    let text = String::from_utf8_lossy(&output.stdout);
    parse_whoami_sid(&text).ok_or_else(|| "whoami did not print a security identifier".to_string())
}

/// The SID in the last field of one `whoami /user /fo csv /nh` line, e.g.
/// `"PC\user","S-1-5-21-1-2-3-1001"`.
#[cfg(any(windows, test))]
fn parse_whoami_sid(text: &str) -> Option<String> {
    let field = text.trim().lines().next()?.rsplit(',').next()?;
    let sid = field.trim().trim_matches('"');
    let valid = sid.starts_with("S-1-")
        && sid.len() > 4
        && sid.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    valid.then(|| sid.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!(
            "pleochroma-net-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ))
    }

    #[test]
    fn write_private_key_pem_creates_parent_dirs_and_writes_the_exact_content() {
        let dir = temp_dir("write-key-test");
        let path = dir.join("nested").join("client.key");
        let pem = "-----BEGIN PRIVATE KEY-----\nfake\n-----END PRIVATE KEY-----\n";

        write_private_key_pem(&path, pem).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), pem);

        std::fs::remove_dir_all(&dir).ok();
    }

    /// A failing permission step leaves an existing key byte-for-byte intact and removes
    /// the temporary file.
    #[test]
    fn a_failed_restrict_step_leaves_an_existing_key_intact() {
        let dir = temp_dir("keep-key-test");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("client.key");
        std::fs::write(&path, "old key").unwrap();

        let err = write_private_key_with(&path, "new key", |_| Err("acl refused".to_string()))
            .unwrap_err();
        assert!(err.contains("acl refused"), "{err}");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "old key");
        assert!(!dir.join("client.key.tmp").exists());

        write_private_key_with(&path, "new key", |_| Ok(())).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "new key");
        assert!(!dir.join("client.key.tmp").exists());

        std::fs::remove_dir_all(&dir).ok();
    }

    /// A leftover `<name>.tmp` is replaced, never written into: the key lands in a file
    /// this call created.
    #[cfg(unix)]
    #[test]
    fn a_stale_temp_file_with_a_loose_mode_is_replaced_by_a_private_one() {
        use std::os::unix::fs::PermissionsExt;
        let dir = temp_dir("stale-tmp-test");
        std::fs::create_dir_all(&dir).unwrap();
        let stale = dir.join("client.key.tmp");
        std::fs::write(&stale, "planted").unwrap();
        std::fs::set_permissions(&stale, std::fs::Permissions::from_mode(0o644)).unwrap();

        let path = dir.join("client.key");
        write_private_key_with(&path, "the key", |_| Ok(())).unwrap();

        assert_eq!(std::fs::read_to_string(&path).unwrap(), "the key");
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        assert!(!stale.exists());

        std::fs::remove_dir_all(&dir).ok();
    }

    /// A symbolic link planted as the temporary file is not followed.
    #[cfg(unix)]
    #[test]
    fn a_symlink_in_place_of_the_temp_file_is_not_followed() {
        let dir = temp_dir("symlink-tmp-test");
        std::fs::create_dir_all(&dir).unwrap();
        let victim = dir.join("victim");
        std::fs::write(&victim, "untouched").unwrap();
        std::os::unix::fs::symlink(&victim, dir.join("client.key.tmp")).unwrap();

        let path = dir.join("client.key");
        write_private_key_with(&path, "the key", |_| Ok(())).unwrap();

        assert_eq!(std::fs::read_to_string(&victim).unwrap(), "untouched");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "the key");

        std::fs::remove_dir_all(&dir).ok();
    }

    /// A stale temporary file is replaced on every platform.
    #[test]
    fn a_stale_temp_file_is_replaced_not_appended_to() {
        let dir = temp_dir("stale-content-test");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("client.key.tmp"), "a much longer stale content").unwrap();

        let path = dir.join("client.key");
        write_private_key_with(&path, "key", |_| Ok(())).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "key");

        std::fs::remove_dir_all(&dir).ok();
    }

    /// The real `whoami` and `icacls` steps, run on Windows: the key is written through the
    /// access rule for the current account by SID, in a directory whose name has a non-ASCII
    /// character, and the file stays readable by that account afterwards.
    #[cfg(windows)]
    #[test]
    fn the_real_icacls_step_restricts_a_key_file_by_sid() {
        let dir = temp_dir("icacls-j\u{fc}rgen-test");
        let path = dir.join("client.key");

        write_private_key_pem(&path, "the key").unwrap();

        assert_eq!(std::fs::read_to_string(&path).unwrap(), "the key");
        assert!(!dir.join("client.key.tmp").exists());
        std::fs::remove_dir_all(&dir).ok();
    }

    /// `whoami /user` answers with a SID this module accepts, whatever the account name is.
    #[cfg(windows)]
    #[test]
    fn the_current_user_sid_is_read_from_the_real_whoami() {
        let sid = current_user_sid().unwrap();
        assert!(sid.starts_with("S-1-"), "{sid}");
        assert_eq!(parse_whoami_sid(&format!("\"x\",\"{sid}\"")), Some(sid));
    }

    /// The SID is the last field; the account name before it may be damaged by the console
    /// code page and is never used.
    #[test]
    fn the_sid_is_read_from_the_last_csv_field_whatever_the_account_name_looks_like() {
        assert_eq!(
            parse_whoami_sid("\"PC\\J\u{fffd}rgen\",\"S-1-5-21-111-222-333-1001\"\r\n"),
            Some("S-1-5-21-111-222-333-1001".to_string())
        );
        assert_eq!(
            parse_whoami_sid("\"DOMAIN\\a,b\",\"S-1-5-21-1-2-3-500\""),
            Some("S-1-5-21-1-2-3-500".to_string())
        );
        assert_eq!(parse_whoami_sid(""), None);
        assert_eq!(parse_whoami_sid("\"PC\\user\""), None);
        assert_eq!(parse_whoami_sid("\"PC\\user\",\"not a sid\""), None);
        assert_eq!(parse_whoami_sid("\"PC\\user\",\"S-1-\""), None);
    }
}
