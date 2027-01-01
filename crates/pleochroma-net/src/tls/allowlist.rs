//! The client-certificate fingerprint allowlist: the file, its parser and the edits made to
//! it while a coordinator runs.

use std::{
    collections::HashSet,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard, PoisonError},
};

use super::{Fingerprint, TlsError, fingerprint_from_hex, fingerprint_to_hex, io_err};

/// An allowlist of trusted client-certificate SHA-256 fingerprints -- the whole
/// revocation story for this design (no CRL, no OCSP).
///
/// # File format
///
/// One entry per line: a 64-character hex fingerprint, optionally followed by
/// whitespace and a `#`-prefixed comment (conventionally the `--name` it was issued
/// under, e.g. `... # laptop`). Blank lines and `#`-comment lines are ignored. Revoking a
/// client is deleting its line -- meant to be hand-editable, not just machine-written.
/// The trailing comment is the device's name as the coordinator window shows it
/// ([`Allowlist::entries`]); a line without one is an unnamed device. A line written when a
/// certificate was issued also ends in `# ends <unix seconds>`, the end of that certificate
/// ([`AllowlistEntry::not_after`]); a line without it (written before ends were recorded, or by
/// hand) has no known end. A UTF-8 byte order mark at the start of the file, which some editors
/// write, is ignored.
///
/// A line that isn't blank, a comment, or 64 hex characters is a load error rather than
/// silently skipped: a typo silently dropping an entry would fail open (nobody notices a
/// client is no longer allowed), the wrong direction for an allowlist to fail in.
///
/// # Editing the file
///
/// [`append_to_allowlist`], [`Allowlist::remove`] and [`Allowlist::rename`] hold one lock
/// for the whole read-modify-write: a mutex for the threads of this process and an
/// operating-system lock on the sibling file `<name>.lock` for other processes (the
/// worker's `cert issue-client` appends from its own process while a coordinator may be
/// renaming a device). The lock file stays beside the allowlist; its content is empty.
#[derive(Debug, Default, Clone)]
pub struct Allowlist {
    fingerprints: HashSet<Fingerprint>,
    entries: Vec<AllowlistEntry>,
}

/// One allowlist line: the fingerprint and the name written after it, if any.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AllowlistEntry {
    /// The client certificate's fingerprint.
    pub fingerprint: Fingerprint,
    /// The trailing `# name` comment, trimmed; `None` for a bare fingerprint (a line written
    /// before names were kept, or by hand).
    pub name: Option<String>,
    /// When the client certificate ends, in seconds since the Unix epoch, as recorded when it was
    /// issued; `None` for a line without that record.
    pub not_after: Option<i64>,
}

/// The marker of the recorded end in a line's comment: `# ends <unix seconds>`.
const ENDS_MARKER: &str = "ends ";

/// Splits the text after a line's first `#` into the name and the recorded end. Text that does not
/// end in `# ends <number>` is all name.
fn split_comment(comment: &str) -> (&str, Option<i64>) {
    if let Some((name, trailer)) = comment.rsplit_once('#')
        && let Some(end) = trailer
            .trim()
            .strip_prefix(ENDS_MARKER)
            .and_then(|seconds| seconds.trim().parse::<i64>().ok())
    {
        return (name, Some(end));
    }
    (comment, None)
}

impl AllowlistEntry {
    /// The name to show: the stored one, or "Unnamed device (middle dot) 3B9E..." with the first
    /// four hex characters of the fingerprint in upper case.
    #[must_use]
    pub fn display_name(&self) -> String {
        self.name.as_ref().map_or_else(
            || {
                let hex = fingerprint_to_hex(&self.fingerprint);
                format!("Unnamed device \u{b7} {}\u{2026}", hex[..4].to_uppercase())
            },
            Clone::clone,
        )
    }
}

/// The byte order mark some editors put at the start of a UTF-8 file.
const BYTE_ORDER_MARK: char = '\u{feff}';

impl Allowlist {
    /// Loads an allowlist from `path`. See the struct docs for the file format.
    ///
    /// # Errors
    ///
    /// [`TlsError::Io`] if `path` can't be opened or read, including if it doesn't
    /// exist -- fail-closed is deliberate; a caller wanting "no allowlist yet" to mean
    /// "trust nobody" should check [`Path::exists`] first.
    /// [`TlsError::MalformedAllowlistLine`] for the first line that isn't blank, a
    /// comment, or a valid fingerprint.
    pub fn load(path: &Path) -> Result<Self, TlsError> {
        let contents = std::fs::read_to_string(path).map_err(|e| io_err(path, e))?;
        let contents = contents.strip_prefix(BYTE_ORDER_MARK).unwrap_or(&contents);
        let mut fingerprints = HashSet::new();
        let mut entries = Vec::new();
        for (i, raw_line) in contents.lines().enumerate() {
            let (code, comment) = raw_line.split_once('#').unwrap_or((raw_line, ""));
            let line = code.trim();
            if line.is_empty() {
                continue;
            }
            let fp =
                fingerprint_from_hex(line).ok_or_else(|| TlsError::MalformedAllowlistLine {
                    path: path.to_path_buf(),
                    line_number: i + 1,
                    line: raw_line.to_string(),
                })?;
            if fingerprints.insert(fp) {
                let (name, not_after) = split_comment(comment);
                let name = name.trim();
                entries.push(AllowlistEntry {
                    fingerprint: fp,
                    name: (!name.is_empty()).then(|| name.to_string()),
                    not_after,
                });
            }
        }
        Ok(Self {
            fingerprints,
            entries,
        })
    }

    /// Every entry in file order, each fingerprint once (the first line wins).
    #[must_use]
    pub fn entries(&self) -> &[AllowlistEntry] {
        &self.entries
    }

    /// Removes every line of `fp` from the allowlist file at `path`.
    ///
    /// Comments, blank lines and all other entries stay. Returns whether a line was removed
    /// (`false` if `fp` was not listed or the file does not exist).
    ///
    /// The file is rewritten atomically and durably: the new text goes to a temporary file
    /// next to it, which is flushed to disk and then replaces it, under the allowlist lock
    /// (see the struct docs). A running coordinator re-reads the file on its next check, so
    /// the device is refused from then on.
    ///
    /// # Errors
    ///
    /// The I/O error from reading, writing or replacing the file.
    pub fn remove(path: &Path, fp: &Fingerprint) -> io::Result<bool> {
        rewrite_allowlist(path, fp, &AllowlistEdit::Remove)
    }

    /// Sets the name of `fp` in the allowlist file at `path`.
    ///
    /// Its line becomes `fingerprint  # name` (a bare fingerprint when `name` is empty after
    /// trimming). The name goes through [`sanitize_allowlist_label`]. Comments, blank lines
    /// and the other entries stay as they are. Returns whether `fp` was found.
    ///
    /// The file is rewritten atomically and durably, as [`Allowlist::remove`] does.
    ///
    /// # Errors
    ///
    /// The I/O error from reading, writing or replacing the file.
    pub fn rename(path: &Path, fp: &Fingerprint, name: &str) -> io::Result<bool> {
        rewrite_allowlist(path, fp, &AllowlistEdit::Rename(name))
    }

    /// Whether `fp` is in the allowlist.
    #[must_use]
    pub fn contains(&self, fp: &Fingerprint) -> bool {
        self.fingerprints.contains(fp)
    }

    /// Number of fingerprints in the allowlist.
    #[must_use]
    pub fn len(&self) -> usize {
        self.fingerprints.len()
    }

    /// Whether the allowlist holds no fingerprints.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.fingerprints.is_empty()
    }
}

/// What [`rewrite_allowlist`] does to the lines of one fingerprint.
enum AllowlistEdit<'a> {
    /// Drop the line.
    Remove,
    /// Rewrite the line with this name.
    Rename(&'a str),
}

/// Applies `edit` to every line of `fp` in the file at `path` and replaces the file
/// atomically and durably (temporary file, flushed to disk, then rename), under the
/// allowlist lock. Lines of other fingerprints, comments, blank lines and each line's own
/// ending are kept byte for byte; a leading byte order mark is dropped.
fn rewrite_allowlist(path: &Path, fp: &Fingerprint, edit: &AllowlistEdit<'_>) -> io::Result<bool> {
    if !path.exists() {
        return Ok(false);
    }
    let _lock = match lock_allowlist(path) {
        Ok(lock) => lock,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e),
    };

    let contents = match std::fs::read_to_string(path) {
        Ok(contents) => contents,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e),
    };
    let contents = contents.strip_prefix(BYTE_ORDER_MARK).unwrap_or(&contents);

    let mut found = false;
    let mut out = String::with_capacity(contents.len() + 32);
    for line in contents.split_inclusive('\n') {
        let body = line.trim_end_matches(['\r', '\n']);
        let ending = &line[body.len()..];
        let code = body.split('#').next().unwrap_or("").trim();
        if fingerprint_from_hex(code).as_ref() != Some(fp) {
            out.push_str(line);
            continue;
        }
        found = true;
        if let AllowlistEdit::Rename(name) = edit {
            // A rename keeps the recorded end of the certificate.
            let not_after = body
                .split_once('#')
                .and_then(|(_, comment)| split_comment(comment).1);
            out.push_str(&fingerprint_to_hex(fp));
            let name = sanitize_allowlist_label(name);
            push_comment(&mut out, name.trim(), not_after);
            out.push_str(ending);
        }
    }
    if !found {
        return Ok(false);
    }

    crate::atomic_write::write_atomic_with(path, |file| {
        file.write_all(out.as_bytes())?;
        if let Ok(meta) = std::fs::metadata(path) {
            // Best effort: the replacement keeps the original's permissions.
            let _ = file.set_permissions(meta.permissions());
        }
        Ok(())
    })?;
    Ok(true)
}

/// Appends the comment of a line: `  # name` when there is a name, then `  # ends <seconds>` when the
/// end is known. Nothing for a bare fingerprint.
fn push_comment(line: &mut String, name: &str, not_after: Option<i64>) {
    if !name.is_empty() || not_after.is_some() {
        line.push_str("  # ");
        line.push_str(name);
    }
    if let Some(end) = not_after {
        line.push_str("  # ");
        line.push_str(ENDS_MARKER);
        line.push_str(&end.to_string());
    }
}

/// The longest label, in UTF-8 bytes (the same limit as a pairing link's display name).
pub const MAX_LABEL_BYTES: usize = 64;

/// Makes a device name or allowlist label safe for the allowlist file.
///
/// The one rule every device name and allowlist label follows: `\r`, `\n`, `#` and the path
/// separators `/` and `\` become `_`, other control characters are dropped, the text is trimmed
/// and cut to [`MAX_LABEL_BYTES`] bytes on a character boundary. The result may be empty.
///
/// So it can never inject a second allowlist line (`\r`/`\n`) or start a comment early
/// (`#`) in the `"{fingerprint}  # {label}"` line that [`append_to_allowlist`] and
/// [`Allowlist::rename`] write, and never names a path. `label` may come from an operator (a
/// `--name` or an enrollment name) or from a remote administrator's rename request, so this
/// makes any text safe for the file. [`Allowlist::load`] rejects the whole file on one
/// malformed line, which would fail every client.
///
/// `pub` so `apps/pleochroma-worker` applies this same rule to an enrollment name before it is
/// minted into a certificate's Subject Common Name; the worker has no second copy.
#[must_use]
pub fn sanitize_allowlist_label(label: &str) -> String {
    let scrubbed: String = label
        .chars()
        .filter_map(|c| match c {
            '\r' | '\n' | '#' | '/' | '\\' => Some('_'),
            c if c.is_control() => None,
            c => Some(c),
        })
        .collect();
    let trimmed = scrubbed.trim();
    let mut end = trimmed.len().min(MAX_LABEL_BYTES);
    while !trimmed.is_char_boundary(end) {
        end -= 1;
    }
    trimmed[..end].trim_end().to_string()
}

/// Serializes every edit of an allowlist file (append, remove, rename) among the threads of
/// this process. [`lock_allowlist`] adds the operating-system lock that covers other
/// processes.
static ALLOWLIST_LOCK: Mutex<()> = Mutex::new(());

/// The allowlist lock, held until dropped: the process-wide mutex and an exclusive
/// operating-system lock on `<path>.lock`.
struct AllowlistLock {
    /// Closing the file releases the operating-system lock; it is dropped first.
    _file: std::fs::File,
    _process: MutexGuard<'static, ()>,
}

/// Takes the allowlist lock for `path`, waiting for any other holder. The directory of
/// `path` must exist.
fn lock_allowlist(path: &Path) -> io::Result<AllowlistLock> {
    let process = ALLOWLIST_LOCK
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    let file = std::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(lock_path(path))?;
    file.lock()?;
    Ok(AllowlistLock {
        _file: file,
        _process: process,
    })
}

/// `<name>.lock` next to the allowlist file.
fn lock_path(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".lock");
    PathBuf::from(name)
}

/// Appends one `fingerprint  # label` line to the allowlist file at `path`, creating
/// the file (and its parent directory) if it doesn't exist yet.
///
/// Used by `pleochroma-worker cert issue-client` to enroll a freshly issued certificate
/// automatically; removing trust later is still the manual one-line file edit above.
/// `label` is sanitized via [`sanitize_allowlist_label`] before being written.
///
/// # Corruption this guards against
///
/// Three separate hazards, all closed here:
/// 1. **No trailing newline on the existing file's last line.** A hand-edited allowlist
///    that doesn't end in `\n` would otherwise glue the new fingerprint onto the
///    previous line's comment (that entry silently stops parsing as a bare
///    fingerprint) or directly onto a bare fingerprint (128 hex characters in a row,
///    which [`Allowlist::load`] rejects as [`TlsError::MalformedAllowlistLine`] --
///    failing every client, not just the new one, since `load` treats one bad line as a
///    hard parse error). Detected by reading the file's last byte first and prefixing a
///    `\n` onto the new line when it's missing (or the file is empty/new).
/// 2. **Interleaved writes.** The whole line is built in a `String` and written with one
///    `write_all` call. `writeln!` on a `File` would issue one write per piece of the
///    format string, which another thread's write could interleave with.
/// 3. **Concurrent edits.** Two appends, or an append and a remove or rename, must not
///    interleave: the "check trailing newline, then write" pair and a rewrite's
///    "read, then replace" would each lose the other's change. The allowlist lock (see
///    [`Allowlist`]) holds the trailing-newline read, the write and the post-write
///    re-validation as one step against other threads and other processes.
///
/// The line is flushed to disk before the lock is released. Re-validates with
/// [`Allowlist::load`] after writing (holding the same lock) so a write that somehow still
/// produced a malformed file is caught immediately, as an error from THIS call, rather than
/// silently failing every future connection's allowlist check.
///
/// # Errors
///
/// [`TlsError::Io`] if the parent directory can't be created, the lock file can't be
/// opened, the existing file can't be read, or the file can't be opened for
/// appending/written to.
/// [`TlsError::MalformedAllowlistLine`] if the post-write re-validation finds the file
/// malformed despite this call's own write.
pub fn append_to_allowlist(path: &Path, fp: &Fingerprint, label: &str) -> Result<(), TlsError> {
    append_to_allowlist_until(path, fp, label, None)
}

/// [`append_to_allowlist`] for a certificate that has just been issued, with its end.
///
/// The line also records when the certificate ends (`not_after`, seconds since the Unix epoch), so
/// the coordinator can warn before a paired device stops working ([`AllowlistEntry::not_after`]).
///
/// # Errors
///
/// As [`append_to_allowlist`].
pub fn append_to_allowlist_until(
    path: &Path,
    fp: &Fingerprint,
    label: &str,
    not_after: Option<i64>,
) -> Result<(), TlsError> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent).map_err(|e| io_err(path, e))?;
    }
    let _lock = lock_allowlist(path).map_err(|e| io_err(path, e))?;

    // Whether the file already ends in a newline (or doesn't exist / is empty, in which
    // case no leading newline is needed either) -- see point 1 above.
    let needs_leading_newline = match std::fs::read(path) {
        Ok(bytes) => !bytes.is_empty() && bytes.last() != Some(&b'\n'),
        Err(e) if e.kind() == io::ErrorKind::NotFound => false,
        Err(e) => return Err(io_err(path, e)),
    };

    let mut line = String::new();
    if needs_leading_newline {
        line.push('\n');
    }
    line.push_str(&fingerprint_to_hex(fp));
    push_comment(&mut line, &sanitize_allowlist_label(label), not_after);
    line.push('\n');

    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .map_err(|e| io_err(path, e))?;
    file.write_all(line.as_bytes())
        .map_err(|e| io_err(path, e))?;
    file.sync_all().map_err(|e| io_err(path, e))?;
    drop(file);

    Allowlist::load(path).map(|_| ())
}

#[cfg(test)]
mod tests;
