use super::*;
use crate::test_dir::TempDir;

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
    let guard = TempDir::new("allowlist-parse");
    let path = guard.path().join("allowlist.txt");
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
}

#[test]
fn allowlist_rejects_a_malformed_line() {
    let guard = TempDir::new("allowlist-bad");
    let path = guard.path().join("allowlist.txt");
    std::fs::write(&path, "not-a-fingerprint\n").unwrap();

    let err = Allowlist::load(&path).unwrap_err();
    assert!(
        matches!(err, TlsError::MalformedAllowlistLine { .. }),
        "{err}"
    );
}

/// the one sanitizer handles control characters, path separators and
/// over-long input, and the writer of the list goes through it. Fails when one case is lost.
#[test]
fn the_label_sanitizer_covers_every_case_and_guards_the_writer() {
    sanitize_allowlist_label_drops_other_control_characters_and_trims();
    sanitize_allowlist_label_makes_path_separators_harmless();
    sanitize_allowlist_label_cuts_on_a_character_boundary();
    append_to_allowlist_sanitizes_a_label_that_would_otherwise_inject_a_line();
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

#[test]
fn sanitize_allowlist_label_drops_other_control_characters_and_trims() {
    assert_eq!(sanitize_allowlist_label("  At\u{7}t\u{0}ic\t "), "Attic");
    assert_eq!(sanitize_allowlist_label("a\u{1b}[31mb"), "a[31mb");
    assert_eq!(sanitize_allowlist_label("\u{85}\u{9f}"), "");
}

#[test]
fn sanitize_allowlist_label_makes_path_separators_harmless() {
    assert_eq!(
        sanitize_allowlist_label("../../etc/passwd"),
        ".._.._etc_passwd"
    );
    assert_eq!(sanitize_allowlist_label("C:\\Users\\me"), "C:_Users_me");
    assert!(!sanitize_allowlist_label("a/b\\c").contains(['/', '\\']));
}

#[test]
fn sanitize_allowlist_label_cuts_on_a_character_boundary() {
    let long = "\u{e4}".repeat(100);
    let cut = sanitize_allowlist_label(&long);
    assert_eq!(cut, "\u{e4}".repeat(MAX_LABEL_BYTES / 2));
    let odd = format!("a{}", "\u{e4}".repeat(100));
    let cut = sanitize_allowlist_label(&odd);
    assert!(cut.len() <= MAX_LABEL_BYTES);
    assert!(cut.starts_with('a'));
    assert_eq!(
        sanitize_allowlist_label(&"x".repeat(1000)).len(),
        MAX_LABEL_BYTES
    );
    // A cut that ends in a space does not leave it.
    let spaced = format!("{} tail", "x".repeat(MAX_LABEL_BYTES - 1));
    assert_eq!(
        sanitize_allowlist_label(&spaced),
        "x".repeat(MAX_LABEL_BYTES - 1)
    );
}

#[test]
fn sanitize_allowlist_label_can_end_up_empty() {
    assert_eq!(sanitize_allowlist_label(""), "");
    assert_eq!(sanitize_allowlist_label(" \t\r"), "_");
    assert_eq!(sanitize_allowlist_label("\u{7}\u{8}"), "");
}

/// An empty label gives a bare fingerprint line, never a dangling comment marker.
#[test]
fn append_to_allowlist_writes_a_bare_fingerprint_for_an_empty_label() {
    let guard = TempDir::new("allowlist-empty-label");
    let path = guard.path().join("allowlist.txt");
    let fp: Fingerprint = patterned_fingerprint(0);

    append_to_allowlist(&path, &fp, "\u{7}").unwrap();

    let contents = std::fs::read_to_string(&path).unwrap();
    assert_eq!(contents, format!("{}\n", fingerprint_to_hex(&fp)));
    assert_eq!(Allowlist::load(&path).unwrap().entries()[0].name, None);
}

/// A label containing `\r\n` must not be able to inject a second,
/// attacker-chosen allowlist line.
#[test]
fn append_to_allowlist_sanitizes_a_label_that_would_otherwise_inject_a_line() {
    let guard = TempDir::new("allowlist-injection");
    let path = guard.path().join("allowlist.txt");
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
}

/// Appending to a hand-edited allowlist whose last line has no trailing
/// newline must not glue the new fingerprint onto the previous line -- both entries
/// must parse as their own, separate lines.
#[test]
fn append_to_allowlist_prefixes_a_newline_when_the_file_lacks_a_trailing_one() {
    let guard = TempDir::new("allowlist-no-trailing-newline");
    let path = guard.path().join("allowlist.txt");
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
}

#[test]
fn append_to_allowlist_creates_file_and_parent_dir() {
    let guard = TempDir::new("allowlist-append");
    let path = guard.path().join("nested").join("allowlist.txt");
    let fp: Fingerprint = patterned_fingerprint(0);

    append_to_allowlist(&path, &fp, "laptop").unwrap();
    let list = Allowlist::load(&path).unwrap();
    assert!(list.contains(&fp));
}

#[test]
fn entries_carry_names_and_unnamed_devices_get_a_fallback() {
    let guard = TempDir::new("allowlist-entries");
    let path = guard.path().join("allowlist.txt");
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
}

#[test]
fn remove_drops_only_that_fingerprint_and_keeps_the_rest() {
    let guard = TempDir::new("allowlist-remove");
    let dir = guard.path();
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
}

#[test]
fn rename_writes_the_comment_and_keeps_other_lines() {
    let guard = TempDir::new("allowlist-rename");
    let path = guard.path().join("allowlist.txt");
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
}

/// a file saved by Notepad or PowerShell 5 with a byte order mark loads, and an edit
/// keeps it loadable.
#[test]
fn a_leading_byte_order_mark_is_ignored_on_load_and_on_rewrite() {
    let guard = TempDir::new("allowlist-bom");
    let path = guard.path().join("allowlist.txt");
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
}

/// the edits take an operating-system lock on `<name>.lock`, so an append from another
/// process cannot land between a rewrite's read and its rename.
#[test]
fn the_allowlist_lock_excludes_a_second_holder_of_the_lock_file() {
    let dir = TempDir::new("allowlist-lock");
    let path = dir.path().join("allowlist.txt");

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
}

/// A line written with the end of its certificate loads with that end and its name; a line
/// written before ends were recorded still loads, with no end. Fails when the end is not written,
/// not read, or read into the name.
#[test]
fn a_recorded_certificate_end_is_read_back_and_an_old_line_has_none() {
    let dir = TempDir::new("allowlist-ends");
    let path = dir.path().join("allowlist.txt");
    let old = patterned_fingerprint(1);
    let new = patterned_fingerprint(2);
    let unnamed = patterned_fingerprint(3);
    std::fs::write(
        &path,
        format!("{}  # old laptop\n", fingerprint_to_hex(&old)),
    )
    .unwrap();
    append_to_allowlist_until(&path, &new, "new laptop", Some(1_893_456_000)).unwrap();
    append_to_allowlist_until(&path, &unnamed, "", Some(1_893_456_001)).unwrap();

    let text = std::fs::read_to_string(&path).unwrap();
    assert!(
        text.contains("  # new laptop  # ends 1893456000\n"),
        "{text}"
    );
    let list = Allowlist::load(&path).unwrap();
    let entry = |fp: &Fingerprint| {
        list.entries()
            .iter()
            .find(|entry| entry.fingerprint == *fp)
            .expect("listed")
            .clone()
    };
    assert_eq!(entry(&old).not_after, None);
    assert_eq!(entry(&old).name.as_deref(), Some("old laptop"));
    assert_eq!(entry(&new).not_after, Some(1_893_456_000));
    assert_eq!(entry(&new).name.as_deref(), Some("new laptop"));
    assert_eq!(entry(&unnamed).not_after, Some(1_893_456_001));
    assert_eq!(entry(&unnamed).name, None);
}

/// Renaming a device keeps the recorded end of its certificate.
#[test]
fn a_rename_keeps_the_recorded_certificate_end() {
    let dir = TempDir::new("allowlist-ends-rename");
    let path = dir.path().join("allowlist.txt");
    let fp = patterned_fingerprint(4);
    append_to_allowlist_until(&path, &fp, "laptop", Some(1_893_456_000)).unwrap();
    assert!(Allowlist::rename(&path, &fp, "desk").unwrap());
    let list = Allowlist::load(&path).unwrap();
    assert_eq!(list.entries()[0].name.as_deref(), Some("desk"));
    assert_eq!(list.entries()[0].not_after, Some(1_893_456_000));
}

/// appends racing renames and removes, all through the lock, lose nothing.
#[test]
fn concurrent_appends_and_rewrites_lose_no_entry() {
    let dir = TempDir::new("allowlist-race");
    let path = dir.path().join("allowlist.txt");
    let keeper = patterned_fingerprint(200);
    append_to_allowlist(&path, &keeper, "keeper").unwrap();

    let appenders: Vec<_> = (0..8u8)
        .map(|i| {
            let path = path.clone();
            std::thread::Builder::new()
                .name(format!("allowlist-appender-{i}"))
                .spawn(move || {
                    let fp = patterned_fingerprint(i);
                    append_to_allowlist(&path, &fp, "device").unwrap();
                    Allowlist::rename(&path, &keeper, &format!("keeper {i}")).unwrap();
                })
                .expect("start the appender thread")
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
}
