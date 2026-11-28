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
/// ([`Allowlist::entries`]); a line without one is an unnamed device. A UTF-8 byte order
/// mark at the start of the file, which some editors write, is ignored.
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
                let name = comment.trim();
                entries.push(AllowlistEntry {
                    fingerprint: fp,
                    name: (!name.is_empty()).then(|| name.to_string()),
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
            out.push_str(&fingerprint_to_hex(fp));
            let name = sanitize_allowlist_label(name);
            let name = name.trim();
            if !name.is_empty() {
                out.push_str("  # ");
                out.push_str(name);
            }
            out.push_str(ending);
        }
    }
    if !found {
        return Ok(false);
    }

    let mut tmp_name = path.as_os_str().to_owned();
    tmp_name.push(".tmp");
    let tmp = PathBuf::from(tmp_name);
    let written = write_synced(&tmp, out.as_bytes()).and_then(|()| {
        if let Ok(meta) = std::fs::metadata(path) {
            // Best effort: the replacement keeps the original's permissions.
            let _ = std::fs::set_permissions(&tmp, meta.permissions());
        }
        std::fs::rename(&tmp, path)
    });
    if let Err(e) = written {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    Ok(true)
}

/// Writes `bytes` to `path` (created or truncated) and flushes them to disk before
/// returning, so a power loss after the following rename cannot leave an empty file.
fn write_synced(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = std::fs::File::create(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

/// Replaces `\r`, `\n`, and `#` in `label` with `_`.
///
/// So it can never inject a second allowlist line (`\r`/`\n`) or start a comment early
/// (`#`) in the `"{fingerprint}  # {label}"` line that [`append_to_allowlist`] and
/// [`Allowlist::rename`] write. `label` may come from an operator (a `--name` or an
/// enrollment name) or from a remote administrator's rename request, so this makes any text
/// safe for the file. [`Allowlist::load`] rejects the whole file on one malformed line,
/// which would fail every client.
///
/// `pub` so `apps/pleochroma-worker`'s `EnrollRegistry::issue` applies the same scrub to the
/// enrollment name before it is minted into a certificate's Subject Common Name.
#[must_use]
pub fn sanitize_allowlist_label(label: &str) -> String {
    label.replace(['\r', '\n', '#'], "_")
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
    line.push_str("  # ");
    line.push_str(&sanitize_allowlist_label(label));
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
mod tests {
    use super::*;

    /// A fingerprint whose byte `i` is `i + shift`, so two shifts give distinct values.
    fn patterned_fingerprint(shift: u8) -> Fingerprint {
        std::array::from_fn(|i| {
            u8::try_from(i)
                .expect("a fingerprint has 32 bytes")
                .wrapping_add(shift)
        })
    }

    #[test]
    fn allowlist_parses_comments_and_blank_lines() {
        let dir = std::env::temp_dir().join(format!(
            "pleochroma-net-allowlist-test-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("allowlist.txt");
        let fp: Fingerprint = patterned_fingerprint(0);
        std::fs::write(
            &path,
            format!(
                "\n# a comment line\n{}  # laptop\n\n",
                fingerprint_to_hex(&fp)
            ),
        )
        .unwrap();

        let list = Allowlist::load(&path).unwrap();
        assert_eq!(list.len(), 1);
        assert!(list.contains(&fp));

        let other: Fingerprint = patterned_fingerprint(1);
        assert!(!list.contains(&other));

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn allowlist_rejects_a_malformed_line() {
        let dir = std::env::temp_dir().join(format!(
            "pleochroma-net-allowlist-bad-test-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("allowlist.txt");
        std::fs::write(&path, "not-a-fingerprint\n").unwrap();

        let err = Allowlist::load(&path).unwrap_err();
        assert!(
            matches!(err, TlsError::MalformedAllowlistLine { .. }),
            "{err}"
        );

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn sanitize_allowlist_label_replaces_line_breaking_and_comment_characters() {
        assert_eq!(sanitize_allowlist_label("laptop"), "laptop");
        assert_eq!(
            sanitize_allowlist_label("evil\r\ndeadbeef  # injected"),
            "evil__deadbeef  _ injected"
        );
        assert_eq!(sanitize_allowlist_label("a\nb"), "a_b");
        assert_eq!(sanitize_allowlist_label("a#b"), "a_b");
    }

    /// A label containing `\r\n` must not be able to inject a second,
    /// attacker-chosen allowlist line.
    #[test]
    fn append_to_allowlist_sanitizes_a_label_that_would_otherwise_inject_a_line() {
        let dir = std::env::temp_dir().join(format!(
            "pleochroma-net-allowlist-injection-test-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("allowlist.txt");
        let fp: Fingerprint = patterned_fingerprint(0);
        let evil_fp: Fingerprint = patterned_fingerprint(1);
        let label = format!(
            "laptop\r\n{}  # not really trusted",
            fingerprint_to_hex(&evil_fp)
        );

        append_to_allowlist(&path, &fp, &label).unwrap();

        // Loads clean (no MalformedAllowlistLine) and contains only the ONE fingerprint
        // actually passed to append_to_allowlist -- the embedded fingerprint-shaped text
        // inside the label never becomes its own trusted entry.
        let list = Allowlist::load(&path).unwrap();
        assert_eq!(list.len(), 1);
        assert!(list.contains(&fp));
        assert!(!list.contains(&evil_fp));

        std::fs::remove_dir_all(&dir).ok();
    }

    /// Appending to a hand-edited allowlist whose last line has no trailing
    /// newline must not glue the new fingerprint onto the previous line -- both entries
    /// must parse as their own, separate lines.
    #[test]
    fn append_to_allowlist_prefixes_a_newline_when_the_file_lacks_a_trailing_one() {
        let dir = std::env::temp_dir().join(format!(
            "pleochroma-net-allowlist-no-trailing-newline-test-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("allowlist.txt");
        let existing: Fingerprint = patterned_fingerprint(0);
        // Deliberately no trailing `\n` -- exactly the hand-edited shape described above.
        std::fs::write(
            &path,
            format!("{}  # existing", fingerprint_to_hex(&existing)),
        )
        .unwrap();

        let new_fp: Fingerprint = patterned_fingerprint(1);
        append_to_allowlist(&path, &new_fp, "new-client").unwrap();

        let contents = std::fs::read_to_string(&path).unwrap();
        assert_eq!(
            contents.lines().count(),
            2,
            "the new entry must be its own line, not glued onto the previous one: {contents:?}"
        );

        let list = Allowlist::load(&path).unwrap();
        assert_eq!(list.len(), 2);
        assert!(list.contains(&existing));
        assert!(list.contains(&new_fp));

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn append_to_allowlist_creates_file_and_parent_dir() {
        let dir = std::env::temp_dir().join(format!(
            "pleochroma-net-allowlist-append-test-{}",
            std::process::id()
        ));
        let path = dir.join("nested").join("allowlist.txt");
        let fp: Fingerprint = patterned_fingerprint(0);

        append_to_allowlist(&path, &fp, "laptop").unwrap();
        let list = Allowlist::load(&path).unwrap();
        assert!(list.contains(&fp));

        std::fs::remove_dir_all(&dir).ok();
    }

    /// A fresh directory for one test, removed by the caller.
    fn test_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "pleochroma-net-allowlist-{tag}-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn entries_carry_names_and_unnamed_devices_get_a_fallback() {
        let dir = test_dir("entries");
        let path = dir.join("allowlist.txt");
        let named = patterned_fingerprint(0);
        let bare = patterned_fingerprint(0x3b);
        std::fs::write(
            &path,
            format!(
                "# header\n{}  # Niklas's S23 \n{}\n{}  #\n",
                fingerprint_to_hex(&named),
                fingerprint_to_hex(&bare),
                fingerprint_to_hex(&named),
            ),
        )
        .unwrap();

        let list = Allowlist::load(&path).unwrap();
        let entries = list.entries();
        assert_eq!(entries.len(), 2, "a repeated fingerprint is listed once");
        assert_eq!(entries[0].fingerprint, named);
        assert_eq!(entries[0].name.as_deref(), Some("Niklas's S23"));
        assert_eq!(entries[0].display_name(), "Niklas's S23");
        assert_eq!(entries[1].fingerprint, bare);
        assert_eq!(entries[1].name, None);
        // Byte 0 of `bare` is 0x3b, byte 1 is 0x3c: "3b3c".
        assert_eq!(
            entries[1].display_name(),
            "Unnamed device \u{b7} 3B3C\u{2026}"
        );

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn remove_drops_only_that_fingerprint_and_keeps_the_rest() {
        let dir = test_dir("remove");
        let path = dir.join("allowlist.txt");
        let a = patterned_fingerprint(0);
        let b = patterned_fingerprint(1);
        std::fs::write(
            &path,
            format!(
                "# keep me\r\n{}  # a\r\n\r\n{}  # b",
                fingerprint_to_hex(&a),
                fingerprint_to_hex(&b)
            ),
        )
        .unwrap();

        assert!(Allowlist::remove(&path, &a).unwrap());
        let contents = std::fs::read_to_string(&path).unwrap();
        assert_eq!(
            contents,
            format!("# keep me\r\n\r\n{}  # b", fingerprint_to_hex(&b))
        );
        let list = Allowlist::load(&path).unwrap();
        assert!(!list.contains(&a));
        assert!(list.contains(&b));
        assert!(!dir.join("allowlist.txt.tmp").exists());

        assert!(!Allowlist::remove(&path, &a).unwrap(), "already gone");
        assert!(!Allowlist::remove(&dir.join("missing.txt"), &a).unwrap());

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn rename_writes_the_comment_and_keeps_other_lines() {
        let dir = test_dir("rename");
        let path = dir.join("allowlist.txt");
        let a = patterned_fingerprint(0);
        let b = patterned_fingerprint(1);
        std::fs::write(
            &path,
            format!(
                "# header\n{}\n{}  # old name\n",
                fingerprint_to_hex(&a),
                fingerprint_to_hex(&b)
            ),
        )
        .unwrap();

        assert!(Allowlist::rename(&path, &a, "Workshop laptop").unwrap());
        assert!(Allowlist::rename(&path, &b, "evil\n# x").unwrap());
        let contents = std::fs::read_to_string(&path).unwrap();
        assert_eq!(
            contents,
            format!(
                "# header\n{}  # Workshop laptop\n{}  # evil__ x\n",
                fingerprint_to_hex(&a),
                fingerprint_to_hex(&b)
            )
        );
        let list = Allowlist::load(&path).unwrap();
        assert_eq!(list.entries()[0].name.as_deref(), Some("Workshop laptop"));

        // An empty name clears it back to a bare fingerprint.
        assert!(Allowlist::rename(&path, &a, "  ").unwrap());
        let list = Allowlist::load(&path).unwrap();
        assert_eq!(list.entries()[0].name, None);
        assert!(!Allowlist::rename(&path, &patterned_fingerprint(9), "x").unwrap());

        std::fs::remove_dir_all(&dir).ok();
    }

    /// A file saved by Notepad or PowerShell 5 with a byte order mark loads, and an edit
    /// keeps it loadable.
    #[test]
    fn a_leading_byte_order_mark_is_ignored_on_load_and_on_rewrite() {
        let dir = test_dir("bom");
        let path = dir.join("allowlist.txt");
        let a = patterned_fingerprint(0);
        let b = patterned_fingerprint(1);
        std::fs::write(
            &path,
            format!(
                "\u{feff}{}  # first\n{}  # second\n",
                fingerprint_to_hex(&a),
                fingerprint_to_hex(&b)
            ),
        )
        .unwrap();

        let list = Allowlist::load(&path).unwrap();
        assert_eq!(list.len(), 2);
        assert!(list.contains(&a) && list.contains(&b));

        assert!(Allowlist::rename(&path, &a, "renamed").unwrap());
        let contents = std::fs::read_to_string(&path).unwrap();
        assert!(!contents.starts_with('\u{feff}'), "{contents:?}");
        let list = Allowlist::load(&path).unwrap();
        assert_eq!(list.entries()[0].name.as_deref(), Some("renamed"));
        assert!(list.contains(&b));

        // The same file with the mark in front of the entry the edit looks for.
        std::fs::write(&path, format!("\u{feff}{}\n", fingerprint_to_hex(&a))).unwrap();
        assert!(Allowlist::remove(&path, &a).unwrap());
        assert!(Allowlist::load(&path).unwrap().is_empty());

        std::fs::remove_dir_all(&dir).ok();
    }

    /// The edits take an operating-system lock on `<name>.lock`, so an append from another
    /// process cannot land between a rewrite's read and its rename.
    #[test]
    fn the_allowlist_lock_excludes_a_second_holder_of_the_lock_file() {
        let dir = test_dir("lock");
        let path = dir.join("allowlist.txt");

        let guard = lock_allowlist(&path).unwrap();
        let other = std::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(false)
            .open(lock_path(&path))
            .unwrap();
        assert!(
            matches!(other.try_lock(), Err(std::fs::TryLockError::WouldBlock)),
            "a second handle on the lock file must not get the lock while it is held"
        );
        drop(guard);
        assert!(other.try_lock().is_ok());
        drop(other);

        std::fs::remove_dir_all(&dir).ok();
    }

    /// Appends racing renames and removes, all through the lock, lose nothing.
    #[test]
    fn concurrent_appends_and_rewrites_lose_no_entry() {
        let dir = test_dir("race");
        let path = dir.join("allowlist.txt");
        let keeper = patterned_fingerprint(200);
        append_to_allowlist(&path, &keeper, "keeper").unwrap();

        let appenders: Vec<_> = (0..8u8)
            .map(|i| {
                let path = path.clone();
                std::thread::spawn(move || {
                    let fp = patterned_fingerprint(i);
                    append_to_allowlist(&path, &fp, "device").unwrap();
                    Allowlist::rename(&path, &keeper, &format!("keeper {i}")).unwrap();
                })
            })
            .collect();
        for handle in appenders {
            handle.join().unwrap();
        }

        let list = Allowlist::load(&path).unwrap();
        assert_eq!(list.len(), 9);
        for i in 0..8u8 {
            assert!(list.contains(&patterned_fingerprint(i)), "device {i} lost");
        }
        assert!(list.contains(&keeper));

        std::fs::remove_dir_all(&dir).ok();
    }
}
